<script setup lang="ts">
import { computed, defineAsyncComponent, onUnmounted, ref, watch } from "vue";
import Sortable from "sortablejs";
import {
  Check,
  CheckCircle2,
  CircleSlash,
  Coffee,
  Copy,
  Globe,
  ListChecks,
  Loader2,
  MoreVertical,
  Package,
  PanelTop,
  Pencil,
  Pin,
  PinOff,
  PlugZap,
  Plus,
  RefreshCw,
  Rocket,
  ScrollText,
  Server as ServerIcon,
  Settings2,
  Share2,
  Terminal,
  Trash2,
  Upload,
  X,
  XCircle,
} from "lucide-vue-next";
import {
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuPortal,
  DropdownMenuRoot,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "reka-ui";
import { api } from "@/ipc";
import type { Project, Server } from "@/ipc/types";
import { useAppStore, type ServerNodeState } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";
import { useDialogs } from "@/stores/dialogs";
const ProjectModal = defineAsyncComponent(() => import("@/components/ProjectModal.vue"));
const ServerModal = defineAsyncComponent(() => import("@/components/ServerModal.vue"));
const ConfigShareModal = defineAsyncComponent(() => import("@/components/ConfigShareModal.vue"));
const ConfigImportModal = defineAsyncComponent(() => import("@/components/ConfigImportModal.vue"));
const BatchDeployModal = defineAsyncComponent(() => import("@/components/BatchDeployModal.vue"));

const store = useAppStore();
const deployStore = useDeployStore();
const dialogs = useDialogs();
const emit = defineEmits<{ (e: "add-project"): void }>();

const mode = computed<"monitor" | "project" | null>(() => {
  if (store.view.kind === "monitor" || store.view.kind === "servers") return "monitor";
  if (store.view.kind === "project") return "project";
  return null;
});

/** 将项目拆分为置顶区与普通区，各组内独立排序 */
const pinnedProjects = computed(() => store.projects.filter((p) => p.pinned));
const unpinnedProjects = computed(() => store.projects.filter((p) => !p.pinned));

interface ProjectGroup {
  key: "pinned" | "normal";
  pinned: boolean;
  items: Project[];
}

const projectGroups = computed<ProjectGroup[]>(() => {
  const groups: ProjectGroup[] = [];
  if (pinnedProjects.value.length > 0) {
    groups.push({ key: "pinned", pinned: true, items: pinnedProjects.value });
  }
  if (unpinnedProjects.value.length > 0) {
    groups.push({ key: "normal", pinned: false, items: unpinnedProjects.value });
  }
  return groups;
});

/** 将服务器节点拆分为置顶区与普通区，各组内独立排序 */
const pinnedServers = computed(() => store.servers.filter((s) => s.pinned));
const unpinnedServers = computed(() => store.servers.filter((s) => !s.pinned));

interface ServerGroup {
  key: "pinned" | "normal";
  pinned: boolean;
  items: Server[];
}

const serverGroups = computed<ServerGroup[]>(() => {
  const groups: ServerGroup[] = [];
  if (pinnedServers.value.length > 0) {
    groups.push({ key: "pinned", pinned: true, items: pinnedServers.value });
  }
  if (unpinnedServers.value.length > 0) {
    groups.push({ key: "normal", pinned: false, items: unpinnedServers.value });
  }
  return groups;
});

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

function isProjectRunning(id: number): boolean {
  return !!deployStore.states[id]?.running;
}

interface ProjectActivityStatus {
  kind: "running" | "packaging" | "success" | "failed" | "cancelled";
  title: string;
}

/**
 * Agent 风格侧边栏活动状态：
 * - 运行中：展示旋转动画（部署中 / 回滚中 / 打包中）
 * - 后台执行结束且用户尚未切回查看：展示完成 / 失败 / 已取消图标
 * - 点过去已看或空闲态：返回 null，列表保持干净
 */
function projectActivityStatus(id: number): ProjectActivityStatus | null {
  const live = deployStore.states[id];
  if (!live) return null;
  const actionLabel =
    live.mode === "rollback" ? "回滚" : live.mode === "package" ? "打包" : "部署";

  if (live.running) {
    return {
      kind: live.mode === "package" ? "packaging" : "running",
      title: `正在${actionLabel}中…`,
    };
  }
  if (!live.unseen || !live.result) return null;

  if (live.result.ok) {
    return { kind: "success", title: `${actionLabel}完成 · 点击查看` };
  }
  if (live.result.cancelled) {
    return { kind: "cancelled", title: `${actionLabel}已取消 · 点击查看` };
  }
  return { kind: "failed", title: `${actionLabel}失败 · 点击查看` };
}

function serverNode(id: number): ServerNodeState | null {
  return store.serverNodes[id] ?? null;
}

function serverCpu(id: number): number | null {
  const node = serverNode(id);
  if (node) return node.online ? node.cpuPercent : null;
  return null;
}

function serverAddressLabel(s: Server): string {
  if (s.server_type === "bt") {
    const raw = (s.panel_url || "").trim();
    if (!raw) return "未配置面板地址";
    try {
      const u = new URL(raw);
      return u.host || raw;
    } catch {
      return raw.replace(/^https?:\/\//i, "");
    }
  }
  return `${s.host}:${s.port}`;
}

function serverDotClass(id: number): string {
  const node = serverNode(id);
  if (node) {
    if (node.status === "probing") return "blue pulse";
    if (!node.online) return "red";
    const cpu = node.cpuPercent ?? 0;
    const mem = node.memPercent ?? 0;
    const peak = Math.max(cpu, mem);
    if (peak >= 85) return "red pulse";
    if (peak >= 70) return "yellow pulse";
    return "green pulse";
  }
  const t = store.serverTests[id]?.result;
  if (t?.ok) return "green";
  if (t && !t.ok) return "red";
  return store.monitorServerId === id ? "blue" : "gray";
}

/** 生成节点卡片真实遥测摘要行（全部来自远端真实采集，缺项不伪造） */
function serverTelemetryLine(id: number): string {
  const node = serverNode(id);
  if (!node) return "";
  if (node.status === "probing") return "正在探测真实状态…";
  if (!node.online) return node.error ? `离线 · ${node.error}` : "节点离线";
  const parts: string[] = [];
  if (node.memPercent !== null) parts.push(`内存 ${Math.round(node.memPercent)}%`);
  if (node.diskPercent !== null) parts.push(`磁盘 ${Math.round(node.diskPercent)}%`);
  if (node.cpuCores !== null) parts.push(`${node.cpuCores}核`);
  if (node.latencyMs !== null) parts.push(`${node.latencyMs}ms`);
  return parts.join(" · ");
}

/** 节点悬浮详情：完整展示远端真实主机名、系统、资源与采样时间 */
function serverNodeTooltip(s: Server): string {
  const addr = serverAddressLabel(s);
  const node = serverNode(s.id);
  if (!node) return `${s.name}（${addr}）\n尚未完成真实探测`;
  if (node.status === "probing") return `${s.name}（${addr}）\n正在连接服务器采集真实信息…`;
  if (!node.online) {
    return `${s.name}（${addr}）\n状态：离线${node.sampledAt ? `（${node.sampledAt}）` : ""}\n原因：${node.error || "连接失败"}`;
  }
  const lines = [`${s.name}（${addr}）`];
  if (node.hostname) lines.push(`主机名：${node.hostname}`);
  if (node.osName) lines.push(`系统：${node.osName}`);
  const res: string[] = [];
  if (node.cpuPercent !== null) res.push(`CPU ${node.cpuPercent.toFixed(1)}%`);
  if (node.cpuCores !== null) res.push(`${node.cpuCores} 核`);
  if (node.memPercent !== null) res.push(`内存 ${node.memPercent.toFixed(1)}%`);
  if (node.diskPercent !== null) res.push(`磁盘 ${node.diskPercent.toFixed(1)}%`);
  if (res.length) lines.push(res.join(" · "));
  if (node.latencyMs !== null || node.sampledAt) {
    lines.push(
      `延迟：${node.latencyMs !== null ? `${node.latencyMs}ms` : "-"}${node.sampledAt ? ` · 采样于 ${node.sampledAt}` : ""}`
    );
  }
  return lines.join("\n");
}

/* ==================== 服务器节点后台真实探测 ==================== */
const NODE_POLL_INTERVAL_MS = 30_000;
let nodePollTimer: ReturnType<typeof setInterval> | null = null;

function stopNodePolling() {
  if (nodePollTimer) {
    clearInterval(nodePollTimer);
    nodePollTimer = null;
  }
}

function startNodePolling() {
  stopNodePolling();
  if (mode.value !== "monitor" || store.servers.length === 0) return;
  // 进入监控视图时立即并发探测其他非当前选中节点（当前节点由右侧监控页实时采样同步）
  void store.probeAllServerNodes({ skipServerId: store.monitorServerId });
  nodePollTimer = setInterval(() => {
    if (mode.value === "monitor" && store.servers.length > 0) {
      void store.probeAllServerNodes({ skipServerId: store.monitorServerId });
    }
  }, NODE_POLL_INTERVAL_MS);
}

watch(
  [mode, () => store.servers.map((s) => s.id).join(",")],
  ([nextMode]) => {
    if (nextMode === "monitor") {
      startNodePolling();
    } else {
      stopNodePolling();
    }
  },
  { immediate: true }
);

function onRefreshAllNodes() {
  void store.probeAllServerNodes();
}

/* ==================== 服务器节点更多操作（弹窗与菜单状态） ==================== */
const openMenuServerId = ref<number | null>(null);
const serverModalState = ref<{ mode: "add" } | { mode: "edit"; server: Server } | null>(null);

function onServerMenuOpenChange(serverId: number, open: boolean) {
  if (open) {
    openMenuServerId.value = serverId;
  } else if (openMenuServerId.value === serverId) {
    openMenuServerId.value = null;
  }
}

function isServerTesting(id: number): boolean {
  return store.serverTests[id]?.status === "testing";
}

async function onToggleServerPin(id: number) {
  await store.toggleServerPin(id);
}

async function onTestServer(s: Server) {
  store.serverTests[s.id] = { status: "testing" };
  try {
    const result = await api.testServer(s.id);
    store.serverTests[s.id] = { status: "done", result };
    if (result.ok) {
      void store.probeServerNode(s.id);
    } else {
      store.markServerNodeOffline(s.id, result.message);
    }
  } catch (e) {
    store.serverTests[s.id] = {
      status: "done",
      result: { ok: false, latency_ms: 0, os_info: null, message: String(e) },
    };
    store.markServerNodeOffline(s.id, String(e));
  }
}

async function onRemoveServer(s: Server) {
  const ok = await dialogs.confirm(
    `确定删除服务器「${s.name}」？\n保存的凭据将一并删除，关联的部署配置也会失效。`,
    {
      title: "删除服务器",
      danger: true,
    }
  );
  if (!ok) return;
  await api.deleteServer(s.id);
  delete store.serverTests[s.id];
  delete store.serverCpuCache[s.id];
  delete store.serverNodes[s.id];
  await store.refresh();
}

async function onServerSaved() {
  const editedId = serverModalState.value?.mode === "edit" ? serverModalState.value.server.id : null;
  await store.refresh();
  if (editedId !== null) {
    void store.probeServerNode(editedId);
  } else if (mode.value === "monitor") {
    void store.probeAllServerNodes({ skipServerId: store.monitorServerId });
  }
}

function onServerClick(id: number) {
  if (suppressNextClick) return;
  store.openServerMonitor(id);
}

/* ==================== 项目更多操作（弹窗与菜单状态） ==================== */
const openMenuProjectId = ref<number | null>(null);
const editingProject = ref<Project | null>(null);
const cloningProject = ref<Project | null>(null);
const sharingProject = ref<Project | null>(null);
const showImportModal = ref(false);

/* ==================== 批量同时并发部署 ==================== */
const batchMode = ref(false);
const selectedProjectIds = ref<number[]>([]);
const showBatchModal = ref(false);

const selectableProjects = computed(() =>
  store.projects.filter((p) => !isProjectRunning(p.id))
);

const selectedProjects = computed(() => {
  const idSet = new Set(selectedProjectIds.value);
  return store.projects.filter((p) => idSet.has(p.id));
});

const allSelectableChecked = computed(() => {
  if (selectableProjects.value.length === 0) return false;
  const idSet = new Set(selectedProjectIds.value);
  return selectableProjects.value.every((p) => idSet.has(p.id));
});

function toggleBatchMode() {
  batchMode.value = !batchMode.value;
  selectedProjectIds.value = [];
  showBatchModal.value = false;
}

function exitBatchMode() {
  batchMode.value = false;
  selectedProjectIds.value = [];
  showBatchModal.value = false;
}

function isProjectSelected(id: number): boolean {
  return selectedProjectIds.value.includes(id);
}

function toggleProjectSelect(id: number) {
  if (isProjectRunning(id)) return;
  if (selectedProjectIds.value.includes(id)) {
    selectedProjectIds.value = selectedProjectIds.value.filter((x) => x !== id);
  } else {
    selectedProjectIds.value = [...selectedProjectIds.value, id];
  }
}

function toggleSelectAllProjects() {
  if (allSelectableChecked.value) {
    selectedProjectIds.value = [];
  } else {
    selectedProjectIds.value = selectableProjects.value.map((p) => p.id);
  }
}

function onBatchStarted(startedIds: number[]) {
  exitBatchMode();
  if (
    startedIds.length > 0 &&
    !(store.view.kind === "project" && store.view.id !== null && startedIds.includes(store.view.id))
  ) {
    store.openProject(startedIds[0]);
  }
}

function onMenuOpenChange(projectId: number, open: boolean) {
  if (open) {
    openMenuProjectId.value = projectId;
  } else if (openMenuProjectId.value === projectId) {
    openMenuProjectId.value = null;
  }
}

async function onTogglePin(id: number) {
  await store.toggleProjectPin(id);
}

function onOpenRemoteLog(p: Project) {
  store.requestProjectAction(p.id, "remote-log");
}

function onOpenProfile(p: Project) {
  store.requestProjectAction(p.id, "profile");
}

async function onRemoveProject(p: Project) {
  const ok = await dialogs.confirm(
    `确定删除项目「${p.name}」？\n相关部署配置将一并删除（不影响服务器上的文件）。`,
    {
      title: "删除项目",
      danger: true,
    }
  );
  if (!ok) return;
  await api.deleteProject(p.id);
  deployStore.clearState(p.id);
  store.removeProjectTarget(p.id);
  await store.refresh();
}

async function onProjectEdited() {
  await store.refresh();
}

async function onProjectCloned(created?: Project) {
  const sourceId = cloningProject.value?.id;
  if (created && sourceId) {
    const target = store.getProjectTarget(sourceId);
    if (target) {
      store.setProjectTarget(created.id, target.serverId, target.env);
    }
  }
  await store.refresh();
  if (created) {
    store.openProject(created.id);
  }
}

async function onProjectImported(created: Project, importedServerId: number | null, envName: string) {
  if (importedServerId !== null) {
    store.setProjectTarget(created.id, importedServerId, envName || "default");
  }
  await store.refresh();
  store.openProject(created.id);
}

/* ==================== SortableJS 拖拽排序 ==================== */
// NOTE: Tauri v2 默认开启原生 dragDropEnabled，HTML5 draggable 在 Windows WebView2 下会被拦截；
// 开启 forceFallback 后 SortableJS 使用纯指针事件驱动，既不与外部文件拖入冲突，
// 又能获得丝滑的实时 FLIP 位移动画与悬浮卡片效果。

const isReordering = ref(false);
/** 刚刚完成一次拖拽时抑制随后触发的 click，避免拖拽结束误切换项目 */
let suppressNextClick = false;

const sortableMap = new Map<"pinned" | "normal", { el: HTMLElement; instance: Sortable }>();
const serverSortableMap = new Map<"pinned" | "normal", { el: HTMLElement; instance: Sortable }>();

function destroySortable(key: "pinned" | "normal") {
  const entry = sortableMap.get(key);
  if (entry) {
    entry.instance.destroy();
    sortableMap.delete(key);
  }
}

function destroyServerSortable(key: "pinned" | "normal") {
  const entry = serverSortableMap.get(key);
  if (entry) {
    entry.instance.destroy();
    serverSortableMap.delete(key);
  }
}

function setServerGroupContainerEl(key: "pinned" | "normal", el: unknown) {
  if (!(el instanceof HTMLElement)) {
    destroyServerSortable(key);
    return;
  }
  const existing = serverSortableMap.get(key);
  if (existing && existing.el === el) return;
  destroyServerSortable(key);

  const isPinned = key === "pinned";
  const instance = Sortable.create(el, {
    group: `server-nodes-${key}`,
    animation: 180,
    easing: "cubic-bezier(0.22, 1, 0.36, 1)",
    forceFallback: true,
    fallbackOnBody: true,
    fallbackTolerance: 4,
    draggable: ".ctx-server-item",
    filter: ".ctx-more-btn",
    preventOnFilter: false,
    disabled: openMenuServerId.value !== null,
    ghostClass: "ctx-drag-ghost",
    chosenClass: "ctx-drag-chosen",
    fallbackClass: "ctx-drag-fallback",
    onStart() {
      isReordering.value = true;
      document.body.style.cursor = "grabbing";
    },
    onEnd(evt) {
      isReordering.value = false;
      document.body.style.cursor = "";
      suppressNextClick = true;
      setTimeout(() => {
        suppressNextClick = false;
      }, 60);

      const { oldIndex, newIndex, item, from } = evt;
      if (oldIndex == null || newIndex == null || oldIndex === newIndex) return;

      // 还原 SortableJS 对 DOM 的直接移动，交由 Vue 响应式列表统一重排，避免 VDOM 错位
      from.removeChild(item);
      const refNode = from.children[oldIndex] ?? null;
      from.insertBefore(item, refNode);

      const groupIds = (isPinned ? pinnedServers.value : unpinnedServers.value).map((s) => s.id);
      const [moved] = groupIds.splice(oldIndex, 1);
      if (moved === undefined) return;
      groupIds.splice(newIndex, 0, moved);

      const orderedIds = isPinned
        ? [...groupIds, ...unpinnedServers.value.map((s) => s.id)]
        : [...pinnedServers.value.map((s) => s.id), ...groupIds];

      void store.reorderServers(orderedIds);
    },
  });

  serverSortableMap.set(key, { el, instance });
}

function setGroupContainerEl(key: "pinned" | "normal", el: unknown) {
  if (!(el instanceof HTMLElement)) {
    destroySortable(key);
    return;
  }
  const existing = sortableMap.get(key);
  if (existing && existing.el === el) return;
  destroySortable(key);

  const isPinned = key === "pinned";
  const instance = Sortable.create(el, {
    group: `deploy-projects-${key}`,
    animation: 180,
    easing: "cubic-bezier(0.22, 1, 0.36, 1)",
    forceFallback: true,
    fallbackOnBody: true,
    fallbackTolerance: 4,
    draggable: ".ctx-project-item",
    filter: ".ctx-more-btn",
    preventOnFilter: false,
    disabled: openMenuProjectId.value !== null || batchMode.value,
    ghostClass: "ctx-drag-ghost",
    chosenClass: "ctx-drag-chosen",
    fallbackClass: "ctx-drag-fallback",
    onStart() {
      isReordering.value = true;
      document.body.style.cursor = "grabbing";
    },
    onEnd(evt) {
      isReordering.value = false;
      document.body.style.cursor = "";
      suppressNextClick = true;
      setTimeout(() => {
        suppressNextClick = false;
      }, 60);

      const { oldIndex, newIndex, item, from } = evt;
      if (oldIndex == null || newIndex == null || oldIndex === newIndex) return;

      // 还原 SortableJS 对 DOM 的直接移动，交由 Vue 响应式列表统一重排，避免 VDOM 错位
      from.removeChild(item);
      const refNode = from.children[oldIndex] ?? null;
      from.insertBefore(item, refNode);

      const groupIds = (isPinned ? pinnedProjects.value : unpinnedProjects.value).map((p) => p.id);
      const [moved] = groupIds.splice(oldIndex, 1);
      if (moved === undefined) return;
      groupIds.splice(newIndex, 0, moved);

      const orderedIds = isPinned
        ? [...groupIds, ...unpinnedProjects.value.map((p) => p.id)]
        : [...pinnedProjects.value.map((p) => p.id), ...groupIds];

      void store.reorderProjects(orderedIds);
    },
  });

  sortableMap.set(key, { el, instance });
}

watch([openMenuProjectId, batchMode], ([id, inBatch]) => {
  const disabled = id !== null || inBatch;
  for (const entry of sortableMap.values()) {
    entry.instance.option("disabled", disabled);
  }
});

watch(mode, (m) => {
  if (m !== "project" && batchMode.value) {
    exitBatchMode();
  }
});

watch(openMenuServerId, (id) => {
  const disabled = id !== null;
  for (const entry of serverSortableMap.values()) {
    entry.instance.option("disabled", disabled);
  }
});

function onProjectClick(id: number) {
  if (suppressNextClick) return;
  if (batchMode.value) {
    toggleProjectSelect(id);
    return;
  }
  store.openProject(id);
  if (typeof deployStore.markSeen === "function") {
    deployStore.markSeen(id);
  } else if (deployStore.states[id]) {
    deployStore.states[id].unseen = false;
  }
}

onUnmounted(() => {
  stopNodePolling();
  document.body.style.cursor = "";
  for (const key of Array.from(sortableMap.keys())) {
    destroySortable(key);
  }
  for (const key of Array.from(serverSortableMap.keys())) {
    destroyServerSortable(key);
  }
});
</script>

<template>
  <aside
    v-if="mode"
    class="context-pane"
    aria-label="上下文列表"
  >
    <!-- 实时监控模式：服务器节点列表 -->
    <template v-if="mode === 'monitor'">
      <div class="ctx-head">
        <span class="ctx-head-title">
          <span>服务器节点</span>
          <span v-if="store.servers.length > 0" class="ctx-head-count mono">
            {{ store.servers.length }}
          </span>
        </span>
        <div class="ctx-head-actions">
          <button
            v-if="store.servers.length > 0"
            type="button"
            class="ctx-add"
            :disabled="store.probingAllNodes"
            title="刷新全部节点真实状态"
            aria-label="刷新全部节点真实状态"
            @click="onRefreshAllNodes"
          >
            <RefreshCw :size="14" :stroke-width="2.1" :class="{ 'ctx-spin': store.probingAllNodes }" />
          </button>
          <button
            type="button"
            class="ctx-add"
            title="添加服务器"
            aria-label="添加服务器"
            @click="serverModalState = { mode: 'add' }"
          >
            <Plus :size="16" :stroke-width="2.2" />
          </button>
        </div>
      </div>
      <div class="ctx-list" :class="{ 'is-reordering': isReordering }">
        <template v-for="(group, groupIdx) in serverGroups" :key="group.key">
          <div v-if="group.pinned" class="ctx-group-label">
            <Pin :size="11" :stroke-width="2.2" />
            <span>已置顶</span>
          </div>
          <div v-else-if="groupIdx > 0" class="ctx-divider"></div>

          <div
            :ref="(el) => setServerGroupContainerEl(group.key, el)"
            class="ctx-group-items"
          >
            <div
              v-for="s in group.items"
              :key="s.id"
              class="ctx-item ctx-server-item"
              :class="{
                'is-pinned': s.pinned,
                active: store.monitorServerId === s.id,
                'is-menu-open': openMenuServerId === s.id,
                'is-offline': serverNode(s.id)?.status === 'offline',
              }"
              :title="serverNodeTooltip(s)"
              @click="onServerClick(s.id)"
            >
              <span
                class="ctx-type-icon"
                :class="s.server_type === 'bt' ? 'is-java' : 'is-web'"
                aria-hidden="true"
              >
                <PanelTop v-if="s.server_type === 'bt'" :size="15" :stroke-width="2" />
                <ServerIcon v-else :size="15" :stroke-width="2" />
                <span class="dot ctx-badge-dot" :class="serverDotClass(s.id)"></span>
              </span>
              <div class="ctx-info">
                <div class="ctx-name">{{ s.name }}</div>
                <div class="ctx-sub-row">
                  <span
                    class="ctx-type-badge"
                    :class="s.server_type === 'bt' ? 'is-java' : 'is-web'"
                  >
                    {{ s.server_type === "bt" ? "宝塔" : "SSH" }}
                  </span>
                  <span class="ctx-server-name mono">
                    {{ serverAddressLabel(s) }}
                  </span>
                </div>
                <div
                  v-if="serverTelemetryLine(s.id)"
                  class="ctx-node-telemetry mono"
                  :class="{
                    'is-offline': serverNode(s.id)?.status === 'offline',
                    'is-probing': serverNode(s.id)?.status === 'probing',
                  }"
                >
                  {{ serverTelemetryLine(s.id) }}
                </div>
              </div>

              <!-- 右侧槽位：常态展示真实 CPU/延迟/离线状态，悬浮或菜单展开时切换为更多操作 -->
              <div class="ctx-tail ctx-server-tail">
                <span
                  v-if="isServerTesting(s.id) || serverNode(s.id)?.status === 'probing'"
                  class="ctx-status-icon is-running"
                  title="正在探测服务器真实状态…"
                >
                  <Loader2 :size="14" :stroke-width="2.2" class="ctx-spin" />
                </span>
                <span
                  v-else-if="serverNode(s.id)?.status === 'offline'"
                  class="ctx-metric danger"
                >
                  离线
                </span>
                <span
                  v-else-if="serverCpu(s.id) !== null"
                  class="ctx-metric mono"
                  :class="{
                    warn: (serverCpu(s.id) ?? 0) >= 70 && (serverCpu(s.id) ?? 0) < 85,
                    danger: (serverCpu(s.id) ?? 0) >= 85,
                  }"
                  :title="`真实 CPU 使用率 ${(serverCpu(s.id) ?? 0).toFixed(1)}%`"
                >
                  {{ Math.round(serverCpu(s.id) ?? 0) }}%
                </span>
                <span
                  v-else-if="serverNode(s.id)?.online && serverNode(s.id)?.latencyMs !== null"
                  class="ctx-metric mono"
                >
                  {{ serverNode(s.id)?.latencyMs }}ms
                </span>

                <DropdownMenuRoot
                  :open="openMenuServerId === s.id"
                  @update:open="(open) => onServerMenuOpenChange(s.id, open)"
                >
                  <DropdownMenuTrigger as-child>
                    <button
                      type="button"
                      class="ctx-more-btn"
                      title="更多操作"
                      aria-label="更多操作"
                      @pointerdown.stop
                      @click.stop
                    >
                      <MoreVertical :size="15" :stroke-width="2.1" />
                    </button>
                  </DropdownMenuTrigger>
                  <DropdownMenuPortal>
                    <DropdownMenuContent class="deploy-more-menu" :side-offset="6" align="end">
                      <DropdownMenuItem class="deploy-more-item" @select="onToggleServerPin(s.id)">
                        <PinOff v-if="s.pinned" :size="15" :stroke-width="1.9" />
                        <Pin v-else :size="15" :stroke-width="1.9" />
                        <span>{{ s.pinned ? "取消置顶" : "置顶节点" }}</span>
                      </DropdownMenuItem>
                      <DropdownMenuSeparator class="deploy-more-sep" />
                      <DropdownMenuItem
                        class="deploy-more-item"
                        :disabled="isServerTesting(s.id)"
                        @select="onTestServer(s)"
                      >
                        <PlugZap :size="15" :stroke-width="1.9" />
                        <span>{{ isServerTesting(s.id) ? "连接检测中…" : "测试连接" }}</span>
                      </DropdownMenuItem>
                      <DropdownMenuItem
                        class="deploy-more-item"
                        @select="store.requestServerTerminal(s.id, null)"
                      >
                        <Terminal :size="15" :stroke-width="1.9" />
                        <span>{{ s.server_type === "bt" ? "远程命令控制台" : "打开 SSH 终端" }}</span>
                      </DropdownMenuItem>
                      <DropdownMenuItem
                        class="deploy-more-item"
                        @select="serverModalState = { mode: 'edit', server: s }"
                      >
                        <Pencil :size="15" :stroke-width="1.9" />
                        <span>编辑服务器</span>
                      </DropdownMenuItem>
                      <DropdownMenuSeparator class="deploy-more-sep" />
                      <DropdownMenuItem
                        class="deploy-more-item danger"
                        @select="onRemoveServer(s)"
                      >
                        <Trash2 :size="15" :stroke-width="1.9" />
                        <span>删除服务器</span>
                      </DropdownMenuItem>
                    </DropdownMenuContent>
                  </DropdownMenuPortal>
                </DropdownMenuRoot>
              </div>
            </div>
          </div>
        </template>

        <div v-if="store.loaded && store.servers.length === 0" class="ctx-empty">
          暂无节点
        </div>
      </div>
    </template>

    <!-- 一键部署模式：项目列表 -->
    <template v-else-if="mode === 'project'">
      <div class="ctx-head">
        <span class="ctx-head-title">
          <span>项目部署</span>
          <span v-if="store.projects.length > 0" class="ctx-head-count mono">
            {{ store.projects.length }}
          </span>
        </span>
        <div class="ctx-head-actions">
          <button
            v-if="store.projects.length >= 2"
            type="button"
            class="ctx-add"
            :class="{ 'is-active': batchMode }"
            :title="batchMode ? '退出批量部署' : '批量同时部署'"
            :aria-label="batchMode ? '退出批量部署' : '批量同时部署'"
            @click="toggleBatchMode"
          >
            <X v-if="batchMode" :size="15" :stroke-width="2.2" />
            <ListChecks v-else :size="15" :stroke-width="2.1" />
          </button>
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
      </div>

      <!-- 批量部署多选工具条 -->
      <div v-if="batchMode" class="ctx-batch-bar">
        <div class="ctx-batch-top">
          <button
            type="button"
            class="ctx-batch-link"
            :disabled="selectableProjects.length === 0"
            @click="toggleSelectAllProjects"
          >
            <span class="ctx-batch-mini-check" :class="{ checked: allSelectableChecked }">
              <Check v-if="allSelectableChecked" :size="10" :stroke-width="3" />
            </span>
            <span>{{ allSelectableChecked ? "取消全选" : "全选可部署" }}</span>
          </button>
          <span class="ctx-batch-count mono" :class="{ 'has-count': selectedProjectIds.length > 0 }">
            已选 {{ selectedProjectIds.length }}
          </span>
        </div>
        <button
          type="button"
          class="btn primary sm ctx-batch-go"
          :disabled="selectedProjectIds.length === 0"
          @click="showBatchModal = true"
        >
          <Rocket :size="13" />
          <span>一键并发部署{{ selectedProjectIds.length > 0 ? ` (${selectedProjectIds.length})` : "" }}</span>
        </button>
      </div>
      <div class="ctx-list" :class="{ 'is-reordering': isReordering }">
        <template v-for="(group, groupIdx) in projectGroups" :key="group.key">
          <div v-if="group.pinned" class="ctx-group-label">
            <Pin :size="11" :stroke-width="2.2" />
            <span>已置顶</span>
          </div>
          <div v-else-if="groupIdx > 0" class="ctx-divider"></div>

          <div
            :ref="(el) => setGroupContainerEl(group.key, el)"
            class="ctx-group-items"
          >
            <div
              v-for="p in group.items"
              :key="p.id"
              class="ctx-item ctx-project-item"
              :class="{
                'is-pinned': p.pinned,
                active: !batchMode && store.view.kind === 'project' && store.view.id === p.id,
                'is-selected': batchMode && isProjectSelected(p.id),
                'is-batch-disabled': batchMode && isProjectRunning(p.id),
                'has-status': projectActivityStatus(p.id) !== null,
                'is-menu-open': openMenuProjectId === p.id,
              }"
              @click="onProjectClick(p.id)"
            >
            <span
              v-if="batchMode"
              class="ctx-batch-check"
              :class="{ checked: isProjectSelected(p.id), disabled: isProjectRunning(p.id) }"
              aria-hidden="true"
            >
              <Check v-if="isProjectSelected(p.id)" :size="11" :stroke-width="3" />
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
              <div class="ctx-name" :title="p.name">{{ p.name }}</div>
              <div class="ctx-sub-row" :title="`${projectTypeBadge(p)} · ${projectServerName(p.id)}`">
                <span class="ctx-type-badge" :class="`is-${projectVisualKind(p)}`">
                  {{ projectTypeBadge(p) }}
                </span>
                <span class="ctx-server-name">{{ projectServerName(p.id) }}</span>
              </div>
            </div>

            <!-- 右侧槽位：运行中或后台未读结果时展示状态图标，悬浮或菜单展开时切换为更多操作 -->
            <div class="ctx-tail">
              <span
                v-if="projectActivityStatus(p.id)"
                class="ctx-status-icon"
                :class="`is-${projectActivityStatus(p.id)!.kind}`"
                :title="projectActivityStatus(p.id)!.title"
              >
                <Loader2
                  v-if="projectActivityStatus(p.id)!.kind === 'running' || projectActivityStatus(p.id)!.kind === 'packaging'"
                  :size="14"
                  :stroke-width="2.2"
                  class="ctx-spin"
                />
                <CheckCircle2
                  v-else-if="projectActivityStatus(p.id)!.kind === 'success'"
                  :size="14"
                  :stroke-width="2.2"
                />
                <XCircle
                  v-else-if="projectActivityStatus(p.id)!.kind === 'failed'"
                  :size="14"
                  :stroke-width="2.2"
                />
                <CircleSlash
                  v-else
                  :size="14"
                  :stroke-width="2.1"
                />
              </span>

              <DropdownMenuRoot
                :open="openMenuProjectId === p.id"
                @update:open="(open) => onMenuOpenChange(p.id, open)"
              >
                <DropdownMenuTrigger as-child>
                  <button
                    type="button"
                    class="ctx-more-btn"
                    title="更多操作"
                    aria-label="更多操作"
                    @pointerdown.stop
                    @click.stop
                  >
                    <MoreVertical :size="15" :stroke-width="2.1" />
                  </button>
                </DropdownMenuTrigger>
                <DropdownMenuPortal>
                  <DropdownMenuContent class="deploy-more-menu" :side-offset="6" align="end">
                    <DropdownMenuItem class="deploy-more-item" @select="onTogglePin(p.id)">
                      <PinOff v-if="p.pinned" :size="15" :stroke-width="1.9" />
                      <Pin v-else :size="15" :stroke-width="1.9" />
                      <span>{{ p.pinned ? "取消置顶" : "置顶项目" }}</span>
                    </DropdownMenuItem>
                    <DropdownMenuSeparator class="deploy-more-sep" />
                    <DropdownMenuItem
                      class="deploy-more-item"
                      :disabled="store.servers.length === 0"
                      @select="onOpenRemoteLog(p)"
                    >
                      <ScrollText :size="15" :stroke-width="1.9" />
                      <span>运行日志</span>
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      class="deploy-more-item"
                      :disabled="isProjectRunning(p.id) || store.servers.length === 0"
                      @select="onOpenProfile(p)"
                    >
                      <Settings2 :size="15" :stroke-width="1.9" />
                      <span>部署配置</span>
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      class="deploy-more-item"
                      :disabled="isProjectRunning(p.id)"
                      @select="editingProject = p"
                    >
                      <Pencil :size="15" :stroke-width="1.9" />
                      <span>编辑项目</span>
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      class="deploy-more-item"
                      :disabled="isProjectRunning(p.id)"
                      @select="cloningProject = p"
                    >
                      <Copy :size="15" :stroke-width="1.9" />
                      <span>克隆项目</span>
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      class="deploy-more-item"
                      :disabled="isProjectRunning(p.id)"
                      @select="sharingProject = p"
                    >
                      <Share2 :size="15" :stroke-width="1.9" />
                      <span>分享配置</span>
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      class="deploy-more-item"
                      @select="showImportModal = true"
                    >
                      <Upload :size="15" :stroke-width="1.9" />
                      <span>导入配置</span>
                    </DropdownMenuItem>
                    <DropdownMenuSeparator class="deploy-more-sep" />
                    <DropdownMenuItem
                      class="deploy-more-item danger"
                      :disabled="isProjectRunning(p.id)"
                      @select="onRemoveProject(p)"
                    >
                      <Trash2 :size="15" :stroke-width="1.9" />
                      <span>删除项目</span>
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenuPortal>
              </DropdownMenuRoot>
            </div>
            </div>
          </div>
        </template>

        <div v-if="store.loaded && store.projects.length === 0" class="ctx-empty">
          暂无项目
        </div>
      </div>
    </template>

    <!-- 侧边栏更多操作对应的项目级弹窗 -->
    <ProjectModal
      v-if="editingProject"
      :project="editingProject"
      @close="editingProject = null"
      @saved="onProjectEdited"
    />
    <ProjectModal
      v-if="cloningProject"
      :project="null"
      :clone-from="cloningProject"
      @close="cloningProject = null"
      @saved="onProjectCloned"
    />
    <ConfigShareModal
      v-if="sharingProject"
      mode="project"
      :project="sharingProject"
      :servers="store.servers"
      @close="sharingProject = null"
    />
    <ConfigImportModal
      v-if="showImportModal"
      mode="project"
      :servers="store.servers"
      @close="showImportModal = false"
      @imported-project="onProjectImported"
    />
    <BatchDeployModal
      v-if="showBatchModal"
      :projects="selectedProjects"
      @close="showBatchModal = false"
      @started="onBatchStarted"
    />
    <ServerModal
      v-if="serverModalState"
      :server="serverModalState.mode === 'edit' ? serverModalState.server : null"
      @close="serverModalState = null"
      @saved="onServerSaved"
    />
  </aside>
</template>

<style scoped>
.context-pane {
  width: 244px;
  flex: none;
  background: var(--chrome);
  border-right: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  overflow: hidden;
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

.ctx-head-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.ctx-head-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 18px;
  height: 16px;
  padding: 0 5px;
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1;
  color: var(--faint);
  background: var(--elev);
  border: 1px solid var(--border);
  border-radius: 999px;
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
  position: relative;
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
.ctx-badge-dot {
  position: absolute;
  right: -2px;
  bottom: -2px;
  width: 8px;
  height: 8px;
  border: 1.5px solid var(--chrome);
}
.ctx-item.active .ctx-badge-dot {
  border-color: var(--elev);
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

.ctx-group-items {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.ctx-item {
  position: relative;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 9px;
  border-radius: 8px;
  border: 1px solid transparent;
  color: var(--muted);
  cursor: pointer;
  transition: background 0.14s var(--ease), border-color 0.14s var(--ease), color 0.14s var(--ease), opacity 0.14s;
}
.ctx-project-item {
  padding: 7px 32px 7px 8px;
  gap: 8px;
}
.ctx-server-item {
  padding: 7px 36px 7px 8px;
  gap: 8px;
}
.ctx-item:hover,
.ctx-item.is-menu-open {
  background: var(--hover);
  color: var(--text);
}
.ctx-item.active {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
  color: var(--text);
}
.ctx-item.active:hover,
.ctx-item.active.is-menu-open {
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

.ctx-item.ctx-drag-ghost {
  opacity: 0.32;
  background: var(--cyan-dim) !important;
  border: 1px dashed var(--cyan-border) !important;
}
.ctx-item.ctx-drag-ghost::before {
  display: none;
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
  justify-content: center;
  padding: 2px 5px;
  min-height: 16px;
  border-radius: 4px;
  font-size: 10px;
  font-weight: 600;
  line-height: 1.1;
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

/* Agent 风格右侧槽位：空闲不占位，有活动状态或悬浮时平滑呈现 */
.ctx-tail {
  position: absolute;
  right: 6px;
  top: 50%;
  transform: translateY(-50%);
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  pointer-events: none;
}
.ctx-server-tail {
  width: 30px;
}
.ctx-server-tail .ctx-more-btn {
  left: auto;
  right: 0;
}

.ctx-status-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  border-radius: 6px;
  transition: opacity 0.12s ease;
}
.ctx-status-icon.is-running {
  color: var(--cyan);
  filter: drop-shadow(0 0 6px var(--cyan-glow));
}
.ctx-status-icon.is-packaging {
  color: var(--violet);
}
.ctx-status-icon.is-success {
  color: var(--green);
  filter: drop-shadow(0 0 6px var(--green-glow));
}
.ctx-status-icon.is-failed {
  color: var(--red);
  filter: drop-shadow(0 0 6px var(--red-glow));
}
.ctx-status-icon.is-cancelled {
  color: var(--yellow);
}

.ctx-spin {
  animation: ctxSpin 0.9s linear infinite;
}
@keyframes ctxSpin {
  from {
    transform: rotate(0deg);
  }
  to {
    transform: rotate(360deg);
  }
}

.ctx-more-btn {
  position: absolute;
  inset: 0;
  width: 24px;
  height: 24px;
  border-radius: 6px;
  border: none;
  background: transparent;
  color: var(--muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  opacity: 0;
  pointer-events: none;
  transition: opacity 0.12s ease, background 0.12s ease, color 0.12s ease;
}
.ctx-more-btn:hover {
  background: rgba(255, 255, 255, 0.08);
  color: var(--text);
}
[data-theme="light"] .ctx-more-btn:hover {
  background: rgba(15, 23, 42, 0.08);
}

.ctx-list:not(.is-reordering) .ctx-project-item:hover .ctx-status-icon,
.ctx-project-item.is-menu-open .ctx-status-icon,
.ctx-list:not(.is-reordering) .ctx-server-item:hover .ctx-status-icon,
.ctx-list:not(.is-reordering) .ctx-server-item:hover .ctx-metric,
.ctx-server-item.is-menu-open .ctx-status-icon,
.ctx-server-item.is-menu-open .ctx-metric {
  opacity: 0;
  pointer-events: none;
}

.ctx-list:not(.is-reordering) .ctx-project-item:hover .ctx-more-btn,
.ctx-project-item.is-menu-open .ctx-more-btn,
.ctx-list:not(.is-reordering) .ctx-server-item:hover .ctx-more-btn,
.ctx-server-item.is-menu-open .ctx-more-btn {
  opacity: 1;
  pointer-events: auto;
}

.ctx-project-item.is-menu-open .ctx-more-btn,
.ctx-server-item.is-menu-open .ctx-more-btn {
  background: rgba(255, 255, 255, 0.09);
  color: var(--text);
}
[data-theme="light"] .ctx-project-item.is-menu-open .ctx-more-btn,
[data-theme="light"] .ctx-server-item.is-menu-open .ctx-more-btn {
  background: rgba(15, 23, 42, 0.09);
}

.ctx-metric {
  font-size: 11px;
  font-weight: 600;
  color: var(--cyan);
  flex: none;
  transition: opacity 0.12s ease;
}
.ctx-metric.warn {
  color: var(--yellow);
}
.ctx-metric.danger {
  color: var(--red);
}

.ctx-head-actions {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.ctx-node-telemetry {
  margin-top: 2px;
  font-size: 10px;
  line-height: 1.25;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.ctx-node-telemetry.is-offline {
  color: var(--red);
  opacity: 0.9;
}
.ctx-node-telemetry.is-probing {
  color: var(--cyan);
  opacity: 0.85;
}
.ctx-item.active .ctx-node-telemetry:not(.is-offline) {
  color: var(--muted);
}

.ctx-empty {
  font-size: 12px;
  color: var(--faint);
  padding: 16px 10px;
  text-align: center;
}

.ctx-add.is-active {
  color: var(--cyan);
  background: var(--cyan-dim);
  border-color: var(--border-accent);
}

.ctx-batch-bar {
  padding: 9px 10px 10px;
  border-bottom: 1px solid var(--border);
  background: var(--elev);
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.ctx-batch-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12px;
}

.ctx-batch-link {
  border: none;
  background: transparent;
  color: var(--text);
  font-size: 12px;
  font-weight: 500;
  padding: 2px 0;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  cursor: pointer;
  transition: color 0.14s ease;
}

.ctx-batch-link:hover:not(:disabled) {
  color: var(--blue-deep);
}

.ctx-batch-link:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.ctx-batch-mini-check {
  width: 14px;
  height: 14px;
  border-radius: 4px;
  border: 1.5px solid var(--border-light);
  background: var(--panel);
  color: #fff;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition: background 0.14s ease, border-color 0.14s ease;
}

.ctx-batch-mini-check.checked {
  background: var(--blue-deep);
  border-color: var(--blue-deep);
}

.ctx-batch-count {
  color: var(--muted);
  font-size: 11px;
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--panel);
  border: 1px solid var(--border);
  transition: background 0.14s ease, color 0.14s ease, border-color 0.14s ease;
}

.ctx-batch-count.has-count {
  color: var(--blue-deep);
  background: var(--cyan-dim);
  border-color: var(--border-accent);
  font-weight: 600;
}

.ctx-batch-go {
  width: 100%;
  justify-content: center;
  height: 30px;
  border-radius: 8px;
  font-weight: 600;
}

.ctx-batch-check {
  width: 16px;
  height: 16px;
  border-radius: 5px;
  border: 1.5px solid var(--border-light);
  background: var(--panel);
  color: #fff;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  transition: background 0.14s ease, border-color 0.14s ease, box-shadow 0.14s ease, transform 0.12s ease;
}

.ctx-item:hover:not(.is-batch-disabled) .ctx-batch-check:not(.checked) {
  border-color: var(--cyan);
}

.ctx-batch-check.checked {
  background: var(--blue-deep);
  border-color: var(--blue-deep);
  box-shadow: 0 1px 5px var(--cyan-glow);
  transform: scale(1.03);
}

.ctx-batch-check.disabled {
  opacity: 0.35;
}

.ctx-item.is-selected {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
  color: var(--text);
}

.ctx-item.is-selected:hover {
  background: var(--cyan-dim);
  border-color: var(--cyan);
}

.ctx-item.is-batch-disabled {
  opacity: 0.55;
  cursor: not-allowed;
}
</style>

<style>
.deploy-more-menu {
  z-index: 200;
  min-width: 148px;
  padding: 4px;
  background: var(--panel);
  border: 1px solid var(--border-light);
  border-radius: 9px;
  box-shadow: 0 14px 40px rgba(0, 0, 0, 0.36);
  animation: deployMoreIn 0.14s cubic-bezier(0.22, 1, 0.36, 1);
}
@keyframes deployMoreIn {
  from {
    opacity: 0;
    transform: translateY(-4px) scale(0.98);
  }
  to {
    opacity: 1;
    transform: translateY(0) scale(1);
  }
}
.deploy-more-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 10px;
  border-radius: 6px;
  font-size: 12.5px;
  color: var(--muted);
  cursor: pointer;
  outline: none;
  user-select: none;
  transition: background 0.1s, color 0.1s;
}
.deploy-more-item[data-highlighted] {
  background: var(--hover);
  color: var(--text);
}
.deploy-more-item[data-disabled] {
  opacity: 0.4;
  cursor: not-allowed;
  pointer-events: none;
}
.deploy-more-item.danger {
  color: var(--red);
}
.deploy-more-item.danger[data-highlighted] {
  background: var(--red-dim);
  color: var(--red);
}
.deploy-more-sep {
  height: 1px;
  margin: 4px 6px;
  background: var(--border);
}

/* SortableJS forceFallback 悬浮拖拽卡片（挂载于 body） */
.ctx-drag-fallback {
  opacity: 0.96 !important;
  background: var(--panel) !important;
  border: 1px solid var(--border-accent) !important;
  border-radius: 8px !important;
  box-shadow: 0 14px 32px rgba(0, 0, 0, 0.44), 0 0 0 1px rgba(56, 189, 248, 0.16) !important;
  cursor: grabbing !important;
  pointer-events: none !important;
  z-index: 300 !important;
}
.ctx-drag-fallback .ctx-more-btn {
  opacity: 0 !important;
}
</style>
