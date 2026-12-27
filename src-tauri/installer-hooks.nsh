; Explorer can keep the r2 image for an unchanged exe path. Give default
; shortcuts a distinct icon path, preserving user icons and other properties.
; New artwork needs a new file name: 0.8.1 set gooseplayer-outline.ico, and
; Explorer can keep that image too. That path counts as ours, not the user's.
!macro RefreshGooseIcon name link
  ${If} ${FileExists} "${link}"
    !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
    ${If} $0 P<> 0
      ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}", .r1)'
      ${If} $1 P<> 0
        ${IPersistFile::Load} $1 '("${link}", ${STGM_READWRITE}).r2'
        ${IfThen} $2 != 0 ${|} Goto release_${name} ${|}
        ${IShellLink::GetPath} $0 '(.r3, ${NSIS_MAX_STRLEN}, 0, ${SLGP_RAWPATH}).r2'
        ${IfThen} $2 != 0 ${|} Goto release_${name} ${|}
        ${IfThen} $3 != "$INSTDIR\${MAINBINARYNAME}.exe" ${|} Goto release_${name} ${|}
        ${IShellLink::GetIconLocation} $0 '(.r3, ${NSIS_MAX_STRLEN}, .r4).r2'
        ${IfThen} $2 != 0 ${|} Goto release_${name} ${|}
        ${If} $3 != ""
        ${AndIf} $3 != "$INSTDIR\gooseplayer-outline.ico"
          Goto release_${name}
        ${EndIf}
        ${IfThen} $4 != 0 ${|} Goto release_${name} ${|}

        ${IShellLink::SetIconLocation} $0 '("$INSTDIR\gooseplayer-glow.ico", 0).r2'
        ${IfThen} $2 != 0 ${|} Goto release_${name} ${|}
        ${IPersistFile::Save} $1 '("${link}", 1).r2'
        ${If} $2 = 0
          ; SHCNE_UPDATEITEM, SHCNF_PATHW: refresh just this shortcut.
          System::Call 'shell32::SHChangeNotify(i 0x2000, i 0x5, w "${link}", p 0)'
        ${EndIf}
        release_${name}:
        ${IUnknown::Release} $1 ""
      ${EndIf}
      ${IUnknown::Release} $0 ""
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro RefreshGooseIcon desktop "$DESKTOP\${PRODUCTNAME}.lnk"
  !insertmacro RefreshGooseIcon startmenu "$SMPROGRAMS\${PRODUCTNAME}.lnk"
!macroend

; Runs at the end of the uninstaller, never during an update.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    SetShellVarContext current
    ; The icon file of 0.8.1. An update leaves it for shortcuts it does not
    ; change, such as taskbar pins, and it is not in this version's file list.
    Delete "$INSTDIR\gooseplayer-outline.ico"
    RMDir "$INSTDIR"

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
