Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
Name "PixelFerry"
OutFile "${PROJECT_ROOT}\release\PixelFerry-Setup-0.2.0.exe"
InstallDir "$LOCALAPPDATA\Programs\PixelFerry"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_ABORTWARNING
!define MUI_ICON "${PROJECT_ROOT}\crates\app\icons\icon.ico"
!define MUI_UNICON "${PROJECT_ROOT}\crates\app\icons\icon.ico"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"
Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "PixelFerry requires Windows x64."
    Abort
  ${EndIf}
FunctionEnd
Section "PixelFerry" Main
  SetOutPath "$INSTDIR"
  File /r "${PORTABLE_ROOT}\*"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateDirectory "$SMPROGRAMS\PixelFerry"
  CreateShortcut "$SMPROGRAMS\PixelFerry\PixelFerry.lnk" "$INSTDIR\pixelferry.exe"
  CreateShortcut "$SMPROGRAMS\PixelFerry\Uninstall.lnk" "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelFerry" "DisplayName" "PixelFerry"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelFerry" "DisplayIcon" "$INSTDIR\pixelferry.exe,0"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelFerry" "DisplayVersion" "0.2.0"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelFerry" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
SectionEnd
Section "Uninstall"
  Delete "$SMPROGRAMS\PixelFerry\PixelFerry.lnk"
  Delete "$SMPROGRAMS\PixelFerry\Uninstall.lnk"
  RMDir "$SMPROGRAMS\PixelFerry"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\PixelFerry"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "PixelFerry"
  Delete "$INSTDIR\pixelferry.exe"
  Delete "$INSTDIR\pixelferry-agent-bridge.exe"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\THIRD_PARTY.md"
  Delete "$INSTDIR\Skia-LICENSE.txt"
  Delete "$INSTDIR\Cargo.lock"
  Delete "$INSTDIR\LICENSE"

  Delete "$INSTDIR\vcruntime140.dll"
  Delete "$INSTDIR\vcruntime140_1.dll"
  Delete "$INSTDIR\msvcp140.dll"
  Delete "$INSTDIR\msvcp140_1.dll"
  Delete "$INSTDIR\msvcp140_2.dll"
  Delete "$INSTDIR\msvcp140_atomic_wait.dll"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir /r "$INSTDIR\tools"
  RMDir /r "$INSTDIR\licenses"
  RMDir /r "$INSTDIR\docs"
  RMDir "$INSTDIR"
SectionEnd
