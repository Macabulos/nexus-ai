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

/// Finds human speech in recorded audio (Silero) and writes it down (NVIDIA Parakeet). The models are
/// installed by scripts/setup-voice.ps1.
const SPEECH_CODE: &str = r#"
Add-Type -TypeDefinition @'
using System; using System.IO; using System.Runtime.InteropServices;
public static class Speech {
  const string D = "sherpa-onnx-c-api.dll";
  [StructLayout(LayoutKind.Sequential)] struct Model { public IntPtr path; public float threshold, minSilence, minSpeech; public int window; public float maxSpeech; }
  [StructLayout(LayoutKind.Sequential)] struct Config { public Model silero; public int rate, threads; public IntPtr provider; public int debug; public Model ten; }
  [DllImport("kernel32", CharSet = CharSet.Unicode)] static extern IntPtr LoadLibraryW(string path);
  [DllImport(D)] static extern IntPtr SherpaOnnxCreateVoiceActivityDetector(ref Config c, float seconds);
  [DllImport(D)] static extern void SherpaOnnxVoiceActivityDetectorAcceptWaveform(IntPtr v, float[] x, int n);
  [DllImport(D)] static extern int SherpaOnnxVoiceActivityDetectorDetected(IntPtr v);
  [DllImport(D)] static extern void SherpaOnnxVoiceActivityDetectorReset(IntPtr v);
  [DllImport(D)] static extern IntPtr SherpaOnnxCreateOfflineRecognizer(IntPtr config);
  [DllImport(D)] static extern IntPtr SherpaOnnxCreateOfflineStream(IntPtr r);
  [DllImport(D)] static extern void SherpaOnnxAcceptWaveformOffline(IntPtr s, int rate, float[] x, int n);
  [DllImport(D)] static extern void SherpaOnnxDecodeOfflineStream(IntPtr r, IntPtr s);
  [DllImport(D)] static extern IntPtr SherpaOnnxGetOfflineStreamResult(IntPtr s);
  [DllImport(D)] static extern void SherpaOnnxDestroyOfflineRecognizerResult(IntPtr r);
  [DllImport(D)] static extern void SherpaOnnxDestroyOfflineStream(IntPtr s);
  static IntPtr vad, words;
  public static void LoadWords(string dir) {
    // SherpaOnnxOfflineRecognizerConfig of sherpa-onnx 2.0.4 on x64: 640 bytes, only these fields are set.
    var c = Marshal.AllocHGlobal(640);
    Marshal.Copy(new byte[640], 0, c, 640);
    Marshal.WriteInt32(c, 0, 16000);
    Marshal.WriteInt32(c, 4, 80);
    Marshal.WriteInt32(c, 112, 3); // threads
    Action<int, string> set = (at, s) => Marshal.WriteIntPtr(c, at, Marshal.StringToHGlobalAnsi(s));
    set(40, Path.Combine(dir, "parakeet.onnx"));
    set(104, Path.Combine(dir, "tokens.txt"));
    set(120, "cpu");
    set(544, "greedy_search");
    words = SherpaOnnxCreateOfflineRecognizer(c);
    if (words == IntPtr.Zero) throw new Exception("Could not load the speech recognition model");
  }
  public static string Text(byte[] pcm, int rate) {
    var x = new float[pcm.Length / 2];
    for (int i = 0; i < x.Length; i++) x[i] = BitConverter.ToInt16(pcm, i * 2) / 32768f;
    var s = SherpaOnnxCreateOfflineStream(words);
    SherpaOnnxAcceptWaveformOffline(s, rate, x, x.Length);
    SherpaOnnxDecodeOfflineStream(words, s);
    var r = SherpaOnnxGetOfflineStreamResult(s);
    var p = Marshal.ReadIntPtr(r); // UTF-8 text
    int n = 0;
    while (Marshal.ReadByte(p, n) != 0) n++;
    var b = new byte[n];
    Marshal.Copy(p, b, 0, n);
    SherpaOnnxDestroyOfflineRecognizerResult(r);
    SherpaOnnxDestroyOfflineStream(s);
    return System.Text.Encoding.UTF8.GetString(b).Trim();
  }
  public static void Load(string dir) {
    // By full path: Windows has its own, incompatible onnxruntime.dll in System32.
    foreach (var f in new[] { "onnxruntime.dll", D })
      if (LoadLibraryW(Path.Combine(dir, f)) == IntPtr.Zero) throw new Exception("Could not load " + f);
    var c = new Config { rate = 16000, threads = 1, provider = Marshal.StringToHGlobalAnsi("cpu") };
    c.silero = new Model { path = Marshal.StringToHGlobalAnsi(Path.Combine(dir, "silero_vad.onnx")), threshold = 0.5f, minSilence = 0.1f, minSpeech = 0.1f, window = 512, maxSpeech = 60 };
    vad = SherpaOnnxCreateVoiceActivityDetector(ref c, 60);
    if (vad == IntPtr.Zero) throw new Exception("Could not load silero_vad.onnx");
  }
  // Seconds of human speech in 16-bit mono audio.
  public static double Seconds(byte[] pcm, int rate) {
    SherpaOnnxVoiceActivityDetectorReset(vad);
    var x = new float[512];
    long total = pcm.Length / 2 * 16000L / rate;
    int windows = 0;
    for (long at = 0; at + 512 <= total; at += 512) {
      for (int i = 0; i < 512; i++) x[i] = BitConverter.ToInt16(pcm, (int)((at + i) * rate / 16000) * 2) / 32768f;
      SherpaOnnxVoiceActivityDetectorAcceptWaveform(vad, x, 512);
      windows += SherpaOnnxVoiceActivityDetectorDetected(vad);
    }
    return windows * 512 / 16000.0;
  }
}
'@
"#;

/// PowerShell script for offline dictation. Prints "READY" once the microphone is
/// open, then "TEXT:<phrase>" after every phrase, until `stop_file` appears.
/// With the models in `voice_dir`, sounds without a human voice are ignored and Parakeet writes
/// the words. Windows then only finds where a phrase starts and ends.
pub fn recognize_script(stop_file: &str, voice_dir: &str) -> String {
    let stop = base64_text(stop_file);
    let voice = base64_text(voice_dir);
    let speech = SPEECH_CODE;
    let parent = std::process::id();
    format!(
        r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
Add-Type -AssemblyName System.Speech
$stopFile = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{stop}'))
$voiceDir = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{voice}'))
$installed = [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()
if ($installed.Count -eq 0) {{ [Console]::Out.Write('NO_RECOGNIZER'); exit 3 }}
$rec = $installed | Where-Object {{ $_.Culture.Name -like 'en-*' }} | Select-Object -First 1
if ($rec -eq $null) {{ $rec = $installed | Select-Object -First 1 }}
try {{
  $speechOnly = Test-Path -LiteralPath (Join-Path $voiceDir 'silero_vad.onnx')
  if ($speechOnly) {{
    {speech}
    [Speech]::Load($voiceDir)
    $words = Test-Path -LiteralPath (Join-Path $voiceDir 'parakeet.onnx')
    if ($words) {{ [Speech]::LoadWords($voiceDir) }}
  }}
  $minimum = if ($speechOnly) {{ 0.05 }} else {{ 0.3 }}
  # The microphone must never stay open after NEXUS is gone.
  $parent = [Diagnostics.Process]::GetProcessById({parent})
  $r = New-Object System.Speech.Recognition.SpeechRecognitionEngine($rec)
  $r.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))
  $r.SetInputToDefaultAudioDevice()
  Register-ObjectEvent $r SpeechRecognized -SourceIdentifier nexus_text
  # Phrases that Windows itself does not understand.
  if ($words) {{ Register-ObjectEvent $r SpeechRecognitionRejected -SourceIdentifier nexus_rejected }}
  Register-ObjectEvent $r RecognizeCompleted -SourceIdentifier nexus_done
  $r.RecognizeAsync([System.Speech.Recognition.RecognizeMode]::Multiple)
  [Console]::Out.WriteLine('READY')
  $giveUp = $null
  $level = 0
  $heard = $false
  while ($true) {{
    $done = [bool](Get-Event -SourceIdentifier nexus_done -ErrorAction SilentlyContinue)
    foreach ($e in @(Get-Event | Where-Object {{ $_.SourceIdentifier -in 'nexus_text', 'nexus_rejected' }})) {{
      Remove-Event -EventIdentifier $e.EventIdentifier
      $result = $e.SourceEventArgs.Result
      $heard = $true
      if ($speechOnly) {{
        $pcm = New-Object IO.MemoryStream
        $result.Audio.WriteToAudioStream($pcm)
        # Even a short "Stop" has 0.35 s of speech; music, fans and knocks have none.
        if ([Speech]::Seconds($pcm.ToArray(), $result.Audio.Format.SamplesPerSecond) -lt 0.2) {{ continue }}
        if ($words) {{
          $text = [Speech]::Text($pcm.ToArray(), $result.Audio.Format.SamplesPerSecond)
          # The model does not know the name of the app.
          $text = $text -replace '\bnote+\s?pad\b', 'Notepad'
          if ($text) {{ [Console]::Out.WriteLine('TEXT:' + $text) }}
          continue
        }}
      }}
      # Without the speech model, noise is only recognizable by a low confidence. Accents score low too.
      if ($result.Confidence -ge $minimum) {{ [Console]::Out.WriteLine('TEXT:' + $result.Text) }}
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
  exit 0
}} catch {{
  [Console]::Out.Write('ERROR:' + $_.Exception.Message)
  exit 4
}}
"#
    )
}
