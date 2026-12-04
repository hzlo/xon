<script setup>
// 右侧终端面板:多标签(Tabs)+ 高密度日志查看器 + 底部轻量状态栏
import {
  ArrowLeft,
  ArrowRight,
  CheckSquare,
  Copy,
  Eraser,
  ExternalLink,
  FolderOutput,
  Layers,
  Network,
  Play,
  Pause,
  Power,
  RotateCw,
  Search,
  Square,
  Terminal,
  Trash2,
  X,
} from "lucide-vue-next";
import { computed, nextTick, onMounted, ref, watch } from "vue";
import { inspectPort, killPortProcess, openBrowserUrl, openDirInExplorer } from "../api.js";
import ContextMenu from "./ContextMenu.vue";
import {
  clearLog,
  confirmAction,
  effectiveSaveDir,
  formatDuration,
  formatTime,
  locateCommand,
  notify,
  portsOfKey,
  restartCommand,
  runningOf,
  selectCommand,
  selectFirstCommand,
  startCommand,
  stopRun,
  store,
} from "../stores/app.js";
import { parseAnsiLine } from "../utils/ansi.js";

onMounted(() => {
  if (!store.selectedKey.value) {
    selectFirstCommand();
  }
});

const sel = computed(() => locateCommand(store.selectedKey.value));
const selKey = computed(() => store.selectedKey.value);
const activeRun = computed(() => store.selectedRun.value);
const proc = computed(() => store.running.get(activeRun.value?.runId) ?? null);
const lines = computed(() => store.selectedLines.value);
const selSaveDir = computed(() =>
  sel.value ? effectiveSaveDir(sel.value.project, sel.value.command) : "",
);

async function onOpenSaveDir() {
  if (!selSaveDir.value) return;
  try {
    const target = selSaveDir.value.trim();
    if (/^https?:\/\//i.test(target)) {
      await openBrowserUrl(target);
    } else if (target.startsWith("/") || target.startsWith("~")) {
      notify(`远端产物目录: ${target}`);
    } else {
      await openDirInExplorer(target);
    }
  } catch (e) {
    notify(String(e));
  }
}

// ---- ANSI 与高密度日志渲染 ----
// 日志行对象入缓冲后不再变化,按行 id 缓存解析结果,避免滚屏/搜索时重复解析。
// 单行解析结果约 0.5KB,上限 1 万条约 5MB,足以覆盖多个标签页各 5000 行的缓冲。
const ANSI_CACHE_MAX = 10000;
const ansiCache = new Map();

const URL_REGEX = /(?:https?:\/\/[^\s"'`<>]+|\b(?:localhost|127\.0\.0\.1):\d+(?:\/[^\s"'`<>]*)?)/gi;

function hasPossibleUrl(str) {
  return (
    str.includes("http://") ||
    str.includes("https://") ||
    str.includes("localhost:") ||
    str.includes("127.0.0.1:")
  );
}

function sanitizeUrl(raw) {
  let url = raw;
  while (/[.,;:!?)\]]$/.test(url)) {
    if (url.endsWith(")")) {
      const opens = (url.match(/\(/g) || []).length;
      const closes = (url.match(/\)/g) || []).length;
      if (opens >= closes) break;
    }
    url = url.slice(0, -1);
  }
  return url;
}

function findUrlsInPlain(plain) {
  if (!hasPossibleUrl(plain)) return [];
  URL_REGEX.lastIndex = 0;
  const urls = [];
  let match;
  while ((match = URL_REGEX.exec(plain)) !== null) {
    const raw = match[0];
    const clean = sanitizeUrl(raw);
    if (!clean) continue;
    const start = match.index;
    const end = start + clean.length;
    const href =
      clean.startsWith("http://") || clean.startsWith("https://")
        ? clean
        : `http://${clean}`;
    urls.push({ start, end, href, text: clean });
    URL_REGEX.lastIndex = match.index + raw.length;
  }
  return urls;
}

/**
 * 将整行 plain 文本中检测到的 URL 绝对跨度,映射对齐回各个 ANSI 切片。
 * 完美解决 CLI 工具(如 Vite)将 URL 中间端口加粗导致切片截断的问题,
 * 确保整条 URL(含协议、主机、端口、路径)完整识别、完整下划线且能全局点击。
 */
function alignSegmentsWithUrls(segs, plain, styled) {
  const urls = findUrlsInPlain(plain);
  if (urls.length === 0) {
    return { tokens: segs, hasTokens: styled };
  }

  const tokens = [];
  let pos = 0;
  let urlIdx = 0;

  for (let i = 0; i < segs.length; i++) {
    const seg = segs[i];
    const segText = seg.text;
    if (!segText) continue;

    const segStart = pos;
    const segEnd = pos + segText.length;
    pos = segEnd;

    while (urlIdx < urls.length && urls[urlIdx].end <= segStart) {
      urlIdx++;
    }

    let cursor = segStart;
    let localUrlIdx = urlIdx;

    while (cursor < segEnd && localUrlIdx < urls.length) {
      const u = urls[localUrlIdx];
      if (u.start >= segEnd) {
        break;
      }

      if (cursor < u.start) {
        const sliceEnd = Math.min(segEnd, u.start);
        tokens.push({
          text: segText.slice(cursor - segStart, sliceEnd - segStart),
          style: seg.style,
          url: null,
        });
        cursor = sliceEnd;
      }

      if (cursor < segEnd && cursor >= u.start && cursor < u.end) {
        const sliceEnd = Math.min(segEnd, u.end);
        tokens.push({
          text: segText.slice(cursor - segStart, sliceEnd - segStart),
          style: seg.style,
          url: u.href,
        });
        cursor = sliceEnd;
      }

      if (cursor >= u.end) {
        localUrlIdx++;
      }
    }

    if (cursor < segEnd) {
      tokens.push({
        text: segText.slice(cursor - segStart),
        style: seg.style,
        url: null,
      });
    }
  }

  return { tokens, hasTokens: true };
}

function tokenizeSegments(segs, styled, plain) {
  return alignSegmentsWithUrls(segs, plain, styled);
}

function cleanSysText(text) {
  if (!text) return "";
  let clean = text.replace(/^—\s*|\s*—$/g, "").trim();
  clean = clean.replace(/:([^\s])/g, ": $1");
  clean = clean.replace(/,([^\s])/g, ", $1");
  return clean;
}

function classifySys(text) {
  if (!text) return { kind: "info", clean: "" };
  const clean = cleanSysText(text);
  if (/异常退出|\bexit\s+[1-9]\d*|failed|crash/i.test(clean)) {
    return { kind: "error", clean };
  }
  if (/启动|started|running/i.test(clean)) {
    return { kind: "start", clean };
  }
  if (/停止|退出|已终止|exit/i.test(clean)) {
    return { kind: "stop", clean };
  }
  return { kind: "info", clean };
}

function classifyLine(stream, text) {
  if (!text) return "";
  if (
    /(?:^|\b)(?:error|err|fatal|panic|exception)(?:\b|:)/i.test(text) &&
    !/(?:0 errors|no errors|without error)/i.test(text)
  ) {
    return "is-error";
  }
  if (stream === "err" || /(?:^|\b)(?:warn|warning)(?:\b|:)/i.test(text)) {
    return "is-warning";
  }
  return "";
}

function ansiOf(line) {
  let hit = ansiCache.get(line.id);
  if (!hit) {
    let rawParsed;
    try {
      rawParsed = parseAnsiLine(line.text);
    } catch (err) {
      // 外部日志内容是任意的:解析失败时退化为纯文本,不能让整页日志/搜索崩掉
      console.error("ANSI 解析失败,已降级为纯文本:", err);
      rawParsed = { segs: [{ text: line.text ?? "", style: null }], plain: line.text ?? "", styled: false };
    }
    const lineClass = classifyLine(line.stream, rawParsed.plain);
    let sysKind = "info";
    let cleanSys = "";
    if (line.stream === "sys") {
      const res = classifySys(rawParsed.plain);
      sysKind = res.kind;
      cleanSys = res.clean;
    }
    const { tokens, hasTokens } = tokenizeSegments(rawParsed.segs, rawParsed.styled, rawParsed.plain);
    hit = {
      plain: rawParsed.plain,
      styled: rawParsed.styled,
      segs: rawParsed.segs,
      tokens,
      hasTokens,
      lineClass,
      sysKind,
      cleanSys,
    };
    if (ansiCache.size >= ANSI_CACHE_MAX) {
      let drop = Math.floor(ANSI_CACHE_MAX / 4);
      for (const key of ansiCache.keys()) {
        ansiCache.delete(key);
        if (--drop <= 0) break;
      }
    }
    ansiCache.set(line.id, hit);
  }
  return hit;
}

// ---- 标签页 (Tabs) ----
const openTabs = ref([]);
const tabsListRef = ref(null);

watch(
  () => [selKey.value, activeRun.value?.runId],
  async ([key, runName]) => {
    if (!key) return;
    const found = locateCommand(key);
    if (!found && !runName && !activeRun.value?.commandName) return;
    const exists = openTabs.value.find((t) => t.key === key);
    if (!exists) {
      openTabs.value.push({
        key,
        name: found?.command.name ?? activeRun.value?.commandName ?? runName,
        cmd: found?.command.cmd ?? "",
      });
    }
    await nextTick();
    const activeEl = tabsListRef.value?.querySelector(".tab-item.active");
    activeEl?.scrollIntoView({ block: "nearest", inline: "nearest" });
  },
  { immediate: true },
);

function selectTab(key) {
  aggregateMode.value = false;
  selectCommand(key);
}

function onTabsWheel(e) {
  const el = tabsListRef.value;
  if (!el) return;
  if (Math.abs(e.deltaY) >= Math.abs(e.deltaX)) {
    el.scrollLeft += e.deltaY;
  } else {
    el.scrollLeft += e.deltaX;
  }
}

function applyClosedSelection(fallbackKey = null) {
  if (openTabs.value.length === 0) {
    selectCommand(null);
    return;
  }
  if (!openTabs.value.some((t) => t.key === store.selectedKey.value)) {
    selectCommand(fallbackKey ?? openTabs.value[0].key);
  }
}

function closeTab(key, e) {
  e?.stopPropagation();
  const idx = openTabs.value.findIndex((t) => t.key === key);
  if (idx < 0) return;
  openTabs.value.splice(idx, 1);
  if (store.selectedKey.value === key) {
    const next = openTabs.value[Math.max(0, idx - 1)]?.key ?? null;
    applyClosedSelection(next);
  }
}

function closeOtherTabs(key) {
  openTabs.value = openTabs.value.filter((t) => t.key === key);
  applyClosedSelection(key);
}

function closeTabsToLeft(key) {
  const idx = openTabs.value.findIndex((t) => t.key === key);
  if (idx <= 0) return;
  openTabs.value.splice(0, idx);
  applyClosedSelection(key);
}

function closeTabsToRight(key) {
  const idx = openTabs.value.findIndex((t) => t.key === key);
  if (idx < 0 || idx >= openTabs.value.length - 1) return;
  openTabs.value.splice(idx + 1);
  applyClosedSelection(key);
}

function closeExitedTabs() {
  openTabs.value = openTabs.value.filter((t) => !!runningOf(t.key));
  applyClosedSelection();
}

function closeAllTabs() {
  openTabs.value = [];
  selectCommand(null);
}

function tabStatus(key) {
  if (runningOf(key)) return "running";
  const exit = store.lastExitByCommand.get(key);
  if (exit?.code != null && exit.code !== 0) return "error";
  return "stopped";
}

function portOf(cmd) {
  if (!cmd) return "";
  const m = cmd.match(/(?:--port[=\s]|:|-p\s+|PORT=|port=)(\d{2,5})/i);
  if (m) return `:${m[1]}`;
  return "";
}

function tabPortLabel(tab) {
  const live = portsOfKey(tab.key);
  if (live.length > 0) {
    return live.length > 1 ? `:${live[0]}+${live.length - 1}` : `:${live[0]}`;
  }
  return portOf(tab.cmd);
}

const activeLivePorts = computed(() => {
  if (!activeRun.value) return [];
  return store.portsByRun.get(activeRun.value.runId) ?? [];
});

const footerPortItems = computed(() => {
  if (activeLivePorts.value.length > 0) {
    return activeLivePorts.value.map((p) => ({ port: String(p), live: true }));
  }
  const m = sel.value?.command.cmd?.match(/(?:--port[=\s]|:|-p\s+|PORT=|port=)(\d{2,5})/i);
  return m ? [{ port: m[1], live: false }] : [];
});

// ---- 跨服务联合搜索与时间线 ----
const AGG_MAX_RENDER = 500;
const aggregateMode = ref(false);
const aggQuery = ref("");
const aggScope = ref("all"); // all | running
const aggLevel = ref("all"); // all | err | error
const aggSort = ref("desc"); // desc | asc

function toggleAggregateMode() {
  aggregateMode.value = !aggregateMode.value;
}

const aggregateStats = computed(() => {
  if (!aggregateMode.value) return { rows: [], totalMatched: 0, sessionCount: 0 };
  const runsMap = new Map();
  for (const [runId, entry] of store.running.entries()) {
    runsMap.set(runId, { ...entry, isRunning: true });
  }
  if (aggScope.value === "all") {
    for (const entry of store.lastRunByCommand.values()) {
      if (!runsMap.has(entry.runId)) {
        runsMap.set(entry.runId, { ...entry, isRunning: false });
      }
    }
  }

  const q = aggQuery.value.trim().toLowerCase();
  const matched = [];
  let sessionCount = 0;

  for (const [runId, entry] of runsMap.entries()) {
    const buf = store.logs.get(runId);
    if (!buf || buf.length === 0) continue;
    sessionCount += 1;
    const loc = locateCommand(entry.key);
    const projectName = loc?.project?.name ?? "";
    const commandName = loc?.command?.name ?? entry.commandName;

    for (const line of buf) {
      if (line.stream === "sys") continue;
      if (aggLevel.value === "err" && line.stream !== "err") continue;
      const ansi = ansiOf(line);
      if (aggLevel.value === "error" && ansi.lineClass !== "is-error") continue;
      if (q) {
        const hitText = ansi.plain.toLowerCase().includes(q);
        const hitService =
          commandName.toLowerCase().includes(q) || projectName.toLowerCase().includes(q);
        if (!hitText && !hitService) continue;
      }
      matched.push({
        id: line.id,
        runId,
        key: entry.key,
        projectName,
        commandName,
        isRunning: entry.isRunning,
        line,
        ansi,
        ts: line.ts,
      });
    }
  }

  matched.sort((a, b) => {
    const diff = a.ts - b.ts || a.id - b.id;
    return aggSort.value === "asc" ? diff : -diff;
  });

  return {
    rows: matched.slice(0, AGG_MAX_RENDER),
    totalMatched: matched.length,
    sessionCount,
  };
});

function jumpToAggregateLine(item) {
  aggregateMode.value = false;
  selectCommand(item.key, item.runId);
}

// ---- 端口排查与占用清理弹窗 ----
const portModalOpen = ref(false);
const portInput = ref("8080");
const portChecking = ref(false);
const portCheckedPort = ref(null);
const portOccupants = ref([]);
const portError = ref("");

const activePortRuns = computed(() => {
  const list = [];
  for (const [runId, ports] of store.portsByRun.entries()) {
    if (!ports || ports.length === 0) continue;
    const entry = store.running.get(runId);
    if (!entry) continue;
    const loc = locateCommand(entry.key);
    list.push({
      runId,
      key: entry.key,
      pid: entry.pid,
      projectName: loc?.project?.name ?? "",
      commandName: loc?.command?.name ?? entry.commandName,
      ports,
    });
  }
  return list;
});

function openPortModal(presetPort = "") {
  if (presetPort) portInput.value = String(presetPort);
  portModalOpen.value = true;
  portError.value = "";
  if (presetPort) {
    void checkPortInput();
  }
}

async function checkPortInput() {
  const port = Number(String(portInput.value).trim());
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    portError.value = "请输入 1 到 65535 之间的有效端口号";
    return;
  }
  portChecking.value = true;
  portError.value = "";
  try {
    portOccupants.value = await inspectPort(port);
    portCheckedPort.value = port;
  } catch (err) {
    portError.value = String(err?.message || err);
  } finally {
    portChecking.value = false;
  }
}

async function onKillOccupant(occ) {
  if (occ.managedByXon) {
    if (occ.runId) await stopRun(occ.runId);
    await checkPortInput();
    return;
  }
  const ok = await confirmAction(
    `确定结束占用端口 ${occ.port} 的外部进程「${occ.processName}」(PID ${occ.pid})?`,
    { title: "结束占用进程", danger: true },
  );
  if (!ok) return;
  try {
    await killPortProcess(occ.port, occ.pid);
    notify(`已结束进程 ${occ.processName} (PID ${occ.pid})`);
    await checkPortInput();
  } catch (err) {
    portError.value = String(err?.message || err);
  }
}

// ---- 搜索与筛选 ----
const query = ref("");
const streamFilter = ref("all"); // all | out | err

const filteredLines = computed(() => {
  let list = lines.value ?? [];
  if (streamFilter.value !== "all") {
    list = list.filter((l) => l.stream === streamFilter.value);
  }
  const q = query.value.trim().toLowerCase();
  if (q) {
    // 用去掉转义序列的纯文本匹配,避免 ANSI 参数干扰搜索结果
    list = list.filter((l) => ansiOf(l).plain.toLowerCase().includes(q));
  }
  return list;
});


const matchInfo = computed(() => {
  const q = query.value.trim();
  if (!q && streamFilter.value === "all") return "";
  return `${filteredLines.value.length}/${(lines.value ?? []).length} 行`;
});

function clearFilters() {
  query.value = "";
  streamFilter.value = "all";
}

const status = computed(() => {
  if (proc.value) return { state: "running", label: "运行中" };
  const exit = selKey.value ? store.lastExitByCommand.get(selKey.value) : null;
  if (exit?.code != null && exit.code !== 0) return { state: "error", label: `退出 ${exit.code}` };
  return { state: "stopped", label: "已停止" };
});

const pid = computed(() => activeRun.value?.pid ?? null);

const uptime = computed(() => {
  if (proc.value) return formatDuration(store.now.value - proc.value.startedAtMs);
  const exit = selKey.value ? store.lastExitByCommand.get(selKey.value) : null;
  return exit ? formatDuration(exit.durationMs) : "";
});

// ---- 自动滚动控制 ----
const bodyRef = ref(null);
const manualPaused = ref(false);
const scrolledUp = ref(false);
const paused = computed(() => manualPaused.value || scrolledUp.value);

function onScroll() {
  const el = bodyRef.value;
  if (!el) return;
  const dist = el.scrollHeight - el.scrollTop - el.clientHeight;
  scrolledUp.value = dist > 48;
}

function jumpToBottom() {
  const el = bodyRef.value;
  if (el) el.scrollTop = el.scrollHeight;
}

watch(
  () => [selKey.value, activeRun.value?.runId, filteredLines.value?.length ?? 0],
  async () => {
    if (paused.value) return;
    await nextTick();
    jumpToBottom();
  },
);

async function resumeAutoScroll() {
  manualPaused.value = false;
  scrolledUp.value = false;
  await nextTick();
  jumpToBottom();
}

function streamClass(stream) {
  switch (stream) {
    case "out":
      return "log-info";
    case "err":
      return "log-warn";
    case "sys":
      return "log-sys";
    default:
      return "log-debug";
  }
}

function onStop() {
  if (proc.value) stopRun(proc.value.runId);
}
function onStart() {
  if (sel.value) startCommand(sel.value.project, sel.value.command);
}
function onRestart() {
  if (sel.value) restartCommand(sel.value.project, sel.value.command, proc.value?.runId);
}
function onClear() {
  clearLog(activeRun.value?.runId);
}

// ---- 右键上下文菜单 (Context Menu) ----
const contextMenu = ref({ visible: false, x: 0, y: 0, items: [] });

async function copyText(text, successMsg) {
  try {
    await navigator.clipboard.writeText(text);
    notify(successMsg);
  } catch (err) {
    console.error("复制失败:", err);
  }
}

function selectAllLogs() {
  if (!bodyRef.value) return;
  const range = document.createRange();
  range.selectNodeContents(bodyRef.value);
  const selection = window.getSelection();
  selection.removeAllRanges();
  selection.addRange(range);
}

function onLogContextMenu(e) {
  const linkEl = e.target.closest(".log-link");
  const linkUrl = linkEl ? linkEl.getAttribute("href") : null;
  const selText = window.getSelection()?.toString()?.trim() || "";

  const items = [];

  if (linkUrl) {
    items.push({
      label: "在默认浏览器中打开",
      icon: ExternalLink,
      action: () => openBrowserUrl(linkUrl),
    });
    items.push({
      label: "复制链接地址",
      icon: Copy,
      action: () => copyText(linkUrl, "链接已复制到剪贴板"),
    });
    items.push({ divider: true });
  }

  if (selText) {
    items.push({
      label: "复制",
      icon: Copy,
      badge: "Ctrl+C",
      action: () => copyText(selText, "已复制到剪贴板"),
    });
  }

  items.push({
    label: "全选日志",
    icon: CheckSquare,
    badge: "Ctrl+A",
    action: selectAllLogs,
  });

  items.push({ divider: true });

  items.push({
    label: "清空日志",
    icon: Eraser,
    action: onClear,
  });

  items.push({
    label: paused.value ? "恢复自动滚动" : "暂停自动滚动",
    icon: paused.value ? Play : Pause,
    action: () => {
      if (paused.value) resumeAutoScroll();
      else manualPaused.value = true;
    },
  });

  contextMenu.value = {
    visible: true,
    x: e.clientX,
    y: e.clientY,
    items,
  };
}

function onTabContextMenu(e, tab) {
  const idx = openTabs.value.findIndex((t) => t.key === tab.key);
  const hasExited = openTabs.value.some((t) => !runningOf(t.key));
  const items = [
    {
      label: "关闭选项卡",
      icon: X,
      action: () => closeTab(tab.key),
    },
    {
      label: "关闭其他选项卡",
      icon: CheckSquare,
      disabled: openTabs.value.length <= 1,
      action: () => closeOtherTabs(tab.key),
    },
    {
      label: "关闭左侧选项卡",
      icon: ArrowLeft,
      disabled: idx <= 0,
      action: () => closeTabsToLeft(tab.key),
    },
    {
      label: "关闭右侧选项卡",
      icon: ArrowRight,
      disabled: idx < 0 || idx >= openTabs.value.length - 1,
      action: () => closeTabsToRight(tab.key),
    },
    { divider: true },
    {
      label: "关闭已退出选项卡",
      icon: Power,
      disabled: !hasExited,
      action: closeExitedTabs,
    },
    {
      label: "关闭全部选项卡",
      icon: Trash2,
      danger: true,
      disabled: openTabs.value.length === 0,
      action: closeAllTabs,
    },
  ];
  contextMenu.value = {
    visible: true,
    x: e.clientX,
    y: e.clientY,
    items,
  };
}

function onTabsBarContextMenu(e) {
  if (openTabs.value.length === 0) return;
  const hasExited = openTabs.value.some((t) => !runningOf(t.key));
  contextMenu.value = {
    visible: true,
    x: e.clientX,
    y: e.clientY,
    items: [
      {
        label: "关闭已退出选项卡",
        icon: Power,
        disabled: !hasExited,
        action: closeExitedTabs,
      },
      {
        label: "关闭全部选项卡",
        icon: Trash2,
        danger: true,
        action: closeAllTabs,
      },
    ],
  };
}
</script>

<template>
  <section class="logpane" aria-label="日志面板">
    <!-- 顶部多标签栏 (Tabs Bar) -->
    <div class="tabs-header" @contextmenu.prevent="onTabsBarContextMenu">
      <div ref="tabsListRef" class="tabs-list" @wheel.prevent="onTabsWheel">
        <div
          v-for="tab in openTabs"
          :key="tab.key"
          class="tab-item"
          :class="{ active: !aggregateMode && tab.key === store.selectedKey.value }"
          @click="selectTab(tab.key)"
          @auxclick.middle.prevent="closeTab(tab.key, $event)"
          @contextmenu.prevent.stop="onTabContextMenu($event, tab)"
        >
          <span class="tab-dot" :class="tabStatus(tab.key)"></span>
          <span class="tab-name">{{ tab.name }}</span>
          <span v-if="tabPortLabel(tab)" class="tab-port">{{ tabPortLabel(tab) }}</span>
          <button
            class="tab-close"
            title="关闭选项卡"
            @click="closeTab(tab.key, $event)"
          >
            <X />
          </button>
        </div>
      </div>

      <div class="tabs-tools">
        <button
          class="tabs-tool-btn"
          :class="{ active: aggregateMode }"
          title="跨所有服务联合搜索与时间线查看"
          @click="toggleAggregateMode"
        >
          <Layers class="tool-btn-icon" />
          <span>聚合日志</span>
        </button>
        <button
          class="tabs-tool-btn"
          :class="{ active: portModalOpen }"
          title="查看本机服务监听端口或清理占用进程"
          @click="openPortModal(activeLivePorts[0] ?? '')"
        >
          <Network class="tool-btn-icon" />
          <span>端口排查</span>
        </button>
      </div>
    </div>

    <!-- 跨服务聚合日志视图 -->
    <div v-if="aggregateMode" class="agg-pane">
      <div class="agg-toolbar">
        <div class="agg-search-box">
          <Search class="search-mini-icon" />
          <input
            v-model="aggQuery"
            type="search"
            autocomplete="off"
            spellcheck="false"
            placeholder="跨服务搜索关键词、服务名或 traceId…"
            class="agg-search-input"
          />
          <button v-if="aggQuery" class="search-mini-clear" @click="aggQuery = ''">×</button>
        </div>

        <select v-model="aggScope" class="select-mini" aria-label="日志会话范围">
          <option value="all">全部缓存会话</option>
          <option value="running">仅运行中服务</option>
        </select>

        <select v-model="aggLevel" class="select-mini" aria-label="日志级别过滤">
          <option value="all">全部级别</option>
          <option value="err">仅 stderr</option>
          <option value="error">仅错误行</option>
        </select>

        <select v-model="aggSort" class="select-mini" aria-label="时间排序">
          <option value="desc">最新优先</option>
          <option value="asc">时间正序</option>
        </select>

        <span class="agg-count">
          {{ aggregateStats.totalMatched }} 条命中 ({{ aggregateStats.sessionCount }} 个会话)
        </span>

        <button class="btn-ghost btn-sm agg-close-btn" @click="aggregateMode = false">返回单标签</button>
      </div>

      <div class="log-viewer agg-viewer">
        <div
          v-for="item in aggregateStats.rows"
          :key="`${item.runId}-${item.id}`"
          class="log-line agg-line"
          :class="item.ansi.lineClass"
          title="点击跳转到该服务日志"
          @click="jumpToAggregateLine(item)"
        >
          <span class="log-ts">{{ formatTime(item.ts) }}</span>
          <span class="agg-svc-tag" :class="{ running: item.isRunning }">
            {{ item.projectName ? `${item.projectName}/` : '' }}{{ item.commandName }}
          </span>
          <span :class="streamClass(item.line.stream)">{{ item.ansi.plain }}</span>
        </div>

        <div v-if="aggregateStats.rows.length === 0" class="empty-state">
          <Layers />
          <p>暂无匹配的跨服务日志</p>
          <p class="hint">可调整关键词或切换到「全部缓存会话」</p>
        </div>
      </div>

      <footer class="log-footer">
        <div class="footer-left">
          <span class="footer-dot running"></span>
          <span class="footer-item name-item">跨服务日志聚合视图</span>
          <span v-if="aggregateStats.totalMatched > aggregateStats.rows.length" class="footer-item">
            仅展示前 {{ aggregateStats.rows.length }} 条，请缩小关键词范围
          </span>
        </div>
        <div class="footer-right">
          <span class="footer-item">点击任意日志行即可跳转原服务标签</span>
        </div>
      </footer>
    </div>

    <!-- 单服务日志流主体 -->
    <div v-else class="log-body" @contextmenu.prevent="onLogContextMenu">
      <!-- 悬浮快速操作区 -->
      <div v-if="sel || activeRun" class="log-floating-controls" @contextmenu.stop>
        <div class="log-search-wrap">
          <Search class="search-mini-icon" />
          <input
            v-model="query"
            type="search"
            autocomplete="off"
            spellcheck="false"
            placeholder="过滤日志…"
            class="log-search-mini"
          />
          <button v-if="query" class="search-mini-clear" @click="query = ''">×</button>
        </div>

        <select v-model="streamFilter" class="select-mini" aria-label="按输出流筛选">
          <option value="all">全部</option>
          <option value="out">stdout</option>
          <option value="err">stderr</option>
        </select>

        <span class="ctrl-sep"></span>

        <button
          v-if="sel"
          class="btn-ghost icon-btn"
          :title="proc ? '重启' : '启动'"
          @click="proc ? onRestart() : onStart()"
        >
          <RotateCw v-if="proc" />
          <Play v-else />
        </button>

        <button
          v-if="proc"
          class="btn-ghost icon-btn is-danger"
          title="停止"
          @click="onStop"
        >
          <Square />
        </button>

        <button
          v-if="selSaveDir"
          class="btn-ghost icon-btn"
          :title="`打开产物目录 (${selSaveDir})`"
          @click="onOpenSaveDir"
        >
          <FolderOutput />
        </button>

        <button class="btn-ghost icon-btn" title="清空日志" @click="onClear">
          <Eraser />
        </button>

        <button
          class="btn-ghost icon-btn"
          :title="paused ? '恢复自动滚动' : '暂停自动滚动'"
          :class="{ 'is-accent': !paused }"
          @click="paused ? resumeAutoScroll() : (manualPaused = true)"
        >
          <Pause v-if="!paused" />
          <Play v-else />
        </button>
      </div>
      <div
        v-if="sel || activeRun"
        ref="bodyRef"
        class="log-viewer"
        @scroll="onScroll"
      >
        <template v-for="line in filteredLines" :key="line.id">
          <!-- 系统事件分割线 (已启动/退出/停止/异常) -->
          <div
            v-if="line.stream === 'sys'"
            v-memo="[line.id]"
            class="log-sys-divider"
            :class="`is-${ansiOf(line).sysKind}`"
          >
            <span class="sys-dash"></span>
            <div class="sys-badge">
              <span class="sys-dot"></span>
              <span class="sys-ts">{{ formatTime(line.ts) }}</span>
              <span class="sys-text">{{ ansiOf(line).cleanSys }}</span>
            </div>
            <span class="sys-dash"></span>
          </div>

          <!-- 常规日志行 (stdout / stderr) -->
          <div
            v-else
            v-memo="[line.id]"
            class="log-line"
            :class="ansiOf(line).lineClass"
          >
            <span class="log-ts">{{ formatTime(line.ts) }}</span>
            <span :class="streamClass(line.stream)">
              <template v-if="ansiOf(line).hasTokens">
                <template v-for="(tok, ti) in ansiOf(line).tokens" :key="ti">
                  <a
                    v-if="tok.url"
                    :href="tok.url"
                    class="log-link"
                    :style="tok.style"
                    :title="`在默认浏览器中打开 ${tok.url}`"
                    @click.stop.prevent="openBrowserUrl(tok.url)"
                  >{{ tok.text }}</a>
                  <span v-else-if="tok.style" :style="tok.style">{{ tok.text }}</span>
                  <template v-else>{{ tok.text }}</template>
                </template>
              </template>
              <template v-else>{{ ansiOf(line).plain }}</template>
            </span>
          </div>
        </template>

        <div v-if="!lines || lines.length === 0" class="empty-state">
          <Terminal />
          <p>暂无输出</p>
          <p class="hint">启动后, stdout / stderr 将逐行流式输出到这里</p>
        </div>
        <div v-else-if="filteredLines.length === 0" class="empty-state">
          <Search />
          <p>没有匹配的日志行</p>
          <p class="hint">调整搜索关键词或输出流筛选</p>
        </div>
      </div>

      <div v-else class="empty-state">
        <Terminal />
        <p>未选择进程</p>
        <p class="hint">从左侧点击一条命令查看实时终端日志</p>
      </div>

      <div v-if="(sel || activeRun) && paused && lines && lines.length > 0" class="resume-row">
        <button class="btn-secondary resume-chip" @click="resumeAutoScroll">
          自动滚动已暂停 — 点击恢复
        </button>
      </div>
    </div>

    <!-- 底部微型状态栏 (Mini Statusbar) -->
    <footer v-if="!aggregateMode && (sel || activeRun)" class="log-footer">
      <div class="footer-left">
        <span class="footer-dot" :class="status.state"></span>
        <span class="footer-item name-item">{{ sel?.command.name ?? activeRun?.commandName }}</span>
        <template v-for="pItem in footerPortItems" :key="pItem.port">
          <button
            class="footer-port-btn"
            :class="{ live: pItem.live }"
            :title="`${pItem.live ? '实时监听端口' : '命令行端口'}: http://localhost:${pItem.port} — 点击在浏览器打开`"
            @click="openBrowserUrl(`http://localhost:${pItem.port}`)"
          >
            :{{ pItem.port }}
          </button>
        </template>
        <span class="footer-sep">·</span>
        <span class="footer-item">PID {{ pid ?? "—" }}</span>
        <span class="footer-sep">·</span>
        <span class="footer-item">{{ uptime ? `运行 ${uptime}` : status.label }}</span>
      </div>

      <div class="footer-right">
        <span v-if="matchInfo" class="footer-item match-tag">{{ matchInfo }}</span>
        <span class="footer-item">缓冲区 {{ lines?.length ?? 0 }} 行</span>
        <span class="footer-sep">·</span>
        <span class="footer-item" :class="{ 'text-accent': !paused }">{{ paused ? '滚屏暂停' : '实时滚屏' }}</span>
      </div>
    </footer>

    <!-- 端口排查与清理弹窗 -->
    <div v-if="portModalOpen" class="modal-overlay" @click.self="portModalOpen = false">
      <div class="modal port-modal" role="dialog" aria-modal="true" aria-label="端口排查与占用清理">
        <div class="port-modal-header">
          <h2 class="modal-title">端口探测与占用清理</h2>
          <button class="btn-ghost icon-btn" title="关闭" @click="portModalOpen = false">
            <X />
          </button>
        </div>

        <div class="port-section">
          <div class="port-section-title">运行中 XON 服务实时监听端口</div>
          <div v-if="activePortRuns.length === 0" class="port-empty-tip">
            当前运行中的服务暂未检测到 TCP 监听端口
          </div>
          <div v-else class="active-ports-list">
            <div v-for="item in activePortRuns" :key="item.runId" class="active-port-row">
              <span
                class="active-port-name"
                title="点击跳转到该服务日志"
                @click="portModalOpen = false; aggregateMode = false; selectCommand(item.key, item.runId)"
              >
                {{ item.projectName ? `${item.projectName} / ` : '' }}{{ item.commandName }}
              </span>
              <span class="active-port-pid">PID {{ item.pid }}</span>
              <div class="active-port-badges">
                <button
                  v-for="p in item.ports"
                  :key="p"
                  class="port-chip"
                  title="点击在浏览器打开"
                  @click="openBrowserUrl(`http://localhost:${p}`)"
                >
                  :{{ p }}
                </button>
              </div>
            </div>
          </div>
        </div>

        <div class="port-section">
          <div class="port-section-title">按端口号排查与清理冲突</div>
          <form class="port-check-form" @submit.prevent="checkPortInput">
            <input
              v-model="portInput"
              type="text"
              class="input"
              placeholder="输入端口号，例如 8080"
              autocomplete="off"
            />
            <button type="submit" class="btn-primary" :disabled="portChecking">
              {{ portChecking ? "检测中…" : "检测占用" }}
            </button>
          </form>

          <div v-if="portError" class="field-error">{{ portError }}</div>

          <div v-if="portCheckedPort != null && !portError" class="port-result-box">
            <div v-if="portOccupants.length === 0" class="port-free-tip">
              端口 {{ portCheckedPort }} 当前空闲，无监听进程。
            </div>
            <div v-else class="occupant-list">
              <div v-for="occ in portOccupants" :key="`${occ.port}-${occ.pid}`" class="occupant-row">
                <div class="occupant-info">
                  <span class="occupant-proc">{{ occ.processName }}</span>
                  <span class="occupant-pid">PID {{ occ.pid }}</span>
                  <span v-if="occ.managedByXon" class="occupant-tag xon">
                    XON 托管: {{ occ.commandName }}
                  </span>
                  <span v-else class="occupant-tag ext">外部进程</span>
                </div>
                <button
                  class="btn-sm"
                  :class="occ.managedByXon ? 'btn-secondary' : 'btn-danger'"
                  @click="onKillOccupant(occ)"
                >
                  {{ occ.managedByXon ? "停止服务" : "结束进程" }}
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- 右键上下文菜单 -->
    <ContextMenu
      v-if="contextMenu.visible"
      :x="contextMenu.x"
      :y="contextMenu.y"
      :items="contextMenu.items"
      @close="contextMenu.visible = false"
    />
  </section>
</template>

<style scoped>
.logpane {
  display: flex;
  flex-direction: column;
  flex: 1;
  height: 100%;
  min-width: 0;
  background: var(--color-background);
}

/* 顶部标签栏 */
.tabs-header {
  display: flex;
  align-items: center;
  height: 35px;
  background: var(--color-card);
  border-bottom: 1px solid var(--color-divider);
  padding: 0 4px 0 0;
  box-sizing: border-box;
  flex: none;
}

.tabs-list {
  display: flex;
  flex: 1;
  min-width: 0;
  align-items: stretch;
  height: 100%;
  gap: 2px;
  overflow-x: auto;
  overflow-y: hidden;
  scrollbar-width: thin;
  scrollbar-color: rgba(216, 222, 233, 0.24) transparent;
}
.tabs-list::-webkit-scrollbar {
  height: 3px;
}
.tabs-list::-webkit-scrollbar-track {
  background: transparent;
}
.tabs-list::-webkit-scrollbar-thumb {
  background: rgba(216, 222, 233, 0.24);
  border: none;
  border-radius: 999px;
}
.tabs-list::-webkit-scrollbar-thumb:hover {
  background: rgba(216, 222, 233, 0.45);
}

.tab-item {
  display: flex;
  flex: none;
  align-items: center;
  gap: 6px;
  padding: 0 10px;
  font-size: 0.8462rem;
  font-weight: 500;
  color: var(--color-muted-foreground);
  cursor: pointer;
  border-top: 2px solid transparent;
  transition: all var(--dur-fast) var(--ease);
}
.tab-item:hover {
  color: var(--color-foreground);
  background: var(--overlay-hover);
}
.tab-item.active {
  color: var(--color-foreground);
  background: var(--color-background);
  border-top-color: var(--color-accent);
}

.tab-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--color-border);
  flex: none;
}
.tab-dot.running {
  background: var(--color-success, #A3BE8C);
  box-shadow: 0 0 5px rgba(163, 190, 140, 0.6);
}
.tab-dot.error {
  background: var(--color-destructive, #BF616A);
}

.tab-name {
  white-space: nowrap;
}

.tab-port {
  font-family: var(--font-mono);
  font-size: 0.77rem;
  color: var(--color-accent);
  opacity: 0.85;
}

.tab-close {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 14px;
  height: 14px;
  border: none;
  background: transparent;
  color: var(--color-muted-foreground);
  border-radius: var(--radius-sm);
  cursor: pointer;
  padding: 0;
  margin-left: 2px;
  opacity: 0.6;
}
.tab-close svg {
  width: 10px;
  height: 10px;
}
.tab-close:hover {
  background: var(--overlay-hover);
  opacity: 1;
  color: var(--color-foreground);
}

.log-floating-controls {
  position: absolute;
  top: 8px;
  right: 16px;
  z-index: 20;
  display: flex;
  align-items: center;
  gap: var(--space-xs);
  padding: 4px 6px;
  background: rgba(59, 66, 82, 0.9);
  backdrop-filter: blur(8px);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  box-shadow: var(--shadow-md);
  transition: background var(--dur-fast) var(--ease), border-color var(--dur-fast) var(--ease);
}
.log-floating-controls:hover,
.log-floating-controls:focus-within {
  background: var(--color-card);
  border-color: rgba(136, 192, 208, 0.45);
}
@media (prefers-reduced-transparency: reduce) {
  .log-floating-controls {
    background: var(--color-card);
    backdrop-filter: none;
  }
}

.log-search-wrap {
  display: flex;
  align-items: center;
  background: var(--input-bg);
  border: 1px solid var(--input-border);
  border-radius: var(--radius-sm);
  height: 22px;
  padding: 0 6px;
}
.search-mini-icon {
  width: 11px;
  height: 11px;
  color: var(--color-muted-foreground);
  opacity: 0.6;
  margin-right: 4px;
}
.log-search-mini {
  border: none;
  background: transparent;
  color: var(--color-foreground);
  font-family: var(--font-mono);
  font-size: 0.77rem;
  outline: none;
  width: 120px;
}
.search-mini-clear {
  border: none;
  background: transparent;
  color: var(--color-muted-foreground);
  font-size: 12px;
  cursor: pointer;
  padding: 0;
}

.select-mini {
  background: var(--input-bg);
  color: var(--color-foreground);
  border: 1px solid var(--input-border);
  border-radius: var(--radius-sm);
  height: 22px;
  font-size: 0.77rem;
  padding: 0 4px;
  outline: none;
}

.ctrl-sep {
  width: 1px;
  height: 14px;
  background: var(--color-border);
  margin: 0 2px;
}

.log-body {
  position: relative;
  flex: 1;
  min-height: 0;
}
.log-viewer {
  height: 100%;
}

.resume-row {
  position: absolute;
  left: 0;
  right: 0;
  bottom: var(--space-xl);
  display: flex;
  justify-content: center;
  pointer-events: none;
}
.resume-chip {
  pointer-events: auto;
  box-shadow: var(--shadow-md);
  font-size: 0.8462rem;
}

/* 底部状态脚标 */
.log-footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  height: 24px;
  background: var(--color-card);
  border-top: 1px solid var(--color-divider);
  padding: 0 10px;
  box-sizing: border-box;
  font: 400 0.77rem/1 var(--font-mono);
  color: var(--color-muted-foreground);
  flex: none;
  user-select: none;
}

.footer-left,
.footer-right {
  display: flex;
  align-items: center;
  gap: var(--space-sm);
}

.footer-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--color-border);
}
.footer-dot.running {
  background: var(--color-success, #A3BE8C);
  box-shadow: 0 0 5px rgba(163, 190, 140, 0.6);
}
.footer-dot.error {
  background: var(--color-destructive, #BF616A);
}

.name-item {
  color: var(--color-foreground);
  font-weight: 500;
}

.port-item {
  color: var(--color-accent);
}

.footer-sep {
  opacity: 0.4;
}

.text-accent {
  color: var(--color-accent);
}

.tabs-tools {
  display: flex;
  align-items: center;
  gap: 4px;
  padding-left: 6px;
  border-left: 1px solid var(--color-divider);
  flex: none;
}

.tabs-tool-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 7px;
  border-radius: var(--radius-sm);
  border: 1px solid transparent;
  background: transparent;
  color: var(--color-muted-foreground);
  font-size: 0.78rem;
  font-weight: 500;
  cursor: pointer;
  transition: all var(--dur-fast) var(--ease);
}

.tabs-tool-btn:hover {
  background: var(--overlay-hover);
  color: var(--color-foreground);
}

.tabs-tool-btn.active {
  background: var(--color-accent-soft-bg);
  border-color: var(--color-accent-soft-border);
  color: var(--color-accent-text);
}

.tool-btn-icon {
  width: 12px;
  height: 12px;
}

.agg-pane {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
}

.agg-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  padding: 6px 10px;
  background: var(--color-card);
  border-bottom: 1px solid var(--color-divider);
  flex: none;
}

.agg-search-box {
  display: flex;
  align-items: center;
  flex: 1;
  min-width: 180px;
  background: var(--input-bg);
  border: 1px solid var(--input-border);
  border-radius: var(--radius-sm);
  height: 24px;
  padding: 0 6px;
}

.agg-search-input {
  flex: 1;
  min-width: 0;
  border: none;
  background: transparent;
  color: var(--color-foreground);
  font-family: var(--font-mono);
  font-size: 0.8rem;
  outline: none;
}

.agg-count {
  font-family: var(--font-mono);
  font-size: 0.76rem;
  color: var(--color-muted-foreground);
}

.agg-close-btn {
  font-size: 0.78rem;
  padding: 2px 8px;
}

.agg-viewer {
  flex: 1;
  min-height: 0;
}

.agg-line {
  cursor: pointer;
}

.agg-line:hover {
  background: var(--overlay-hover);
}

.agg-svc-tag {
  display: inline-block;
  font-family: var(--font-mono);
  font-size: 0.74rem;
  padding: 0 5px;
  margin-right: 6px;
  border-radius: 3px;
  background: var(--overlay-hover);
  color: var(--color-muted-foreground);
  border: 1px solid var(--color-border);
  white-space: nowrap;
}

.agg-svc-tag.running {
  color: var(--color-success);
  border-color: rgba(163, 190, 140, 0.35);
}

.footer-port-btn {
  border: none;
  background: transparent;
  padding: 0 4px;
  font-family: var(--font-mono);
  font-size: 0.77rem;
  color: var(--color-accent);
  cursor: pointer;
  border-radius: 3px;
}

.footer-port-btn.live {
  background: var(--color-accent-soft-bg);
}

.footer-port-btn:hover {
  text-decoration: underline;
}

.port-modal {
  width: min(520px, 92vw);
  max-height: 82vh;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.port-modal-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.port-modal-header .modal-title {
  margin: 0;
}

.port-section {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.port-section-title {
  font-size: 0.82rem;
  font-weight: 600;
  color: var(--color-muted-foreground);
}

.port-empty-tip,
.port-free-tip {
  font-size: 0.82rem;
  color: var(--color-muted-foreground);
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  background: var(--input-bg);
  border: 1px solid var(--color-border);
}

.active-ports-list,
.occupant-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.active-port-row,
.occupant-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 10px;
  border-radius: var(--radius-sm);
  background: var(--input-bg);
  border: 1px solid var(--color-border);
  font-size: 0.82rem;
}

.active-port-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  cursor: pointer;
  color: var(--color-foreground);
  font-weight: 500;
}

.active-port-name:hover {
  color: var(--color-accent);
}

.active-port-pid,
.occupant-pid {
  font-family: var(--font-mono);
  font-size: 0.76rem;
  color: var(--color-muted-foreground);
}

.active-port-badges {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.port-chip {
  font-family: var(--font-mono);
  font-size: 0.76rem;
  padding: 1px 6px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--color-accent-soft-border);
  background: var(--color-accent-soft-bg);
  color: var(--color-accent-text);
  cursor: pointer;
}

.port-chip:hover {
  background: var(--color-accent);
  color: var(--color-on-accent);
}

.port-check-form {
  display: flex;
  gap: 8px;
}

.port-check-form .input {
  flex: 1;
}

.occupant-info {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.occupant-proc {
  font-weight: 600;
  color: var(--color-foreground);
}

.occupant-tag {
  font-size: 0.72rem;
  padding: 1px 6px;
  border-radius: var(--radius-sm);
}

.occupant-tag.xon {
  background: var(--color-accent-soft-bg);
  color: var(--color-accent-text);
}

.occupant-tag.ext {
  background: rgba(235, 203, 139, 0.14);
  color: var(--color-warning);
}
</style>
