@echo off
rem Double-click to download a private portable VLC into the vlc folder.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-vlc.ps1"
pause
