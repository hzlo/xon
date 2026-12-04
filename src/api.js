// 跨语言调用统一收口:所有 invoke / listen 只允许出现在这里。
// 每个导出函数的参数与返回结构 Rust 侧结构体一一对应(见 src-tauri/src/lib.rs)。
//
// 浏览器预览:`npm run dev` 直接开浏览器时没有 Tauri 环境,自动切换到 mock 后端,
// 用于纯前端开发与视觉验收;不影响打包(Tauri 内运行时走真实实现)。

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as dialogOpen, save as dialogSave } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";

/** 是否运行在 Tauri WebView 内 */
export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** @typedef {{version: number, groups: Group[], projects: Project[], scenarios: Scenario[], settings: AppSettings}} AppConfig */
/** @typedef {{id: string, name: string, collapsed?: boolean, groups?: Group[], projects: Project[]}} Group */
/** @typedef {{id: string, name: string, dir: string, saveDir?: string, sshHost?: string, gitTunnel?: string, remoteSaveDir?: string, remotePublicUrl?: string, collapsed?: boolean, commands: CommandSpec[]}} Project */
/** @typedef {{repoDir?: string, gitUrl?: string, gitBranch?: string, imageName: string, imageTag?: string, dockerfilePath: string, buildContext?: string, gitPull?: boolean, exportTar?: boolean, sshHost?: string, gitTunnel?: string, remoteSaveDir?: string, remotePublicUrl?: string, pruneAfterBuild?: boolean}} PipelineSpec */
/** @typedef {{id: string, name: string, cmd: string, stopCmd?: string, shell?: 'cmd'|'powershell', cwd?: string, env?: Record<string, string>, kind?: 'service'|'task'|'pipeline', notifyOnError?: boolean, pipeline?: PipelineSpec}} CommandSpec */
/** @typedef {{id: string, name: string, items: ScenarioItem[]}} Scenario */
/** @typedef {{projectId: string, commandId: string, delaySeconds?: number}} ScenarioItem */
/** @typedef {{theme: 'dark'|'light', accent: string, uiFont: string, logFont: string, logFontSize: number, uiFontSize: number, closeAction: 'minimize'|'exit'}} AppSettings */
/** @typedef {{pid: number, runId: string, projectId: string, commandId: string, commandName: string, startedAtMs: number}} RunningInfo */
/** @typedef {{projectId: string, commandId: string, commandName: string, cmd: string, stopCmd?: string, shell?: string, cwd: string, env: Record<string, string>, notifyOnError?: boolean}} StartRequest */
/** @typedef {{pid: number, runId: string, startedAtMs: number}} StartInfo */
/** @typedef {{pid: number, runId: string, stream: 'out'|'err', ts: number, lines: string[]}} LogChunk */
/** @typedef {{pid: number, runId: string, code: number|null, durationMs: number}} ProcExit */
/**
 * 命令级错误提醒(前端无需关联运行会话)。count 首次为 1，汇总时为待报告的不同错误数。
 * @typedef {{runId: string, commandName: string, count: number, summary: string}} ProcErrorAlert
 */
/** @typedef {{enabled: boolean, listening: boolean, error?: string, authorized: {projectId: string, commandId: string}[]}} McpStatus */

/**
 * 读取 %LOCALAPPDATA%\xon\data.json;不存在时返回 { version: 1, groups: [] }。
 * @returns {Promise<AppConfig>}
 */
export function loadConfig() {
  return impl.loadConfig();
}

/**
 * 全量保存配置(原子写:临时文件 + rename)。
 * @param {AppConfig} config
 * @returns {Promise<void>}
 */
export function saveConfig(config) {
  return impl.saveConfig(config);
}

/**
 * 以 `cmd /C <cmd>` 启动一条命令,进程树任务杀由 stopProcess 负责。
 * @param {StartRequest} req
 * @returns {Promise<StartInfo>}
 */
export function startProcess(req) {
  return impl.startProcess(req);
}

/** 按运行 ID 停止整棵进程树；false 表示该运行已不在运行表中。 */
export function stopProcess(runId) {
  return impl.stopProcess(runId);
}

/**
 * 向运行中的进程写入一行标准输入并冲刷。
 * @param {number} pid
 * @param {string} text
 * @returns {Promise<void>}
 */
export function sendInput(pid, text) {
  return impl.sendInput(pid, text);
}

/** 停掉当前所有运行中的进程树。 @returns {Promise<void>} */
export function stopAllProcesses() {
  return impl.stopAllProcesses();
}

/** 列出运行中的进程(前端刷新后恢复状态用)。 @returns {Promise<RunningInfo[]>} */
export function listRunning() {
  return impl.listRunning();
}

/** 查询运行中进程作业树真实监听的 TCP 端口映射 { [runId]: number[] }。 */
export function getRunningPorts() {
  return impl.getRunningPorts();
}

/** 探测指定本机 TCP 端口当前监听进程列表。 */
export function inspectPort(port) {
  return impl.inspectPort(port);
}

/** 结束占用指定端口的外部进程(非 XON 托管)。 */
export function killPortProcess(port, pid) {
  return impl.killPortProcess(port, pid);
}

/**
 * 导出配置到指定 JSON 文件。
 * @param {string} path 系统保存对话框返回的绝对路径
 * @param {AppConfig} config
 * @returns {Promise<void>}
 */
export function exportConfig(path, config) {
  return impl.exportConfig(path, config);
}

/**
 * 从 JSON 文件读取配置(仅解析校验,不落盘)。
 * @param {string} path 系统打开对话框返回的绝对路径
 * @returns {Promise<AppConfig>}
 */
export function importConfig(path) {
  return impl.importConfig(path);
}

/** 系统保存对话框;返回所选绝对路径,取消返回 null。 @returns {Promise<string|null>} */
export function pickSavePath() {
  return impl.pickSavePath();
}

/** 系统打开对话框;返回所选绝对路径,取消返回 null。 @returns {Promise<string|null>} */
export function pickOpenPath(opts) {
  return impl.pickOpenPath(opts);
}

/** 系统文件夹选择对话框;返回所选目录绝对路径,取消返回 null。 @returns {Promise<string|null>} */
export function pickFolder() {
  return impl.pickFolder();
}

/**
 * 用资源管理器打开目录。
 * @param {string} dir
 * @returns {Promise<void>}
 */
export function openDirInExplorer(dir) {
  return impl.openDirInExplorer(dir);
}

/**
 * 在新控制台窗口打开项目目录。
 * @param {string} dir
 * @returns {Promise<void>}
 */
export function openTerminal(dir) {
  return impl.openTerminal(dir);
}

/**
 * 在默认浏览器中打开 URL。
 * @param {string} url
 * @returns {Promise<void>}
 */
export function openBrowserUrl(url) {
  return impl.openBrowserUrl(url);
}

/**
 * 枚举系统已安装字体(GDI,含所有 Windows 安装字体)。
 * @returns {Promise<string[]>} 字体族名列表,已排序去重
 */
export function listFonts() {
  return impl.listFonts();
}

/**
 * 订阅日志流(后端已按 50ms / 每流一条批量打包)。
 * @param {(chunk: LogChunk) => void} cb
 * @returns {Promise<() => void>} unlisten
 */
export function onProcLog(cb) {
  return impl.onProcLog(cb);
}

/**
 * 订阅进程退出(含退出码与运行时长)。
 * @param {(exit: ProcExit) => void} cb
 * @returns {Promise<() => void>} unlisten
 */
export function onProcExit(cb) {
  return impl.onProcExit(cb);
}

/**
 * 订阅命令级错误提醒；首次提醒和冷却汇总由后端生成。
 * @param {(alert: ProcErrorAlert) => void} cb
 * @returns {Promise<() => void>} unlisten
 */
export function onProcErrorAlert(cb) {
  return impl.onProcErrorAlert(cb);
}

/** @param {(info: RunningInfo) => void} cb */
export function onProcStarted(cb) {
  return impl.onProcStarted(cb);
}

/** @returns {Promise<McpStatus>} */
export function mcpStatus() {
  return impl.mcpStatus();
}

export function mcpSetEnabled(enabled) {
  return impl.mcpSetEnabled(enabled);
}

export function mcpSetAllowAll(allowAll) {
  return impl.mcpSetAllowAll(allowAll);
}

export function mcpSetGrants(allowAll, commands) {
  return impl.mcpSetGrants(allowAll, commands);
}

export function mcpSetCommandAllowed(projectId, commandId, allowed) {
  return impl.mcpSetCommandAllowed(projectId, commandId, allowed);
}

/** @param {(status: McpStatus) => void} cb */
export function onMcpStatus(cb) {
  return impl.onMcpStatus(cb);
}

export function onScenarioStarted(cb) {
  return impl.onScenarioStarted(cb);
}

export function onScenarioStopped(cb) {
  return impl.onScenarioStopped(cb);
}

/**
 * 订阅配置外部变更(MCP 创建项目/命令后后端广播);收到后应重新拉取 loadConfig。
 * @param {() => void} cb
 * @returns {Promise<() => void>} unlisten
 */
export function onConfigChanged(cb) {
  return impl.onConfigChanged(cb);
}

// ---------------------------------------------------------------- Tauri 实现

const tauriImpl = {
  loadConfig: () => invoke("load_config"),
  saveConfig: (config) => invoke("save_config", { config }),
  startProcess: (req) => invoke("start_process", { req }),
  stopProcess: (runId) => invoke("stop_process", { runId }),
  sendInput: (pid, text) => invoke("send_input", { pid, text }),
  stopAllProcesses: () => invoke("stop_all_processes"),
  listRunning: () => invoke("list_running"),
  getRunningPorts: () => invoke("get_running_ports"),
  inspectPort: (port) => invoke("inspect_port", { port }),
  killPortProcess: (port, pid) => invoke("kill_port_process", { port, pid }),
  exportConfig: (path, config) => invoke("export_config", { path, config }),
  importConfig: (path) => invoke("import_config", { path }),
  pickSavePath: () =>
    dialogSave({
      title: "导出配置",
      defaultPath: "xon-config.json",
      filters: [{ name: "JSON", extensions: ["json"] }],
    }),
  pickOpenPath: (opts = {}) =>
    dialogOpen({
      title: opts.title || "导入配置",
      multiple: false,
      filters: opts.filters || [{ name: "JSON", extensions: ["json"] }],
    }),
  pickFolder: () =>
    dialogOpen({
      title: "选择目录",
      directory: true,
      multiple: false,
    }),
  openTerminal: (dir) => invoke("open_terminal", { dir }),
  openDirInExplorer: (dir) => invoke("open_dir_in_explorer", { dir }),
  openBrowserUrl: async (url) => {
    try {
      await openUrl(url);
    } catch (err) {
      console.warn("openUrl 失败，降级调用 open_browser:", err);
      await invoke("open_browser", { url }).catch(() => window.open(url, "_blank"));
    }
  },
  listFonts: () => invoke("list_fonts"),
  onProcStarted: (cb) => listen("proc:started", (e) => cb(e.payload)),
  onProcLog: (cb) => listen("proc:log", (e) => cb(e.payload)),
  onProcExit: (cb) => listen("proc:exit", (e) => cb(e.payload)),
  onProcErrorAlert: (cb) => listen("proc:error-alert", (e) => cb(e.payload)),
  mcpStatus: () => invoke("mcp_status"),
  mcpSetEnabled: (enabled) => invoke("mcp_set_enabled", { enabled }),
  mcpSetAllowAll: (allowAll) => invoke("mcp_set_allow_all", { allowAll }),
  mcpSetGrants: (allowAll, commands) => invoke("mcp_set_grants", { allowAll, commands }),
  mcpSetCommandAllowed: (projectId, commandId, allowed) =>
    invoke("mcp_set_command_allowed", { projectId, commandId, allowed }),
  onMcpStatus: (cb) => listen("mcp:status", (e) => cb(e.payload)),
  onConfigChanged: (cb) => listen("config:changed", () => cb()),
  onScenarioStarted: (cb) => listen("scenario:started", (e) => cb(e.payload)),
  onScenarioStopped: (cb) => listen("scenario:stopped", (e) => cb(e.payload)),
};

// ---------------------------------------------------------------- 浏览器 mock

function createMockImpl() {
  const startedSubs = new Set();
  const logSubs = new Set();
  const exitSubs = new Set();
  const mcpStatusSubs = new Set();
  const configChangedSubs = new Set();
  const scenarioStartedSubs = new Set();
  const scenarioStoppedSubs = new Set();
  const running = new Map(); // runId -> { info, timer }
  let nextPid = 48120;
  let nextRunId = 1;
  let mcpEnabled = false;
  let mcpAllowAll = false;
  const authorized = new Map();

  /** @type {AppConfig} */
  let config = {
    version: 1,
    groups: [],
    projects: [
      {
        id: "p-demo",
        name: "演示服务",
        dir: "C:\\path\\to\\project",
        collapsed: false,
        commands: [
          { id: "c-ping", name: "ping 测试", cmd: "ping 127.0.0.1 -n 30", cwd: "", env: {}, kind: "service" },
          { id: "c-dir", name: "目录内容", cmd: "dir /b", cwd: "", env: {}, kind: "task" },
        ],
      },
      {
        id: "p-sub",
        name: "前端应用",
        dir: "C:\\path\\to\\project",
        collapsed: false,
        commands: [
          { id: "c-dev", name: "启动", cmd: "npm run dev --port 3000", cwd: "", env: {}, kind: "service" },
          { id: "c-build", name: "打包构建", cmd: "npm run build", cwd: "", env: {}, kind: "task" },
        ],
      },
    ],
    scenarios: [
      {
        id: "s-demo",
        name: "日常启动",
        items: [{ projectId: "p-demo", commandId: "c-ping" }],
      },
    ],
    settings: {
      theme: "dark",
      accent: "#88C0D0",
      uiFont: "",
      logFont: "",
      logFontSize: 12,
      closeAction: "minimize",
    },
  };

  function subscribe(subs, cb) {
    subs.add(cb);
    return () => subs.delete(cb);
  }

  function findCommand(projectId, commandId) {
    const project = (config.projects ?? []).find((p) => p.id === projectId);
    const command = project?.commands?.find((c) => c.id === commandId);
    return command ? { project, command } : null;
  }

  function commandVersion(projectId, commandId) {
    const found = findCommand(projectId, commandId);
    if (!found) return null;
    const { project, command } = found;
    const { cmd, stopCmd = "", shell, cwd, kind = "", pipeline } = command;
    if (kind === "pipeline" || pipeline) {
      return JSON.stringify([project.dir || "", project.sshHost || "", project.gitTunnel || "",
        project.remoteSaveDir || "", project.remotePublicUrl || "", command.env ?? {}, pipeline ?? null]);
    }
    if (!["", "service", "task"].includes(kind) || !cmd?.trim()) return null;
    const env = { ...(project.env ?? {}), ...(command.env ?? {}) };
    if (project.saveDir && !("XON_SAVE_DIR" in env)) env.XON_SAVE_DIR = project.saveDir;
    const entries = Object.entries(env).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
    if (new Set(entries.map(([key]) => key.toUpperCase())).size !== entries.length) return null;
    return JSON.stringify([cmd, stopCmd, shell?.toLowerCase() === "powershell" ? "powershell" : "cmd",
      cwd || project.dir || "", entries, !!project.loadDotEnv]);
  }

  function mcpStatus() {
    const authList = mcpAllowAll
      ? (config.projects ?? []).flatMap((p) =>
          (p.commands ?? [])
            .filter((c) => commandVersion(p.id, c.id) != null)
            .map((c) => ({ projectId: p.id, commandId: c.id })),
        )
      : [...authorized.values()].map(({ projectId, commandId }) => ({ projectId, commandId }));
    return {
      enabled: mcpEnabled,
      listening: mcpEnabled,
      allowAll: mcpAllowAll,
      authorized: authList,
    };
  }

  function emitMcpStatus() {
    const status = mcpStatus();
    mcpStatusSubs.forEach((cb) => cb(status));
    return status;
  }

  function simulate(req, { pid, runId }) {
    let n = 0;
    const total = 12 + Math.floor(Math.random() * 8);
    const timer = setInterval(() => {
      if (!running.has(runId)) return;
      n += 1;
      if (n % 3 === 0) {
        logSubs.forEach((cb) => cb({ pid, runId, stream: "err", ts: Date.now(), lines: [`[stderr] mock 警告行 ${n}/${total}`] }));
      }
      const chunk = {
        pid,
        runId,
        stream: "out",
        ts: Date.now(),
        lines: [`${new Date().toLocaleTimeString("zh-CN", { hour12: false })}  [mock] ${req.cmd} 输出行 ${n}/${total}`],
      };
      logSubs.forEach((cb) => cb(chunk));
      if (n >= total) {
        clearInterval(timer);
        running.delete(runId);
        exitSubs.forEach((cb) => cb({ pid, runId, code: 0, durationMs: n * 300 }));
      }
    }, 300);
    return timer;
  }

  return {
    async loadConfig() {
      return JSON.parse(JSON.stringify(config));
    },
    async saveConfig(next) {
      config = JSON.parse(JSON.stringify(next));
      let revoked = false;
      for (const [key, { projectId, commandId, version }] of authorized) {
        if (commandVersion(projectId, commandId) !== version) {
          authorized.delete(key);
          revoked = true;
        }
      }
      if (revoked) emitMcpStatus();
    },
    async startProcess(req) {
      const { projectId, commandId, commandName } = req;
      if ([...running.values()].some(({ info }) => info.projectId === projectId && info.commandId === commandId)) {
        throw new Error("该命令已在运行");
      }
      const pid = nextPid++;
      const runId = `mock-${nextRunId++}`;
      const startedAtMs = Date.now();
      const info = { pid, runId, projectId, commandId, commandName, startedAtMs };
      running.set(runId, { info, timer: simulate(req, info) });
      startedSubs.forEach((cb) => cb(info));
      return { pid, runId, startedAtMs };
    },
    async stopProcess(runId) {
      const entry = running.get(runId);
      if (!entry) return false;
      clearInterval(entry.timer);
      running.delete(runId);
      const { pid, startedAtMs } = entry.info;
      exitSubs.forEach((cb) => cb({ pid, runId, code: 1, durationMs: Date.now() - startedAtMs }));
      return true;
    },
    async sendInput(pid, text) {
      console.log(`[mock] sendInput to pid ${pid}:`, text);
    },
    async stopAllProcesses() {
      for (const runId of [...running.keys()]) await this.stopProcess(runId);
    },
    async listRunning() {
      return [...running.values()].map(({ info }) => info);
    },
    async getRunningPorts() {
      const out = {};
      for (const [runId, { info }] of running.entries()) {
        const found = findCommand(info.projectId, info.commandId);
        const m = found?.command?.cmd?.match(/(?:--port[=\s]|:|-p\s+|PORT=|port=)(\d{2,5})/i);
        if (m) out[runId] = [Number(m[1])];
      }
      return out;
    },
    async inspectPort(port) {
      const target = Number(port);
      if (!target || target < 1 || target > 65535) throw new Error("端口号必须为 1~65535");
      for (const [runId, { info }] of running.entries()) {
        const found = findCommand(info.projectId, info.commandId);
        const m = found?.command?.cmd?.match(/(?:--port[=\s]|:|-p\s+|PORT=|port=)(\d{2,5})/i);
        if (m && Number(m[1]) === target) {
          return [{
            pid: info.pid,
            processName: "node.exe",
            port: target,
            managedByXon: true,
            runId,
            commandName: info.commandName,
          }];
        }
      }
      return [];
    },
    async killPortProcess() {},
    async mcpStatus() {
      return mcpStatus();
    },
    async mcpSetEnabled(enabled) {
      mcpEnabled = enabled;
      return emitMcpStatus();
    },
    async mcpSetAllowAll(allowAll) {
      mcpAllowAll = allowAll;
      authorized.clear();
      return emitMcpStatus();
    },
    async mcpSetGrants(allowAll, commands) {
      mcpAllowAll = allowAll;
      authorized.clear();
      if (!allowAll) {
        for (const { projectId, commandId } of commands ?? []) {
          const version = commandVersion(projectId, commandId);
          if (version == null) throw new Error("存在无法授权的无效命令");
          authorized.set(JSON.stringify([projectId, commandId]), { projectId, commandId, version });
        }
      }
      return emitMcpStatus();
    },
    async mcpSetCommandAllowed(projectId, commandId, allowed) {
      const key = JSON.stringify([projectId, commandId]);
      if (mcpAllowAll) {
        if (!allowed) {
          mcpAllowAll = false;
          authorized.clear();
          for (const p of config.projects ?? []) {
            for (const c of p.commands ?? []) {
              if (p.id === projectId && c.id === commandId) continue;
              const version = commandVersion(p.id, c.id);
              if (version != null) {
                authorized.set(JSON.stringify([p.id, c.id]), { projectId: p.id, commandId: c.id, version });
              }
            }
          }
        }
      } else if (allowed) {
        const version = commandVersion(projectId, commandId);
        if (version == null) throw new Error("仅可授权已保存的有效命令");
        authorized.set(key, { projectId, commandId, version });
      } else {
        authorized.delete(key);
      }
      return emitMcpStatus();
    },
    async exportConfig(path, cfg) {
      window.alert(`[mock] 已导出到 ${path}(${cfg.groups.length} 个分组)`);
    },
    async importConfig(path) {
      const raw = window.prompt(`[mock] 读取导入文件:\n${path}\n(浏览器预览直接沿用当前配置)`);
      if (raw == null) throw new Error("导入已取消");
      return JSON.parse(JSON.stringify(config));
    },
    async pickSavePath() {
      return window.prompt("[mock] 保存路径", "C:\\path\\to\\xon-config.json");
    },
    async pickOpenPath(opts = {}) {
      return window.prompt(`[mock] ${opts.title || "打开路径"}`, "C:\\path\\to\\xon-config.json");
    },
    async pickFolder() {
      return window.prompt("[mock] 选择目录", "C:\\path\\to\\project");
    },
    async openTerminal(dir) {
      window.alert(`[mock] 在终端打开:${dir}`);
    },
    async listFonts() {
      return ["IBM Plex Sans", "Segoe UI", "Segoe UI Variable Text", "Microsoft YaHei", "JetBrains Mono", "Cascadia Mono", "Consolas", "SimSun", "Microsoft JhengHei"];
    },
    async openDirInExplorer(dir) {
      window.alert(`[mock] 在资源管理器打开:${dir}`);
    },
    async openBrowserUrl(url) {
      window.open(url, "_blank");
    },
    async onProcStarted(cb) {
      return subscribe(startedSubs, cb);
    },
    async onProcLog(cb) {
      return subscribe(logSubs, cb);
    },
    async onProcExit(cb) {
      return subscribe(exitSubs, cb);
    },
    async onMcpStatus(cb) {
      return subscribe(mcpStatusSubs, cb);
    },
    async onConfigChanged(cb) {
      // 浏览器预览中配置由本地 mock 持有,不会出现外部变更。
      return subscribe(configChangedSubs, cb);
    },
    async onScenarioStarted(cb) {
      return subscribe(scenarioStartedSubs, cb);
    },
    async onScenarioStopped(cb) {
      return subscribe(scenarioStoppedSubs, cb);
    },
    async onProcErrorAlert(cb) {
      // 浏览器预览可显式派发同名 CustomEvent 验证提醒；随机模拟日志不会触发它。
      const target = globalThis.window;
      const handler = (e) => cb(e.detail);
      target?.addEventListener("proc:error-alert", handler);
      return () => target?.removeEventListener("proc:error-alert", handler);
    },
  };
}

const impl = isTauri ? tauriImpl : createMockImpl();
