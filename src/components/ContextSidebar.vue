<script setup lang="ts">
import { computed, onUnmounted, ref } from "vue";
import { Coffee, Globe, GripVertical, Package, Pin, Plus } from "lucide-vue-next";
import { useAppStore } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";
import type { Project } from "@/ipc/types";

const store = useAppStore();
const deployStore = useDeployStore();
const emit = defineEmits<{ (e: "add-project"): void }>();

const mode = computed<"monitor" | "project" | null>(() => {
  if (store.view.kind === "monitor") return "monitor";
  if (store.view.kind === "project") return "project";
  return null;
});

/** 将项目拆分为置顶区与普通区，各组内独立排序 */
const pinnedProjects = computed(() => store.projects.filter((p) => p.pinned));
const unpinnedProjects = computed(() => store.projects.filter((p) => !p.pinned));

type ProjectVisualKind = "pkg" | "java" | "web";

function projectVisualKind(p: Project): ProjectVisualKind {
  if (p.source_type === "package" || p.type === "package") return "pkg";
  if (p.type === "java") return "java";
  return "web";
}

function projectTypeBadge(p: Project): string {
  const kind = projectVisualKind(p);
  if (kind === "pkg") return "成品包";
  if (kind === "java") return "Java";
  return "前端";
}

function projectServerName(projectId: number): string {
  const target = store.getProjectTarget(projectId);
  if (target) {
    const srv = store.servers.find((s) => s.id === target.serverId);
    if (srv) return srv.name;
  }
  return store.servers[0]?.name ?? "未选服务器";
}

function projectDotClass(id: number): string {
  if (deployStore.getState(id).running) return "blue pulse";
  const st = store.projectStatus[id];
  if (st === "success") return "green";
  if (st === "failed") return "red";
  if (st === "cancelled") return "yellow";
  return "gray";
}

function serverCpu(id: number): number | null {
  return store.serverCpuCache[id] ?? null;
}

function serverDotClass(id: number): string {
  const cpu = serverCpu(id);
  if (cpu !== null) {
    if (cpu >= 85) return "red pulse";
    if (cpu >= 70) return "yellow pulse";
    return "green pulse";
  }
  const t = store.serverTests[id]?.result;
  if (t?.ok) return "green";
  if (t && !t.ok) return "red";
  return store.monitorServerId === id ? "blue" : "gray";
}

/* ==================== 置顶与 Pointer Events 拖拽排序 ==================== */
// NOTE: Tauri v2 默认开启原生 dragDropEnabled，HTML5 draggable 在 Windows WebView2 下会被拦截，
// 因此使用 Pointer Events 实现列表内拖拽排序，既不与外部文件拖入冲突，也更顺滑。

const DRAG_THRESHOLD_PX = 5;

const draggingId = ref<number | null>(null);
const draggingPinned = ref(false);
const dropTargetId = ref<number | null>(null);
const dropPosition = ref<"before" | "after" | null>(null);

let pendingDrag: { id: number; pinned: boolean; startX: number; startY: number } | null = null;
/** 刚刚完成一次拖拽时抑制随后触发的 click，避免拖拽结束误切换项目 */
let suppressNextClick = false;
const itemElements = new Map<number, HTMLElement>();

function setProjectItemEl(id: number, el: unknown) {
  if (el instanceof HTMLElement) {
    itemElements.set(id, el);
  } else {
    itemElements.delete(id);
  }
}

function resetDragState() {
  pendingDrag = null;
  draggingId.value = null;
  dropTargetId.value = null;
  dropPosition.value = null;
  document.body.style.cursor = "";
  window.removeEventListener("pointermove", onPointerMove);
  window.removeEventListener("pointerup", onPointerUp);
  window.removeEventListener("pointercancel", onPointerCancel);
}

function onProjectPointerDown(p: Project, e: PointerEvent) {
  if (e.button !== 0) return;
  pendingDrag = {
    id: p.id,
    pinned: p.pinned,
    startX: e.clientX,
    startY: e.clientY,
  };
  window.addEventListener("pointermove", onPointerMove);
  window.addEventListener("pointerup", onPointerUp);
  window.addEventListener("pointercancel", onPointerCancel);
}

function onPointerMove(e: PointerEvent) {
  if (!pendingDrag) return;
  if (draggingId.value === null) {
    const dx = e.clientX - pendingDrag.startX;
    const dy = e.clientY - pendingDrag.startY;
    if (Math.hypot(dx, dy) < DRAG_THRESHOLD_PX) return;
    draggingId.value = pendingDrag.id;
    draggingPinned.value = pendingDrag.pinned;
    document.body.style.cursor = "grabbing";
  }

  // 仅在同组（置顶区 / 普通区）内计算落点
  const group = draggingPinned.value ? pinnedProjects.value : unpinnedProjects.value;
  let matchedId: number | null = null;
  let matchedPos: "before" | "after" | null = null;

  for (const item of group) {
    const el = itemElements.get(item.id);
    if (!el) continue;
    const rect = el.getBoundingClientRect();
    if (e.clientY >= rect.top - 4 && e.clientY <= rect.bottom + 4) {
      matchedId = item.id;
      matchedPos = e.clientY < rect.top + rect.height / 2 ? "before" : "after";
      break;
    }
  }

  // 拖到分组边界外时吸附到首项之前或末项之后
  if (matchedId === null && group.length > 0) {
    const firstEl = itemElements.get(group[0].id);
    const lastEl = itemElements.get(group[group.length - 1].id);
    if (firstEl && e.clientY < firstEl.getBoundingClientRect().top) {
      matchedId = group[0].id;
      matchedPos = "before";
    } else if (lastEl && e.clientY > lastEl.getBoundingClientRect().bottom) {
      matchedId = group[group.length - 1].id;
      matchedPos = "after";
    }
  }

  if (matchedId === draggingId.value) {
    dropTargetId.value = null;
    dropPosition.value = null;
  } else {
    dropTargetId.value = matchedId;
    dropPosition.value = matchedPos;
  }
}

async function onPointerUp() {
  const srcId = draggingId.value;
  const targetId = dropTargetId.value;
  const pos = dropPosition.value;
  const isPinnedGroup = draggingPinned.value;
  const didDrag = srcId !== null;

  resetDragState();

  if (didDrag) {
    suppressNextClick = true;
    setTimeout(() => {
      suppressNextClick = false;
    }, 0);
  }

  if (srcId === null || targetId === null || pos === null || srcId === targetId) {
    return;
  }

  const groupIds = (isPinnedGroup ? pinnedProjects.value : unpinnedProjects.value).map((p) => p.id);
  const fromIdx = groupIds.indexOf(srcId);
  if (fromIdx < 0) return;

  groupIds.splice(fromIdx, 1);
  const targetIdx = groupIds.indexOf(targetId);
  if (targetIdx < 0) return;

  const insertIdx = pos === "before" ? targetIdx : targetIdx + 1;
  groupIds.splice(insertIdx, 0, srcId);

  const orderedIds = isPinnedGroup
    ? [...groupIds, ...unpinnedProjects.value.map((p) => p.id)]
    : [...pinnedProjects.value.map((p) => p.id), ...groupIds];

  await store.reorderProjects(orderedIds);
}

function onPointerCancel() {
  resetDragState();
}

function onProjectClick(id: number) {
  if (suppressNextClick) return;
  store.openProject(id);
}

async function onTogglePin(id: number) {
  await store.toggleProjectPin(id);
}

onUnmounted(() => {
  resetDragState();
  itemElements.clear();
});
</script>

<template>
  <aside
    v-if="mode"
    class="context-pane"
    :class="{ collapsed: store.sidebarCollapsed }"
    aria-label="上下文列表"
  >
    <!-- 实时监控模式：服务器节点列表 -->
    <template v-if="mode === 'monitor'">
      <div class="ctx-head">
        <span>服务器节点</span>
        <button
          type="button"
          class="ctx-add"
          title="管理服务器"
          aria-label="管理服务器"
          @click="store.view = { kind: 'servers' }"
        >
          <Plus :size="16" :stroke-width="2.2" />
        </button>
      </div>
      <div class="ctx-list">
        <div
          v-for="s in store.servers"
          :key="s.id"
          class="ctx-item"
          :class="{ active: store.monitorServerId === s.id }"
          @click="store.openServerMonitor(s.id)"
        >
          <span class="dot" :class="serverDotClass(s.id)"></span>
          <div class="ctx-info">
            <div class="ctx-name">{{ s.name }}</div>
            <div class="ctx-sub mono">
              {{ s.server_type === "bt" ? "BT API" : `${s.host}:${s.port}` }}
            </div>
          </div>
          <span
            v-if="serverCpu(s.id) !== null"
            class="ctx-metric mono"
            :class="{
              warn: (serverCpu(s.id) ?? 0) >= 70 && (serverCpu(s.id) ?? 0) < 85,
              danger: (serverCpu(s.id) ?? 0) >= 85,
            }"
          >
            {{ Math.round(serverCpu(s.id) ?? 0) }}%
          </span>
        </div>
        <div v-if="store.loaded && store.servers.length === 0" class="ctx-empty">
          暂无节点
        </div>
      </div>
    </template>

    <!-- 一键部署模式：项目列表 -->
    <template v-else-if="mode === 'project'">
      <div class="ctx-head">
        <span>项目部署</span>
        <button
          type="button"
          class="ctx-add"
          title="添加项目"
          aria-label="添加项目"
          @click="emit('add-project')"
        >
          <Plus :size="16" :stroke-width="2.2" />
        </button>
      </div>
      <div class="ctx-list" :class="{ 'is-reordering': draggingId !== null }">
        <!-- 置顶项目分组 -->
        <template v-if="pinnedProjects.length > 0">
          <div class="ctx-group-label">
            <Pin :size="11" :stroke-width="2.2" />
            <span>已置顶</span>
          </div>
          <div
            v-for="p in pinnedProjects"
            :key="p.id"
            :ref="(el) => setProjectItemEl(p.id, el)"
            class="ctx-item ctx-project-item is-pinned"
            :class="{
              active: store.view.kind === 'project' && store.view.id === p.id,
              'is-dragging': draggingId === p.id,
              'drop-before': dropTargetId === p.id && dropPosition === 'before',
              'drop-after': dropTargetId === p.id && dropPosition === 'after',
            }"
            @pointerdown="onProjectPointerDown(p, $event)"
            @click="onProjectClick(p.id)"
          >
            <span class="ctx-drag-grip" aria-hidden="true">
              <GripVertical :size="12" :stroke-width="2" />
            </span>
            <span
              class="ctx-type-icon"
              :class="`is-${projectVisualKind(p)}`"
              aria-hidden="true"
            >
              <Package v-if="projectVisualKind(p) === 'pkg'" :size="15" :stroke-width="2" />
              <Coffee v-else-if="projectVisualKind(p) === 'java'" :size="15" :stroke-width="2" />
              <Globe v-else :size="15" :stroke-width="2" />
            </span>
            <div class="ctx-info">
              <div class="ctx-name">{{ p.name }}</div>
              <div class="ctx-sub-row" :title="`${projectTypeBadge(p)} · ${projectServerName(p.id)}`">
                <span class="ctx-type-badge" :class="`is-${projectVisualKind(p)}`">
                  {{ projectTypeBadge(p) }}
                </span>
                <span class="ctx-server-name">{{ projectServerName(p.id) }}</span>
              </div>
            </div>
            <div class="ctx-tail">
              <button
                type="button"
                class="ctx-pin-btn active"
                title="取消置顶"
                aria-label="取消置顶"
                @pointerdown.stop
                @click.stop="onTogglePin(p.id)"
              >
                <Pin :size="12" :stroke-width="2.2" />
              </button>
              <span class="dot" :class="projectDotClass(p.id)"></span>
            </div>
          </div>
          <div v-if="unpinnedProjects.length > 0" class="ctx-divider"></div>
        </template>

        <!-- 普通项目分组 -->
        <div
          v-for="p in unpinnedProjects"
          :key="p.id"
          :ref="(el) => setProjectItemEl(p.id, el)"
          class="ctx-item ctx-project-item"
          :class="{
            active: store.view.kind === 'project' && store.view.id === p.id,
            'is-dragging': draggingId === p.id,
            'drop-before': dropTargetId === p.id && dropPosition === 'before',
            'drop-after': dropTargetId === p.id && dropPosition === 'after',
          }"
          @pointerdown="onProjectPointerDown(p, $event)"
          @click="onProjectClick(p.id)"
        >
          <span class="ctx-drag-grip" aria-hidden="true">
            <GripVertical :size="12" :stroke-width="2" />
          </span>
          <span
            class="ctx-type-icon"
            :class="`is-${projectVisualKind(p)}`"
            aria-hidden="true"
          >
            <Package v-if="projectVisualKind(p) === 'pkg'" :size="15" :stroke-width="2" />
            <Coffee v-else-if="projectVisualKind(p) === 'java'" :size="15" :stroke-width="2" />
            <Globe v-else :size="15" :stroke-width="2" />
          </span>
          <div class="ctx-info">
            <div class="ctx-name">{{ p.name }}</div>
            <div class="ctx-sub-row" :title="`${projectTypeBadge(p)} · ${projectServerName(p.id)}`">
              <span class="ctx-type-badge" :class="`is-${projectVisualKind(p)}`">
                {{ projectTypeBadge(p) }}
              </span>
              <span class="ctx-server-name">{{ projectServerName(p.id) }}</span>
            </div>
          </div>
          <div class="ctx-tail">
            <button
              type="button"
              class="ctx-pin-btn"
              title="置顶项目"
              aria-label="置顶项目"
              @pointerdown.stop
              @click.stop="onTogglePin(p.id)"
            >
              <Pin :size="12" :stroke-width="2.1" />
            </button>
            <span class="dot" :class="projectDotClass(p.id)"></span>
          </div>
        </div>

        <div v-if="store.loaded && store.projects.length === 0" class="ctx-empty">
          暂无项目
        </div>
      </div>
    </template>
  </aside>
</template>

<style scoped>
.context-pane {
  width: 236px;
  flex: none;
  background: var(--chrome);
  border-right: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  overflow: hidden;
  transition: width 0.2s var(--ease), opacity 0.16s var(--ease);
}
.context-pane.collapsed {
  width: 0;
  border-right: none;
  opacity: 0;
  pointer-events: none;
}

.ctx-head {
  height: 40px;
  padding: 0 10px 0 12px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  border-bottom: 1px solid var(--border);
  font-size: 12px;
  font-weight: 700;
  letter-spacing: 0.4px;
  color: var(--muted);
  flex: none;
  white-space: nowrap;
}

.ctx-add {
  width: 26px;
  height: 26px;
  border-radius: 7px;
  border: 1px solid var(--border-light);
  background: var(--elev);
  color: var(--text);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.14s, border-color 0.14s, color 0.14s, transform 0.12s;
}
.ctx-add:hover {
  background: var(--hover);
  border-color: var(--border-accent);
  color: var(--cyan);
}
.ctx-add:active {
  transform: scale(0.95);
}

.ctx-group-label {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 2px 6px 4px;
  font-size: 10.5px;
  font-weight: 600;
  color: var(--faint);
  letter-spacing: 0.3px;
}

.ctx-divider {
  height: 1px;
  margin: 6px 6px;
  background: var(--border-light);
  flex: none;
}

.ctx-type-icon {
  width: 28px;
  height: 28px;
  border-radius: 7px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  background: var(--elev);
  color: var(--muted);
  border: 1px solid transparent;
  transition: background 0.14s, color 0.14s, border-color 0.14s;
}
.ctx-type-icon.is-java {
  background: var(--orange-dim);
  color: var(--orange);
  border-color: var(--orange-border);
}
.ctx-type-icon.is-web {
  background: var(--cyan-dim);
  color: var(--cyan);
  border-color: var(--cyan-border);
}
.ctx-type-icon.is-pkg {
  background: var(--violet-dim);
  color: var(--violet);
  border-color: var(--violet-border);
}

.ctx-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 8px;
  display: flex;
  flex-direction: column;
  gap: 3px;
}
.ctx-list.is-reordering {
  user-select: none;
}

.ctx-item {
  position: relative;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 9px;
  border-radius: 7px;
  border: 1px solid transparent;
  color: var(--muted);
  cursor: pointer;
  transition: background 0.14s var(--ease), border-color 0.14s var(--ease), color 0.14s var(--ease), opacity 0.14s;
}
.ctx-project-item {
  padding-left: 4px;
  gap: 6px;
}
.ctx-item:hover {
  background: var(--hover);
  color: var(--text);
}
.ctx-item.active {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
  color: var(--text);
}
.ctx-item.active:hover {
  background: var(--cyan-dim);
  border-color: var(--cyan);
}
.ctx-item.active::before {
  content: "";
  position: absolute;
  left: -1px;
  top: 7px;
  bottom: 7px;
  width: 3px;
  border-radius: 0 3px 3px 0;
  background: var(--cyan);
  box-shadow: 0 0 8px var(--cyan-glow);
}
.ctx-item.active .ctx-sub,
.ctx-item.active .ctx-server-name {
  color: var(--muted);
}

.ctx-item.is-dragging {
  opacity: 0.42;
  background: var(--elev);
  border-color: var(--border-light);
}

.ctx-item.drop-before::after,
.ctx-item.drop-after::after {
  content: "";
  position: absolute;
  left: 6px;
  right: 6px;
  height: 2px;
  border-radius: 2px;
  background: var(--cyan);
  box-shadow: 0 0 6px var(--cyan-glow);
  pointer-events: none;
  z-index: 2;
}
.ctx-item.drop-before::after {
  top: -3px;
}
.ctx-item.drop-after::after {
  bottom: -3px;
}

.ctx-drag-grip {
  width: 12px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--faint);
  opacity: 0;
  flex: none;
  cursor: grab;
  transition: opacity 0.14s, color 0.14s;
}
.ctx-project-item:hover .ctx-drag-grip,
.ctx-project-item.is-dragging .ctx-drag-grip {
  opacity: 0.85;
}
.ctx-project-item:hover .ctx-drag-grip:hover {
  color: var(--text);
}

.ctx-info {
  flex: 1;
  min-width: 0;
}
.ctx-name {
  font-size: 12.5px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.ctx-sub {
  font-size: 10.5px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  margin-top: 1px;
}

.ctx-sub-row {
  display: flex;
  align-items: center;
  gap: 5px;
  margin-top: 3px;
  min-width: 0;
}

.ctx-type-badge {
  display: inline-flex;
  align-items: center;
  padding: 0 5px;
  height: 15px;
  border-radius: 4px;
  font-size: 10px;
  font-weight: 700;
  line-height: 1;
  letter-spacing: 0.2px;
  border: 1px solid transparent;
  flex: none;
}
.ctx-type-badge.is-java {
  background: var(--orange-dim);
  color: var(--orange);
  border-color: var(--orange-border);
}
.ctx-type-badge.is-web {
  background: var(--cyan-dim);
  color: var(--cyan);
  border-color: var(--cyan-border);
}
.ctx-type-badge.is-pkg {
  background: var(--violet-dim);
  color: var(--violet);
  border-color: var(--violet-border);
}

.ctx-server-name {
  font-size: 10.5px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  min-width: 0;
}

.ctx-tail {
  display: flex;
  align-items: center;
  gap: 5px;
  flex: none;
}

.ctx-pin-btn {
  width: 20px;
  height: 20px;
  border-radius: 5px;
  border: none;
  background: transparent;
  color: var(--faint);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  opacity: 0;
  pointer-events: none;
  transition: opacity 0.14s, background 0.14s, color 0.14s, transform 0.14s;
}
.ctx-project-item:hover .ctx-pin-btn,
.ctx-pin-btn.active {
  opacity: 1;
  pointer-events: auto;
}
.ctx-pin-btn:hover {
  background: var(--elev);
  color: var(--text);
}
.ctx-pin-btn.active {
  color: var(--cyan);
  transform: rotate(35deg);
}
.ctx-pin-btn.active:hover {
  background: var(--cyan-dim);
  color: var(--cyan);
}

.ctx-metric {
  font-size: 11px;
  font-weight: 600;
  color: var(--cyan);
  flex: none;
}
.ctx-metric.warn {
  color: var(--yellow);
}
.ctx-metric.danger {
  color: var(--red);
}

.ctx-empty {
  font-size: 12px;
  color: var(--faint);
  padding: 16px 10px;
  text-align: center;
}
</style>
