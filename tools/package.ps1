# Makes a zip of the game to hand to playtesters: dist\Project Meltline test.zip
# Needs no Rust or anything else on the other PC.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
cargo build --release -p meltline
if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }
$folder = 'dist\Project Meltline'
if (Test-Path $folder) { Remove-Item -Recurse -Force $folder }
New-Item -ItemType Directory -Force $folder | Out-Null
Copy-Item target\release\meltline.exe $folder
$strip = Get-Command strip -ErrorAction SilentlyContinue
if ($strip) { & $strip.Source "$folder\meltline.exe" }
Copy-Item -Recurse assets "$folder\assets"
Copy-Item docs\playtest\*.txt $folder
Compress-Archive -Force -Path $folder -DestinationPath 'dist\Project Meltline test.zip'
Get-Item 'dist\Project Meltline test.zip' | Select-Object FullName, Length
