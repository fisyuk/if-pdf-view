; The Windows installer of ifPDF View: per user, no
; administrator; it lists View for PDF and DXF in "Open with" and never makes it the default.
;
;
;
;
;
;
;
;
;
;
;
;
;

!ifndef VERSION
  !error "VERSION must be defined (/DVERSION=...)"
!endif
!ifndef EXE
  !error "EXE must be defined (/DEXE=...)"
!endif
!ifndef LICENSE
  !error "LICENSE must be defined (/DLICENSE=...)"
!endif
!ifndef NOTICE
  !error "NOTICE must be defined (/DNOTICE=...)"
!endif
!ifndef THIRDPARTY
  !error "THIRDPARTY must be defined (/DTHIRDPARTY=...)"
!endif
!ifndef RUSTSTD
  !error "RUSTSTD must be defined (/DRUSTSTD=...)"
!endif
!ifndef OUTFILE
  !error "OUTFILE must be defined (/DOUTFILE=...)"
!endif
; The uninstaller signed before it is packed, by the script that signs the program and the setup. Its
; first word has no quotes: cmd, which system() calls, would drop them with the last ones of the line.
!ifdef SIGNER
  !uninstfinalize 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "${SIGNER}" "%1"' = 0
!endif

Unicode true
; bzip2, not LZMA: every part of the stub stays under a permissive license.
SetCompressor /SOLID bzip2
RequestExecutionLevel user

!define NAME "ifPDF View"
!define PUBLISHER "Fisyuk Ilya"
!define UNINSTALLER "Uninstall ifPDF View.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\ifPDFView"
!define CAPABILITIES "Software\ifPDF\View\Capabilities"
!define CLASSES "Software\Classes"

Name "${NAME}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\${NAME}"
; Over an installed copy: the same folder.
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=1033 "ProductName" "${NAME}"
VIAddVersionKey /LANG=1033 "FileDescription" "${NAME} Setup"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Copyright 2026 ${PUBLISHER}"
VIAddVersionKey /LANG=1049 "ProductName" "${NAME}"
VIAddVersionKey /LANG=1049 "FileDescription" "Установка ${NAME}"
VIAddVersionKey /LANG=1049 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=1049 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=1049 "LegalCopyright" "Copyright 2026 ${PUBLISHER}"

!include "MUI2.nsh"
!include "FileFunc.nsh"

!define MUI_FINISHPAGE_RUN "$INSTDIR\ifpdf-view.exe"
!define MUI_FINISHPAGE_RUN_TEXT "$(TextRun)"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Russian"

LangString TextRun ${LANG_ENGLISH} "Run ${NAME}"
LangString TextRun ${LANG_RUSSIAN} "Запустить ${NAME}"
LangString TextOpen ${LANG_ENGLISH} "${NAME} is open. Close its windows, then press Retry."
LangString TextOpen ${LANG_RUSSIAN} "Программа ${NAME} открыта. Закройте её окна и попробуйте ещё раз."
LangString TextPdf ${LANG_ENGLISH} "PDF document"
LangString TextPdf ${LANG_RUSSIAN} "Документ PDF"
LangString TextDxf ${LANG_ENGLISH} "DXF drawing"
LangString TextDxf ${LANG_RUSSIAN} "Чертёж DXF"
LangString TextAbout ${LANG_ENGLISH} "A viewer of production PDF for print, with quality control."
LangString TextAbout ${LANG_RUSSIAN} "Просмотр производственных PDF с контролем качества перед печатью."

; Tells the shell that file associations changed: SHChangeNotify(SHCNE_ASSOCCHANGED 0x08000000,
; SHCNF_IDLIST 0 | SHCNF_FLUSH 0x1000, NULL, NULL)
; (https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shchangenotify).
!macro ASSOCIATIONS_CHANGED
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)'
!macroend

; Lists View for the files of one extension: a class of View's own, named in "Open with", and the
; class beside the other programs' under the extension, whose (Default) is never read or written;
; the extension among those the program takes, and as a possible default in the system's settings,
; where the user chooses.
!macro OFFER_FOR EXTENSION PROGID TEXT
  WriteRegStr HKCU "${CLASSES}\${PROGID}" "" "${TEXT}"
  WriteRegStr HKCU "${CLASSES}\${PROGID}\DefaultIcon" "" '"$INSTDIR\ifpdf-view.exe",0'
  WriteRegStr HKCU "${CLASSES}\${PROGID}\shell\open\command" "" '"$INSTDIR\ifpdf-view.exe" "%1"'
  WriteRegNone HKCU "${CLASSES}\${EXTENSION}\OpenWithProgids" "${PROGID}"
  WriteRegStr HKCU "${CLASSES}\Applications\ifpdf-view.exe\SupportedTypes" "${EXTENSION}" ""
  WriteRegStr HKCU "${CAPABILITIES}\FileAssociations" "${EXTENSION}" "${PROGID}"
!macroend

; Takes away what OFFER_FOR wrote outside the program's own keys, which go whole: the class, its one
; value under the extension, and the extension's keys when nothing else is in them.
!macro OFFER_NO_MORE_FOR EXTENSION PROGID
  DeleteRegKey HKCU "${CLASSES}\${PROGID}"
  DeleteRegValue HKCU "${CLASSES}\${EXTENSION}\OpenWithProgids" "${PROGID}"
  DeleteRegKey /ifempty HKCU "${CLASSES}\${EXTENSION}\OpenWithProgids"
  DeleteRegKey /ifempty HKCU "${CLASSES}\${EXTENSION}"
!macroend

Section "ifPDF View"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  ; The program first, and nothing else before it stands: written beside its place, flushed, and
  ; moved over the old one at once, so a setup cut short leaves a whole program. The move alone
  ; does not promise the bytes written before it
  ; (https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw).
  File "/oname=ifpdf-view.exe.new" "${EXE}"
place:
  ; 5 s at the least: a scanner may hold a fresh file, and a program that ends holds its own.
  StrCpy $3 0
move:
  ; GENERIC_WRITE 0x40000000, shared with nobody, OPEN_EXISTING 3.
  System::Call 'kernel32::CreateFileW(w "$INSTDIR\ifpdf-view.exe.new", i 0x40000000, i 0, p 0, i 3, i 0, p 0) p .r1'
  StrCmp $1 -1 wait
  System::Call 'kernel32::FlushFileBuffers(p r1) i .r2'
  System::Call 'kernel32::CloseHandle(p r1)'
  StrCmp $2 0 wait
  ; MOVEFILE_REPLACE_EXISTING 1 with MOVEFILE_WRITE_THROUGH 8.
  System::Call 'kernel32::MoveFileExW(w "$INSTDIR\ifpdf-view.exe.new", w "$INSTDIR\ifpdf-view.exe", i 9) i .r2'
  StrCmp $2 0 wait placed
wait:
  IntOp $3 $3 + 1
  Sleep 100
  IntCmp $3 50 0 move
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION \
    "$(TextOpen)" /SD IDCANCEL IDRETRY place
  Delete "$INSTDIR\ifpdf-view.exe.new"
  SetErrorLevel 2
  Quit
placed:
  File "/oname=LICENSE.txt" "${LICENSE}"
  File "/oname=NOTICE.txt" "${NOTICE}"
  File "/oname=THIRD-PARTY-LICENSES.txt" "${THIRDPARTY}"
  File "/oname=RUST-STD-COPYRIGHT.html" "${RUSTSTD}"
  WriteUninstaller "$INSTDIR\${UNINSTALLER}"
  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\ifpdf-view.exe"

  !insertmacro OFFER_FOR ".pdf" "ifPDFView.PDF.1" "$(TextPdf)"
  !insertmacro OFFER_FOR ".dxf" "ifPDFView.DXF.1" "$(TextDxf)"
  ; The program itself, by its file name.
  WriteRegStr HKCU "${CLASSES}\Applications\ifpdf-view.exe" "FriendlyAppName" "${NAME}"
  WriteRegStr HKCU "${CLASSES}\Applications\ifpdf-view.exe\shell\open\command" "" \
    '"$INSTDIR\ifpdf-view.exe" "%1"'
  ; The program in the system's settings of defaults.
  WriteRegStr HKCU "${CAPABILITIES}" "ApplicationName" "${NAME}"
  WriteRegStr HKCU "${CAPABILITIES}" "ApplicationDescription" "$(TextAbout)"
  WriteRegStr HKCU "Software\RegisteredApplications" "${NAME}" "${CAPABILITIES}"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" '"$INSTDIR\ifpdf-view.exe",0'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\${UNINSTALLER}"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALLER}" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0

  !insertmacro ASSOCIATIONS_CHANGED
SectionEnd

; Removes exactly what the installer added: its files by name, the folder only when then empty,
; and of the extensions' keys only what is its own.
Section "Uninstall"
  SetShellVarContext current
  ; The program first, and nothing else before it has gone: while it runs its file stays, and the copy
  ; with it, its row in the list of programs too. No file is no error
  ; (https://nsis.sourceforge.io/Docs/Chapter4.html, Delete).
remove:
  ; 5 s at the least, as in the setup.
  StrCpy $3 0
delete:
  ClearErrors
  Delete "$INSTDIR\ifpdf-view.exe"
  IfErrors 0 removed
  IntOp $3 $3 + 1
  Sleep 100
  IntCmp $3 50 0 delete
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION \
    "$(TextOpen)" /SD IDCANCEL IDRETRY remove
  SetErrorLevel 2
  Quit
removed:
  ; What a setup or an update cut short left.
  Delete "$INSTDIR\ifpdf-view.exe.new"
  Delete "$INSTDIR\ifpdf-view.exe.update"
  Delete "$INSTDIR\ifpdf-view.exe.old"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\NOTICE.txt"
  Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
  Delete "$INSTDIR\RUST-STD-COPYRIGHT.html"
  Delete "$INSTDIR\${UNINSTALLER}"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"

  !insertmacro OFFER_NO_MORE_FOR ".pdf" "ifPDFView.PDF.1"
  !insertmacro OFFER_NO_MORE_FOR ".dxf" "ifPDFView.DXF.1"
  DeleteRegKey HKCU "${CLASSES}\Applications\ifpdf-view.exe"
  DeleteRegValue HKCU "Software\RegisteredApplications" "${NAME}"
  DeleteRegKey HKCU "${CAPABILITIES}"
  DeleteRegKey /ifempty HKCU "Software\ifPDF\View"
  DeleteRegKey /ifempty HKCU "Software\ifPDF"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"

  !insertmacro ASSOCIATIONS_CHANGED
SectionEnd
