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

/// Files of the "only my voice" feature inside the voice folder.
pub const VOICE_FILES: [&str; 3] = ["onnxruntime.dll", "sherpa-onnx-c-api.dll", "speaker.onnx"];
pub const PROFILE_FILE: &str = "my-voice.txt";

/// Turns speech into a voice fingerprint with sherpa-onnx. Two fingerprints of one person score
/// about 0.5-0.75, different people below 0.25.
const SPEAKER_CODE: &str = r#"
Add-Type -TypeDefinition @'
using System; using System.IO; using System.Runtime.InteropServices;
public static class Speaker {
  const string D = "sherpa-onnx-c-api.dll";
  [StructLayout(LayoutKind.Sequential)] struct Config { public IntPtr model; public int threads, debug; public IntPtr provider; }
  [DllImport("kernel32", CharSet = CharSet.Unicode)] static extern IntPtr LoadLibraryW(string path);
  [DllImport(D)] static extern IntPtr SherpaOnnxCreateSpeakerEmbeddingExtractor(ref Config c);
  [DllImport(D)] static extern int SherpaOnnxSpeakerEmbeddingExtractorDim(IntPtr e);
  [DllImport(D)] static extern IntPtr SherpaOnnxSpeakerEmbeddingExtractorCreateStream(IntPtr e);
  [DllImport(D)] static extern void SherpaOnnxOnlineStreamAcceptWaveform(IntPtr s, int rate, float[] x, int n);
  [DllImport(D)] static extern void SherpaOnnxOnlineStreamInputFinished(IntPtr s);
  [DllImport(D)] static extern IntPtr SherpaOnnxSpeakerEmbeddingExtractorComputeEmbedding(IntPtr e, IntPtr s);
  [DllImport(D)] static extern void SherpaOnnxSpeakerEmbeddingExtractorDestroyEmbedding(IntPtr v);
  [DllImport(D)] static extern void SherpaOnnxDestroyOnlineStream(IntPtr s);
  static IntPtr engine;
  public static void Load(string dir) {
    // By full path: Windows has its own, incompatible onnxruntime.dll in System32.
    foreach (var f in new[] { "onnxruntime.dll", D })
      if (LoadLibraryW(Path.Combine(dir, f)) == IntPtr.Zero) throw new Exception("Could not load " + f);
    var c = new Config { model = Marshal.StringToHGlobalAnsi(Path.Combine(dir, "speaker.onnx")), threads = 2, provider = Marshal.StringToHGlobalAnsi("cpu") };
    engine = SherpaOnnxCreateSpeakerEmbeddingExtractor(ref c);
    if (engine == IntPtr.Zero) throw new Exception("Could not load speaker.onnx");
  }
  public static float[] Embed(byte[] pcm, int rate) {
    var x = new float[pcm.Length / 2];
    for (int i = 0; i < x.Length; i++) x[i] = BitConverter.ToInt16(pcm, i * 2) / 32768f;
    var s = SherpaOnnxSpeakerEmbeddingExtractorCreateStream(engine);
    SherpaOnnxOnlineStreamAcceptWaveform(s, rate, x, x.Length);
    SherpaOnnxOnlineStreamInputFinished(s);
    var p = SherpaOnnxSpeakerEmbeddingExtractorComputeEmbedding(engine, s);
    SherpaOnnxDestroyOnlineStream(s);
    if (p == IntPtr.Zero) return null; // too short to tell
    var v = new float[SherpaOnnxSpeakerEmbeddingExtractorDim(engine)];
    Marshal.Copy(p, v, 0, v.Length);
    SherpaOnnxSpeakerEmbeddingExtractorDestroyEmbedding(p);
    return v;
  }
  public static double Match(float[] a, float[] b) {
    if (a == null || a.Length != b.Length) return 0;
    double ab = 0, aa = 0, bb = 0;
    for (int i = 0; i < a.Length; i++) { ab += a[i] * b[i]; aa += a[i] * a[i]; bb += b[i] * b[i]; }
    return ab / Math.Sqrt(aa * bb);
  }
}
'@
"#;

/// PowerShell script for offline dictation. Prints "READY" once the microphone is
/// open, then "TEXT:<phrase>" after every phrase, until `stop_file` appears.
/// With a saved voice in `voice_dir`, phrases of other people print "OTHER" instead.
/// `enroll` saves the speaker's voice there: "PROGRESS:<percent>" lines, then "ENROLLED".
pub fn recognize_script(stop_file: &str, voice_dir: &str, enroll: bool) -> String {
    let stop = base64_text(stop_file);
    let voice = base64_text(voice_dir);
    let enroll = if enroll { "$true" } else { "$false" };
    let speaker = SPEAKER_CODE;
    let parent = std::process::id();
    format!(
        r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
Add-Type -AssemblyName System.Speech
$stopFile = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{stop}'))
$voiceDir = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{voice}'))
$profileFile = Join-Path $voiceDir '{PROFILE_FILE}'
$enroll = {enroll}
$installed = [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()
if ($installed.Count -eq 0) {{ [Console]::Out.Write('NO_RECOGNIZER'); exit 3 }}
$rec = $installed | Where-Object {{ $_.Culture.Name -like 'en-*' }} | Select-Object -First 1
if ($rec -eq $null) {{ $rec = $installed | Select-Object -First 1 }}
try {{
  $mine = $null
  if ($enroll -or (Test-Path -LiteralPath $profileFile)) {{
    {speaker}
    [Speaker]::Load($voiceDir)
    if (-not $enroll) {{ $mine = [float[]]((Get-Content -LiteralPath $profileFile -Raw).Trim() -split ' ') }}
  }}
  $samples = New-Object IO.MemoryStream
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
      $heard = $true
      if ($enroll -or $mine) {{
        $format = $result.Audio.Format
        $pcm = New-Object IO.MemoryStream
        $result.Audio.WriteToAudioStream($pcm)
        if ($enroll) {{
          $pcm.WriteTo($samples)
          $percent = [int](100 * $samples.Length / (12 * $format.AverageBytesPerSecond))
          if ($percent -lt 100) {{ [Console]::Out.WriteLine("PROGRESS:$percent"); continue }}
          $voice = [Speaker]::Embed($samples.ToArray(), $format.SamplesPerSecond)
          $line = ($voice | ForEach-Object {{ $_.ToString('R', [Globalization.CultureInfo]::InvariantCulture) }}) -join ' '
          [IO.File]::WriteAllText($profileFile, $line)
          [Console]::Out.WriteLine('ENROLLED')
          exit 0
        }}
        if ([Speaker]::Match([Speaker]::Embed($pcm.ToArray(), $format.SamplesPerSecond), $mine) -lt 0.35) {{
          [Console]::Out.WriteLine('OTHER')
          continue
        }}
      }}
      # Background noise comes back as words with a very low confidence.
      if ($result.Confidence -ge 0.3) {{ [Console]::Out.WriteLine('TEXT:' + $result.Text) }}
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
