# Installs the small local Qwen model for NEXUS (about 700 MB, no admin rights needed).
# Run: powershell -ExecutionPolicy Bypass -File scripts\setup-qwen.ps1
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
$data = if ($env:NEXUS_DATA_DIR) { $env:NEXUS_DATA_DIR } else { Join-Path $env:LOCALAPPDATA 'NEXUS AI' }
$dir = Join-Path $data 'qwen'
New-Item -ItemType Directory -Force $dir | Out-Null

function Get-Checked($url, $file, $sha256) {
    if ((Test-Path $file) -and (Get-FileHash $file).Hash -eq $sha256) { return }
    Write-Host "Downloading $url"
    Invoke-WebRequest $url -OutFile $file -UseBasicParsing
    if ((Get-FileHash $file).Hash -ne $sha256) { Remove-Item $file; throw "Wrong checksum: $url" }
}

if (-not (Test-Path "$env:WINDIR\System32\msvcp140.dll")) {
    throw 'Install the Microsoft Visual C++ runtime first: https://aka.ms/vs/17/release/vc_redist.x64.exe'
}
Get-Checked 'https://huggingface.co/Qwen/Qwen3-0.6B-GGUF/resolve/main/Qwen3-0.6B-Q8_0.gguf' "$dir\Qwen3-0.6B-Q8_0.gguf" '9465e63a22add5354d9bb4b99e90117043c7124007664907259bd16d043bb031'
if (-not (Test-Path "$dir\llama\llama-server.exe")) {
    Get-Checked 'https://github.com/ggml-org/llama.cpp/releases/download/b13640/llama-b13640-bin-win-cpu-x64.zip' "$dir\llama.zip" '6aad6b50c5d6e7dccefb16147de87d717b2c43ae310d36d0c967af5b518c9cf6'
    Expand-Archive "$dir\llama.zip" "$dir\llama" -Force
    Remove-Item "$dir\llama.zip"
}
Write-Host 'Done. In NEXUS open Settings > AI engine, choose "Qwen3 0.6B" and save.'
