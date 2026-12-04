<script setup>
// 应用外壳:自定义标题栏 + 工具条
// + 左侧项目树 / 中间实时终端 / 右侧可折叠运行方案抽屉,支持拖拽调整宽度。
import { computed, defineAsyncComponent, onMounted, ref, shallowRef, watch } from "vue";
import {
  ChevronDown,
  Download,
  PanelRight,
  Settings as SettingsIcon,
  Square,
  Upload,
} from "lucide-vue-next";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  addCommand,
  addProject,
  addScenario,
  commandKey,
  confirmAction,
  exportConfigToFile,
  formatDuration,
  importConfigFromFile,
  initStore,
  locateCommand,
  notify,
  removeScenario,
  selectCommand,
  selectRun,
  stopAll,
  stopRun,
  updateCommand,
  updateProject,
  updateScenario,
  updateSettings,
  store,
} from "./stores/app.js";
import { isTauri } from "./api.js";
import logoColor from "./assets/logo-color.svg";
import SidebarPane from "./components/SidebarPane.vue";
import LogPane from "./components/LogPane.vue";
import ScenarioDrawer from "./components/ScenarioDrawer.vue";

import { checkUpdate } from "./updater.js";

const EditDialog = defineAsyncComponent(() => import("./components/EditDialog.vue"));
const SettingsDialog = defineAsyncComponent(() => import("./components/SettingsDialog.vue"));
const ScenarioDialog = defineAsyncComponent(() => import("./components/ScenarioDialog.vue"));
const ConfirmDialog = defineAsyncComponent(() => import("./components/ConfirmDialog.vue"));
const ToastStack = defineAsyncComponent(() => import("./components/ToastStack.vue"));
const UpdateDialog = defineAsyncComponent(() => import("./components/UpdateDialog.vue"));

import pkg from "../package.json";

// shallowRef:Update 内部用私有字段,深度代理会让 downloadAndInstall 的 this 变成 Proxy 而报错
const activeUpdate = shallowRef(null);
const currentAppVersion = pkg.version;

// ---- 窗口控制(自定义标题栏;浏览器预览下不渲染) ----
const appWindow = isTauri ? getCurrentWindow() : null;
const isMaximized = ref(false);

async function toggleMaximize() {
  if (!appWindow) return;
  await appWindow.toggleMaximize();
  isMaximized.value = await appWindow.isMaximized();
}

function onTitlebarDblClick(e) {
  if (e.target.hasAttribute("data-tauri-drag-region")) {
    toggleMaximize();
  }
}

onMounted(() => {
  initStore();

  if (appWindow) {
    appWindow.isMaximized().then((m) => {
      isMaximized.value = m;
    });
    appWindow.onResized(async () => {
      isMaximized.value = await appWindow.isMaximized();
    });
  }

  // 启动 4 秒后静默检查更新(首屏轻量加载)
  setTimeout(async () => {
    try {
      const u = await checkUpdate();
      if (u) {
        activeUpdate.value = u;
      }
    } catch {
      // 静默检查，忽略错误
    }
  }, 4000);
});

const logoSrc = computed(() => logoColor);

function readStoredBool(key, fallback) {
  try {
    const raw = localStorage.getItem(key);
    if (raw === "true") return true;
    if (raw === "false") return false;
  } catch {
    // 忽略存储异常
  }
  return fallback;
}

function readStoredWidth(key, fallback, min, max) {
  try {
    const n = Number(localStorage.getItem(key));
    if (Number.isFinite(n) && n >= min && n <= max) return n;
  } catch {
    // 忽略存储异常
  }
  return fallback;
}

function writeStorage(key, value) {
  try {
    localStorage.setItem(key, String(value));
  } catch {
    // 忽略存储异常
  }
}

// ---- 面板分隔条 ----
const SIDEBAR_MIN = 240;
const SIDEBAR_MAX = 640;
const sidebarWidth = ref(360);

const DRAWER_MIN = 210;
const DRAWER_MAX = 420;
const scenarioDrawerOpen = ref(readStoredBool("xon.scenarioDrawerOpen", true));
const scenarioDrawerWidth = ref(readStoredWidth("xon.scenarioDrawerWidth", 256, DRAWER_MIN, DRAWER_MAX));

function setScenarioDrawerOpen(open) {
  scenarioDrawerOpen.value = open;
  writeStorage("xon.scenarioDrawerOpen", open);
}

function toggleScenarioDrawer() {
  setScenarioDrawerOpen(!scenarioDrawerOpen.value);
}

function startColumnResize(e, widthRef, min, max, sign, persistKey = "") {
  e.preventDefault();
  const startX = e.clientX;
  const startWidth = widthRef.value;
  const target = e.currentTarget;
  target.setPointerCapture(e.pointerId);

  const onMove = (ev) => {
    widthRef.value = Math.min(max, Math.max(min, startWidth + (ev.clientX - startX) * sign));
  };
  const onUp = () => {
    target.removeEventListener("pointermove", onMove);
    target.removeEventListener("pointerup", onUp);
    if (persistKey) writeStorage(persistKey, widthRef.value);
  };
  target.addEventListener("pointermove", onMove);
  target.addEventListener("pointerup", onUp);
}

function handleSplitterKey(e, widthRef, min, max, sign, persistKey = "") {
  if (e.key === "ArrowLeft") {
    widthRef.value = Math.min(max, Math.max(min, widthRef.value - 16 * sign));
  } else if (e.key === "ArrowRight") {
    widthRef.value = Math.min(max, Math.max(min, widthRef.value + 16 * sign));
  } else {
    return;
  }
  if (persistKey) writeStorage(persistKey, widthRef.value);
  e.preventDefault();
}

function onSplitterPointerdown(e) {
  startColumnResize(e, sidebarWidth, SIDEBAR_MIN, SIDEBAR_MAX, 1);
}

function onSplitterKeydown(e) {
  handleSplitterKey(e, sidebarWidth, SIDEBAR_MIN, SIDEBAR_MAX, 1);
}

function onDrawerSplitterPointerdown(e) {
  startColumnResize(e, scenarioDrawerWidth, DRAWER_MIN, DRAWER_MAX, -1, "xon.scenarioDrawerWidth");
}

function onDrawerSplitterKeydown(e) {
  handleSplitterKey(e, scenarioDrawerWidth, DRAWER_MIN, DRAWER_MAX, -1, "xon.scenarioDrawerWidth");
}

// ---- 新建 / 编辑对话框(项目、命令;mode 区分新建/编辑) ----
const dialog = ref(null);

function openCreate(payload) {
  dialog.value = { kind: payload.kind, mode: "create", project: payload.project ?? null };
}

function openEdit(payload) {
  dialog.value = { ...payload, mode: "edit" };
}

function closeDialog() {
  dialog.value = null;
}

const dialogTitle = computed(() => {
  const d = dialog.value;
  if (!d) return "";
  if (d.mode === "edit") {
    return d.kind === "command" ? "编辑命令" : "编辑项目";
  }
  return d.kind === "command"
    ? (d.project ? `在「${d.project.name}」中新建命令` : "新建命令")
    : "新建项目";
});

const dialogInitial = computed(() => {
  const d = dialog.value;
  if (!d || d.mode !== "edit") return {};
  return d.command ?? d.project ?? {};
});

function submitDialog(form) {
  const d = dialog.value;
  if (!d) return;
  if (d.kind === "project") {
    if (d.mode === "edit") updateProject(d.project, form);
    else addProject(form);
  } else if (d.kind === "command") {
    if (d.mode === "edit") {
      updateCommand(d.command, form);
      selectCommand(commandKey(d.project.id, d.command.id));
    } else {
      const cmd = addCommand(d.project, form);
      selectCommand(commandKey(d.project.id, cmd.id));
    }
  }
  closeDialog();
}

// ---- 设置对话框 ----
const settingsOpen = ref(false);

function submitSettings(form) {
  updateSettings(form);
  settingsOpen.value = false;
}

// ---- 运行方案弹窗 ----
const scenarioOpen = ref(null); // null = 关闭; {} = 新建; {scenario} = 编辑

function openNewScenario() {
  scenarioOpen.value = {};
}

function openEditScenario(scenario) {
  scenarioOpen.value = scenario ? { scenario } : {};
}

// ---- 运行中命令监控 & 悬停菜单 ----
const runningMenuOpen = ref(false);
let runningMenuTimer = null;

function onRunningMouseEnter() {
  if (store.runningCount.value === 0) return;
  clearTimeout(runningMenuTimer);
  runningMenuOpen.value = true;
}

function onRunningMouseLeave() {
  clearTimeout(runningMenuTimer);
  runningMenuTimer = setTimeout(() => {
    runningMenuOpen.value = false;
  }, 220);
}

watch(
  () => store.runningCount.value,
  (cnt) => {
    if (cnt === 0) runningMenuOpen.value = false;
  },
);

const runningList = computed(() => {
  const result = [];
  for (const entry of store.running.values()) {
    const loc = locateCommand(entry.key);
    result.push({
      runId: entry.runId,
      pid: entry.pid,
      commandName: entry.commandName,
      projectName: loc?.project?.name || "未知项目",
      cmd: loc?.command?.cmd || "",
      startedAtMs: entry.startedAtMs,
    });
  }
  return result;
});

function submitScenario(form) {
  const editing = scenarioOpen.value?.scenario;
  if (editing) updateScenario(editing, form.name, form.items);
  else addScenario(form.name, form.items);
  scenarioOpen.value = null;
}

async function onDeleteScenario() {
  const s = scenarioOpen.value?.scenario;
  if (!s) return;
  if (await confirmAction(`删除方案「${s.name}」?`, { title: "删除方案", danger: true })) {
    removeScenario(s);
    scenarioOpen.value = null;
  }
}

// ---- 导入 / 导出 ----
async function onExport() {
  try {
    if (await exportConfigToFile()) notify("配置已导出");
  } catch (err) {
    notify(`导出失败: ${err?.message || err}`);
  }
}

async function onImport() {
  try {
    if (await importConfigFromFile()) notify("配置已导入");
  } catch (err) {
    notify(`导入失败: ${err?.message || err}`);
  }
}
</script>

<template>
  <div class="app">
    <header class="titlebar" data-tauri-drag-region @dblclick="onTitlebarDblClick">
      <!-- 左侧：品牌 Logo 与名称 -->
      <div class="brand-group" data-tauri-drag-region>
        <img class="brand-logo" :src="logoSrc" alt="XON" draggable="false" />
        <span class="brand-name">XON</span>
      </div>

      <span class="spacer drag-fill" data-tauri-drag-region></span>

      <!-- 右侧：方案抽屉开关、全局监控与设置 -->
      <div class="titlebar-right" data-tauri-drag-region>
        <button
          class="drawer-toggle-btn"
          :class="{ active: scenarioDrawerOpen }"
          :title="scenarioDrawerOpen ? '收起运行方案栏' : '展开运行方案栏'"
          @click="toggleScenarioDrawer"
        >
          <PanelRight class="drawer-toggle-icon" />
          <span>方案栏</span>
        </button>
        <!-- 运行中指示器与悬停浮层 -->
        <div
          class="running-wrapper"
          @mouseenter="onRunningMouseEnter"
          @mouseleave="onRunningMouseLeave"
        >
          <div
            class="running-chip"
            :class="{ active: store.runningCount.value > 0, clickable: store.runningCount.value > 0 }"
            :title="store.runningCount.value > 0 ? '移入展开运行中命令' : '暂无运行中命令'"
          >
            <span class="dot" aria-hidden="true"></span>
            <span>{{ store.runningCount.value }} 运行中</span>
            <ChevronDown v-if="store.runningCount.value > 0" class="running-arrow" />
          </div>

          <!-- 运行中命令下拉浮层 -->
          <div
            v-if="runningMenuOpen && store.runningCount.value > 0"
            class="running-dropdown-popover"
          >
            <div class="running-popover-header">
              <span class="popover-title">运行中命令 ({{ store.runningCount.value }})</span>
              <button
                class="popover-stop-all-btn"
                title="停止全部运行中命令"
                @click="stopAll"
              >
                <Square :size="10" />
                <span>全部停止</span>
              </button>
            </div>

            <div class="running-items-list">
              <div
                v-for="item in runningList"
                :key="item.runId"
                class="running-item"
                :class="{ 'is-selected': store.selectedRun.value?.runId === item.runId }"
                @click="selectRun(item.runId)"
              >
                <span class="status-dot running" aria-hidden="true">
                  <span class="dot-inner"></span>
                </span>

                <div class="item-meta">
                  <div class="item-top">
                    <span class="item-name" :title="item.commandName">{{ item.commandName }}</span>
                    <span class="item-project" :title="item.projectName">{{ item.projectName }}</span>
                  </div>
                  <div class="item-bottom">
                    <span class="item-uptime">{{ formatDuration(store.now.value - item.startedAtMs) }}</span>
                    <span class="item-pid">PID {{ item.pid }}</span>
                    <span v-if="item.cmd" class="item-cmd" :title="item.cmd">{{ item.cmd }}</span>
                  </div>
                </div>

                <button
                  class="item-stop-btn"
                  :title="`停止 ${item.commandName}`"
                  @click.stop="stopRun(item.runId)"
                >
                  <Square :size="11" />
                </button>
              </div>
            </div>
          </div>
        </div>

        <!-- 全部停止按钮 (运行中 > 0 时常驻展示于右侧) -->
        <button
          v-if="store.runningCount.value > 0"
          class="btn-stop-all"
          title="停止全部运行中命令"
          @click="stopAll"
        >
          <Square :size="11" />
          <span>全部停止</span>
        </button>

        <button class="btn-ghost icon-btn" title="导出配置" aria-label="导出配置" @click="onExport"><Download /></button>
        <button class="btn-ghost icon-btn" title="导入配置" aria-label="导入配置" @click="onImport"><Upload /></button>
        <button class="btn-ghost icon-btn" title="设置" aria-label="设置" @click="settingsOpen = true"><SettingsIcon /></button>
      </div>

      <div v-if="appWindow" class="win-controls">
        <button class="win-btn" aria-label="最小化" title="最小化" @click="appWindow.minimize()">
          <svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
            <path d="M0 5H10" stroke="currentColor" stroke-width="1.2" />
          </svg>
        </button>
        <button
          class="win-btn"
          :aria-label="isMaximized ? '还原' : '最大化'"
          :title="isMaximized ? '还原' : '最大化'"
          @click="toggleMaximize"
        >
          <!-- 还原: 两个交叠方框 -->
          <svg v-if="isMaximized" width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
            <path d="M2.5 2V0.75H9.25V7.5H8" stroke="currentColor" stroke-width="1.1" />
            <rect x="0.75" y="2.5" width="6.75" height="6.75" stroke="currentColor" stroke-width="1.1" />
          </svg>
          <!-- 最大化: 单个矩形方框 -->
          <svg v-else width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
            <rect x="0.75" y="0.75" width="8.5" height="8.5" stroke="currentColor" stroke-width="1.1" />
          </svg>
        </button>
        <button class="win-btn win-close" aria-label="关闭窗口" title="关闭" @click="appWindow.close()">
          <svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
            <path d="M1 1L9 9M9 1L1 9" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" />
          </svg>
        </button>
      </div>
    </header>

    <div v-if="store.loadError.value" class="load-error-banner" role="alert">
      <span>配置加载失败，自动保存已禁用（原文件未被覆盖）：{{ store.loadError.value }}</span>
    </div>

    <main class="workspace">
      <aside class="sidebar" :style="{ width: `${sidebarWidth}px` }" aria-label="项目分组">
        <SidebarPane @edit="openEdit" @create="openCreate" />
      </aside>

      <div
        class="splitter"
        role="separator"
        aria-orientation="vertical"
        aria-label="拖拽或用左右方向键调整面板宽度"
        :aria-valuenow="sidebarWidth"
        :aria-valuemin="SIDEBAR_MIN"
        :aria-valuemax="SIDEBAR_MAX"
        tabindex="0"
        @pointerdown="onSplitterPointerdown"
        @keydown="onSplitterKeydown"
      ></div>

      <LogPane />

      <template v-if="scenarioDrawerOpen">
        <div
          class="splitter"
          role="separator"
          aria-orientation="vertical"
          aria-label="拖拽或用左右方向键调整方案栏宽度"
          :aria-valuenow="scenarioDrawerWidth"
          :aria-valuemin="DRAWER_MIN"
          :aria-valuemax="DRAWER_MAX"
          tabindex="0"
          @pointerdown="onDrawerSplitterPointerdown"
          @keydown="onDrawerSplitterKeydown"
        ></div>

        <aside
          class="right-drawer"
          :style="{ width: `${scenarioDrawerWidth}px` }"
          aria-label="运行方案"
        >
          <ScenarioDrawer
            @create="openNewScenario"
            @edit="openEditScenario"
            @close="setScenarioDrawerOpen(false)"
          />
        </aside>
      </template>
    </main>

    <EditDialog
      v-if="dialog"
      :key="dialog.command?.id ?? dialog.project?.id ?? dialog.kind"
      :kind="dialog.kind"
      :title="dialogTitle"
      :initial="dialogInitial"
      :mcp-project-id="dialog.kind === 'command' && dialog.mode === 'edit' ? dialog.project.id : ''"
      :defaults="{
        dir: dialog.project?.dir ?? dialog.parentGroup?.projects?.[0]?.dir ?? '',
        saveDir: dialog.project?.saveDir ?? '',
        sshHost: dialog.project?.sshHost ?? '',
        gitTunnel: dialog.project?.gitTunnel ?? '',
        remoteSaveDir: dialog.project?.remoteSaveDir ?? '',
        remotePublicUrl: dialog.project?.remotePublicUrl ?? '',
      }"
      @submit="submitDialog"
      @cancel="closeDialog"
    />

    <SettingsDialog
      v-if="settingsOpen"
      :initial="store.config.settings"
      :version="currentAppVersion"
      @submit="submitSettings"
      @cancel="settingsOpen = false"
      @show-update="(u) => { activeUpdate = u; settingsOpen = false; }"
    />

    <UpdateDialog
      v-if="activeUpdate"
      :update="activeUpdate"
      :current-version="currentAppVersion"
      @close="activeUpdate = null"
    />

    <ConfirmDialog />
    <ToastStack />
    <ScenarioDialog
      v-if="scenarioOpen"
      :key="scenarioOpen.scenario?.id ?? 'new'"
      :initial="scenarioOpen.scenario ?? null"
      @submit="submitScenario"
      @cancel="scenarioOpen = null"
      @pick="(s) => (scenarioOpen = s ? { scenario: s } : {})"
      @delete="onDeleteScenario"
    />
  </div>
</template>

<style scoped>
.app {
  display: flex;
  flex-direction: column;
  height: 100%;
}

.load-error-banner {
  flex: none;
  padding: 6px var(--space-md);
  font-size: 0.8rem;
  color: var(--color-destructive);
  background: var(--color-destructive-soft-bg);
  border-bottom: 1px solid var(--color-destructive-soft-border);
  user-select: text;
}

.titlebar {
  position: relative;
  z-index: 100;
  display: flex;
  align-items: center;
  padding-left: var(--space-md);
  height: 38px;
  background: var(--glass-panel-bg);
  backdrop-filter: var(--glass-blur);
  -webkit-backdrop-filter: var(--glass-blur);
  border-bottom: 1px solid var(--glass-border);
  box-shadow: var(--glass-highlight);
  flex: none;
  user-select: none;
}

.brand-group {
  display: flex;
  align-items: center;
  gap: 8px;
}

.brand-logo {
  height: 20px;
  width: auto;
  flex: none;
  pointer-events: none;
}

.brand-name {
  font-weight: 600;
  font-size: 0.95rem;
  letter-spacing: 0.05em;
  color: var(--color-foreground);
}

.spacer {
  flex: 1;
  align-self: stretch;
}

.drawer-toggle-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 9px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--color-border);
  background: var(--overlay-hover);
  color: var(--color-muted-foreground);
  font: 500 0.82rem var(--font-ui);
  cursor: pointer;
  transition: all var(--dur-fast) var(--ease);
}
.drawer-toggle-btn:hover {
  color: var(--color-foreground);
  border-color: var(--color-elevated);
}
.drawer-toggle-btn.active {
  color: var(--color-accent-text);
  border-color: var(--color-accent-soft-border);
  background: var(--color-accent-soft-bg);
}
.drawer-toggle-icon {
  width: 13px;
  height: 13px;
}

.titlebar-right {
  display: flex;
  align-items: center;
  gap: var(--space-xs);
}

/* 运行中监控区域 & 悬停菜单 */
.running-wrapper {
  position: relative;
  display: inline-flex;
  align-items: center;
}

.running-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 2px 9px;
  border-radius: var(--radius-sm);
  font: 500 0.82rem/1.6 var(--font-ui);
  color: var(--color-muted-foreground);
  border: 1px solid var(--color-border);
  background: var(--overlay-hover);
  transition: all var(--dur-fast) var(--ease);
}
.running-chip.clickable {
  cursor: pointer;
  user-select: none;
}
.running-chip .dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--color-muted-foreground);
}
.running-chip.active {
  color: var(--color-accent-text);
  border-color: var(--color-accent-soft-border);
  background: var(--color-accent-soft-bg);
}
.running-chip.active .dot {
  background: var(--color-success, #A3BE8C);
  box-shadow: 0 0 6px rgba(163, 190, 140, 0.6);
}
.running-arrow {
  width: 10px;
  height: 10px;
  opacity: 0.7;
  transition: transform var(--dur-fast) var(--ease);
}
.running-wrapper:hover .running-arrow {
  transform: rotate(180deg);
}

/* 右侧全部停止按钮 */
.btn-stop-all {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 2px 8px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--color-destructive-soft-border);
  background: var(--color-destructive-soft-bg);
  color: var(--color-destructive);
  font: 500 0.8rem var(--font-ui);
  cursor: pointer;
  transition: all var(--dur-fast) var(--ease);
}
.btn-stop-all:hover {
  background: var(--color-destructive);
  color: #ECEFF4;
  border-color: var(--color-destructive);
}

/* 运行中命令悬停展开浮层 */
.running-dropdown-popover {
  position: absolute;
  top: 100%;
  right: 0;
  margin-top: 6px;
  width: 320px;
  background: var(--color-card);
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  box-shadow: 0 12px 36px rgba(0, 0, 0, 0.55), 0 2px 8px rgba(0, 0, 0, 0.3);
  z-index: 1000;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}
/* 鼠标跨越缝隙防丢失桥梁 */
.running-dropdown-popover::before {
  content: "";
  position: absolute;
  top: -8px;
  left: 0;
  right: 0;
  height: 8px;
}

.running-popover-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 6px 10px;
  border-bottom: 1px solid var(--color-divider);
  background: var(--color-bg-alt);
}
.popover-title {
  font-size: 0.78rem;
  font-weight: 600;
  color: var(--color-muted-foreground);
}
.popover-stop-all-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 6px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--color-destructive-soft-border);
  background: var(--color-destructive-soft-bg);
  color: var(--color-destructive);
  font-size: 0.74rem;
  font-weight: 500;
  cursor: pointer;
  transition: all var(--dur-fast) var(--ease);
}
.popover-stop-all-btn:hover {
  background: var(--color-destructive);
  color: #ECEFF4;
}

.running-items-list {
  max-height: 280px;
  overflow-y: auto;
  padding: 4px;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.running-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-radius: var(--radius-sm);
  background: transparent;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease);
}
.running-item:hover {
  background: var(--overlay-hover);
}
.running-item.is-selected {
  background: var(--overlay-selected);
}

.item-meta {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.item-top {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.item-name {
  font-size: 0.84rem;
  font-weight: 500;
  color: var(--color-foreground);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.item-project {
  font-size: 0.72rem;
  color: var(--color-muted-foreground);
  background: var(--overlay-hover);
  padding: 1px 4px;
  border-radius: 3px;
  white-space: nowrap;
  flex-shrink: 0;
}

.item-bottom {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 0.73rem;
  color: var(--color-muted-foreground);
  font-family: var(--font-mono);
  min-width: 0;
}

.item-uptime {
  color: var(--color-success, #A3BE8C);
  flex-shrink: 0;
}

.item-pid {
  opacity: 0.75;
  flex-shrink: 0;
}

.item-cmd {
  opacity: 0.6;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  flex: 1;
  min-width: 0;
}

.item-stop-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  border-radius: var(--radius-sm);
  border: none;
  background: transparent;
  color: var(--color-muted-foreground);
  cursor: pointer;
  flex-shrink: 0;
  transition: all var(--dur-fast) var(--ease);
}
.item-stop-btn:hover {
  background: var(--color-destructive-soft-bg);
  color: var(--color-destructive);
}

/* 窗口控制按钮:贴右缘、占满标题栏高度、精致极简风格 */
.win-controls {
  display: flex;
  align-self: stretch;
  flex: none;
  -webkit-app-region: no-drag;
}
.win-btn {
  width: 44px;
  height: 100%;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: transparent;
  border: none;
  color: var(--color-muted-foreground);
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease), color var(--dur-fast) var(--ease);
}
.win-btn svg {
  pointer-events: none;
}
.win-btn:hover {
  background: rgba(255, 255, 255, 0.08);
  color: var(--color-foreground);
}
.win-btn:active {
  background: rgba(255, 255, 255, 0.14);
}
.win-close:hover {
  background: #e81123 !important;
  color: #ffffff !important;
}
.win-close:active {
  background: #c42b1c !important;
  color: #ffffff !important;
}

.workspace {
  display: flex;
  flex: 1;
  min-height: 0;
}

.sidebar,
.right-drawer {
  flex: none;
  background: var(--color-card);
  min-width: 0;
  overflow: hidden;
}

.splitter {
  flex: none;
  width: 1px;
  background: var(--color-divider);
  cursor: col-resize;
  position: relative;
  z-index: 10;
  transition: background var(--dur-fast) var(--ease);
}
.splitter::before {
  content: "";
  position: absolute;
  top: 0;
  bottom: 0;
  left: -3px;
  right: -3px;
  cursor: col-resize;
}
.splitter:hover,
.splitter:focus-visible {
  background: var(--color-accent);
  box-shadow: 0 0 6px var(--color-accent-glow);
}
</style>
