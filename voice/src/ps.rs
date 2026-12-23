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

/// Finds human speech in recorded audio (Silero) and writes it down (OpenAI Whisper). The models are
/// installed by scripts/setup-voice.ps1.
const SPEECH_CODE: &str = r#"
Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.IO; using System.Runtime.InteropServices;
public static class Speech {
  const string D = "sherpa-onnx-c-api.dll";
  [StructLayout(LayoutKind.Sequential)] struct Model { public IntPtr path; public float threshold, minSilence, minSpeech; public int window; public float maxSpeech; }
  [StructLayout(LayoutKind.Sequential)] struct Config { public Model silero; public int rate, threads; public IntPtr provider; public int debug; public Model ten; }
  [DllImport("kernel32", CharSet = CharSet.Unicode)] static extern IntPtr LoadLibraryW(string path);
  [DllImport(D)] static extern IntPtr SherpaOnnxCreateVoiceActivityDetector(ref Config c, float seconds);
  [DllImport(D)] static extern void SherpaOnnxVoiceActivityDetectorAcceptWaveform(IntPtr v, float[] x, int n);
  [DllImport(D)] static extern int SherpaOnnxVoiceActivityDetectorDetected(IntPtr v);
  [DllImport(D)] static extern void SherpaOnnxVoiceActivityDetectorReset(IntPtr v);
  [DllImport(D)] static extern void SherpaOnnxVoiceActivityDetectorClear(IntPtr v);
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
    set(48, Path.Combine(dir, "whisper-encoder.onnx"));
    set(56, Path.Combine(dir, "whisper-decoder.onnx"));
    set(64, "en");
    set(72, "transcribe");
    Marshal.WriteInt32(c, 80, -1); // default padding
    set(104, Path.Combine(dir, "whisper-tokens.txt"));
    set(120, "cpu");
    set(544, "greedy_search");
    words = SherpaOnnxCreateOfflineRecognizer(c);
    if (words == IntPtr.Zero) throw new Exception("Could not load the speech recognition model");
  }
  static string Text(float[] x) {
    var s = SherpaOnnxCreateOfflineStream(words);
    SherpaOnnxAcceptWaveformOffline(s, 16000, x, x.Length);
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

  [StructLayout(LayoutKind.Sequential)] struct Format { public short tag, channels; public int rate, bytes; public short align, bits, extra; }
  [DllImport("winmm")] static extern int waveInOpen(out IntPtr h, int device, ref Format f, IntPtr callback, IntPtr instance, int flags);
  [DllImport("winmm")] static extern int waveInPrepareHeader(IntPtr h, IntPtr header, int size);
  [DllImport("winmm")] static extern int waveInAddBuffer(IntPtr h, IntPtr header, int size);
  [DllImport("winmm")] static extern int waveInStart(IntPtr h);
  // 30 s of 100 ms buffers: nothing is lost while the model writes a phrase. 48 is WAVEHDR on x64.
  const int Buffers = 300, Bytes = 3200, Header = 48;
  static IntPtr mic, headers;
  static int buffer;
  static readonly System.Diagnostics.Stopwatch clock = new System.Diagnostics.Stopwatch();
  static long lastData;
  public static void OpenMic() {
    var f = new Format { tag = 1, channels = 1, rate = 16000, bytes = 32000, align = 2, bits = 16 };
    int e = waveInOpen(out mic, -1, ref f, IntPtr.Zero, IntPtr.Zero, 0);
    if (e != 0) throw new Exception("Microphone error " + e);
    headers = Marshal.AllocHGlobal(Buffers * Header);
    Marshal.Copy(new byte[Buffers * Header], 0, headers, Buffers * Header);
    for (int i = 0; i < Buffers; i++) {
      var h = headers + i * Header;
      Marshal.WriteIntPtr(h, Marshal.AllocHGlobal(Bytes));
      Marshal.WriteInt32(h, 8, Bytes);
      waveInPrepareHeader(mic, h, Header);
      waveInAddBuffer(mic, h, Header);
    }
    clock.Start();
    e = waveInStart(mic);
    if (e != 0) throw new Exception("Microphone error " + e);
  }
  static byte[] Read() {
    var h = headers + buffer * Header;
    if ((Marshal.ReadInt32(h, 24) & 1) == 0) return null; // not filled yet
    var b = new byte[Marshal.ReadInt32(h, 12)];
    Marshal.Copy(Marshal.ReadIntPtr(h), b, 0, b.Length);
    waveInAddBuffer(mic, h, Header);
    buffer = (buffer + 1) % Buffers;
    return b;
  }
  static readonly List<float> pending = new List<float>(), phrase = new List<float>();
  static bool talking;
  static int speech, quiet;
  static long heard, start;
  public static float Level;
  public static bool Lost { get { return clock.ElapsedMilliseconds - lastData > 5000; } }
  // Milliseconds since the last phrase began.
  public static long Age { get { return Math.Max(0, clock.ElapsedMilliseconds - start / 16); } }
  // The next finished phrase, "" when it was only noise, null when there is none yet.
  public static string Next(bool stopping) {
    byte[] b;
    while (true) {
      while (pending.Count >= 512) {
        var x = pending.GetRange(0, 512).ToArray();
        pending.RemoveRange(0, 512);
        heard += 512;
        phrase.AddRange(x);
        SherpaOnnxVoiceActivityDetectorAcceptWaveform(vad, x, 512);
        if (SherpaOnnxVoiceActivityDetectorDetected(vad) != 0) { talking = true; speech++; quiet = 0; }
        else if (talking) quiet++;
        else if (phrase.Count > 16 * 512) phrase.RemoveRange(0, 512); // half a second before the first word
        // 0.9 s of silence ends a phrase, so a short pause between two words does not.
        if (talking && (quiet >= 28 || phrase.Count >= 20 * 16000)) return Finish();
      }
      if ((b = Read()) == null) break;
      lastData = clock.ElapsedMilliseconds;
      for (int i = 0; i + 1 < b.Length; i += 2) {
        var v = BitConverter.ToInt16(b, i) / 32768f;
        Level = Math.Max(Level, Math.Abs(v));
        pending.Add(v);
      }
    }
    return stopping && talking ? Finish() : null;
  }
  static string Finish() {
    var x = phrase.ToArray();
    // Even a short "Stop" has 0.35 s of speech; music, fans and knocks have none.
    bool person = speech * 512 >= 0.2 * 16000;
    start = heard - x.Length;
    phrase.Clear();
    talking = false;
    speech = quiet = 0;
    SherpaOnnxVoiceActivityDetectorClear(vad);
    SherpaOnnxVoiceActivityDetectorReset(vad);
    return person ? Text(x) : "";
  }
}
'@
"#;

/// PowerShell script for offline dictation. Prints "READY" once the microphone is
/// open, then "TEXT:<phrase>" after every phrase, until `stop_file` appears.
/// With the models in `voice_dir`, sounds without a human voice are ignored and Whisper writes
/// the words; "AGE:<ms since the phrase began>" comes before each TEXT. Otherwise Windows does it.
pub fn recognize_script(stop_file: &str, voice_dir: &str) -> String {
    let stop = base64_text(stop_file);
    let voice = base64_text(voice_dir);
    // Without indentation: Windows limits the length of a command line.
    let speech = SPEECH_CODE.lines().map(str::trim_start).collect::<Vec<_>>().join("\n");
    let parent = std::process::id();
    format!(
        r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
$stopFile = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{stop}'))
$voiceDir = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{voice}'))
try {{
  # The microphone must never stay open after NEXUS is gone.
  $parent = [Diagnostics.Process]::GetProcessById({parent})
  if (Test-Path -LiteralPath (Join-Path $voiceDir 'whisper-tokens.txt')) {{
    {speech}
    [Speech]::Load($voiceDir)
    [Speech]::LoadWords($voiceDir)
    [Speech]::OpenMic()
    [Console]::Out.WriteLine('READY')
    while ($true) {{
      $stopping = Test-Path -LiteralPath $stopFile
      $text = [Speech]::Next($stopping)
      if ($text) {{
        # Whisper describes sounds without words like "[MUSIC]" or "(wind blowing)".
        $text = ($text -replace '\[[^\]]*\]|\([^)]*\)', '').Trim()
        # A slowly spoken "open brave" comes as "Open. Brave".
        if (($text -split ' ').Count -le 3) {{ $text = $text -replace '[.,!?;:]+(?=\s|$)', '' }}
        if ($text) {{
          [Console]::Out.WriteLine('AGE:' + [Speech]::Age)
          [Console]::Out.WriteLine('TEXT:' + $text)
        }}
        continue
      }}
      if ($stopping -or $parent.HasExited -or [Speech]::Lost) {{ break }}
      Start-Sleep -Milliseconds 50
    }}
    if ([Speech]::Level -eq 0) {{ [Console]::Out.Write('MIC_SILENT'); exit 5 }}
    exit 0
  }}
  # Without the models: Windows Speech Recognition.
  Add-Type -AssemblyName System.Speech
  $installed = [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()
  if ($installed.Count -eq 0) {{ [Console]::Out.Write('NO_RECOGNIZER'); exit 3 }}
  $rec = $installed | Where-Object {{ $_.Culture.Name -like 'en-*' }} | Select-Object -First 1
  if ($rec -eq $null) {{ $rec = $installed | Select-Object -First 1 }}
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
  exit 0
}} catch {{
  [Console]::Out.Write('ERROR:' + $_.Exception.Message)
  exit 4
}}
"#
    )
}
