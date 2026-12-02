; 安装/升级/卸载前释放可能被第三方 MCP 客户端（如 Antigravity、ZCode、Cursor）托管占用的 xon-mcp.exe。
; 先通过 Windows Restart Manager 通知持锁进程退出，再将旧文件同盘改名移走，彻底避免“Error opening file for writing”。

!macro XonReleaseMcpBinary
  ${If} ${FileExists} "$INSTDIR\xon-mcp.exe"
    !insertmacro RestartManager_StartSession $R0
    ${If} $R0 != ""
      !insertmacro RestartManager_RegisterFile $R0 "$INSTDIR\xon-mcp.exe"
      ${If} $0 = 0
        System::Call 'RSTRTMGR::RmGetList(p R0, *i .r1, *i .r2, p 0, *i .r3) i .r0'
        ${If} $0 = ${ERROR_MORE_DATA}
          System::Call 'RSTRTMGR::RmShutdown(p R0, i ${RmForceShutdown}, p 0) i .r0'
        ${EndIf}
      ${EndIf}
      !insertmacro RestartManager_EndSession $R0
    ${EndIf}

    ${If} ${FileExists} "$INSTDIR\xon-mcp.exe"
      System::Call 'kernel32::GetTickCount() i .r0'
      ClearErrors
      Rename "$INSTDIR\xon-mcp.exe" "$INSTDIR\xon-mcp.old.$0.exe"
      ${If} ${Errors}
        Rename "$INSTDIR\xon-mcp.exe" "$INSTDIR\xon-mcp.old.$0.1.exe"
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

!macro XonCleanupOldMcpBinaries
  Delete "$INSTDIR\xon-mcp.old.*.exe"
  ClearErrors
  FindFirst $R0 $R1 "$INSTDIR\xon-mcp.old.*.exe"
  ${DoWhile} $R1 != ""
    Delete /REBOOTOK "$INSTDIR\$R1"
    FindNext $R0 $R1
  ${Loop}
  ${If} $R0 != ""
    FindClose $R0
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro XonCleanupOldMcpBinaries
  !insertmacro XonReleaseMcpBinary
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro XonCleanupOldMcpBinaries
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro XonReleaseMcpBinary
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro XonCleanupOldMcpBinaries
  RMDir /REBOOTOK "$INSTDIR"
!macroend
