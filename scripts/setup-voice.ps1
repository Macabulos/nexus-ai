# Installs the models that let the NEXUS microphone understand accents and ignore sounds that are
# not speech (about 115 MB download, no admin rights needed).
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
if (-not (Test-Path "$dir\parakeet.onnx") -or (Get-FileHash "$dir\parakeet.onnx").Hash -ne '9177a9146cf32ee0cc8152276ef95116f312018d316be37ccf57f7efea81fc1a') {
    $name = 'sherpa-onnx-nemo-parakeet_tdt_ctc_110m-en-36000-int8'
    Get-Checked "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/$name.tar.bz2" "$dir\model.tar.bz2" '17f945007b52ccd8b7200ffc7c5652e9e8e961dfdf479cefcabd06cf5703630b'
    # Windows cannot unpack bzip2 itself.
    Get-Checked 'https://api.nuget.org/v3-flatcontainer/sharpziplib/1.3.3/sharpziplib.1.3.3.nupkg' "$dir\bzip2.zip" '1d61104ca87d2adc20ff3225d3bf5d0221fea1bd92856140a8b806e9780832be'
    Expand-Archive "$dir\bzip2.zip" "$dir\bzip2" -Force
    # Loaded from memory, so the file can be deleted afterwards.
    [void][Reflection.Assembly]::Load([IO.File]::ReadAllBytes("$dir\bzip2\lib\net45\ICSharpCode.SharpZipLib.dll"))
    Write-Host 'Unpacking the speech model (about a minute)'
    [ICSharpCode.SharpZipLib.BZip2.BZip2]::Decompress([IO.File]::OpenRead("$dir\model.tar.bz2"), [IO.File]::Create("$dir\model.tar"), $true)
    & "$env:SystemRoot\System32\tar.exe" -xf "$dir\model.tar" -C $dir
    if ($LASTEXITCODE -ne 0) { throw 'Could not unpack the speech model' }
    Move-Item "$dir\$name\tokens.txt" "$dir\tokens.txt" -Force
    Move-Item "$dir\$name\model.int8.onnx" "$dir\parakeet.onnx" -Force
    Remove-Item "$dir\$name", "$dir\bzip2", "$dir\bzip2.zip", "$dir\model.tar.bz2", "$dir\model.tar" -Recurse
}
Write-Host 'Done. Turn the NEXUS microphone off and on again.'
