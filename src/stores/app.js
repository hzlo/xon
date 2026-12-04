// 前端状态层:配置树、运行中进程、日志缓冲(按 runId 区分每次运行,浅响应 + 批量冲刷)。
// 日志行是不可变的追加型记录,按 MASTER.md 的 Vue 注意事项用 shallowReactive 承载,
// 后端 50ms 批量事件到达后先入普通队列,统一在 50ms 定时器里合并进响应式数组。

import { computed, reactive, ref, shallowReactive } from "vue";
import * as api from "../api.js";
import {
  buildPipelineStartPayload,
  formatPipelineSummary,
} from "../utils/pipeline.js";

const MAX_LOG_LINES = 5000;
const LOG_FLUSH_MS = 50;
const PERSIST_DEBOUNCE_MS = 300;

let lineIdSeq = 0;

/** @type {import("api.js").AppSettings} */
export const DEFAULT_SETTINGS = Object.freeze({
  theme: "dark",
  accent: "#88C0D0",
  uiFont: "",
  logFont: "",
  logFontSize: 12,
  uiFontSize: 13,
  closeAction: "minimize",
});

/* ---------------------------------------------------------------- 设置与主题派生 */

function hexToRgb(hex) {
  const m = /^#?([0-9a-f]{6})$/i.exec((hex || "").trim());
  if (!m) return null;
  const n = parseInt(m[1], 16);
  return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 };
}

function clampByte(v) {
  return Math.max(0, Math.min(255, Math.round(v)));
}

/** amt > 0 向白靠拢,amt < 0 向黑靠拢(比例) */
function shadeRgb({ r, g, b }, amt) {
  const target = amt >= 0 ? 255 : 0;
  const p = Math.abs(amt);
  return {
    r: clampByte(r + (target - r) * p),
    g: clampByte(g + (target - g) * p),
    b: clampByte(b + (target - b) * p),
  };
}

function rgbCss({ r, g, b }) {
  return `rgb(${r}, ${g}, ${b})`;
}

function rgbaCss({ r, g, b }, a) {
  return `rgba(${r}, ${g}, ${b}, ${a})`;
}

/** 把强调色与主题落到 CSS 变量:按钮、徽章、光晕、日志字号全部随之派生 */
export function applySettings(settings) {
  const s = { ...DEFAULT_SETTINGS, ...settings };
  if (typeof s.accent === "string" && s.accent.toLowerCase().replace("#", "") === ["22", "c5", "5e"].join("")) {
    s.accent = DEFAULT_SETTINGS.accent;
  }
  const root = document.documentElement;
  root.dataset.theme = "dark";

  if (s.accent?.toUpperCase() === "#88C0D0") {
    root.style.removeProperty("--color-accent");
    root.style.removeProperty("--color-on-accent");
    root.style.removeProperty("--color-accent-hover");
    root.style.removeProperty("--color-accent-active");
    root.style.removeProperty("--color-accent-text");
    root.style.removeProperty("--color-accent-text-hover");
    root.style.removeProperty("--color-accent-soft-bg");
    root.style.removeProperty("--color-accent-soft-border");
    root.style.removeProperty("--color-accent-glow");
    root.style.removeProperty("--color-accent-glow-soft");
    root.style.removeProperty("--color-ring");
  } else {
    const base = hexToRgb(s.accent) ?? hexToRgb(DEFAULT_SETTINGS.accent);
    // 深色模式下提亮保证对比度, 按压/hover 提亮而非变暗 (符合 MASTER.md)
    const textColor = shadeRgb(base, 0.32);
    const hoverColor = shadeRgb(base, 0.15);
    const activeColor = shadeRgb(base, 0.25);
    root.style.setProperty("--color-accent", rgbCss(base));
    root.style.setProperty("--color-accent-hover", rgbCss(hoverColor));
    root.style.setProperty("--color-accent-active", rgbCss(activeColor));
    root.style.setProperty("--color-accent-text", rgbCss(textColor));
    root.style.setProperty("--color-accent-text-hover", rgbCss(shadeRgb(textColor, 0.15)));
    root.style.setProperty("--color-accent-soft-bg", rgbaCss(base, 0.12));
    root.style.setProperty("--color-accent-soft-border", rgbaCss(base, 0.35));
    root.style.setProperty("--color-accent-glow", rgbaCss(base, 0.45));
    root.style.setProperty("--color-accent-glow-soft", rgbaCss(base, 0.22));
    root.style.setProperty("--color-ring", rgbCss(base));
  }

  const uiFont = s.uiFont ?? "";
  root.style.setProperty(
    "--font-ui",
    uiFont
      ? `'${uiFont}', "IBM Plex Sans", "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif`
      : `"IBM Plex Sans", "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif`,
  );
  const logFont = s.logFont ?? "";
  root.style.setProperty(
    "--font-mono",
    logFont
      ? `'${logFont}', "JetBrains Mono", "Cascadia Mono", Consolas, monospace`
      : `"JetBrains Mono", "Cascadia Mono", Consolas, monospace`,
  );
  // 界面字号 = 全站 rem 基准(html font-size),所有界面文字随之缩放
  root.style.setProperty("--ui-font-size", `${Math.max(11, Math.min(18, Number(s.uiFontSize) || 13))}px`);
  root.style.setProperty("--log-font-size", `${Math.max(10, Math.min(18, Number(s.logFontSize) || 12))}px`);
}

export const store = {
  loaded: ref(false),
  /** 配置读取失败原因;非空时禁止自动保存,避免用默认空配置覆盖原文件 */
  loadError: ref(null),
  /** @type {import("vue").Reactive<import("api.js").AppConfig>} */
  config: reactive({ version: 1, groups: [], projects: [], scenarios: [], settings: { ...DEFAULT_SETTINGS } }),
  /** runId → RunningInfo + 命令 key */
  running: reactive(new Map()),
  /** runId → 作业树真实监听的 TCP 端口数组 */
  portsByRun: reactive(new Map()),
  /** 通过方案启动的方案 ID 集合(用于控制标题栏方案停止按钮) */
  launchedScenarioIds: ref(new Set()),
  /** 运行方案列表(引用 config.scenarios,单独暴露便于模板使用) */
  scenarios: computed(() => store.config.scenarios ?? []),
  /** runId → 浅响应日志行数组 [{ id, stream, ts, text }] */
  logs: shallowReactive(new Map()),
  /** "projectId/commandId" → 最近一次会话的元数据（含退出后的 PID 展示） */
  lastRunByCommand: shallowReactive(new Map()),
  /** "projectId/commandId" → 最近一次会话的退出记录 */
  lastExitByCommand: reactive(new Map()),
  selectedKey: ref(null),
  explicitRunId: ref(null),
  /** MCP 授权状态独立于可导入、导出的项目配置 */
  mcp: ref({ enabled: false, listening: false, allowAll: false, authorized: [] }),
  mcpReady: ref(false),
  mcpBusy: ref(false),
  mcpStatusError: ref(""),
  /** 1s 心跳,用于运行时长显示 */
  now: ref(Date.now()),

  runningCount: computed(() => store.running.size),
  selectedRun: computed(() => {
    const key = store.selectedKey.value;
    if (!key) return null;
    const explicit = store.running.get(store.explicitRunId.value);
    if (explicit?.key === key) return explicit;
    return runningOf(key) ?? store.lastRunByCommand.get(key) ?? null;
  }),
  selectedLines: computed(() => store.logs.get(store.selectedRun.value?.runId) ?? null),
};

setInterval(() => {
  store.now.value = Date.now();
}, 1000);

export function commandKey(projectId, commandId) {
  return `${projectId}/${commandId}`;
}

/** 按 key 在配置列表中定位 { project, command }; 找不到返回 null */
export function locateCommand(key) {
  if (!key) return null;
  for (const project of store.config.projects ?? []) {
    for (const command of project.commands ?? []) {
      if (command.id && commandKey(project.id, command.id) === key) {
        return { group: null, project, command };
      }
    }
  }
  return null;
}

export function runningOf(key) {
  let latest = null;
  const preferredId = store.lastRunByCommand.get(key)?.runId;
  for (const p of store.running.values()) {
    if (p.key !== key) continue;
    if (!latest || p.startedAtMs > latest.startedAtMs ||
        (p.startedAtMs === latest.startedAtMs && p.runId === preferredId)) latest = p;
  }
  return latest;
}

export function portsOfKey(key) {
  const runId = runningOf(key)?.runId;
  if (!runId) return [];
  return store.portsByRun.get(runId) ?? [];
}

let portsPollTimer = null;
let portsProbeTimer = null;

export async function refreshRunningPorts() {
  if (store.running.size === 0) {
    store.portsByRun.clear();
    return;
  }
  try {
    const map = await api.getRunningPorts();
    for (const key of [...store.portsByRun.keys()]) {
      if (!(key in map)) store.portsByRun.delete(key);
    }
    for (const [runId, ports] of Object.entries(map)) {
      if (Array.isArray(ports) && ports.length > 0) {
        store.portsByRun.set(runId, ports);
      } else {
        store.portsByRun.delete(runId);
      }
    }
  } catch {
    // 轮询失败时保持上次状态，不打扰用户
  }
}

function syncPortsPolling() {
  if (store.running.size > 0) {
    if (portsPollTimer == null) {
      portsPollTimer = setInterval(refreshRunningPorts, 2500);
    }
  } else {
    if (portsPollTimer != null) {
      clearInterval(portsPollTimer);
      portsPollTimer = null;
    }
    if (portsProbeTimer != null) {
      clearTimeout(portsProbeTimer);
      portsProbeTimer = null;
    }
    store.portsByRun.clear();
  }
}

export function selectCommand(key, explicitRunId = null) {
  store.explicitRunId.value = explicitRunId;
  store.selectedKey.value = key;
}

export function selectRun(runId) {
  const entry = store.running.get(runId);
  if (!entry) return;
  store.selectedKey.value = entry.key;
  store.explicitRunId.value = runId;
}

// ---------------------------------------------------------------- 日志缓冲

function logBufferFor(runId) {
  let buf = store.logs.get(runId);
  if (!buf) {
    buf = shallowReactive([]);
    store.logs.set(runId, buf);
  }
  return buf;
}

const pendingByRun = new Map();
const MAX_PENDING_LINES = MAX_LOG_LINES * 2;
const MAX_UNREGISTERED_LOGS = 128;
let flushTimer = null;

function queueLog(chunk) {
  const { runId } = chunk;
  if (!runId || (terminalRuns.has(runId) && !terminalRuns.get(runId)?.exit && !store.logs.has(runId))) return;
  let pending = pendingByRun.get(runId);
  if (!pending) {
    pending = [];
    pendingByRun.set(runId, pending);
    if (!store.logs.has(runId) && pendingByRun.size > MAX_UNREGISTERED_LOGS) {
      for (const id of pendingByRun.keys()) {
        if (id !== runId && !store.logs.has(id)) {
          pendingByRun.delete(id);
          break;
        }
      }
    }
  }
  const lines = chunk.lines ?? [];
  for (let i = 0; i < lines.length; i++) {
    pending.push({
      id: ++lineIdSeq,
      stream: chunk.stream,
      ts: chunk.ts,
      text: lines[i],
      replace: i === 0 && chunk.replaceFirst === true,
    });
  }
  if (pending.length > MAX_PENDING_LINES) pending.splice(0, pending.length - MAX_PENDING_LINES);
  if (flushTimer == null) flushTimer = setTimeout(flushLogs, LOG_FLUSH_MS);
}

function flushRunLogs(runId) {
  const buf = store.logs.get(runId);
  const pending = pendingByRun.get(runId);
  // 日志可能早于启动事件或快照，先保留，直到拿到运行会话元数据。
  if (!buf || !pending) return;
  pendingByRun.delete(runId);
  const from = Math.max(0, pending.length - MAX_LOG_LINES);
  let startAppend = from;
  for (let i = from; i < pending.length; i++) {
    const item = pending[i];
    if (item.replace) {
      let replaced = false;
      for (let j = buf.length - 1; j >= 0; j--) {
        if (buf[j].stream === "sys") break;
        if (buf[j].stream === item.stream) {
          buf[j] = { id: item.id, stream: item.stream, ts: item.ts, text: item.text };
          replaced = true;
          break;
        }
      }
      if (!replaced) {
        buf.push({ id: item.id, stream: item.stream, ts: item.ts, text: item.text });
      }
      startAppend = i + 1;
    } else {
      break;
    }
  }
  const restCount = pending.length - startAppend;
  if (restCount <= 0) return;
  const overflow = buf.length + restCount - MAX_LOG_LINES;
  if (overflow > 0) buf.splice(0, overflow);
  // 分段追加，以免超长数组触发实参数量上限；同时处理队列后半段可能出现的原地替换。
  let hasInlineReplace = false;
  for (let i = startAppend; i < pending.length; i++) {
    if (pending[i].replace) {
      hasInlineReplace = true;
      break;
    }
  }
  if (!hasInlineReplace) {
    const clean = pending.slice(startAppend).map(({ id, stream, ts, text }) => ({ id, stream, ts, text }));
    for (let i = 0; i < clean.length; i += 1024) {
      buf.push(...clean.slice(i, i + 1024));
    }
    return;
  }
  for (let i = startAppend; i < pending.length; i++) {
    const item = pending[i];
    let replaced = false;
    if (item.replace) {
      for (let j = buf.length - 1; j >= 0; j--) {
        if (buf[j].stream === "sys") break;
        if (buf[j].stream === item.stream) {
          buf[j] = { id: item.id, stream: item.stream, ts: item.ts, text: item.text };
          replaced = true;
          break;
        }
      }
    }
    if (!replaced) {
      if (buf.length >= MAX_LOG_LINES) buf.shift();
      buf.push({ id: item.id, stream: item.stream, ts: item.ts, text: item.text });
    }
  }
}

function flushLogs() {
  flushTimer = null;
  for (const runId of pendingByRun.keys()) flushRunLogs(runId);
}

function appendSysLine(runId, text, ts = Date.now()) {
  const buf = logBufferFor(runId);
  if (buf.length >= MAX_LOG_LINES) buf.shift();
  buf.push({ id: ++lineIdSeq, stream: "sys", ts, text });
}

export function clearLog(runId) {
  if (runId == null) return;
  pendingByRun.delete(runId);
  store.logs.get(runId)?.splice(0);
}

// ---------------------------------------------------------------- 初始化与事件

let configReady = false;

/** 旧版分组树 → 两级扁平项目;导入旧配置时也走同一套迁移,避免项目不可见 */
function flattenLegacyGroups(config) {
  const list = [...(config.projects ?? [])];
  if (!config.groups || config.groups.length === 0) {
    return { projects: list, migrated: false };
  }
  const extract = (groups) => {
    for (const g of groups) {
      for (const p of g.projects ?? []) {
        const newName = (!p.name || p.name === g.name) ? g.name : `${g.name} - ${p.name}`;
        list.push({ ...p, name: newName });
      }
      extract(g.groups ?? []);
    }
  };
  extract(config.groups);
  return { projects: list, migrated: true };
}

export async function initStore() {
  // 优先注册退出、日志监听，覆盖启动事件注册窗口内的快退和早期输出。
  const subscribe = (subscription) => subscription.catch((err) => notify(`订阅运行事件失败：${err?.message || err}`));
  await Promise.all([subscribe(api.onProcExit(recordExit)), subscribe(api.onProcLog(queueLog))]);
  await Promise.all([
    subscribe(api.onProcStarted((info) => registerRun(info))),
    subscribe(api.onConfigChanged(() => {
      reloadConfig().catch((err) => notify(`同步 MCP 配置变更失败：${err?.message || err}`));
    })),
    subscribe(api.onScenarioStarted(({ scenarioId }) => {
      if (!scenarioId || store.launchedScenarioIds.value.has(scenarioId)) return;
      const next = new Set(store.launchedScenarioIds.value);
      next.add(scenarioId);
      store.launchedScenarioIds.value = next;
    })),
    subscribe(api.onScenarioStopped(({ scenarioId }) => {
      if (!scenarioId || !store.launchedScenarioIds.value.has(scenarioId)) return;
      const next = new Set(store.launchedScenarioIds.value);
      next.delete(scenarioId);
      store.launchedScenarioIds.value = next;
    })),
    subscribe(api.onProcErrorAlert(({ commandName, count, summary }) => {
      const detail = count > 1 ? `有 ${count} 个不同错误` : "发生错误";
      notify(`命令「${commandName}」${detail}：${summary}`);
    })),
  ]);
  void initMcp();
  const runningSnapshot = api.listRunning().then((list) => {
    for (const info of list) registerRun(info, true);
  }).catch((err) => notify(`读取运行列表失败：${err?.message || err}`));

  let config = null;
  try {
    config = await api.loadConfig();
  } catch (err) {
    const message = String(err?.message || err || "未知错误");
    store.loadError.value = message;
    console.error("配置加载失败，已禁止自动保存:", err);
    notify(`配置加载失败，已禁止自动保存: ${message}`);
  }
  if (config) {
    store.loadError.value = null;
    store.config.version = config.version ?? 1;
    store.config.groups = [];

    // 自动平滑升级为两级架构: 展开历史 groups 合并进 projects
    const { projects, migrated } = flattenLegacyGroups(config);
    store.config.projects = projects;
    store.config.scenarios = config.scenarios ?? [];
    store.config.settings = { ...DEFAULT_SETTINGS, ...(config.settings ?? {}) };
    if (typeof store.config.settings.accent === "string" && store.config.settings.accent.toLowerCase().replace("#", "") === ["22", "c5", "5e"].join("")) {
      store.config.settings.accent = DEFAULT_SETTINGS.accent;
    }
    applySettings(store.config.settings);
    configReady = true;
    if (migrated) persist();
  } else {
    // 加载失败:保留默认空配置并禁止写盘,但日志/运行状态事件照常订阅,
    // 用户仍可查看正在运行的进程,或通过导入配置恢复
    applySettings(store.config.settings);
  }

  await runningSnapshot;
  store.loaded.value = true;
  if (config) selectFirstCommand();
}

/**
 * 配置被外部(MCP 创建项目/命令)修改后的热重载:以磁盘为准整体替换,
 * 300ms 防抖窗口内未落盘的本地编辑会被磁盘版本覆盖。
 */
async function reloadConfig() {
  return enqueueConfigOp(async () => {
    let config = null;
    try {
      config = await api.loadConfig();
    } catch (err) {
      const message = String(err?.message || err || "未知错误");
      notify(`配置重载失败: ${message}`);
      return;
    }
    clearTimeout(persistTimer);
    persistTimer = null;
    savedRevision = configRevision;
    const { projects, migrated } = flattenLegacyGroups(config);
    store.config.version = config.version ?? 1;
    store.config.groups = [];
    store.config.projects = projects;
    store.config.scenarios = config.scenarios ?? [];
    store.config.settings = { ...DEFAULT_SETTINGS, ...(config.settings ?? {}) };
    applySettings(store.config.settings);
    store.loadError.value = null;
    configReady = true;
    if (store.selectedKey.value && !locateCommand(store.selectedKey.value)) {
      selectCommand(null);
      selectFirstCommand();
    }
    if (migrated) persist();
  });
}

// ---------------------------------------------------------------- 持久化

let persistTimer = null;
let configRevision = 0;
let savedRevision = 0;
let configOps = Promise.resolve();

function enqueueConfigOp(task) {
  const result = configOps.then(task);
  configOps = result.catch(() => {});
  return result;
}

async function savePendingConfig() {
  if (!configReady || store.loadError.value) throw new Error("配置未成功加载，无法保存");
  const revision = configRevision;
  if (savedRevision === revision) return;
  const plain = JSON.parse(JSON.stringify({
    version: store.config.version,
    groups: store.config.groups,
    projects: store.config.projects ?? [],
    scenarios: store.config.scenarios ?? [],
    settings: store.config.settings,
  }));
  await api.saveConfig(plain);
  savedRevision = revision;
}

export function persist() {
  // 配置未成功加载(或解析失败)时禁止落盘,否则会用默认空配置覆盖原文件。
  if (!configReady || store.loadError.value) return;
  configRevision += 1;
  clearTimeout(persistTimer);
  persistTimer = setTimeout(() => {
    enqueueConfigOp(savePendingConfig).catch((err) => notify(`保存配置失败：${err?.message || err}`));
  }, PERSIST_DEBOUNCE_MS);
}

// ---------------------------------------------------------------- MCP 授权

let mcpSubscribed = false;
let mcpEventVersion = 0;

function applyMcpStatus(status) {
  store.mcp.value = status;
  store.mcpReady.value = true;
  store.mcpStatusError.value = "";
}

async function fetchMcpStatus() {
  const version = mcpEventVersion;
  const status = await api.mcpStatus();
  if (version === mcpEventVersion) applyMcpStatus(status);
}

export async function initMcp() {
  if (store.mcpBusy.value) return;
  store.mcpBusy.value = true;
  try {
    if (!mcpSubscribed) {
      await api.onMcpStatus((status) => {
        mcpEventVersion += 1;
        applyMcpStatus(status);
      });
      mcpSubscribed = true;
    }
    await fetchMcpStatus();
  } catch (err) {
    store.mcpStatusError.value = String(err?.message || err);
  } finally {
    store.mcpBusy.value = false;
  }
}

async function updateMcpStatus(change) {
  if (!store.mcpReady.value || store.mcpBusy.value) throw new Error("MCP 状态未就绪，请重试");
  store.mcpBusy.value = true;
  try {
    await change();
  } finally {
    store.mcpBusy.value = false;
  }
}

async function applyMcpChange(request) {
  const version = mcpEventVersion;
  const status = await request();
  if (version === mcpEventVersion) applyMcpStatus(status);
  else await fetchMcpStatus(); // 广播可能比调用结果更新，用新查询对齐而不是覆盖它。
}

export function setMcpEnabled(enabled) {
  return updateMcpStatus(() => applyMcpChange(() => api.mcpSetEnabled(enabled)));
}

export function setMcpAllowAll(allowAll) {
  return updateMcpStatus(() => applyMcpChange(() => api.mcpSetAllowAll(allowAll)));
}

export function mcpCommandVersion(projectId, commandId) {
  const loc = locateById(projectId, commandId);
  if (!loc) return null;
  if (loc.command.kind === "pipeline" || loc.command.pipeline) {
    return JSON.stringify([
      loc.project.dir,
      loc.project.sshHost,
      loc.project.gitTunnel,
      loc.project.remoteSaveDir,
      loc.project.remotePublicUrl,
      loc.command.env ?? {},
      loc.command.pipeline ?? null,
    ]);
  }
  if (![undefined, "", "service", "task"].includes(loc.command.kind) || !loc.command.cmd?.trim()) {
    return null;
  }
  // 只取影响执行与授权指纹的字段;改名、错误提醒等编辑不应锁住 MCP 授权。
  return JSON.stringify([
    loc.project.dir,
    loc.project.saveDir,
    loc.project.env ?? {},
    !!loc.project.loadDotEnv,
    loc.command.cmd,
    loc.command.stopCmd,
    loc.command.shell,
    loc.command.cwd,
    loc.command.env ?? {},
  ]);
}

export function setMcpCommandAllowed(projectId, commandId, allowed, version) {
  // 保存与授权共用队列;授权只作用于与指纹相关的已落盘执行配置。
  return updateMcpStatus(() => enqueueConfigOp(async () => {
    const assertCurrent = () => {
      if (!version || mcpCommandVersion(projectId, commandId) !== version) {
        throw new Error("命令执行配置已修改，请保存后重新打开编辑器");
      }
    };
    assertCurrent();
    await savePendingConfig();
    assertCurrent();
    await applyMcpChange(() => api.mcpSetCommandAllowed(projectId, commandId, allowed));
  }));
}

/** 授权管理弹窗批量保存:支持全局全部允许与按命令白名单一次原子更新 */
export function applyMcpGrantChanges(desired, allowAll = false) {
  const currentAllowAll = !!store.mcp.value.allowAll;
  const current = store.mcp.value.authorized ?? [];
  const wantKeys = new Set(desired.map(({ projectId, commandId }) => commandKey(projectId, commandId)));
  const currentKeys = new Set(current.map(({ projectId, commandId }) => commandKey(projectId, commandId)));
  const sameGrants =
    wantKeys.size === currentKeys.size && [...wantKeys].every((k) => currentKeys.has(k));
  if (allowAll === currentAllowAll && (allowAll || sameGrants)) {
    return Promise.resolve();
  }
  return updateMcpStatus(() => enqueueConfigOp(async () => {
    await savePendingConfig();
    return applyMcpChange(() => api.mcpSetGrants(allowAll, allowAll ? [] : desired));
  }));
}

// ---------------------------------------------------------------- CRUD

export function addGroup(parentId, name) {
  const group = { id: genId("g"), name, collapsed: false, groups: [], projects: [] };
  if (parentId) {
    const pos = findGroupById(parentId);
    if (!pos) return addGroup(null, name);
    (pos.group.groups ??= []).push(group);
  } else {
    store.config.groups.push(group);
  }
  persist();
  return group;
}

export function updateGroup(group, name) {
  group.name = name;
  persist();
}

/** 删除分组:直属子分组与项目上移到父级(与旧版 XProj 一致,不删任何内容) */
export function removeGroup(group) {
  const pos = findGroupById(group.id);
  if (!pos) return;
  pos.list.splice(pos.index, 1, ...(group.groups ?? []), ...(group.projects ?? []));
  persist();
}

export function addProject(spec) {
  const form = spec && typeof spec === "object" ? spec : {};
  const project = {
    id: genId("p"),
    name: form.name || "新项目",
    dir: form.dir || "",
    saveDir: form.saveDir || "",
    sshHost: form.sshHost || "",
    gitTunnel: form.gitTunnel || "",
    remoteSaveDir: form.remoteSaveDir || "",
    remotePublicUrl: form.remotePublicUrl || "",
    env: form.env ?? {},
    loadDotEnv: form.loadDotEnv === true,
    collapsed: false,
    commands: [],
  };
  (store.config.projects ??= []).push(project);
  persist();
  return project;
}

export function updateProject(project, { name, dir, saveDir, sshHost, gitTunnel, remoteSaveDir, remotePublicUrl, env, loadDotEnv }) {
  project.name = name;
  project.dir = dir;
  if (saveDir !== undefined) project.saveDir = saveDir;
  if (sshHost !== undefined) project.sshHost = sshHost;
  if (gitTunnel !== undefined) project.gitTunnel = gitTunnel;
  if (remoteSaveDir !== undefined) project.remoteSaveDir = remoteSaveDir;
  if (remotePublicUrl !== undefined) project.remotePublicUrl = remotePublicUrl;
  if (env !== undefined) project.env = env;
  if (loadDotEnv !== undefined) project.loadDotEnv = !!loadDotEnv;
  persist();
}

export function removeProject(project) {
  for (const cmd of project.commands ?? []) stopIfRunning(project, cmd, true);
  const list = store.config.projects ?? [];
  const idx = list.findIndex((p) => p.id === project.id);
  if (idx >= 0) list.splice(idx, 1);
  persist();
}

/** 拖拽重排项目顺序 */
export function reorderProjects(fromIndex, toIndex) {
  const list = store.config.projects ?? [];
  if (fromIndex < 0 || toIndex < 0 || fromIndex >= list.length || toIndex >= list.length || fromIndex === toIndex) return;
  const [moved] = list.splice(fromIndex, 1);
  list.splice(toIndex, 0, moved);
  persist();
}

/** 拖拽重排命令顺序 */
export function reorderCommands(project, fromIndex, toIndex) {
  const list = project.commands ?? [];
  if (fromIndex < 0 || toIndex < 0 || fromIndex >= list.length || toIndex >= list.length || fromIndex === toIndex) return;
  const [moved] = list.splice(fromIndex, 1);
  list.splice(toIndex, 0, moved);
  persist();
}

/** 判断是否为容器构建流水线命令 */
export function isPipelineCommand(command) {
  return command?.kind === "pipeline";
}

/** 计算命令生效的产物输出目录或下载地址(命令级覆盖 > 项目级默认) */
export function effectiveSaveDir(project, command) {
  if (command?.kind === "pipeline" && command?.pipeline) {
    const p = command.pipeline;
    return (
      (p.remotePublicUrl || "").trim() ||
      (project?.remotePublicUrl || "").trim() ||
      (p.remoteSaveDir || "").trim() ||
      (project?.remoteSaveDir || "").trim()
    );
  }
  return (project?.remotePublicUrl || "").trim() || (project?.saveDir || "").trim();
}

/** 判断是否为一次性任务/构建脚本(含 pipeline) */
export function isTaskCommand(command) {
  if (!command) return false;
  if (command.kind === "task" || command.kind === "pipeline") return true;
  if (command.kind === "service") return false;
  const text = `${command.name || ""} ${command.cmd || ""}`.toLowerCase();
  return /build|package|clean|shutdown|deploy|copy|打包|编译|关机|发布/i.test(text);
}

/** 智能清洗命令行显示,去除冗余 JVM 内存参数,提取核心目标 */
export function cleanCmdSnippet(cmd, command = null) {
  if (command?.kind === "pipeline" && command?.pipeline) {
    return formatPipelineSummary(command.pipeline);
  }
  if (!cmd) return "";
  const trimmed = cmd.trim();

  // 1. Java jar: 提取真实 jar 包名称
  const jarMatch = trimmed.match(/-jar\s+["']?([^"'\s]+\.jar)["']?/i);
  if (jarMatch) {
    const jarName = jarMatch[1].split(/[\\/]/).pop();
    return `jar: ${jarName}`;
  }

  // 2. Maven: 提取 package 模块或 goal
  if (/^mvn\b/i.test(trimmed)) {
    const plMatch = trimmed.match(/-pl\s+["']?([^"'\s]+)["']?/i);
    if (plMatch) {
      const moduleName = plMatch[1].split(/[\\/]/).pop();
      return `mvn: ${moduleName}`;
    }
    const goalMatch = trimmed.match(/^mvn\s+([a-zA-Z:-]+)/i);
    if (goalMatch) return `mvn ${goalMatch[1]}`;
  }

  // 3. Dotnet: 提取 dll 名称
  const dotnetMatch = trimmed.match(/^dotnet\s+["']?([^"'\s]+\.dll)["']?/i);
  if (dotnetMatch) {
    const dllName = dotnetMatch[1].split(/[\\/]/).pop();
    return `dotnet: ${dllName}`;
  }

  // 4. npm/pnpm/yarn/bun run
  const pkgRunMatch = trimmed.match(/^(pnpm|npm|yarn|bun)(\s+run)?\s+([a-zA-Z0-9_:.-]+)/i);
  if (pkgRunMatch) {
    return `${pkgRunMatch[1]} ${pkgRunMatch[3]}`;
  }

  // 5. 去除冗余参数并保留核心
  let s = trimmed;
  if (/^java\b/i.test(s)) {
    s = s.replace(/-Xm[sx]\S+/gi, "").replace(/-D\S+/gi, "").replace(/\s+/g, " ").trim();
  }
  return s;
}

export function addCommand(project, spec) {
  const isPipeline = spec.kind === "pipeline" && spec.pipeline;
  const pipeline = isPipeline ? { ...spec.pipeline } : undefined;
  const command = {
    id: genId("c"),
    name: spec.name,
    cmd: isPipeline ? formatPipelineSummary(pipeline) : spec.cmd,
    stopCmd: spec.stopCmd || "",
    shell: isPipeline ? "powershell" : spec.shell || "cmd",
    cwd: isPipeline ? "" : spec.cwd || "",
    env: spec.env ?? {},
    kind: spec.kind || (isTaskCommand(spec) ? "task" : "service"),
    notifyOnError: spec.notifyOnError === true,
    ...(pipeline ? { pipeline } : {}),
  };
  project.commands.push(command);
  persist();
  return command;
}

export function updateCommand(command, spec) {
  const isPipeline = spec.kind === "pipeline" && spec.pipeline;
  command.name = spec.name;
  command.stopCmd = spec.stopCmd || "";
  command.env = spec.env ?? {};
  command.notifyOnError = spec.notifyOnError === true;
  if (spec.kind) command.kind = spec.kind;
  if (isPipeline) {
    command.pipeline = { ...spec.pipeline };
    command.cmd = formatPipelineSummary(command.pipeline);
    command.shell = "powershell";
    command.cwd = "";
  } else {
    delete command.pipeline;
    command.cmd = spec.cmd;
    command.shell = spec.shell || "cmd";
    command.cwd = spec.cwd || "";
  }
  persist();
}

export function removeCommand(project, command) {
  stopIfRunning(project, command, true);
  const key = commandKey(project.id, command.id);
  if (store.selectedKey.value === key) selectCommand(null);
  project.commands.splice(project.commands.indexOf(command), 1);
  // 同步清理运行方案里引用了该命令的条目
  const cid = command.id;
  const pid2 = project.id;
  for (const scenario of store.config.scenarios ?? []) {
    const before = scenario.items.length;
    scenario.items = scenario.items.filter((it) => !(it.projectId === pid2 && it.commandId === cid));
    if (scenario.items.length !== before) persist();
  }
  persist();
}

function genId(prefix) {
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

// ---------------------------------------------------------------- 进程操作

// 运行 ID 不复用。保留终态标记，迟到的快照/启动响应不会重建已结束的会话。
// null = 已合并退出；{ exit } = 先收到退出；{ missing } = stop 返回未匹配，仍可接收迟到的退出。
const terminalRuns = new Map();
/** 每条命令的启停操作串行化,防止前端重复并发启动 */
const commandOpChains = new Map();

function dropSupersededLogs(entry) {
  if (!entry || store.running.has(entry.runId) || store.lastRunByCommand.get(entry.key)?.runId === entry.runId) return;
  store.logs.delete(entry.runId);
  pendingByRun.delete(entry.runId);
}

function registerRun(info, fromSnapshot = false) {
  const { runId } = info;
  if (!runId || store.running.has(runId)) return;
  const terminal = terminalRuns.get(runId);
  if (terminalRuns.has(runId) && !terminal?.exit) return;
  const key = commandKey(info.projectId, info.commandId);
  const entry = { ...info, key };
  const last = store.lastRunByCommand.get(key);
  if (!last || info.startedAtMs > last.startedAtMs || (!fromSnapshot && info.startedAtMs === last.startedAtMs)) {
    store.lastRunByCommand.set(key, entry);
    store.lastExitByCommand.delete(key);
    dropSupersededLogs(last);
  }
  if (!terminal) store.running.set(runId, entry);
  appendSysLine(runId, `— 已启动:PID ${info.pid} —`, info.startedAtMs);
  flushRunLogs(runId);
  if (terminal?.exit) {
    finishRun(entry, terminal.exit);
  } else {
    syncPortsPolling();
    clearTimeout(portsProbeTimer);
    portsProbeTimer = setTimeout(refreshRunningPorts, 650);
  }
}

function recordExit(exit) {
  const { runId } = exit;
  if (!runId || terminalRuns.get(runId) === null || terminalRuns.get(runId)?.exit) return;
  const entry = store.running.get(runId) ?? terminalRuns.get(runId)?.missing;
  if (entry) finishRun(entry, exit);
  else terminalRuns.set(runId, { exit });
}

function finishRun(entry, exit) {
  const { runId, key } = entry;
  terminalRuns.set(runId, null);
  store.running.delete(runId);
  store.portsByRun.delete(runId);
  syncPortsPolling();
  if (store.explicitRunId.value === runId) store.explicitRunId.value = null;
  if (store.lastRunByCommand.get(key)?.runId === runId) {
    store.lastExitByCommand.set(key, { code: exit.code, durationMs: exit.durationMs, atMs: Date.now() });
  }
  flushRunLogs(runId);
  appendExitLine(runId, exit);
  dropSupersededLogs(entry);
  pruneStoppedScenarios();
}

function pruneStoppedScenarios() {
  const current = store.launchedScenarioIds.value;
  if (current.size === 0) return;
  const next = new Set(current);
  for (const id of current) {
    if (startingScenarios.has(id)) continue;
    const scenario = store.scenarios.value.find((s) => s.id === id);
    if (!scenario?.items?.some((it) => runningOf(commandKey(it.projectId, it.commandId)))) next.delete(id);
  }
  if (current.size !== next.size) store.launchedScenarioIds.value = next;
}

function serializeCommandOp(key, task) {
  const previous = commandOpChains.get(key) ?? Promise.resolve();
  const chained = previous.catch(() => {}).then(task);
  commandOpChains.set(key, chained);
  const cleanup = () => {
    if (commandOpChains.get(key) === chained) commandOpChains.delete(key);
  };
  chained.then(cleanup, cleanup);
  return chained;
}

function appendExitLine(runId, exit) {
  appendSysLine(
    runId,
    exit.code == null
      ? `— 进程已终止(无退出码),运行 ${formatDuration(exit.durationMs)} —`
      : `— 进程已退出,退出码 ${exit.code},运行 ${formatDuration(exit.durationMs)} —`,
  );
}

async function startCommandCore(project, command) {
  const key = commandKey(project.id, command.id);
  if (runningOf(key)) return;
  let req;
  if (command.kind === "pipeline" && command.pipeline) {
    const payload = buildPipelineStartPayload(project, command);
    req = {
      projectId: project.id,
      commandId: command.id,
      commandName: command.name,
      cmd: payload.cmd,
      stopCmd: "",
      shell: payload.shell,
      cwd: payload.cwd,
      env: payload.env,
      notifyOnError: command.notifyOnError === true,
    };
  } else {
    const env = { ...(project?.env ?? {}), ...(command.env ?? {}) };
    if (project?.saveDir && !("XON_SAVE_DIR" in env)) {
      env.XON_SAVE_DIR = project.saveDir;
    }
    req = {
      projectId: project.id,
      commandId: command.id,
      commandName: command.name,
      cmd: command.cmd,
      stopCmd: command.stopCmd || "",
      shell: command.shell || "cmd",
      cwd: command.cwd || project.dir || "",
      env,
      loadDotEnv: project?.loadDotEnv === true,
      notifyOnError: command.notifyOnError === true,
    };
  }
  const info = await api.startProcess(req).catch((e) => {
    notify(`启动「${command.name}」失败:${e}`);
    return null;
  });
  if (!info) return null;
  registerRun({ ...info, projectId: req.projectId, commandId: req.commandId, commandName: req.commandName });
  selectCommand(key);
  return info.runId;
}

export function startCommand(project, command) {
  const key = commandKey(project.id, command.id);
  if (runningOf(key)) return Promise.resolve(null);
  return serializeCommandOp(key, () => startCommandCore(project, command));
}

async function stopRunCore(runId) {
  const entry = store.running.get(runId);
  if (!entry) return false;
  const stopCmd = locateCommand(entry.key)?.command.stopCmd;
  if (stopCmd) {
    flushRunLogs(runId);
    appendSysLine(runId, `— 正在执行停止命令: ${stopCmd} —`);
  }
  try {
    const stopped = await api.stopProcess(runId);
    // 只在明确未匹配时清掉这个 runId；异常不代表进程已退出。
    if (stopped === false && store.running.has(runId)) {
      terminalRuns.set(runId, { missing: entry });
      store.running.delete(runId);
  store.portsByRun.delete(runId);
  syncPortsPolling();
      if (store.explicitRunId.value === runId) store.explicitRunId.value = null;
      dropSupersededLogs(entry);
      pruneStoppedScenarios();
    }
    return stopped;
  } catch (err) {
    notify(`停止「${entry.commandName}」失败：${err?.message || err}`);
    return null;
  }
}

export function stopRun(runId) {
  const p = store.running.get(runId);
  if (!p) return Promise.resolve(false);
  return serializeCommandOp(p.key, () => stopRunCore(runId));
}

function runIdsOf(key) {
  return [...store.running.values()].filter((entry) => entry.key === key).map((entry) => entry.runId);
}

export function stopIfRunning(project, command, awaitStop = false) {
  const key = commandKey(project.id, command.id);
  const runIds = runIdsOf(key);
  return serializeCommandOp(key, async () => {
    for (const runId of runIds) {
      const stopped = await stopRunCore(runId);
      if (awaitStop && stopped === true) await waitForExit(runId);
    }
  });
}

function waitForExit(runId, timeoutMs = 5000) {
  if (!store.running.has(runId)) return Promise.resolve();
  return new Promise((resolve) => {
    const started = Date.now();
    const timer = setInterval(() => {
      if (!store.running.has(runId) || Date.now() - started > timeoutMs) {
        clearInterval(timer);
        resolve();
      }
    }, 120);
  });
}

export function restartCommand(project, command, runId = runningOf(commandKey(project.id, command.id))?.runId) {
  const key = commandKey(project.id, command.id);
  return serializeCommandOp(key, async () => {
    if (runId) {
      const stopped = await stopRunCore(runId);
      if (stopped === true) await waitForExit(runId);
    }
    await startCommandCore(project, command);
  });
}

/** 收集分组下所有项目的所有命令 */
export function allCommandsOfGroup(group) {
  const result = [];
  const walk = (g) => {
    for (const p of g.projects ?? []) {
      for (const c of p.commands ?? []) {
        result.push({ project: p, command: c });
      }
    }
    for (const sub of g.groups ?? []) {
      walk(sub);
    }
  };
  walk(group);
  return result;
}

/** 批量启动分组下的全部命令 */
export async function startGroup(group) {
  const items = allCommandsOfGroup(group);
  let started = 0;
  for (const { project, command } of items) {
    const key = commandKey(project.id, command.id);
    if (runningOf(key)) continue;
    if (isTaskCommand(command)) continue; // 批量默认跳过一次性构建任务
    if (started > 0) {
      await new Promise((r) => setTimeout(r, 200));
    }
    await startCommand(project, command);
    started++;
  }
  return started;
}

/** 批量停止分组下所有正在运行的命令 */
export async function stopGroup(group) {
  const items = allCommandsOfGroup(group);
  for (const { project, command } of items) {
    await stopIfRunning(project, command);
  }
}

/** 批量启动项目下的命令 */
export async function startProject(project) {
  let started = 0;
  for (const cmd of project.commands ?? []) {
    const key = commandKey(project.id, cmd.id);
    if (runningOf(key)) continue;
    if (isTaskCommand(cmd)) continue; // 默认跳过任务/构建
    if (started > 0) await new Promise((r) => setTimeout(r, 200));
    await startCommand(project, cmd);
    started++;
  }
  // 仅当项目里全是任务(没有常驻服务)时,才兜底执行第一个任务;
  // 若只是常驻服务已全部在运行,不能误触发构建/迁移任务
  const commands = project.commands ?? [];
  if (started === 0 && commands.length > 0 && commands.every(isTaskCommand)) {
    for (const cmd of commands) {
      const key = commandKey(project.id, cmd.id);
      if (runningOf(key)) continue;
      if (started > 0) await new Promise((r) => setTimeout(r, 200));
      await startCommand(project, cmd);
      started++;
      break;
    }
  }
  return started;
}

/** 批量停止项目下所有运行中命令 */
export async function stopProject(project) {
  for (const cmd of project.commands ?? []) {
    await stopIfRunning(project, cmd);
  }
}

/** 克隆/复制一条命令 */
export function duplicateCommand(project, command) {
  const spec = {
    name: `${command.name} (副本)`,
    cmd: command.cmd,
    stopCmd: command.stopCmd || "",
    shell: command.shell || "cmd",
    cwd: command.cwd || "",
    env: { ...(command.env ?? {}) },
    kind: command.kind,
    notifyOnError: command.notifyOnError === true,
    ...(command.pipeline ? { pipeline: { ...command.pipeline } } : {}),
  };
  const newCmd = addCommand(project, spec);
  notify(`已克隆命令「${newCmd.name}」`);
  return newCmd;
}

/** 全部展开 */
export function expandAll() {
  const walk = (groups) => {
    for (const g of groups) {
      g.collapsed = false;
      for (const p of g.projects ?? []) p.collapsed = false;
      walk(g.groups ?? []);
    }
  };
  walk(store.config.groups ?? []);
  for (const p of store.config.projects ?? []) p.collapsed = false;
  persist();
}

/** 全部折叠 */
export function collapseAll() {
  const walk = (groups) => {
    for (const g of groups) {
      g.collapsed = true;
      for (const p of g.projects ?? []) p.collapsed = true;
      walk(g.groups ?? []);
    }
  };
  walk(store.config.groups ?? []);
  for (const p of store.config.projects ?? []) p.collapsed = true;
  persist();
}

/** 复制文本到剪贴板 */
export async function copyToClipboard(text, successMsg = "已复制到剪贴板") {
  if (!text) return;
  try {
    await navigator.clipboard.writeText(text);
    notify(successMsg);
  } catch (err) {
    notify(`复制失败: ${err}`);
  }
}

/** 停止所有运行中的进程(同时取消仍在等待延时的方案启动) */
export async function stopAll() {
  for (const scenario of store.config.scenarios ?? []) cancelScenarioRun(scenario.id);
  // 等待在途的启动/重启落地，避免漏掉尚未登记的运行会话。
  await Promise.allSettled([...commandOpChains.values()]);
  for (const runId of [...store.running.keys()]) {
    await stopRun(runId);
  }
  pruneStoppedScenarios();
}

/** 自动选中第一个有效命令 */
export function selectFirstCommand() {
  if (store.selectedKey.value) return;
  for (const p of store.config.projects ?? []) {
    if (p.commands?.length > 0) {
      selectCommand(commandKey(p.id, p.commands[0].id));
      return;
    }
  }
}

// ---------------------------------------------------------------- 设置

export function updateSettings(patch) {
  Object.assign(store.config.settings, patch);
  applySettings(store.config.settings);
  persist();
}

// ---------------------------------------------------------------- 运行方案

/** 按 id 在配置树中定位项目与命令;已删除的返回 null */
export function locateById(projectId, commandId) {
  const project = (store.config.projects ?? []).find((p) => p.id === projectId);
  if (!project) return null;
  const command = (project.commands ?? []).find((c) => c.id === commandId);
  if (!command) return null;
  return { project, command };
}

export function addScenario(name, items) {
  const scenario = { id: genId("s"), name, items };
  (store.config.scenarios ??= []).push(scenario);
  persist();
  return scenario;
}

export function updateScenario(scenario, name, items) {
  scenario.name = name;
  scenario.items = items;
  persist();
}

export function duplicateScenario(scenario) {
  if (!scenario) return null;
  const items = (scenario.items ?? []).map((it) => ({ ...it }));
  const cloned = addScenario(`${scenario.name} (副本)`, items);
  notify(`已复制方案「${cloned.name}」`);
  return cloned;
}

export function reorderScenarios(fromIndex, toIndex) {
  const list = store.config.scenarios ?? [];
  if (fromIndex < 0 || toIndex < 0 || fromIndex >= list.length || toIndex >= list.length || fromIndex === toIndex) return;
  const [moved] = list.splice(fromIndex, 1);
  list.splice(toIndex, 0, moved);
  persist();
}

/** 方案启动代次:每次启动/停止递增,延时结束后据此判断是否已被取消 */
const scenarioRunGenerations = new Map();
const startingScenarios = new Map();

export function cancelScenarioRun(scenarioId) {
  scenarioRunGenerations.set(scenarioId, (scenarioRunGenerations.get(scenarioId) ?? 0) + 1);
  startingScenarios.delete(scenarioId);
}

export function removeScenario(scenario) {
  cancelScenarioRun(scenario.id);
  const list = store.config.scenarios ?? [];
  const idx = list.indexOf(scenario);
  if (idx >= 0) list.splice(idx, 1);
  if (store.launchedScenarioIds.value.has(scenario.id)) {
    const next = new Set(store.launchedScenarioIds.value);
    next.delete(scenario.id);
    store.launchedScenarioIds.value = next;
  }
  persist();
}

/** 按方案批量启动;支持单项独立延时(delaySeconds),默认间隔 400ms 避免抢占目录/端口 */
export async function runScenario(scenario) {
  const generation = (scenarioRunGenerations.get(scenario.id) ?? 0) + 1;
  scenarioRunGenerations.set(scenario.id, generation);
  startingScenarios.set(scenario.id, generation);
  const cancelled = () => scenarioRunGenerations.get(scenario.id) !== generation;

  const next = new Set(store.launchedScenarioIds.value);
  next.add(scenario.id);
  store.launchedScenarioIds.value = next;

  let started = 0;
  try {
    for (const item of scenario.items ?? []) {
      if (cancelled()) return started;
      const loc = locateById(item.projectId, item.commandId);
      if (!loc) continue;
      if (runningOf(commandKey(loc.project.id, loc.command.id))) continue;
      const delay = Number(item.delaySeconds) || 0;
      if (delay > 0) {
        notify(`方案「${scenario.name}」: 等待 ${delay} 秒后启动「${loc.command.name}」`);
        await new Promise((r) => setTimeout(r, delay * 1000));
      } else if (started > 0) {
        await new Promise((r) => setTimeout(r, 400));
      }
      if (cancelled()) return started;
      const runId = await startCommand(loc.project, loc.command);
      if (runId) started += 1;
      // 只回收这次启动；同一命令的外部运行不应被误停。
      if (cancelled()) {
        if (runId) await stopRun(runId);
        return started;
      }
    }
    return started;
  } finally {
    if (startingScenarios.get(scenario.id) === generation) startingScenarios.delete(scenario.id);
    pruneStoppedScenarios();
  }
}

/** 停止方案包含的所有正在运行的命令 */
export async function stopScenario(scenario) {
  if (!scenario) return;
  cancelScenarioRun(scenario.id);
  const runIds = (scenario.items ?? []).flatMap((item) => runIdsOf(commandKey(item.projectId, item.commandId)));
  for (const runId of new Set(runIds)) await stopRun(runId);
  pruneStoppedScenarios();
}

/** 判断方案是否是通过方案启动且当前仍有命令在运行 */
export function isScenarioRunning(scenario) {
  if (!scenario?.id || !store.launchedScenarioIds.value.has(scenario.id)) return false;
  return (scenario.items ?? []).some((it) => runningOf(commandKey(it.projectId, it.commandId)) != null);
}

// ---------------------------------------------------------------- 导入 / 导出

export async function exportConfigToFile() {
  const path = await api.pickSavePath();
  if (!path) return false;
  const plain = JSON.parse(
    JSON.stringify({
      version: store.config.version,
      groups: store.config.groups,
      projects: store.config.projects ?? [],
      scenarios: store.config.scenarios ?? [],
      settings: store.config.settings,
    }),
  );
  await api.exportConfig(path, plain);
  return true;
}

export async function importConfigFromFile() {
  const path = await api.pickOpenPath();
  if (!path) return false;
  const imported = await api.importConfig(path);
  const ok = await confirmAction(
    `导入将覆盖当前的项目、运行方案与设置,继续?\n来源:${path}`,
    { title: "导入配置", danger: true },
  );
  if (!ok) return false;
  // 导入后先恢复成已就绪状态,否则若上次加载失败会拒绝写入
  store.loadError.value = null;
  configReady = true;
  const { projects } = flattenLegacyGroups(imported);
  store.config.version = imported.version ?? 1;
  store.config.groups = [];
  store.config.projects = projects;
  store.config.scenarios = imported.scenarios ?? [];
  store.config.settings = { ...DEFAULT_SETTINGS, ...(imported.settings ?? {}) };
  applySettings(store.config.settings);
  selectCommand(null);
  persist();
  selectFirstCommand();
  return true;
}

// ---------------------------------------------------------------- 确认框 / 轻提示

// Tauri 下 window.confirm/alert 不可靠,一律走应用内自绘对话框。
export const confirmState = ref(null); // { title, message, danger, resolve }

export function confirmAction(message, { title = "确认操作", danger = false } = {}) {
  return new Promise((resolve) => {
    confirmState.value = { title, message, danger, resolve };
  });
}

export function settleConfirm(result) {
  confirmState.value?.resolve(result);
  confirmState.value = null;
}

export const toasts = ref([]);
let toastSeq = 0;

/** 底部轻提示,3.2s 自动消失 */
export function notify(text) {
  const id = ++toastSeq;
  toasts.value.push({ id, text });
  setTimeout(() => {
    const i = toasts.value.findIndex((t) => t.id === id);
    if (i >= 0) toasts.value.splice(i, 1);
  }, 3200);
}

// ---------------------------------------------------------------- 确认框 / 轻提示 结束

// ---------------------------------------------------------------- 格式化

export function formatDuration(ms) {
  if (ms == null || Number.isNaN(ms)) return "";
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(totalSec / 3600);
  const m = Math.floor((totalSec % 3600) / 60);
  const s = totalSec % 60;
  const mm = String(m).padStart(2, "0");
  const ss = String(s).padStart(2, "0");
  return h > 0 ? `${h}:${mm}:${ss}` : `${mm}:${ss}`;
}

export function formatTime(tsMs) {
  const d = new Date(tsMs);
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  const ss = String(d.getSeconds()).padStart(2, "0");
  return `${hh}:${mm}:${ss}`;
}
