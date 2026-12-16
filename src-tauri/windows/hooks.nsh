; Hooks the Windows setup installer runs around Tauri's own steps.
;
; The app was called Agent Workbench before it was Chord, and the setup
; installer keeps its install under the product's name: an Agent Workbench
; install is one this installer does not know as its own, and Chord would go
; in beside it, two entries in the list of apps and two shortcuts. Before
; installing, an Agent Workbench install of this user's, and then one of the
; machine's, is taken out by its own uninstaller, run silently and in place.
; Silently it keeps the app's data, which Chord brings over on its first
; start, and it takes the old shortcuts and pins with it. A machine
; install that this user may not remove is left as it was.

; The bundle identifier is not the one earlier installs of Chord have. The
; installer finds those by the product's and the publisher's names, which
; tauri.conf.json sets, so an update goes in over them. What carries the
; identifier on this machine is the shortcuts and the app's data, which are
; seen to below.

!define CHORD_EARLIER_ID "com.elva-labs.agent-workbench"

; Gives a shortcut to this install the identifier the app has. Windows shows
; an app's notifications only where its Start menu shortcut carries the
; identifier they are sent under, and Tauri's own step leaves a shortcut
; that is already there with the one it has.
!macro CHORD_SHORTCUT_ID LNK
  ${If} ${FileExists} "${LNK}"
    !insertmacro IsShortcutTarget "${LNK}" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      !insertmacro SetLnkAppUserModelId "${LNK}"
    ${EndIf}
  ${EndIf}
!macroend

!macro CHORD_REMOVE_EARLIER ROOT
  Push $R6
  Push $R7
  Push $R8
  Push $R9
  ClearErrors
  ReadRegStr $R9 ${ROOT} "Software\Microsoft\Windows\CurrentVersion\Uninstall\Agent Workbench" "UninstallString"
  ReadRegStr $R8 ${ROOT} "Software\Microsoft\Windows\CurrentVersion\Uninstall\Agent Workbench" "InstallLocation"
  ${If} $R9 != ""
  ${AndIf} $R8 != ""
    ; Both are written in quotes; the folder is wanted without them.
    StrCpy $R7 $R8 1
    ${If} $R7 == '"'
      StrCpy $R8 $R8 -1 1
    ${EndIf}
    ClearErrors
    ExecWait '$R9 /S _?=$R8' $R6
    ${IfNot} ${Errors}
    ${AndIf} $R6 = 0
      ; Run in place, the uninstaller cannot remove itself or its folder.
      Delete "$R8\uninstall.exe"
      RMDir "$R8"
    ${EndIf}
  ${EndIf}
  Pop $R9
  Pop $R8
  Pop $R7
  Pop $R6
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; An open Agent Workbench, or an open Chord from before its executable
  ; took the name chord.exe, is asked about first, as an open Chord is, so
  ; the old uninstaller, run silently, never closes it unasked and an
  ; update never goes in under it.
  !insertmacro CheckIfAppIsRunning "${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !insertmacro CheckIfAppIsRunning "agent-workbench.exe" "${PRODUCTNAME}"
  !insertmacro CHORD_REMOVE_EARLIER HKCU
  !insertmacro CHORD_REMOVE_EARLIER HKLM
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; An update of a Chord whose executable had the earlier name leaves it
  ; beside chord.exe; nothing runs it now.
  Delete "$INSTDIR\agent-workbench.exe"
  !insertmacro CHORD_SHORTCUT_ID "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  !insertmacro CHORD_SHORTCUT_ID "$DESKTOP\${PRODUCTNAME}.lnk"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Asked to delete the app's data, the uninstaller deletes what is kept
  ; under the identifier the app has. What an earlier Chord kept under its
  ; own stays after it is brought over, and goes with it.
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RmDir /r "$APPDATA\${CHORD_EARLIER_ID}"
    RmDir /r "$LOCALAPPDATA\${CHORD_EARLIER_ID}"
  ${EndIf}
!macroend
