<div align="center">

<img src="./public/app-icon.svg" alt="XON Logo" width="100" height="100" />

# XON (eXecute ON)

**专为开发者打造的现代化本地微服务与多进程编排控制台**

轻量 · 极速 · 内核级进程树治理 · 沉浸式 Nord 极客美学

[![Tauri 2](https://img.shields.io/badge/Tauri-v2.0-blue?logo=tauri&logoColor=white)](https://tauri.app/)
[![Vue 3](https://img.shields.io/badge/Vue-3.5-42b883?logo=vuedotjs&logoColor=white)](https://vuejs.org/)
[![Rust](https://img.shields.io/badge/Rust-1.77+-orange?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows-0078d4?logo=windows&logoColor=white)](https://github.com/hzlo/xon)
[![License](https://img.shields.io/badge/License-MIT-green)](./LICENSE)

</div>

---

## 💡 为什么选择 XON？

在日常全栈与微服务开发中，我们经常需要同时启动前端开发服务器（`npm run dev`）、后端微服务（`java -jar` / `go run`）、Python 脚本或本地中间件。

传统做法往往是打开一堆黑漆漆的 CMD 或 PowerShell 窗口，伴随着以下令人头疼的痛点：
- ❌ **孤儿子进程残留**：点击终端关闭后，Node 或 Java 深层子进程仍在后台偷偷霸占 8080/3000 端口，只能手动打开任务管理器大海捞针。
- ❌ **管理混乱**：窗口繁多容易误关，无法按项目模块、业务线清晰分组管理。
- ❌ **编码乱码**：Windows 下 CMD 默认 GBK 编码与现代终端 UTF-8 混用，控制台中文频频乱码。
- ❌ **重复启动繁琐**：每次开机或换需求，都要逐个找到目录手动敲命令启动。

**XON 应运而生**：基于 **Tauri 2 + Rust + Vue 3** 构建，结合 Windows 内核级作业对象治理与优雅的 Nord 设计美学，让多进程开发管理丝滑高效。

---

## ✨ 核心特性

### 1. 🛡️ 内核级进程树治理（Windows Job Object）
- 采用 Windows 原生内核机制 `JobObject`（配置 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`）。
- 点击“停止”或退出 XON 时，通过内核接口原子级斩杀整棵作业树（无论嵌套了多少层子进程），**100% 杜绝端口被占与僵尸进程**。

### 2. 🌲 灵活的分组与项目树
- 支持无限层级分组嵌套，无论是大型单体还是复杂微服务矩阵都能条理分明。
- 直观展示每个服务的运行状态、当前执行命令与快捷操作（启动 / 停止 / 重启 / 编辑 / 复制）。

### 3. 🎯 一键启动方案（Run Scenarios）
- 类似专业 IDE 的 Run Configuration。
- 可自由勾选不同服务组合为自定义方案（如“全量本地联调”、“仅前端与网关”）。
- 顶部常驻快捷胶囊，支持一键并发执行或停止。

### 4. 📜 智能日志终端与跨编码纠错
- 内置基于 `encoding_rs` 的多字节跨块重组解码器，智能识别 UTF-8 与 GBK，彻底消除控制台中文乱码。
- 支持独立进程日志面板、快速清屏、进程持活与标准输入（stdin）实时指令下发。

### 5. 🎨 沉浸式 Nord 极客体验
- 无边框原生窗口设计，专为开发者调校的 Nord 冷灰蓝暗色主题。
- 深度 WebView2 底层加固，屏蔽原生浏览器右键、无感加速，告别“套壳网页”感。
- 支持全系统字体自动枚举，UI 字号与日志终端字号随心调节。

### 6. 🔲 系统托盘常驻
- 独占单实例保护（Single Instance）。
- 关闭窗口自动最小化到系统托盘，后台持续守护进程；任务栏与系统托盘原生图标深度适配。

---

## 🚀 快速上手

### 环境要求
- **操作系统**：Windows 10 / 11 (x64)
- **Node.js**：18.0 或更高版本
- **Rust**：1.77 或更高版本

### 本地开发

```bash
# 1. 克隆代码仓库
git clone https://github.com/hzlo/xon.git
cd xon

# 2. 安装前端依赖
npm install

# 3. 启动开发环境 (热重载)
npm run tauri dev
```

### 本地打包构建

```bash
# 生成 Windows 生产版本安装包与独立可执行文件
npm run tauri build
```
编译产物位于：
- NSIS 现代化安装包：`src-tauri/target/release/bundle/nsis/Xon_0.1.0_x64-setup.exe`
- XON 主程序：`src-tauri/target/release/xon.exe`
- Windows MCP 桥接程序：`src-tauri/target/release/xon-mcp.exe`

---

## Windows MCP

1. 使用支持 MCP 的 Windows 版 XON。使用便携版时，将 `xon.exe` 和 `xon-mcp.exe` 解压到同一目录。
2. 启动 `xon.exe` 并保持运行，窗口收起到系统托盘也可以。MCP 默认关闭；先在 XON 设置中开启 MCP，再编辑已有的本地命令，逐条授予 MCP 权限。
3. 在支持 `mcpServers` 的 MCP 客户端中添加以下 stdio 配置。将 `command` 替换为你实际安装或解压出的 `xon-mcp.exe` 的绝对路径，JSON 中的反斜杠须写作 `\\`。

```json
{
  "mcpServers": {
    "xon": {
      "command": "C:\\Tools\\XON\\xon-mcp.exe",
      "args": []
    }
  }
}
```

客户端通过 stdio 与 `xon-mcp.exe` 通信，桥接程序通过仅当前 Windows 用户可访问的本机命名管道连接 XON。没有 HTTP 接口。MCP 只认已保存的配置；在 XON「授权管理」中可按命令单独授权，或开启**全部允许（全局模式）**使已有及后续新增命令默认全部允许。

| 工具 | 用途 |
| :--- | :--- |
| `list_projects` | 列出所有项目、命令完整配置（含本地命令与容器流水线）及当前授权状态。 |
| `create_project` | 创建项目（支持 `name`、`dir`、`saveDir`、项目共享环境变量 `env` / `.env` 加载、默认远程 SSH/Docker 参数）。 |
| `update_project` | 修改已有项目的任意配置字段（含 `env`、`loadDotEnv`），XON 界面即时同步。 |
| `delete_project` | 删除项目，自动停止其下运行中进程并清理方案引用。 |
| `create_command` | 创建命令（支持 `service`、`task` 及远程 Docker 构建 `pipeline`、环境变量与错误提醒）。 |
| `update_command` | 修改已有命令的配置或类型（含环境变量与 `pipeline` 参数）。 |
| `delete_command` | 删除命令，自动停止运行中实例并清理方案引用。 |
| `list_running` | 列出运行实例，获取 `runId` 与 `pid`。 |
| `start` | 传入 `projectId` 和 `commandId`，启动本地命令或远程容器构建流水线。 |
| `stop` | 传入 `runId`，停止对应的运行实例。 |
| `restart` | 传入 `runId` 或 `projectId` + `commandId`，停止运行实例并按最新配置重新启动。 |
| `stop_all` | 停止全部运行中的命令并取消待执行的方案延时启动。 |
| `send_input` | 传入 `runId` 和 `text`，向运行中的进程标准输入（stdin）写入一行指令。 |
| `get_logs` | 传入 `runId` 读取最近日志；下次把返回的 `nextCursor` 作为 `cursor` 继续读取。日志只在 XON 内存中短期保留。 |
| `get_errors` | 获取已授权运行会话（或指定 `runId`）聚合提取的错误摘要与紧邻前置上下文日志。 |
| `list_ports` | 列出运行中服务作业树真实监听的 TCP 端口，或传入 `port` 查询当前占用该端口的进程信息。 |
| `kill_port_process` | 传入 `port` 与 `pid`，终止占用指定端口的非 XON 外部游离进程。 |
| `list_scenarios` | 列出所有运行方案及其命令项与延时配置。 |
| `create_scenario` | 创建运行方案（批量启动命令组合与单项延时）。 |
| `update_scenario` | 修改运行方案名称或命令列表。 |
| `delete_scenario` | 删除运行方案。 |
| `start_scenario` | 按方案顺序与配置的延时启动批量命令，XON 界面同步更新。 |
| `stop_scenario` | 取消方案未执行的延时启动并停止方案内所有运行中命令。 |
| `get_settings` | 读取当前 XON 界面设置（强调色、字体、字号、关闭行为）。 |
| `update_settings` | 修改 XON 界面设置并即时应用同步。 |

共提供以上 25 项工具，完整覆盖 XON 手动配置与运行控制的全部能力。

---

## 📦 自动化发版 (GitHub Actions)

项目已内置完整的 CI/CD 自动化发布流水线 [`.github/workflows/release.yml`](.github/workflows/release.yml)。

### 发版步骤

1. **版本号同步**：确保以下三个文件版本号一致（例如 `0.1.0`）：
   - `package.json`
   - `src-tauri/tauri.conf.json`
   - `src-tauri/Cargo.toml`
2. **打 Tag 并推送到 GitHub**：
   ```bash
   git add .
   git commit -m "chore: release v0.1.0"
   git push origin main

   # 创建版本标签并推送
   git tag v0.1.0
   git push origin v0.1.0
   ```
3. **自动发布**：GitHub Actions 将自动执行云端编译，并在 [Releases](https://github.com/hzlo/xon/releases) 页面自动生成：
   - 📦 `Xon_x.x.x_x64-setup.exe`（NSIS 智能安装引导）
   - 📦 `Xon_x.x.x_x64_en-US.msi`（MSI 企业级分发包）
   - 📦 `xon-portable-windows-x64.zip`（包含 `xon.exe` 和 `xon-mcp.exe` 的免安装便携版）

Windows 安装包由 Tauri CLI 2.12 按 Cargo 的多 `bin` 列表打包，`xon.exe` 仍是主程序，`xon-mcp.exe` 作为辅助程序随安装包分发。发布顺序不变：先由 Tauri Action 创建 Release 并上传安装包，再检查两个 EXE、生成并上传便携 ZIP。若缺少任一 EXE，ZIP 步骤会失败，但不会撤回已发布的 Release。

---

## 🛠️ 技术栈

| 领域 | 核心技术 | 说明 |
| :--- | :--- | :--- |
| **桌面运行时** | [Tauri 2](https://tauri.app/) | 高性能、低内存占用的跨平台桌面应用引擎 |
| **后端语言** | [Rust](https://www.rust-lang.org/) | 内存安全、零成本抽象的系统级语言 |
| **Windows 治理** | `windows-rs` / `JobObject` | 原生 Win32 API 深度整合与进程树治理 |
| **前端框架** | [Vue 3](https://vuejs.org/) + [Vite](https://vitejs.dev/) | 组合式 API (Script Setup) + 极速打包工具 |
| **图标库** | [Lucide Vue Next](https://lucide.dev/) | 现代高品质矢量线性图标 |
| **状态与存储** | LocalStorage + Tauri FS | 配置自动持久化，支持完整配置导入与导出 |

---

## 📄 开源许可

本项目基于 [MIT License](./LICENSE) 开源。欢迎提交 Issue 或 Pull Request！
