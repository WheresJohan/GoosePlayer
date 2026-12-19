; Runs at the end of the uninstaller, never during an update.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    SetShellVarContext current
    ; The browser link type points to a program that is gone now.
    ; A newer setup started by hand runs this uninstaller in place, without
    ; /UPDATE, and puts the program back: the link type stays valid then.
    ${If} $EXEDIR != $INSTDIR
    ${OrIf} $DeleteAppDataCheckboxState = 1
      DeleteRegKey HKCU "Software\Classes\gooseplayer"
    ${EndIf}

    ${If} $DeleteAppDataCheckboxState = 1
      ; The fixed data folder of paths.rs, never $INSTDIR: that one may hold
      ; files of other programs. The second folder belongs to WebView2; its
      ; name is written out because an empty define would mean all of
      ; $LOCALAPPDATA. WebView2 lets go of that folder and of youtube-view a
      ; moment after the player ends, so try for up to ten seconds.
      StrCpy $0 0
      ${Do}
        RMDir /r "$LOCALAPPDATA\GoosePlayer"
        RMDir /r "$LOCALAPPDATA\com.goose.gooseplayer"
        ${IfNot} ${FileExists} "$LOCALAPPDATA\GoosePlayer\youtube-view\*.*"
        ${AndIfNot} ${FileExists} "$LOCALAPPDATA\com.goose.gooseplayer\*.*"
          ${ExitDo}
        ${EndIf}
        Sleep 500
        IntOp $0 $0 + 1
      ${LoopUntil} $0 = 20

      ; The four names of secrets.rs; type 1 is CRED_TYPE_GENERIC.
      System::Call 'advapi32::CredDeleteW(w "GoosePlayer:OpenSubtitles:key", i 1, i 0)'
      System::Call 'advapi32::CredDeleteW(w "GoosePlayer:OpenSubtitles:user", i 1, i 0)'
      System::Call 'advapi32::CredDeleteW(w "GoosePlayer:OpenSubtitles:pass", i 1, i 0)'
      System::Call 'advapi32::CredDeleteW(w "GoosePlayer:TMDB:key", i 1, i 0)'
    ${EndIf}
  ${EndIf}
!macroend
