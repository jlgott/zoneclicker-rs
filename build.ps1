# Build zoneclicker.exe in Docker. Nothing is installed on Windows.
# Only the empty out/ folder is mounted when the container runs.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

docker build -t zoneclicker-rs .
if ($LASTEXITCODE -ne 0) { throw "docker build failed" }

New-Item -ItemType Directory -Force -Path out | Out-Null
$outDir = (Resolve-Path out).Path
docker run --rm -v "${outDir}:/out" zoneclicker-rs cp target/x86_64-pc-windows-gnu/release/zoneclicker.exe /out/zoneclicker.exe
if ($LASTEXITCODE -ne 0) { throw "docker run failed" }

Get-Item (Join-Path $outDir "zoneclicker.exe") | Select-Object Name, Length
