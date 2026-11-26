# Downloads the official portable VLC (64-bit) from videolan.org into the
# `vlc` folder next to video_killer.exe. Run once after unzipping the
# portable release (or just double-click get-vlc.cmd).
param([string]$Version = "3.0.21")

$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$dest = Join-Path $here "vlc"
if (Test-Path (Join-Path $dest "vlc.exe")) {
    Write-Host "VLC is already in $dest"
    exit 0
}
$url = "https://get.videolan.org/vlc/$Version/win64/vlc-$Version-win64.zip"
$zip = Join-Path $env:TEMP "vlc-$Version-win64.zip"
$tmp = Join-Path $env:TEMP "vlc-$Version-extract"
Write-Host "Downloading VLC $Version from videolan.org ..."
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $zip
if (Test-Path $tmp) { Remove-Item -Recurse -Force $tmp }
Expand-Archive -Path $zip -DestinationPath $tmp
Move-Item -Path (Join-Path $tmp "vlc-$Version") -Destination $dest
Remove-Item $zip
Remove-Item -Recurse -Force $tmp
Write-Host "Done: video_killer will now use $dest\vlc.exe"
