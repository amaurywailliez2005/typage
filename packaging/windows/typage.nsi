; Installateur de Typage (pour un seul compte, sans droits d'administrateur).
;   makensis /DVERSION=1.0.0 typage.nsi      ->  dist\Typage-Setup.exe   (outils\installateur.ps1)
; Options en plus de /S (silencieux), utilisées par la mise à jour automatique (updates.rs) :
;   /MAJ        mise à jour : attend que Typage soit fermé et ne remet pas le raccourci du Bureau
;   /RELANCER   rouvre Typage à la fin
Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!ifndef VERSION
  !error "VERSION manque : utilisez outils\installateur.ps1"
!endif
!define RACINE "..\.."
!define DESINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\Typage"
!define CLASSES "Software\Classes"

Name "Typage"
OutFile "${RACINE}\dist\Typage-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\Typage"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Typage"
VIAddVersionKey "FileDescription" "Installateur de Typage"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT OR Apache-2.0"

!define MUI_ICON "${RACINE}\assets\app-icon\pdfcraft.ico"
!define MUI_UNICON "${RACINE}\assets\app-icon\pdfcraft.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Typage.exe"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "German"

LangString Ouvert ${LANG_FRENCH} "Typage est ouvert. Enregistrez votre travail, fermez Typage, puis cliquez sur Réessayer."
LangString Ouvert ${LANG_ENGLISH} "Typage is open. Save your work, close Typage, then click Retry."
LangString Ouvert ${LANG_GERMAN} "Typage ist geöffnet. Speichern Sie Ihre Arbeit, schließen Sie Typage und klicken Sie auf Wiederholen."
LangString DocPdf ${LANG_FRENCH} "Document PDF"
LangString DocPdf ${LANG_ENGLISH} "PDF document"
LangString DocPdf ${LANG_GERMAN} "PDF-Dokument"

Var MiseAJour
Var Relancer

Function .onInit
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/MAJ" $R1
  IfErrors +2
    StrCpy $MiseAJour 1
  ClearErrors
  ${GetOptions} $R0 "/RELANCER" $R1
  IfErrors +2
    StrCpy $Relancer 1
  ClearErrors
FunctionEnd

; $R9 = 1 si le programme $INSTDIR\Typage.exe est en cours d'utilisation.
!macro Occupe un
Function ${un}Occupe
  StrCpy $R9 0
  IfFileExists "$INSTDIR\Typage.exe" 0 fin
  ClearErrors
  FileOpen $R8 "$INSTDIR\Typage.exe" a
  IfErrors 0 libre
    StrCpy $R9 1
    ClearErrors
    Goto fin
  libre:
    FileClose $R8
  fin:
FunctionEnd
!macroend
!insertmacro Occupe ""
!insertmacro Occupe "un."

Section "Typage"
  SetOutPath "$INSTDIR"
  ; Une mise à jour est lancée pendant que Typage se ferme : lui laisser jusqu'à 30 secondes.
  StrCpy $R7 0
  attendre:
    Call Occupe
    StrCmp $R9 0 pret
    IfSilent 0 demander
    IntOp $R7 $R7 + 1
    IntCmp $R7 60 pret
    Sleep 500
    Goto attendre
  demander:
    MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "$(Ouvert)" IDRETRY attendre
    Abort
  pret:

  ; Le nouveau programme est d'abord écrit à côté : si le disque est plein, l'ancien reste intact.
  File "/oname=Typage.nouveau.exe" "${RACINE}\target\release\pdfcraft.exe"
  Delete "$INSTDIR\Typage.ancien.exe"
  ClearErrors
  ; Renommer marche même si une autre fenêtre de Typage est restée ouverte.
  IfFileExists "$INSTDIR\Typage.exe" 0 +2
    Rename "$INSTDIR\Typage.exe" "$INSTDIR\Typage.ancien.exe"
  IfErrors echec
  Rename "$INSTDIR\Typage.nouveau.exe" "$INSTDIR\Typage.exe"
  IfErrors 0 remplace
    Rename "$INSTDIR\Typage.ancien.exe" "$INSTDIR\Typage.exe"
  echec:
    Delete "$INSTDIR\Typage.nouveau.exe"
    SetErrorLevel 2
    StrCmp $Relancer 1 0 +2
      Exec '"$INSTDIR\Typage.exe"'
    Abort
  remplace:
  Delete "$INSTDIR\Typage.ancien.exe"
  ClearErrors

  File "${RACINE}\LICENSE-MIT"
  File "${RACINE}\LICENSE-APACHE"
  File "${RACINE}\NOTICE"
  File "${RACINE}\ATTRIBUTION.md"
  File "${RACINE}\dist\LICENCES-TIERCES.txt"
  SetOutPath "$INSTDIR\models"
  File "${RACINE}\.deps\models\*.*"
  SetOutPath "$INSTDIR"
  Delete "$INSTDIR\installer.ps1"
  WriteUninstaller "$INSTDIR\Desinstaller.exe"

  CreateShortcut "$SMPROGRAMS\Typage.lnk" "$INSTDIR\Typage.exe"
  StrCmp $MiseAJour 1 +2
    CreateShortcut "$DESKTOP\Typage.lnk" "$INSTDIR\Typage.exe"

  ; « Ouvrir avec » et Applications par défaut ; le lecteur PDF par défaut n'est pas changé.
  WriteRegStr HKCU "${CLASSES}\Typage.Document" "" "$(DocPdf)"
  WriteRegStr HKCU "${CLASSES}\Typage.Document" "TypeOverlay" ""
  WriteRegStr HKCU "${CLASSES}\Typage.Document\DefaultIcon" "" '"$INSTDIR\Typage.exe",-2'
  WriteRegStr HKCU "${CLASSES}\Typage.Document\shell\open\command" "" '"$INSTDIR\Typage.exe" "%1"'
  WriteRegStr HKCU "${CLASSES}\.pdf\OpenWithProgids" "Typage.Document" ""
  WriteRegStr HKCU "${CLASSES}\Applications\Typage.exe" "FriendlyAppName" "Typage"
  WriteRegStr HKCU "${CLASSES}\Applications\Typage.exe\DefaultIcon" "" '"$INSTDIR\Typage.exe",-2'
  WriteRegStr HKCU "${CLASSES}\Applications\Typage.exe\SupportedTypes" ".pdf" ""
  WriteRegStr HKCU "${CLASSES}\Applications\Typage.exe\shell\open\command" "" '"$INSTDIR\Typage.exe" "%1"'
  WriteRegStr HKCU "Software\Typage\Capabilities" "ApplicationName" "Typage"
  WriteRegStr HKCU "Software\Typage\Capabilities" "ApplicationDescription" "Typage"
  WriteRegStr HKCU "Software\Typage\Capabilities" "ApplicationIcon" "$INSTDIR\Typage.exe,0"
  WriteRegStr HKCU "Software\Typage\Capabilities\FileAssociations" ".pdf" "Typage.Document"
  WriteRegStr HKCU "Software\RegisteredApplications" "Typage" "Software\Typage\Capabilities"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\Typage.exe" "" "$INSTDIR\Typage.exe"

  WriteRegStr HKCU "${DESINSTALL}" "DisplayName" "Typage"
  WriteRegStr HKCU "${DESINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${DESINSTALL}" "DisplayIcon" "$INSTDIR\Typage.exe,0"
  WriteRegStr HKCU "${DESINSTALL}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${DESINSTALL}" "UninstallString" '"$INSTDIR\Desinstaller.exe"'
  WriteRegStr HKCU "${DESINSTALL}" "QuietUninstallString" '"$INSTDIR\Desinstaller.exe" /S'
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${DESINSTALL}" "EstimatedSize" $0
  WriteRegDWORD HKCU "${DESINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${DESINSTALL}" "NoRepair" 1
  ${RefreshShellIcons}
  ; Windows garde l’ancienne image du programme dans son cache d’icônes après un remplacement
  ; (une page blanche dans la barre des tâches) : le cache est relu.
  nsExec::Exec '"$SYSDIR\ie4uinit.exe" -show'
  Pop $0

  StrCmp $Relancer 1 0 +2
    Exec '"$INSTDIR\Typage.exe"'
SectionEnd

; Retire seulement ce que l'installateur a posé : ni les réglages, ni les PDF.
Section "Uninstall"
  attendre:
    Call un.Occupe
    StrCmp $R9 0 pret
    IfSilent 0 demander
    SetErrorLevel 2
    Abort
  demander:
    MessageBox MB_RETRYCANCEL|MB_ICONINFORMATION "$(Ouvert)" IDRETRY attendre
    Abort
  pret:
  Delete "$SMPROGRAMS\Typage.lnk"
  Delete "$DESKTOP\Typage.lnk"
  Delete "$INSTDIR\Typage.exe"
  Delete "$INSTDIR\Typage.ancien.exe"
  Delete "$INSTDIR\LICENSE-MIT"
  Delete "$INSTDIR\LICENSE-APACHE"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\ATTRIBUTION.md"
  Delete "$INSTDIR\LICENCES-TIERCES.txt"
  Delete "$INSTDIR\models\*.onnx"
  Delete "$INSTDIR\models\*.txt"
  RMDir "$INSTDIR\models"
  Delete "$INSTDIR\Desinstaller.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${CLASSES}\Typage.Document"
  DeleteRegValue HKCU "${CLASSES}\.pdf\OpenWithProgids" "Typage.Document"
  DeleteRegKey HKCU "${CLASSES}\Applications\Typage.exe"
  DeleteRegKey HKCU "Software\Typage"
  DeleteRegValue HKCU "Software\RegisteredApplications" "Typage"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\App Paths\Typage.exe"
  DeleteRegKey HKCU "${DESINSTALL}"
  ${RefreshShellIcons}
SectionEnd
