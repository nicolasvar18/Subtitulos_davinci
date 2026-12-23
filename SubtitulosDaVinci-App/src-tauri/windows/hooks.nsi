!macro NSIS_HOOK_PREINSTALL
  ; Stop the Open from Resolve watcher (resolve_launcher.rs) before the
  ; "SubtitulosDaVinci is running" check, which would otherwise ask the user to close an
  ; app they never see. Versions without the flag just exit.
  IfFileExists "$INSTDIR\subtitulos-davinci.exe" 0 +2
    ExecWait '"$INSTDIR\subtitulos-davinci.exe" --stop-resolve-watcher' $0
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  IfFileExists "$INSTDIR\subtitulos-davinci.exe" 0 +2
    ExecWait '"$INSTDIR\subtitulos-davinci.exe" --stop-resolve-watcher' $0
  ; Updates run the old uninstaller with /UPDATE; keep all this then, the new
  ; version's postinstall rewrites it.
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "SubtitulosDaVinci"
    ; What NSIS_HOOK_POSTINSTALL and the app put outside of $INSTDIR. PlayerDebugMode
    ; stays: other extensions for Adobe apps may need it.
    Delete "$APPDATA\Blackmagic Design\DaVinci Resolve\Support\Fusion\Scripts\Utility\SubtitulosDaVinci.lua"
    RMDir /r "$APPDATA\Adobe\CEP\extensions\com.subtitulosdavinci.adobe"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Write the Resolve bridge launcher now so it exists before the app first
  ; runs (a headless flag reuses the app's own install path, including
  ; ANSI/8.3 path handling). The app also does this on startup (resolve_scripts.rs),
  ; so a failure here is recoverable - don't check $0. It also adds and starts
  ; the Open from Resolve watcher, so the script opens the app right away.
  ExecWait '"$INSTDIR\subtitulos-davinci.exe" --install-resolve-scripts' $0

  ; Adobe Extension Installation
  CreateDirectory "$APPDATA\Adobe\CEP\extensions"
  CopyFiles "$INSTDIR\resources\com.subtitulosdavinci.adobe" "$APPDATA\Adobe\CEP\extensions"

  ; Enable PlayerDebugMode for Adobe CEP extensions (CSXS 6-14)
  ; CSXS.13/14 are required for Premiere Pro 2026 (v26); older keys cover legacy versions.
  WriteRegStr HKCU "Software\Adobe\CSXS.6" "PlayerDebugMode" "1"
  WriteRegStr HKCU "Software\Adobe\CSXS.7" "PlayerDebugMode" "1"
  WriteRegStr HKCU "Software\Adobe\CSXS.8" "PlayerDebugMode" "1"
  WriteRegStr HKCU "Software\Adobe\CSXS.9" "PlayerDebugMode" "1"
  WriteRegStr HKCU "Software\Adobe\CSXS.10" "PlayerDebugMode" "1"
  WriteRegStr HKCU "Software\Adobe\CSXS.11" "PlayerDebugMode" "1"
  WriteRegStr HKCU "Software\Adobe\CSXS.12" "PlayerDebugMode" "1"
  WriteRegStr HKCU "Software\Adobe\CSXS.13" "PlayerDebugMode" "1"
  WriteRegStr HKCU "Software\Adobe\CSXS.14" "PlayerDebugMode" "1"
!macroend
