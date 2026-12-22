; NSIS installer for video_killer on Windows.
;
; Build (on Linux or Windows):
; Built by packaging/windows/build-windows.sh:
;   makensis -DVERSION=<version> -DSRC=<folder with video_killer.exe ...> -DOUT=<setup.exe> installer.nsi
;
; The source folder may contain a `vlc\` sub-folder with a portable VLC
; (contents of the official vlc-3.x-win64.zip). If it is missing, the
; installer offers to download VLC from videolan.org during installation.

Target amd64-unicode
!include "MUI2.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "0.4.0"
!endif
!ifndef VLC_VERSION
  !define VLC_VERSION "3.0.21"
!endif

Name "video_killer ${VERSION}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\video_killer"
InstallDirRegKey HKCU "Software\video_killer" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "video_killer (required)" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "${SRC}\video_killer.exe"
  File "${SRC}\video_killer_offline.exe"
  File "${SRC}\README.md"
  File "${SRC}\LICENSE-MIT"
  File "${SRC}\LICENSE-APACHE"
  File "${SRC}\THIRD-PARTY-NOTICES.md"
  File "${SRC}\THIRD-PARTY-LICENSES.txt"
  File /r "${SRC}\licenses"
  File /nonfatal "${SRC}\get-vlc.ps1"
  File /nonfatal "${SRC}\get-vlc.cmd"
  File /nonfatal /r "${SRC}\vlc"

  ; Launchers open the app in a terminal window.
  CreateDirectory "$SMPROGRAMS\video_killer"
  CreateShortcut "$SMPROGRAMS\video_killer\video_killer.lnk" "$INSTDIR\video_killer.exe"
  CreateShortcut "$SMPROGRAMS\video_killer\video_killer (offline).lnk" "$INSTDIR\video_killer_offline.exe"
  CreateShortcut "$SMPROGRAMS\video_killer\Uninstall.lnk" "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "Software\video_killer" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\video_killer" "DisplayName" "video_killer"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\video_killer" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\video_killer" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\video_killer" "NoModify" 1
  WriteUninstaller "$INSTDIR\uninstall.exe"
SectionEnd

Section "Private copy of VLC (download if not included)" SecVLC
  ${If} ${FileExists} "$INSTDIR\vlc\vlc.exe"
    DetailPrint "Bundled VLC already present."
  ${Else}
    DetailPrint "Downloading VLC ${VLC_VERSION} (portable) from videolan.org…"
    nsExec::ExecToLog 'powershell -NoProfile -ExecutionPolicy Bypass -Command "\
      $$ErrorActionPreference = ''Stop''; \
      $$zip = Join-Path $$env:TEMP ''vlc-${VLC_VERSION}-win64.zip''; \
      Invoke-WebRequest -UseBasicParsing -Uri ''https://get.videolan.org/vlc/${VLC_VERSION}/win64/vlc-${VLC_VERSION}-win64.zip'' -OutFile $$zip; \
      $$tmp = Join-Path $$env:TEMP ''vlc-${VLC_VERSION}-extract''; \
      if (Test-Path $$tmp) { Remove-Item -Recurse -Force $$tmp }; \
      Expand-Archive -Path $$zip -DestinationPath $$tmp; \
      Move-Item -Path (Join-Path $$tmp ''vlc-${VLC_VERSION}'') -Destination ''$INSTDIR\vlc''; \
      Remove-Item $$zip"'
    Pop $0
    ${If} $0 != 0
      MessageBox MB_ICONEXCLAMATION "VLC could not be downloaded. video_killer will use an installed VLC instead (install it from videolan.org), or run get-vlc.cmd in the install folder later." /SD IDOK
    ${EndIf}
  ${EndIf}
SectionEnd

Section "Uninstall"
  RMDir /r "$INSTDIR\vlc"
  Delete "$INSTDIR\video_killer.exe"
  Delete "$INSTDIR\video_killer_offline.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\LICENSE-MIT"
  Delete "$INSTDIR\LICENSE-APACHE"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.md"
  Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
  RMDir /r "$INSTDIR\licenses"
  Delete "$INSTDIR\get-vlc.ps1"
  Delete "$INSTDIR\get-vlc.cmd"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  RMDir /r "$SMPROGRAMS\video_killer"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\video_killer"
  DeleteRegKey HKCU "Software\video_killer"
SectionEnd
