; Wine can supply stubs for PowerShell, tasklist and findstr that always report success.
; electron-builder interprets each success as a running app, even on a first installation.
; Require a distinctive PowerShell result before using the path-aware Windows check.
!include "getProcessInfo.nsh"
Var pid

!macro customCheckAppRunning
  !insertmacro IS_POWERSHELL_AVAILABLE
  ${If} $IsPowerShellAvailable == 0
    nsExec::Exec `"$PowerShellPath" -C "exit 42"`
    Pop $0
    ${If} $0 != 42
      StrCpy $IsPowerShellAvailable 1
    ${EndIf}
  ${EndIf}

  ${If} $IsPowerShellAvailable == 0
    !insertmacro _CHECK_APP_RUNNING
  ${Else}
    ; Give an updater time to exit. A name alone cannot identify a particular installation,
    ; so ask the player to close a matching app instead of killing another copy.
    StrCpy $R1 0
    checkLauncher:
      ${nsProcess::FindProcess} "${APP_EXECUTABLE_FILENAME}" $R0
      !ifdef PREVIOUS_LAUNCHER
        ${If} $R0 != 0
          ${nsProcess::FindProcess} "${PREVIOUS_LAUNCHER}" $R0
        ${EndIf}
      !endif
      ${nsProcess::Unload}
      ${If} $R0 == 0
        ${If} ${isUpdated}
        ${AndIf} $R1 < 20
          IntOp $R1 $R1 + 1
          Sleep 250
          Goto checkLauncher
        ${EndIf}
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(appCannotBeClosed)" /SD IDCANCEL IDRETRY checkLauncher
        SetErrorLevel 1
        Quit
      ${EndIf}
  ${EndIf}
!macroend
