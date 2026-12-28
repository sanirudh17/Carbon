; Carbon's installer, for this user only. It takes the place of Carbon 0.1 in the same folder; clips and settings stay.
; /S installs silently, /P with a progress bar only (what an update does), /R opens Carbon afterwards.
Unicode true
!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!ifndef NAME
  !define NAME "Carbon"
!endif
!ifndef EXE
  !define EXE "carbon.exe"
!endif
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"
Name "${NAME}"
OutFile "${OUT}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\${NAME}"
InstallDirRegKey HKCU "Software\carbon\${NAME}" ""
SetCompressor /SOLID lzma
BrandingText " "
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME} Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""
!define MUI_ICON "..\assets\icon.ico"
!define MUI_UNICON "..\assets\icon.ico"
Var Passive
Var Reopen
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipPassive
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipPassive
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/P" $1
  ${IfNot} ${Errors}
    StrCpy $Passive 1
    SetAutoClose true
  ${EndIf}
  ClearErrors
  ${GetOptions} $0 "/R" $1
  ${IfNot} ${Errors}
    StrCpy $Reopen 1
  ${EndIf}
FunctionEnd
Function SkipPassive
  ${If} $Passive == 1
    Abort
  ${EndIf}
FunctionEnd

; The app's file can't be replaced while it runs. An update has just asked for this; otherwise it is asked first.
!macro CloseCarbon un
Function ${un}CloseCarbon
  StrCpy $2 0
  again:
  ${IfNot} ${FileExists} "$INSTDIR\${EXE}"
    Return
  ${EndIf}
  ClearErrors
  FileOpen $1 "$INSTDIR\${EXE}" a
  ${IfNot} ${Errors}
    FileClose $1
    Return
  ${EndIf}
  ${If} $2 = 0
  ${AndIf} $Passive != 1
    MessageBox MB_OKCANCEL|MB_ICONINFORMATION "${NAME} is running and will be closed." /SD IDOK IDOK close
    Abort
  ${EndIf}
  close:
  IntOp $2 $2 + 1
  ${If} $2 > 20
    MessageBox MB_OK|MB_ICONSTOP "${NAME} couldn't be closed. Quit it from the tray and try again." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  nsExec::Exec 'taskkill /F /IM "${EXE}"'
  Pop $1
  Sleep 300
  Goto again
FunctionEnd
!macroend
!insertmacro CloseCarbon ""
!insertmacro CloseCarbon "un."

Section
  Call CloseCarbon
  SetOutPath "$INSTDIR"
  File "/oname=${EXE}" "${BINARY}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "Software\carbon\${NAME}" "" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" '"$INSTDIR\${EXE}"'
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "Publisher" "carbon"
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" $0
SectionEnd
Function .onInstSuccess
  ${If} $Reopen == 1
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
FunctionEnd

; Clips and settings stay in %APPDATA%\com.carbon.clipboard. Only files that Carbon put here are removed.
Section "Uninstall"
  Call un.CloseCarbon
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\focus_diagnostic.log"
  Delete "$INSTDIR\ocr\*.*"
  RMDir "$INSTDIR\ocr"
  RMDir /r "$INSTDIR\tesseract"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  DeleteRegKey HKCU "${UNINSTALL}"
  DeleteRegKey HKCU "Software\carbon\${NAME}"
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${NAME}"
  ${If} $0 != ""
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${NAME}"
  ${EndIf}
SectionEnd
