# XON

Windows 本地多进程与微服务编排控制台（便携版）。

## 本地构建

```powershell
# 开发运行
cargo run -p xon-app

# 构建便携发行版（输出至 dist/xon-portable 与 dist/xon-portable-windows-x64.zip）
.\scripts\build-release.bat
```

## 便携存储

所有配置与数据均保存在 `xon.exe` 同级目录（支持 `XON_DATA_DIR` 覆盖）：

- `data.json`：项目、命令、方案与界面配置
- `mcp-policy.json`：本机 MCP 授权策略
- `backups/`：自动配置备份
- `logs/`：可选日志落盘与崩溃快照
