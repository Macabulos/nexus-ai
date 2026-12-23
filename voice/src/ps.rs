//! Helpers to run Windows speech through the .NET speech APIs that ship with
//! Windows (System.Speech). This works offline with no extra install.

use crate::VoiceError;
use base64::Engine as _;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::Child;
#[cfg(windows)]
use std::process::{Command, Stdio};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Encode a PowerShell script as UTF-16LE base64 for `-EncodedCommand`.
pub fn encode_script(script: &str) -> String {
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Spawn a hidden PowerShell process that runs `script` and captures stdout.
pub fn spawn_powershell(script: &str) -> Result<Child, VoiceError> {
    // shortcut: voice uses the Windows speech engine through PowerShell; add espeak-ng / Vosk for Linux.
    #[cfg(not(windows))]
    {
        let _ = script;
        return Err(VoiceError::Unavailable("Voice is not available on Linux yet.".to_string()));
    }
    #[cfg(windows)]
    spawn_powershell_windows(script)
}

#[cfg(windows)]
fn spawn_powershell_windows(script: &str) -> Result<Child, VoiceError> {
    let encoded = encode_script(script);
    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-EncodedCommand",
            &encoded,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| VoiceError::Unavailable(format!("Could not start Windows PowerShell: {e}")))
}

fn base64_text(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text.as_bytes())
}

/// PowerShell script for text-to-speech. Text is passed as base64, so it can
/// never break out of the script.
pub fn speak_script(text: &str, rate: i32) -> String {
    let rate = rate.clamp(-10, 10);
    let encoded = base64_text(text);
    format!(
        "$ErrorActionPreference = 'Stop'; \
Add-Type -AssemblyName System.Speech; \
$t = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{encoded}')); \
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
$s.Rate = {rate}; \
$s.Speak($t); \
$s.Dispose();"
    )
}

/// PowerShell script for offline dictation. Prints "READY" once the microphone is
/// open, then "TEXT:<phrase>" after every phrase, until `stop_file` appears.
pub fn recognize_script(stop_file: &str) -> String {
    let stop = base64_text(stop_file);
    let parent = std::process::id();
    format!(
        r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
Add-Type -AssemblyName System.Speech
$stopFile = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{stop}'))
$installed = [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()
if ($installed.Count -eq 0) {{ [Console]::Out.Write('NO_RECOGNIZER'); exit 3 }}
$rec = $installed | Where-Object {{ $_.Culture.Name -like 'en-*' }} | Select-Object -First 1
if ($rec -eq $null) {{ $rec = $installed | Select-Object -First 1 }}
try {{
  # The microphone must never stay open after NEXUS is gone.
  $parent = [Diagnostics.Process]::GetProcessById({parent})
  $r = New-Object System.Speech.Recognition.SpeechRecognitionEngine($rec)
  $r.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))
  $r.SetInputToDefaultAudioDevice()
  Register-ObjectEvent $r SpeechRecognized -SourceIdentifier nexus_text
  Register-ObjectEvent $r RecognizeCompleted -SourceIdentifier nexus_done
  $r.RecognizeAsync([System.Speech.Recognition.RecognizeMode]::Multiple)
  [Console]::Out.WriteLine('READY')
  $giveUp = $null
  $level = 0
  $heard = $false
  while ($true) {{
    $done = [bool](Get-Event -SourceIdentifier nexus_done -ErrorAction SilentlyContinue)
    foreach ($e in @(Get-Event -SourceIdentifier nexus_text -ErrorAction SilentlyContinue)) {{
      Remove-Event -EventIdentifier $e.EventIdentifier
      $result = $e.SourceEventArgs.Result
      # Background noise comes back as words with a very low confidence.
      if ($result.Confidence -ge 0.3) {{ $heard = $true; [Console]::Out.WriteLine('TEXT:' + $result.Text) }}
    }}
    if ($done -or $parent.HasExited) {{ break }}
    $level = [Math]::Max($level, $r.AudioLevel)
    if ($giveUp -eq $null) {{
      if (Test-Path -LiteralPath $stopFile) {{
        # Finishes the phrase being spoken before it stops.
        $r.RecognizeAsyncStop()
        $giveUp = (Get-Date).AddSeconds(4)
      }}
    }} elseif ((Get-Date) -gt $giveUp) {{ break }}
    Start-Sleep -Milliseconds 100
  }}
  if (-not $heard -and $level -eq 0) {{ [Console]::Out.Write('MIC_SILENT'); exit 5 }}
}} catch {{
  [Console]::Out.Write('ERROR:' + $_.Exception.Message)
  exit 4
}}
"#
    )
}
