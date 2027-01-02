Unicode true
RequestExecutionLevel user
ManifestDPIAware true
!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!include TextFunc.nsh
!include Win\COM.nsh
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\BUNT"
!define MUI_ICON "payload\bunt.ico"
!define MUI_UNICON "payload\bunt.ico"
Name "BUNT ${VERSION}"
OutFile "BUNT-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\BUNT"
SetCompressor zlib
BrandingText "BUNT for Windows"
VIProductVersion "${NUMERIC}"
VIAddVersionKey "ProductName" "BUNT"
VIAddVersionKey "FileDescription" "BUNT Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "See included licenses"

!define MUI_WELCOMEPAGE_TEXT "Install BUNT for your Windows account. Choose a new, writable folder. BUNT stores its settings and updates there.$\r$\n$\r$\nThe game is not included. Choose your game folder when you open BUNT."
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipForRepair
!insertmacro MUI_PAGE_WELCOME
!define MUI_DIRECTORYPAGE_TEXT_TOP "Choose an empty folder you can write to. Keep it separate from your game files and outside OneDrive. For an existing installation, use Check Updates in BUNT."
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipForRepair
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckDestination
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Var LocalOnly
Var Repair

; An antivirus can take any of the programs, so version.txt tells an installation too. Setup puts back what is missing
; and the two programs, which can be damaged, and leaves all else that is there. Of another version it would mix two.
Function .onInit
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/REPAIR" $1
  ${IfNot} ${Errors}
    StrCpy $Repair "yes"
  ${EndIf}
  ClearErrors
  ${GetOptions} $0 "/LOCAL" $1
  ${IfNot} ${Errors}
    StrCpy $LocalOnly "yes"
    ${If} $Repair == ""
      Return
    ${EndIf}
  ${Else}
    ReadRegStr $1 HKCU "${KEY}" "InstallLocation"
    StrCpy $2 ""
    ${If} $1 != ""
      ${If} ${FileExists} "$1\BUNT.exe"
      ${OrIf} ${FileExists} "$1\version.txt"
        StrCpy $2 "found"
        StrCpy $INSTDIR $1
      ${EndIf}
    ${EndIf}
    ${If} $2 == ""
      ${If} $Repair != ""
        Abort
      ${EndIf}
      Return
    ${EndIf}
  ${EndIf}
  StrCpy $2 ""
  ClearErrors
  FileOpen $3 "$INSTDIR\version.txt" r
  ${IfNot} ${Errors}
    FileRead $3 $2
    FileClose $3
    ${TrimNewLines} $2 $2
  ${EndIf}
  ${If} $2 != "${VERSION}"
    MessageBox MB_OK|MB_ICONSTOP "BUNT $2 is already installed in $INSTDIR, and this is Setup for ${VERSION}.$\r$\n$\r$\nTo update, use Check Updates in BUNT. To repair it, run the Setup of the installed version." /SD IDOK
    Abort
  ${EndIf}
  ${If} $Repair == ""
    MessageBox MB_YESNO|MB_ICONQUESTION "BUNT ${VERSION} is already installed in $INSTDIR.$\r$\n$\r$\nRepair it? BUNT.exe, the engine and missing program files are put back. Everything else stays as it is, with your settings, saves and caches. Close BUNT and the game first." /SD IDNO IDYES repair
    Abort
    repair:
    StrCpy $Repair "yes"
  ${EndIf}
FunctionEnd

Function SkipForRepair
  ${If} $Repair != ""
    Abort
  ${EndIf}
FunctionEnd

Function CheckDestination
  ; Saves, settings and caches are there. An uninstalled BUNT must leave them alone, and an installed one not mix them up.
  StrLen $0 "$LOCALAPPDATA\BUNT"
  StrCpy $1 $INSTDIR $0
  StrCpy $2 $INSTDIR 1 $0
  ${If} $1 == "$LOCALAPPDATA\BUNT"
    ${If} $2 == ""
    ${OrIf} $2 == "\"
      MessageBox MB_OK|MB_ICONSTOP "BUNT keeps your saves in this folder. Choose another one for the program." /SD IDOK
      Abort
    ${EndIf}
  ${EndIf}
  StrLen $0 $INSTDIR
  ${If} $0 > 135
    MessageBox MB_OK|MB_ICONSTOP "Choose a shorter folder path." /SD IDOK
    Abort
  ${EndIf}
  FindFirst $0 $1 "$INSTDIR\*"
  ${DoWhile} $1 != ""
    ${If} $1 != "."
    ${AndIf} $1 != ".."
      FindClose $0
      MessageBox MB_OK|MB_ICONSTOP "Choose a new or empty folder. Existing files will be kept." /SD IDOK
      Abort
    ${EndIf}
    FindNext $0 $1
  ${Loop}
  FindClose $0
  ClearErrors
  CreateDirectory "$INSTDIR"
  IfErrors blocked
  GetTempFileName $0 "$INSTDIR"
  ${If} ${Errors}
    blocked:
    MessageBox MB_OK|MB_ICONSTOP "BUNT needs write access here. Choose a folder under your account." /SD IDOK
    Abort
  ${EndIf}
  Delete "$0"
FunctionEnd

Section "BUNT"
  ${If} $Repair == ""
    Call CheckDestination
  ${EndIf}
  SetOverwrite off
  !include "install.nsh"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall BUNT.exe"
  ${IfNot} ${FileExists} "$INSTDIR\BUNT.exe"
  ${OrIfNot} ${FileExists} "$INSTDIR\bin\bunt-engine.exe"
    MessageBox MB_OK|MB_ICONEXCLAMATION "A program file is gone right after it was written. An antivirus may have moved it to quarantine. Leave the protection on, look at its history and report the detection at https://github.com/sak0a/BUNT/issues." /SD IDOK
  ${EndIf}
  ${If} $Repair != ""
    ; A link that is gone may have been removed on purpose.
  ${ElseIf} $LocalOnly == "yes"
    CreateShortcut "$INSTDIR\BUNT.lnk" "$INSTDIR\BUNT.exe" "" "$INSTDIR\BUNT.exe" 0 SW_SHOWNORMAL "" "BUNT launcher"
  ${Else}
    IfFileExists "$DESKTOP\BUNT.lnk" +2
    CreateShortcut "$DESKTOP\BUNT.lnk" "$INSTDIR\BUNT.exe" "" "$INSTDIR\BUNT.exe" 0 SW_SHOWNORMAL "" "BUNT launcher"
    IfFileExists "$SMPROGRAMS\BUNT.lnk" +2
    CreateShortcut "$SMPROGRAMS\BUNT.lnk" "$INSTDIR\BUNT.exe" "" "$INSTDIR\BUNT.exe" 0 SW_SHOWNORMAL "" "BUNT launcher"
  ${EndIf}
  ${If} $LocalOnly == ""
    WriteRegStr HKCU "${KEY}" "DisplayName" "BUNT"
    WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\BUNT.exe"
    WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall BUNT.exe"'
    WriteRegDWORD HKCU "${KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ${EndIf}
SectionEnd

; A link may have been reassigned to another program or install.
Function un.RemoveLink
  Pop $5
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '(r5,0).r2'
      ${If} $2 == 0
        ${IShellLink::GetPath} $0 '(.r3,${NSIS_MAX_STRLEN},0,4).r2'
        ${IShellLink::GetArguments} $0 '(.r4,${NSIS_MAX_STRLEN}).r6'
        ${If} $2 == 0
        ${AndIf} $6 == 0
        ${AndIf} $3 == "$INSTDIR\BUNT.exe"
        ${AndIf} $4 == ""
          Delete "$5"
        ${EndIf}
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
FunctionEnd

Section "Uninstall"
  IfFileExists "$INSTDIR\Uninstall BUNT.exe" +2
  Abort
  ReadRegStr $0 HKCU "${KEY}" "InstallLocation"
  ${If} $0 == $INSTDIR
    Push "$DESKTOP\BUNT.lnk"
    Call un.RemoveLink
    Push "$SMPROGRAMS\BUNT.lnk"
    Call un.RemoveLink
    DeleteRegKey HKCU "${KEY}"
  ${Else}
    Push "$INSTDIR\BUNT.lnk"
    Call un.RemoveLink
  ${EndIf}
  SetOutPath "$TEMP"
  !include "remove.nsh"
  Delete "$INSTDIR\Uninstall BUNT.exe"
  RMDir "$INSTDIR"
SectionEnd
