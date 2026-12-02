<script setup>
// MCP 授权管理:按项目分组勾选允许 MCP 执行的命令,支持全部允许/清空与项目级三态勾选。
// 结构与方案编辑弹窗保持一致(标题栏 + 工具行 + 树画布 + 底栏)。
import { computed, onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { ChevronDown, ChevronRight, Package, X } from "lucide-vue-next";
import { applyMcpGrantChanges, commandKey, mcpCommandVersion, runningOf, store } from "../stores/app.js";

const emit = defineEmits(["close"]);

const allowAllGlobal = ref(!!store.mcp.value.allowAll);

/** key → 勾选意图;初始值来自当前授权列表 */
const checked = reactive(Object.fromEntries(
  (store.mcp.value.authorized ?? []).map(({ projectId, commandId }) =>
    [commandKey(projectId, commandId), true]),
));

const busy = ref(false);
const saveError = ref("");
const collapsedProjects = reactive(new Set());

/** 可授权的命令;无效或空命令不进入列表 */
const entries = computed(() => {
  const out = [];
  for (const project of store.config.projects ?? []) {
    const commands = (project.commands ?? [])
      .filter((command) => mcpCommandVersion(project.id, command.id) !== null)
      .map((command) => ({
        key: commandKey(project.id, command.id),
        projectId: project.id,
        commandId: command.id,
        name: command.name,
      }));
    if (commands.length > 0) {
      out.push({ projectId: project.id, name: project.name, dir: project.dir, commands });
    }
  }
  return out;
});

const totalCount = computed(() =>
  entries.value.reduce((sum, p) => sum + p.commands.length, 0));

const checkedCount = computed(() =>
  allowAllGlobal.value
    ? totalCount.value
    : entries.value.reduce((sum, p) => sum + p.commands.filter((c) => checked[c.key]).length, 0));

const anyChecked = computed(() => allowAllGlobal.value || checkedCount.value > 0);

function isCollapsed(projectId) {
  return collapsedProjects.has(projectId);
}

function toggleCollapse(projectId) {
  if (collapsedProjects.has(projectId)) collapsedProjects.delete(projectId);
  else collapsedProjects.add(projectId);
}

function expandAll() {
  collapsedProjects.clear();
}

function collapseAll() {
  for (const p of entries.value) collapsedProjects.add(p.projectId);
}

function isProjectChecked(project) {
  return project.commands.every((c) => checked[c.key]);
}

function isProjectIndeterminate(project) {
  const count = project.commands.filter((c) => checked[c.key]).length;
  return count > 0 && count < project.commands.length;
}

function toggleProject(project) {
  const next = !isProjectChecked(project);
  if (!next) allowAllGlobal.value = false;
  for (const c of project.commands) checked[c.key] = next;
}

function toggleCommand(key) {
  const next = !checked[key];
  if (!next) allowAllGlobal.value = false;
  checked[key] = next;
}

function onCommandCheckboxChange(key, event) {
  const next = !!event.target.checked;
  if (!next) allowAllGlobal.value = false;
  checked[key] = next;
}

function onToggleGlobalAllowAll(event) {
  const next = !!event.target.checked;
  allowAllGlobal.value = next;
  if (next) {
    for (const p of entries.value) for (const c of p.commands) checked[c.key] = true;
  }
}

function clearAll() {
  allowAllGlobal.value = false;
  for (const p of entries.value) for (const c of p.commands) checked[c.key] = false;
}

async function save() {
  if (busy.value) return;
  busy.value = true;
  saveError.value = "";
  try {
    const desired = [];
    if (!allowAllGlobal.value) {
      for (const p of entries.value) {
        for (const c of p.commands) {
          if (checked[c.key]) desired.push({ projectId: p.projectId, commandId: c.commandId });
        }
      }
    }
    await applyMcpGrantChanges(desired, allowAllGlobal.value);
    emit("close");
  } catch (err) {
    saveError.value = `保存授权失败：${err?.message || err}`;
  } finally {
    busy.value = false;
  }
}

/** 一键全部允许:开启全局全部允许模式(含新增命令)并立即保存 */
async function allowAll() {
  if (busy.value) return;
  allowAllGlobal.value = true;
  for (const p of entries.value) for (const c of p.commands) checked[c.key] = true;
  await save();
}

function onKeydown(e) {
  if (e.key === "Escape" && !busy.value) emit("close");
}

onMounted(() => window.addEventListener("keydown", onKeydown));
onBeforeUnmount(() => window.removeEventListener("keydown", onKeydown));
</script>

<template>
  <div class="modal-overlay">
    <div class="modal grants-modal" role="dialog" aria-modal="true" aria-label="MCP 授权管理">
      <header class="dialog-topbar">
        <h2 class="dialog-title">MCP 授权管理</h2>
        <button class="btn-ghost icon-btn" title="关闭 (Esc)" aria-label="关闭" :disabled="busy" @click="emit('close')">
          <X />
        </button>
      </header>

      <div class="action-bar">
        <label class="global-toggle">
          <input
            type="checkbox"
            :checked="allowAllGlobal"
            :disabled="busy"
            @change="onToggleGlobalAllowAll"
          />
          <span>全局全部允许（新增命令默认允许）</span>
        </label>
        <span class="count-pill">
          {{ allowAllGlobal ? `全局允许（${checkedCount} 项）` : `已选 ${checkedCount} 项` }}
        </span>
        <div class="tool-btns">
          <button
            type="button"
            class="tool-btn allow-all-btn"
            :disabled="busy || allowAllGlobal"
            @click="allowAll"
          >{{ allowAllGlobal ? '已全局允许' : '全部允许' }}</button>
          <button type="button" class="btn-ghost tool-btn" :disabled="busy || !anyChecked" @click="clearAll">清空</button>
          <span class="tool-sep"></span>
          <button type="button" class="btn-ghost tool-btn" @click="expandAll">展开</button>
          <button type="button" class="btn-ghost tool-btn" @click="collapseAll">折叠</button>
        </div>
      </div>

      <div class="tree-canvas">
        <div v-for="project in entries" :key="project.projectId" class="project-item-wrap">
          <div class="project-header" @click="toggleCollapse(project.projectId)">
            <button
              type="button"
              class="toggle-btn"
              :aria-label="isCollapsed(project.projectId) ? '展开项目' : '折叠项目'"
              @click.stop="toggleCollapse(project.projectId)"
            >
              <ChevronDown v-if="!isCollapsed(project.projectId)" class="chevron-icon" />
              <ChevronRight v-else class="chevron-icon" />
            </button>

            <label class="checkbox-wrap" @click.stop>
              <input
                type="checkbox"
                :checked="isProjectChecked(project)"
                :indeterminate="isProjectIndeterminate(project)"
                :disabled="busy"
                @change="toggleProject(project)"
              />
            </label>

            <Package class="project-icon" />
            <span class="project-name">{{ project.name }}</span>
            <span v-if="project.dir" class="project-dir" :title="project.dir">{{ project.dir }}</span>

            <span class="count-badge">
              {{ project.commands.filter((c) => checked[c.key]).length }}/{{ project.commands.length }}
            </span>
          </div>

          <div v-show="!isCollapsed(project.projectId)" class="command-list">
            <div
              v-for="command in project.commands"
              :key="command.key"
              class="cmd-row"
              :class="{ 'is-checked': !!checked[command.key] }"
              @click="toggleCommand(command.key)"
            >
              <label class="checkbox-wrap" @click.stop>
                <input
                  type="checkbox"
                  :checked="!!checked[command.key]"
                  :disabled="busy"
                  @change="onCommandCheckboxChange(command.key, $event)"
                />
              </label>
              <div class="cmd-meta">
                <span class="cmd-title">{{ command.name }}</span>
                <span v-if="runningOf(command.key)" class="running-tag">
                  <span class="dot"></span>运行中
                </span>
              </div>
            </div>
          </div>
        </div>

        <div v-if="entries.length === 0" class="canvas-empty">暂无可授权的本地命令</div>
      </div>

      <footer class="dialog-footer">
        <span v-if="saveError" class="field-error" role="alert">{{ saveError }}</span>
        <div class="footer-right">
          <button type="button" class="btn-secondary" :disabled="busy" @click="emit('close')">取消</button>
          <button type="button" class="btn-primary" :disabled="busy" @click="save">
            {{ busy ? '保存中…' : (allowAllGlobal ? '保存授权（全局允许）' : `保存授权${checkedCount > 0 ? `（${checkedCount} 项）` : ''}`) }}
          </button>
        </div>
      </footer>
    </div>
  </div>
</template>

<style scoped>
.grants-modal {
  width: min(680px, calc(100vw - 32px));
  max-height: min(840px, calc(100vh - 48px));
  display: flex;
  flex-direction: column;
  padding: 16px 20px;
  gap: 12px;
}

.dialog-topbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-md);
}

.dialog-title {
  margin: 0;
  font-size: 1.08rem;
  font-weight: 600;
  color: var(--color-foreground);
}

.action-bar {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  flex-wrap: wrap;
  gap: var(--space-sm) var(--space-md);
}

.global-toggle {
  margin-right: auto;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 0.82rem;
  color: var(--color-foreground);
  cursor: pointer;
  user-select: none;
}
.global-toggle input[type="checkbox"] {
  width: 15px;
  height: 15px;
  accent-color: var(--color-accent);
  cursor: pointer;
  margin: 0;
}

.count-pill {
  font-size: 0.77rem;
  padding: 2px 7px;
  border-radius: var(--radius-sm);
  background: var(--color-accent-soft-bg);
  color: var(--color-accent-text);
  border: 1px solid var(--color-accent-soft-border);
  font-variant-numeric: tabular-nums;
}

.tool-btns {
  display: flex;
  align-items: center;
  gap: 1px;
}

.tool-btn {
  font-size: 0.77rem;
  padding: 2px 6px;
  height: 24px;
  border-radius: var(--radius-sm);
}

.allow-all-btn {
  border: 1px solid var(--color-accent-soft-border);
  background: var(--color-accent-soft-bg);
  color: var(--color-accent-text);
  font-weight: 500;
  margin-right: 4px;
}
.allow-all-btn:hover:not(:disabled) {
  background: var(--color-accent-soft-border);
}
.allow-all-btn:disabled {
  opacity: 0.4;
}

.tool-sep {
  width: 1px;
  height: 12px;
  background: var(--color-divider);
  margin: 0 3px;
}

.tree-canvas {
  flex: 1;
  min-height: 280px;
  max-height: 500px;
  overflow-y: auto;
  border: 1px solid var(--color-border);
  border-radius: var(--radius-md);
  background: rgba(28, 33, 43, 0.45);
  padding: 8px 10px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.canvas-empty {
  color: var(--color-muted-foreground);
  font-size: 0.88rem;
  text-align: center;
  padding: var(--space-2xl) var(--space-md);
  font-style: italic;
}

.project-item-wrap {
  display: flex;
  flex-direction: column;
}

.project-header {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-radius: var(--radius-sm);
  cursor: pointer;
  user-select: none;
  transition: background var(--dur-fast) var(--ease);
}
.project-header:hover {
  background: rgba(236, 239, 244, 0.06);
}

.toggle-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: none;
  border: none;
  color: var(--color-muted-foreground);
  padding: 2px;
  cursor: pointer;
  border-radius: var(--radius-sm);
}
.toggle-btn:hover {
  color: var(--color-foreground);
  background: var(--overlay-hover);
}
.chevron-icon {
  width: 14px;
  height: 14px;
}

.checkbox-wrap {
  display: inline-flex;
  align-items: center;
  cursor: pointer;
}
.checkbox-wrap input[type="checkbox"] {
  width: 15px;
  height: 15px;
  accent-color: var(--color-accent);
  cursor: pointer;
  margin: 0;
}

.project-icon {
  width: 15px;
  height: 15px;
  color: var(--nord-9);
  flex: none;
}

.project-name {
  font-weight: 600;
  font-size: 0.92rem;
  color: var(--color-foreground);
  flex: none;
}

.project-dir {
  font-family: var(--font-mono);
  font-size: 0.76rem;
  color: var(--color-muted-foreground);
  opacity: 0.55;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 220px;
}

.count-badge {
  margin-left: auto;
  font-size: 0.77rem;
  font-variant-numeric: tabular-nums;
  color: var(--color-muted-foreground);
  background: rgba(0, 0, 0, 0.2);
  padding: 1px 7px;
  border-radius: 10px;
}

.command-list {
  margin-left: 14px;
  border-left: 1px solid rgba(236, 239, 244, 0.09);
  padding-left: 6px;
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.cmd-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 8px;
  border-radius: var(--radius-sm);
  cursor: pointer;
  transition: background var(--dur-fast) var(--ease);
}
.cmd-row:hover {
  background: rgba(236, 239, 244, 0.05);
}
.cmd-row.is-checked {
  background: rgba(136, 192, 208, 0.08);
}
.cmd-row.is-checked:hover {
  background: rgba(136, 192, 208, 0.12);
}

.cmd-meta {
  display: flex;
  align-items: center;
  gap: 8px;
}

.cmd-title {
  font-size: 0.9231rem;
  font-weight: 500;
  color: var(--color-foreground);
}

.running-tag {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 0.73rem;
  color: var(--color-success);
  background: rgba(163, 190, 140, 0.15);
  padding: 0 6px;
  border-radius: 10px;
}
.running-tag .dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--color-success);
}

.dialog-footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-md);
  padding-top: 8px;
  border-top: 1px solid var(--color-divider);
}

.footer-right {
  display: flex;
  align-items: center;
  gap: var(--space-md);
  margin-left: auto;
}
</style>
