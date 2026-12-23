# Installs the models that let the NEXUS microphone understand accents and ignore sounds that are
# not speech (about 170 MB download, no admin rights needed).
# Run: powershell -ExecutionPolicy Bypass -File scripts\setup-voice.ps1
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
$data = if ($env:NEXUS_DATA_DIR) { $env:NEXUS_DATA_DIR } else { Join-Path $env:LOCALAPPDATA 'NEXUS AI' }
$dir = Join-Path $data 'voice'
New-Item -ItemType Directory -Force $dir | Out-Null

function Get-Checked($url, $file, $sha256) {
    if ((Test-Path $file) -and (Get-FileHash $file).Hash -eq $sha256) { return }
    Write-Host "Downloading $url"
    Invoke-WebRequest $url -OutFile $file -UseBasicParsing
    if ((Get-FileHash $file).Hash -ne $sha256) { Remove-Item $file; throw "Wrong checksum: $url" }
}

Get-Checked 'https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx' "$dir\silero_vad.onnx" '9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6'
$package = 'org.k2fsa.sherpa.onnx.runtime.win-x64'
Get-Checked "https://api.nuget.org/v3-flatcontainer/$package/2.0.4/$package.2.0.4.nupkg" "$dir\runtime.zip" '0be6ec94ff038281433a58a7f88d28f44efd33f6b2e7d72d2200e02df3f7d40d'
Expand-Archive "$dir\runtime.zip" "$dir\runtime" -Force
Copy-Item "$dir\runtime\runtimes\win-x64\native\*.dll" $dir -Force
Remove-Item "$dir\runtime", "$dir\runtime.zip" -Recurse
$whisper = 'https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base.en/resolve/59eea950fc76df2453efb57e6c0fd334548e8ffe/base.en'
Get-Checked "$whisper-encoder.int8.onnx" "$dir\whisper-encoder.onnx" 'ef6b936f4c9b1d90a3b68634b60c4ed8576b26172b33c2535ec0e933c9edb823'
Get-Checked "$whisper-decoder.int8.onnx" "$dir\whisper-decoder.onnx" 'f7162ad6db2dbef16cfaeaa7f945b9d7dd9c1b8d472f6aca82f2273d185e4d41'
Get-Checked "$whisper-tokens.txt" "$dir\whisper-tokens.txt" '306cd27f03c1a714eca7108e03d66b7dc042abe8c258b44c199a7ed9838dd930'
# Files of the model used before.
Remove-Item "$dir\parakeet.onnx", "$dir\tokens.txt" -ErrorAction SilentlyContinue
Write-Host 'Done. Turn the NEXUS microphone off and on again.'
