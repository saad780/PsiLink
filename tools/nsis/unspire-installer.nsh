; Installer hooks for unspire.yml.

!include "FileFunc.nsh"
!define PREVIOUS_LAUNCHER "Unspire.exe"
!include "${PROJECT_DIR}\tools\nsis\check-app-running.nsh"

; Moves installs made under the RallyRoom name into a PsiLink folder.
;
; unspire.yml keeps RallyRoom's appId, so electron-builder's initMultiUser reads the existing
; install's InstallLocation from the registry and points $INSTDIR at it. The installer section
; later runs that install's uninstaller through uninstallOldVersion, which reads the old location
; from the registry itself rather than from $INSTDIR, so the old folder is removed even after
; $INSTDIR is moved here. App data is kept: the old uninstaller runs with --updated.
;
; A one-click per-user install is placed in a folder named after the package (shieldbattery-app)
; rather than the product, so that name is moved too; it also covers fresh installs, which would
; otherwise share a folder with an upstream ShieldBattery install.
!ifndef BUILD_UNINSTALLER
  Var preserveUnspireExe
!endif

!macro customInit
  Push $0
  Push $1
  ${GetFileName} "$INSTDIR" $0
  ${If} $0 == "Unspire"
  ${OrIf} ${FileExists} "$INSTDIR\Unspire.exe"
    StrCpy $preserveUnspireExe "true"
  ${ElseIf} $0 == "RallyRoom"
  ${OrIf} $0 == "${APP_FILENAME}"
    ${GetParent} "$INSTDIR" $1
    StrCpy $INSTDIR "$1\${PRODUCT_FILENAME}"
  ${EndIf}
  Pop $1
  Pop $0
!macroend

; Keep all existing invitations usable in the same per-user registry hive as Electron.
!macro registerPsiLinkProtocol SCHEME DESCRIPTION
  WriteRegStr HKCU "Software\Classes\${SCHEME}" "" "URL:${DESCRIPTION}"
  WriteRegStr HKCU "Software\Classes\${SCHEME}" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\${SCHEME}\DefaultIcon" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}",0'
  WriteRegStr HKCU "Software\Classes\${SCHEME}\shell\open\command" "" '"$INSTDIR\${APP_EXECUTABLE_FILENAME}" "%1"'
!macroend

!macro customInstall
  ; The old updater restarts the exact executable it launched. Existing Wine menu entries and
  ; pinned shortcuts also keep that path across subsequent upgrades.
  ${If} $preserveUnspireExe == "true"
    Push $0
    System::Call 'kernel32::CreateHardLinkW(w "$INSTDIR\Unspire.exe", w "$INSTDIR\${APP_EXECUTABLE_FILENAME}", p 0) i.r0'
    ${If} $0 == 0
      CopyFiles /SILENT "$INSTDIR\${APP_EXECUTABLE_FILENAME}" "$INSTDIR\Unspire.exe"
    ${EndIf}
    Pop $0
  ${EndIf}
  !insertmacro registerPsiLinkProtocol "psilink" "PsiLink"
  !insertmacro registerPsiLinkProtocol "unspire" "PsiLink"
  !insertmacro registerPsiLinkProtocol "rallyroom" "PsiLink"
!macroend

!macro customUnInstall
  DeleteRegKey HKCU "Software\Classes\psilink"
  DeleteRegKey HKCU "Software\Classes\unspire"
  DeleteRegKey HKCU "Software\Classes\rallyroom"
!macroend
