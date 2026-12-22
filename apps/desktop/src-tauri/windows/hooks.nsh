; Djinio was called LampixIA up to version 0.1.4. Windows takes the new name for another
; program, so without this both would stay installed: once Djinio's files are in place, the
; old app is uninstalled by its own uninstaller. That one keeps the conversations, models and
; settings (it only deletes them with /DELETEAPPDATA): Djinio takes them over when it starts
; (src/legacy.rs).

!macro NSIS_HOOK_POSTINSTALL
  ReadRegStr $R7 HKCU "${WINDOWSUNINSTKEY}\LampixIA" "MainBinaryName"
  ReadRegStr $R8 HKCU "${WINDOWSUNINSTKEY}\LampixIA" "UninstallString"
  ${If} $R7 == "lampix-desktop.exe"
  ${AndIf} $R8 != ""
    ; Between quotes in the registry.
    StrCpy $R8 $R8 -1 1
    ${GetParent} $R8 $R9
    ${If} ${FileExists} "$R8"
      ; An update makes no shortcut: give the new app those the old one had.
      ${If} ${FileExists} "$SMPROGRAMS\LampixIA.lnk"
      ${AndIfNot} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
        CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
        !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
      ${EndIf}
      ${If} ${FileExists} "$DESKTOP\LampixIA.lnk"
      ${AndIfNot} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
        CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
        !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
      ${EndIf}

      ; `_?=` makes the installer wait for it, but then it can't delete itself.
      ExecWait '"$R8" /S _?=$R9'
      Delete "$R8"
      RMDir "$R9"
    ${EndIf}
  ${EndIf}
!macroend
