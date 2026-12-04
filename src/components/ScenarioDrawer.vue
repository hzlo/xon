<script setup>
// 右侧可折叠运行方案抽屉: 一键启停多方案、展开子命令明细、拖拽排序与完整右键菜单。
import { computed, reactive, ref } from "vue";
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  ChevronsDownUp,
  ChevronsUpDown,
  Copy,
  PanelRightClose,
  Pencil,
  Play,
  Plus,
  RotateCw,
  Square,
  Terminal,
  Trash2,
  Zap,
} from "lucide-vue-next";
import {
  commandKey,
  confirmAction,
  duplicateScenario,
  isScenarioRunning,
  locateById,
  notify,
  removeScenario,
  reorderScenarios,
  restartCommand,
  runScenario,
  runningOf,
  selectCommand,
  startCommand,
  stopRun,
  stopScenario,
  store,
} from "../stores/app.js";
import ContextMenu from "./ContextMenu.vue";

const emit = defineEmits(["create", "edit", "close"]);

const expandedIds = reactive(new Set());
const dragOverIdx = ref(-1);
let dragSrcIdx = -1;

const contextMenu = ref({ visible: false, x: 0, y: 0, items: [] });

function openContextMenu(e, items) {
  contextMenu.value = {
    visible: true,
    x: e.clientX,
    y: e.clientY,
    items,
  };
}

const scenarios = computed(() => store.scenarios.value ?? []);

function resolvedItemsOf(scenario) {
  return (scenario.items ?? []).map((item) => {
    const key = commandKey(item.projectId, item.commandId);
    const loc = locateById(item.projectId, item.commandId);
    const run = loc ? runningOf(key) : null;
    const exit = loc && !run ? store.lastExitByCommand.get(key) : null;
    const isErr = Boolean(exit && exit.code != null && exit.code !== 0);
    return {
      key,
      delaySeconds: Number(item.delaySeconds) || 0,
      loc,
      run,
      isErr,
    };
  });
}

function statsOf(scenario) {
  const items = resolvedItemsOf(scenario);
  const total = items.length;
  const running = items.filter((it) => it.run != null).length;
  const active = isScenarioRunning(scenario) || (total > 0 && running === total);
  return { items, total, running, active };
}

const scenarioRows = computed(() =>
  scenarios.value.map((scenario) => ({
    scenario,
    ...statsOf(scenario),
  })),
);

const runningScenarioCount = computed(() => {
  let count = 0;
  for (const row of scenarioRows.value) {
    if (row.running > 0) count++;
  }
  return count;
});

const isAllExpanded = computed(() => {
  if (scenarios.value.length === 0) return false;
  return scenarios.value.every((s) => expandedIds.has(s.id));
});

function toggleExpand(id) {
  if (expandedIds.has(id)) expandedIds.delete(id);
  else expandedIds.add(id);
}

function toggleExpandAll() {
  if (isAllExpanded.value) {
    expandedIds.clear();
  } else {
    for (const s of scenarios.value) expandedIds.add(s.id);
  }
}

async function onToggleScenarioRun(scenario) {
  const { total, active } = statsOf(scenario);
  if (active) {
    await stopScenario(scenario);
    return;
  }
  if (total === 0) {
    notify(`方案「${scenario.name}」尚未包含命令`);
    return;
  }
  const n = await runScenario(scenario);
  if (n === 0) notify("方案没有启动新命令");
}

async function onStartScenario(scenario) {
  const n = await runScenario(scenario);
  if (n === 0) notify("方案没有启动新命令");
}

async function onDeleteScenario(scenario) {
  if (await confirmAction(`删除方案「${scenario.name}」?`, { title: "删除方案", danger: true })) {
    expandedIds.delete(scenario.id);
    removeScenario(scenario);
  }
}

async function onToggleItemRun(item) {
  if (!item.loc) return;
  if (item.run) {
    await stopRun(item.run.runId);
  } else {
    await startCommand(item.loc.project, item.loc.command);
    selectCommand(item.key);
  }
}

function onSelectItem(item) {
  if (!item.loc) return;
  selectCommand(item.key);
}

// ---- 拖拽重排 ----
function onDragStart(e, idx) {
  dragSrcIdx = idx;
  e.dataTransfer.effectAllowed = "move";
  e.dataTransfer.setData("text/plain", String(idx));
}

function onDragOver(e, idx) {
  if (dragSrcIdx < 0 || dragSrcIdx === idx) return;
  e.preventDefault();
  dragOverIdx.value = idx;
}

function onDrop(e, idx) {
  e.preventDefault();
  if (dragSrcIdx >= 0 && dragSrcIdx !== idx) {
    reorderScenarios(dragSrcIdx, idx);
  }
  dragSrcIdx = -1;
  dragOverIdx.value = -1;
}

function onDragEnd() {
  dragSrcIdx = -1;
  dragOverIdx.value = -1;
}

// ---- 右键菜单 ----
function onScenarioContextMenu(e, scenario, idx) {
  const { total, running, active } = statsOf(scenario);
  const expanded = expandedIds.has(scenario.id);
  const items = [];

  if (!active || running < total) {
    items.push({
      label: running > 0 ? "启动剩余项" : "启动方案",
      icon: Play,
      disabled: total === 0,
      action: () => onStartScenario(scenario),
    });
  }
  if (running > 0 || active) {
    items.push({
      label: "停止方案",
      icon: Square,
      action: () => stopScenario(scenario),
    });
  }

  items.push(
    { divider: true },
    {
      label: expanded ? "收起明细" : "展开明细",
      icon: ChevronDown,
      action: () => toggleExpand(scenario.id),
    },
    {
      label: "编辑方案…",
      icon: Pencil,
      action: () => emit("edit", scenario),
    },
    {
      label: "复制方案",
      icon: Copy,
      action: () => duplicateScenario(scenario),
    },
    { divider: true },
    {
      label: "上移",
      icon: ArrowUp,
      disabled: idx === 0,
      action: () => reorderScenarios(idx, idx - 1),
    },
    {
      label: "下移",
      icon: ArrowDown,
      disabled: idx >= scenarios.value.length - 1,
      action: () => reorderScenarios(idx, idx + 1),
    },
    { divider: true },
    {
      label: "删除方案",
      icon: Trash2,
      danger: true,
      action: () => onDeleteScenario(scenario),
    },
  );

  openContextMenu(e, items);
}

function onItemContextMenu(e, item) {
  if (!item.loc) return;
  const items = [
    {
      label: "查看日志",
      icon: Terminal,
      action: () => onSelectItem(item),
    },
    { divider: true },
  ];
  if (item.run) {
    items.push(
      {
        label: "重启命令",
        icon: RotateCw,
        action: () => restartCommand(item.loc.project, item.loc.command),
      },
      {
        label: "停止命令",
        icon: Square,
        danger: true,
        action: () => stopRun(item.run.runId),
      },
    );
  } else {
    items.push({
      label: "启动命令",
      icon: Play,
      action: () => onToggleItemRun(item),
    });
  }
  openContextMenu(e, items);
}

function onBgContextMenu(e) {
  if (e.target.closest(".scenario-card")) return;
  const items = [
    {
      label: "新建运行方案…",
      icon: Plus,
      action: () => emit("create"),
    },
  ];
  if (scenarios.value.length > 0) {
    items.push({
      label: isAllExpanded.value ? "全部折叠明细" : "全部展开明细",
      icon: isAllExpanded.value ? ChevronsDownUp : ChevronsUpDown,
      action: toggleExpandAll,
    });
  }
  items.push(
    { divider: true },
    {
      label: "收起方案栏",
      icon: PanelRightClose,
      action: () => emit("close"),
    },
  );
  openContextMenu(e, items);
}
</script>

<template>
  <div class="drawer-container">
    <header class="drawer-header">
      <div class="drawer-title">
        <Zap class="drawer-title-icon" />
        <span>运行方案</span>
        <span class="drawer-count">{{ scenarios.length }}</span>
      </div>
      <div class="drawer-actions">
        <button
          v-if="scenarios.length > 0"
          class="btn-ghost icon-btn drawer-icon-btn"
          :title="isAllExpanded ? '全部折叠明细' : '全部展开明细'"
          :aria-label="isAllExpanded ? '全部折叠明细' : '全部展开明细'"
          @click="toggleExpandAll"
        >
          <ChevronsDownUp v-if="isAllExpanded" />
          <ChevronsUpDown v-else />
        </button>
        <button
          class="btn-ghost icon-btn drawer-icon-btn"
          title="新建运行方案"
          aria-label="新建运行方案"
          @click="emit('create')"
        >
          <Plus />
        </button>
        <button
          class="btn-ghost icon-btn drawer-icon-btn"
          title="收起方案栏"
          aria-label="收起方案栏"
          @click="emit('close')"
        >
          <PanelRightClose />
        </button>
      </div>
    </header>

    <div class="drawer-scroll" @contextmenu.prevent="onBgContextMenu">
      <div v-if="scenarios.length === 0" class="empty-state drawer-empty">
        <Zap />
        <p>暂无运行方案</p>
        <p class="hint">将常用服务组合为一键方案</p>
        <button class="btn-secondary btn-sm" @click="emit('create')">
          <Plus />新建方案
        </button>
      </div>

      <div v-else class="scenario-list">
        <div
          v-for="(row, idx) in scenarioRows"
          :key="row.scenario.id"
          class="scenario-card"
          :class="{
            'is-running': row.running > 0,
            'is-drag-over': dragOverIdx === idx,
          }"
          draggable="true"
          @dragstart="onDragStart($event, idx)"
          @dragover="onDragOver($event, idx)"
          @drop="onDrop($event, idx)"
          @dragend="onDragEnd"
        >
          <div
            class="scenario-head"
            @click="toggleExpand(row.scenario.id)"
            @contextmenu.prevent.stop="onScenarioContextMenu($event, row.scenario, idx)"
          >
            <ChevronDown
              class="card-chevron"
              :class="{ expanded: expandedIds.has(row.scenario.id) }"
            />
            <span
              class="scenario-dot"
              :class="{ active: row.running > 0 }"
              aria-hidden="true"
            ></span>
            <div class="scenario-meta">
              <div class="scenario-name" :title="row.scenario.name">{{ row.scenario.name }}</div>
              <div class="scenario-sub">
                <span v-if="row.running > 0" class="sub-running">
                  {{ row.running }}/{{ row.total }} 运行中
                </span>
                <span v-else>{{ row.total }} 个命令</span>
              </div>
            </div>

            <button
              class="scenario-run-btn"
              :class="row.active ? 'is-stop' : 'is-start'"
              :disabled="!row.active && row.total === 0"
              :title="row.active ? `停止方案「${row.scenario.name}」` : `启动方案「${row.scenario.name}」`"
              @click.stop="onToggleScenarioRun(row.scenario)"
            >
              <Square v-if="row.active" :size="10" />
              <Play v-else :size="10" />
              <span>{{ row.active ? "停止" : "启动" }}</span>
            </button>
          </div>

          <div v-if="expandedIds.has(row.scenario.id)" class="scenario-items">
            <div v-if="row.items.length === 0" class="scenario-items-empty">
              未包含命令，右键编辑添加
            </div>
            <div
              v-for="item in row.items"
              :key="item.key"
              class="scenario-item-row"
              :class="{
                'is-selected': store.selectedKey.value === item.key,
                'is-missing': !item.loc,
              }"
              @click="onSelectItem(item)"
              @contextmenu.prevent.stop="onItemContextMenu($event, item)"
            >
              <span
                class="item-dot"
                :class="{
                  running: item.run != null,
                  error: item.isErr,
                }"
                aria-hidden="true"
              ></span>
              <span class="item-name" :title="item.loc ? `${item.loc.project.name} / ${item.loc.command.name}` : '命令已删除'">
                {{ item.loc ? item.loc.command.name : "已删除的命令" }}
              </span>
              <span v-if="item.loc" class="item-project" :title="item.loc.project.name">
                {{ item.loc.project.name }}
              </span>
              <span v-if="item.delaySeconds > 0" class="item-delay" :title="`延时 ${item.delaySeconds} 秒`">
                +{{ item.delaySeconds }}s
              </span>
              <button
                v-if="item.loc"
                class="btn-ghost icon-btn item-action-btn"
                :class="item.run ? 'is-danger' : 'is-accent'"
                :title="item.run ? `停止 ${item.loc.command.name}` : `启动 ${item.loc.command.name}`"
                @click.stop="onToggleItemRun(item)"
              >
                <Square v-if="item.run" :size="11" />
                <Play v-else :size="11" />
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <footer class="drawer-footer">
      <span>共 {{ scenarios.length }} 个方案</span>
      <span v-if="runningScenarioCount > 0" class="footer-running">
        <span class="running-dot"></span>
        {{ runningScenarioCount }} 个运行中
      </span>
      <span v-else>就绪</span>
    </footer>

    <ContextMenu
      v-if="contextMenu.visible"
      :x="contextMenu.x"
      :y="contextMenu.y"
      :items="contextMenu.items"
      @close="contextMenu.visible = false"
    />
  </div>
</template>

<style scoped>
.drawer-container {
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--color-card);
  user-select: none;
  position: relative;
}

.drawer-header {
  height: 35px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 var(--space-sm);
  background: var(--color-card);
  border-bottom: 1px solid var(--color-divider);
  flex: none;
  box-sizing: border-box;
}

.drawer-title {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 0.85rem;
  font-weight: 600;
  color: var(--color-foreground);
  min-width: 0;
}

.drawer-title-icon {
  width: 13px;
  height: 13px;
  color: var(--color-warning);
  flex: none;
}

.drawer-count {
  font-family: var(--font-mono);
  font-size: 0.76rem;
  font-weight: 500;
  color: var(--color-muted-foreground);
  padding: 0 5px;
  border-radius: var(--radius-sm);
  background: var(--overlay-hover);
}

.drawer-actions {
  display: flex;
  align-items: center;
  gap: 2px;
  flex: none;
}

.drawer-icon-btn {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--radius-sm);
}

.drawer-scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  padding: var(--space-sm);
}

.drawer-empty {
  padding-top: var(--space-3xl);
}

.scenario-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.scenario-card {
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: var(--input-bg);
  transition: border-color var(--dur-fast) var(--ease), background var(--dur-fast) var(--ease);
  overflow: hidden;
}

.scenario-card:hover {
  border-color: var(--color-elevated);
}

.scenario-card.is-running {
  border-color: rgba(163, 190, 140, 0.38);
  background: rgba(163, 190, 140, 0.06);
}

.scenario-card.is-drag-over {
  border-color: var(--color-accent);
  box-shadow: 0 0 0 1px var(--color-accent-glow);
}

.scenario-head {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 7px 8px;
  cursor: pointer;
}

.scenario-head:hover {
  background: var(--overlay-hover);
}

.card-chevron {
  width: 13px;
  height: 13px;
  color: var(--color-muted-foreground);
  flex: none;
  transform: rotate(-90deg);
  transition: transform var(--dur-fast) var(--ease);
}

.card-chevron.expanded {
  transform: rotate(0deg);
}

.scenario-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--color-disabled-foreground);
  flex: none;
}

.scenario-dot.active {
  background: var(--color-success);
  box-shadow: 0 0 6px rgba(163, 190, 140, 0.55);
}

.scenario-meta {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.scenario-name {
  font-size: 0.86rem;
  font-weight: 500;
  color: var(--color-foreground);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.scenario-sub {
  font-size: 0.74rem;
  color: var(--color-muted-foreground);
  font-family: var(--font-mono);
}

.sub-running {
  color: var(--color-success);
}

.scenario-run-btn {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  height: 22px;
  padding: 0 7px;
  border-radius: var(--radius-sm);
  font-size: 0.76rem;
  font-weight: 500;
  border: 1px solid transparent;
  cursor: pointer;
  flex: none;
  transition: all var(--dur-fast) var(--ease);
}

.scenario-run-btn.is-start {
  background: var(--color-accent-soft-bg);
  color: var(--color-accent-text);
  border-color: var(--color-accent-soft-border);
}

.scenario-run-btn.is-start:hover:not(:disabled) {
  background: var(--color-accent);
  color: var(--color-on-accent);
}

.scenario-run-btn.is-stop {
  background: var(--color-destructive-soft-bg);
  color: var(--color-destructive);
  border-color: var(--color-destructive-soft-border);
}

.scenario-run-btn.is-stop:hover {
  background: var(--color-destructive);
  color: #ECEFF4;
}

.scenario-run-btn:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}

.scenario-items {
  border-top: 1px solid var(--color-divider);
  padding: 4px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  background: rgba(0, 0, 0, 0.12);
}

.scenario-items-empty {
  padding: 6px 8px;
  font-size: 0.75rem;
  color: var(--color-muted-foreground);
  text-align: center;
}

.scenario-item-row {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px 6px;
  border-radius: var(--radius-sm);
  cursor: pointer;
  font-size: 0.8rem;
  transition: background var(--dur-fast) var(--ease);
}

.scenario-item-row:hover {
  background: var(--overlay-hover);
}

.scenario-item-row.is-selected {
  background: var(--overlay-selected);
}

.scenario-item-row.is-missing {
  opacity: 0.55;
  cursor: default;
}

.item-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--color-disabled-foreground);
  flex: none;
}

.item-dot.running {
  background: var(--color-success);
}

.item-dot.error {
  background: var(--color-destructive-icon);
}

.item-name {
  flex: 1;
  min-width: 0;
  color: var(--color-foreground);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.item-project {
  font-size: 0.7rem;
  color: var(--color-muted-foreground);
  background: var(--overlay-hover);
  padding: 0 4px;
  border-radius: 3px;
  max-width: 72px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  flex: none;
}

.item-delay {
  font-family: var(--font-mono);
  font-size: 0.7rem;
  color: var(--color-warning);
  flex: none;
}

.item-action-btn {
  width: 20px;
  height: 20px;
  padding: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border-radius: var(--radius-sm);
  flex: none;
  opacity: 0.75;
}

.scenario-item-row:hover .item-action-btn {
  opacity: 1;
}

.drawer-footer {
  height: 24px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 0 var(--space-sm);
  background: var(--color-card);
  border-top: 1px solid var(--color-divider);
  font-size: 0.7692rem;
  color: var(--color-muted-foreground);
  flex: none;
  box-sizing: border-box;
}

.footer-running {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--color-success);
}

.running-dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--color-success);
}
</style>
