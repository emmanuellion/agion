Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"

!define APPNAME "Agion"
!define APPVERSION "0.1.0"
!define PUBLISHER "Agion"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Agion"

Name "${APPNAME}"
OutFile "Agion-Windows-x64-Setup.exe"
InstallDir "$LOCALAPPDATA\Agion"
InstallDirRegKey HKCU "Software\Agion" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "English"

Section "Agion" SecMain
  SetOutPath "$INSTDIR"
  File "agion.exe"
  File "llama-server.exe"
  File "icon.ico"

  ; Runtime Python 3.12 + bibliothèques Office, embarqué (pas d'installation
  ; Python séparée). Tauri resource_dir() = dossier de l'exe sous Windows.
  SetOutPath "$INSTDIR\python"
  File /r "python\*.*"
!if /FileExists "MicrosoftEdgeWebview2Setup.exe"
  File "MicrosoftEdgeWebview2Setup.exe"
!endif

  ; WebView2 is bundled with recent Windows versions; install the evergreen
  ; bootstrapper only when the runtime is missing.
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${If} $0 == ""
    ReadRegStr $0 HKCU "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  ${EndIf}
!if /FileExists "MicrosoftEdgeWebview2Setup.exe"
  ${If} $0 == ""
    DetailPrint "Installation de Microsoft Edge WebView2..."
    ExecWait '"$INSTDIR\MicrosoftEdgeWebview2Setup.exe" /silent /install'
  ${EndIf}
!endif

  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateDirectory "$SMPROGRAMS\Agion"
  CreateShortcut "$SMPROGRAMS\Agion\Agion.lnk" "$INSTDIR\agion.exe"
  CreateShortcut "$DESKTOP\Agion.lnk" "$INSTDIR\agion.exe"

  WriteRegStr HKCU "Software\Agion" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${APPNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${APPVERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\agion.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" 280000

  ${If} ${FileExists} "$INSTDIR\MicrosoftEdgeWebview2Setup.exe"
    Delete "$INSTDIR\MicrosoftEdgeWebview2Setup.exe"
  ${EndIf}
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\agion.exe"
  Delete "$INSTDIR\llama-server.exe"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir /r "$INSTDIR\python"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\Agion\Agion.lnk"
  RMDir "$SMPROGRAMS\Agion"
  Delete "$DESKTOP\Agion.lnk"

  DeleteRegKey HKCU "Software\Agion"
  DeleteRegKey HKCU "${UNINSTKEY}"
SectionEnd
