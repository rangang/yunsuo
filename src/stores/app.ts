import { acceptHMRUpdate, defineStore } from "pinia";
import { ref } from "vue";
import { api } from "@/ipc";
import type { Project, Server, ServerNodeMetrics, ServerSnapshot, TestResult } from "@/ipc/types";

export type View =
  | { kind: "project"; id: number | null }
  | { kind: "local-run" }
  | { kind: "monitor" }
  | { kind: "servers" }
  | { kind: "history" }
  | { kind: "settings"; section?: string };

export interface ProjectTarget {
  serverId: number;
  env: string;
}

export type PendingProjectActionKind = "remote-log" | "profile";

export interface PendingProjectAction {
  projectId: number;
  action: PendingProjectActionKind;
  nonce: number;
}

export interface TelemetrySummary {
  serverId: number;
  serverName: string;
  host: string;
  protocol: string;
  latencyMs: number | null;
  sampledAt: string;
  live: boolean;
  cpuPercent: number | null;
}

export interface PendingTerminalRequest {
  serverId: number;
  initialDir: string | null;
  nonce: number;
}

/** 侧边栏服务器节点的真实探测状态（不含任何本地虚构数值） */
export interface ServerNodeState {
  status: "probing" | "online" | "offline";
  online: boolean;
  latencyMs: number | null;
  sampledAt: string;
  hostname: string;
  osName: string;
  cpuCores: number | null;
  cpuPercent: number | null;
  memTotalMb: number | null;
  memUsedMb: number | null;
  memPercent: number | null;
  diskPercent: number | null;
  diskAvailGb: number | null;
  load1m: number | null;
  uptimeSecs: number | null;
  error: string | null;
}

const TARGET_STORAGE_KEY = "yunsuo_project_targets";
const SIDEBAR_COLLAPSED_KEY = "yunsuo_sidebar_collapsed";

function loadSavedSidebarCollapsed(): boolean {
  try {
    const raw = localStorage.getItem(SIDEBAR_COLLAPSED_KEY);
    // 默认折叠为仅图标态，保持紧凑布局
    return raw === null ? true : raw === "true";
  } catch {
    return true;
  }
}

function persistSidebarCollapsed(collapsed: boolean) {
  try {
    localStorage.setItem(SIDEBAR_COLLAPSED_KEY, String(collapsed));
  } catch {
    /* 忽略本地存储异常 */
  }
}

function loadSavedTargets(): Record<number, ProjectTarget> {
  try {
    const raw = localStorage.getItem(TARGET_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

function persistTargets(map: Record<number, ProjectTarget>) {
  try {
    localStorage.setItem(TARGET_STORAGE_KEY, JSON.stringify(map));
  } catch {
    /* 忽略本地存储空间不足等异常 */
  }
}

export const useAppStore = defineStore("app", () => {
  const servers = ref<Server[]>([]);
  const projects = ref<Project[]>([]);
  // 首屏归位核心功能「一键部署」（refresh 完成后自动选中首个项目）
  const view = ref<View>({ kind: "project", id: null });
  const loaded = ref(false);
  /** 各项目最近一次部署/回滚状态（success/failed/cancelled） */
  const projectStatus = ref<Record<number, string>>({});
  /** 各项目上次选中的目标服务器与环境（跨切换、跨重启保留） */
  const projectTargets = ref<Record<number, ProjectTarget>>(loadSavedTargets());
  /** 服务器连接测试结果（跨页面保留） */
  const serverTests = ref<Record<number, { status: "testing" | "done"; result?: TestResult }>>({});
  /** 服务器监控页当前选中的服务器 ID */
  const monitorServerId = ref<number | null>(null);
  /** 上次选中的项目 ID，便于从图标轨一键回到部署页 */
  const lastProjectId = ref<number | null>(null);
  /** 左侧主导航菜单栏是否折叠为仅图标态 */
  const sidebarCollapsed = ref(loadSavedSidebarCollapsed());
  /** 供底部状态栏与节点列表复用的最新遥测摘要 */
  const telemetrySummary = ref<TelemetrySummary | null>(null);
  /** 各节点最近一次采样 CPU%（保留兼容） */
  const serverCpuCache = ref<Record<number, number | null>>({});
  /** 各服务器节点的真实实时探测结果（按 server_id 隔离） */
  const serverNodes = ref<Record<number, ServerNodeState>>({});
  /** 是否正在批量探测所有服务器节点 */
  const probingAllNodes = ref(false);
  /** 正在探测中的节点集合，避免同一节点并发重复触发 */
  const probingNodeIds = new Set<number>();
  /** 递增序号，防止过期探测回包覆盖最新真实采样 */
  const nodeProbeSeq = new Map<number, number>();
  /** 由侧边栏「更多操作」发起、需在 ProjectView 中执行的待处理动作 */
  const pendingProjectAction = ref<PendingProjectAction | null>(null);
  /** 由侧边栏或部署页发起、在服务器排障工作台自动打开 SSH 终端的请求 */
  const pendingTerminalRequest = ref<PendingTerminalRequest | null>(null);
  let pendingActionSeq = 0;

  function getProjectTarget(projectId: number): ProjectTarget | null {
    return projectTargets.value[projectId] ?? null;
  }

  function setProjectTarget(projectId: number, serverId: number, env: string) {
    projectTargets.value[projectId] = { serverId, env };
    persistTargets(projectTargets.value);
  }

  function removeProjectTarget(projectId: number) {
    if (projectId in projectTargets.value) {
      delete projectTargets.value[projectId];
      persistTargets(projectTargets.value);
    }
  }

  async function refresh() {
    const [s, p, statuses] = await Promise.all([
      api.listServers(),
      api.listProjects(),
      api.listProjectDeployStatuses().catch(async () => {
        const h = await api.listHistory(null);
        const map: Record<number, string> = {};
        for (const r of h) {
          if (r.kind === "package") continue;
          if (!(r.project_id in map)) map[r.project_id] = r.status;
        }
        return map;
      }),
    ]);
    servers.value = s;
    projects.value = p;
    projectStatus.value = statuses;
    loaded.value = true;

    // 清理已删除服务器的节点探测缓存
    const validServerIds = new Set(s.map((item) => item.id));
    for (const key of Object.keys(serverNodes.value)) {
      const sid = Number(key);
      if (!validServerIds.has(sid)) {
        delete serverNodes.value[sid];
        delete serverCpuCache.value[sid];
      }
    }

    if (!monitorServerId.value || !s.some((x) => x.id === monitorServerId.value)) {
      monitorServerId.value = s.length > 0 ? s[0].id : null;
    }
    if (!lastProjectId.value && p.length > 0) {
      lastProjectId.value = p[0].id;
    }
    if (view.value.kind === "project") {
      const curId = view.value.id;
      if (curId !== null && !p.some((x) => x.id === curId)) {
        view.value = { kind: "project", id: p.length ? p[0].id : null };
      } else if (curId === null && p.length > 0) {
        view.value = { kind: "project", id: p[0].id };
      }
    }
  }

  /** 即时更新单个项目的部署状态，避免部署结束或本地失败时与侧边栏产生闪烁/不同步 */
  function setProjectStatus(projectId: number, status: "success" | "failed" | "cancelled") {
    projectStatus.value = { ...projectStatus.value, [projectId]: status };
  }

  /** 请求在指定项目的详情页执行动作（如查看运行日志、打开部署配置） */
  function requestProjectAction(projectId: number, action: PendingProjectActionKind) {
    openProject(projectId);
    pendingProjectAction.value = { projectId, action, nonce: ++pendingActionSeq };
  }

  function consumeProjectAction(projectId: number): PendingProjectActionKind | null {
    const cur = pendingProjectAction.value;
    if (!cur || cur.projectId !== projectId) return null;
    pendingProjectAction.value = null;
    return cur.action;
  }

  function openProject(id: number) {
    lastProjectId.value = id;
    view.value = { kind: "project", id };
  }

  function openDeployView() {
    const validLast = lastProjectId.value && projects.value.some((p) => p.id === lastProjectId.value);
    const id = validLast ? lastProjectId.value : projects.value[0]?.id ?? null;
    if (id !== null) lastProjectId.value = id;
    view.value = { kind: "project", id };
  }

  function openServerMonitor(serverId?: number | null) {
    if (serverId) {
      monitorServerId.value = serverId;
    } else if (!monitorServerId.value && servers.value.length > 0) {
      monitorServerId.value = servers.value[0].id;
    }
    view.value = { kind: "monitor" };
  }

  function requestServerTerminal(serverId: number, initialDir: string | null = null) {
    monitorServerId.value = serverId;
    view.value = { kind: "monitor" };
    pendingTerminalRequest.value = {
      serverId,
      initialDir,
      nonce: ++pendingActionSeq,
    };
  }

  function consumeServerTerminal(serverId: number): PendingTerminalRequest | null {
    const cur = pendingTerminalRequest.value;
    if (!cur || cur.serverId !== serverId) return null;
    pendingTerminalRequest.value = null;
    return cur;
  }

  function toggleSidebar() {
    sidebarCollapsed.value = !sidebarCollapsed.value;
    persistSidebarCollapsed(sidebarCollapsed.value);
  }

  function updateTelemetrySummary(summary: TelemetrySummary | null) {
    telemetrySummary.value = summary;
    if (summary) {
      serverCpuCache.value[summary.serverId] = summary.cpuPercent;
    }
  }

  function applyNodeMetrics(metrics: ServerNodeMetrics) {
    const sid = metrics.server_id;
    serverNodes.value[sid] = {
      status: metrics.online ? "online" : "offline",
      online: metrics.online,
      latencyMs: metrics.online ? metrics.latency_ms : null,
      sampledAt: metrics.sampled_at,
      hostname: metrics.hostname,
      osName: metrics.os_name,
      cpuCores: metrics.cpu_cores,
      cpuPercent: metrics.cpu_percent,
      memTotalMb: metrics.mem_total_mb,
      memUsedMb: metrics.mem_used_mb,
      memPercent: metrics.mem_percent,
      diskPercent: metrics.disk_percent,
      diskAvailGb: metrics.disk_avail_gb,
      load1m: metrics.load_1m,
      uptimeSecs: metrics.uptime_secs,
      error: metrics.error,
    };
    serverCpuCache.value[sid] = metrics.online ? metrics.cpu_percent : null;
  }

  /** 将监控页完整真实快照同步至侧边栏服务器节点，避免重复采样 */
  function updateServerNodeFromSnapshot(snap: ServerSnapshot) {
    const sid = snap.server_id;
    nodeProbeSeq.set(sid, (nodeProbeSeq.get(sid) ?? 0) + 1);
    const shortTs = snap.sampled_at.includes(" ")
      ? snap.sampled_at.split(" ").pop() || snap.sampled_at
      : snap.sampled_at;
    const rootDisk =
      snap.system.disks.find((d) => d.mount === "/") ?? snap.system.disks[0] ?? null;
    const diskAvailGb = rootDisk
      ? rootDisk.avail_gb
      : snap.system.disk_total_gb > 0
        ? Math.max(0, Number((snap.system.disk_total_gb - snap.system.disk_used_gb).toFixed(1)))
        : null;
    serverNodes.value[sid] = {
      status: "online",
      online: true,
      latencyMs: snap.latency_ms,
      sampledAt: shortTs,
      hostname: snap.system.hostname,
      osName: snap.system.os_name,
      cpuCores: snap.system.cpu_cores > 0 ? snap.system.cpu_cores : null,
      cpuPercent: snap.system.cpu_percent,
      memTotalMb: snap.system.mem_total_mb > 0 ? snap.system.mem_total_mb : null,
      memUsedMb: snap.system.mem_total_mb > 0 ? snap.system.mem_used_mb : null,
      memPercent: snap.system.mem_total_mb > 0 ? snap.system.mem_percent : null,
      diskPercent: snap.system.disk_total_gb > 0 ? snap.system.disk_percent : null,
      diskAvailGb,
      load1m: Number.isFinite(snap.system.load_avg[0]) ? snap.system.load_avg[0] : null,
      uptimeSecs: snap.system.uptime_secs > 0 ? snap.system.uptime_secs : null,
      error: null,
    };
    serverCpuCache.value[sid] = snap.system.cpu_percent;
  }

  /** 采样失败时立即标记节点离线并清空旧资源读数，避免展示过期假象 */
  function markServerNodeOffline(serverId: number, errorMessage: string) {
    nodeProbeSeq.set(serverId, (nodeProbeSeq.get(serverId) ?? 0) + 1);
    const nowTs = new Date().toTimeString().slice(0, 8);
    serverNodes.value[serverId] = {
      status: "offline",
      online: false,
      latencyMs: null,
      sampledAt: nowTs,
      hostname: "",
      osName: "",
      cpuCores: null,
      cpuPercent: null,
      memTotalMb: null,
      memUsedMb: null,
      memPercent: null,
      diskPercent: null,
      diskAvailGb: null,
      load1m: null,
      uptimeSecs: null,
      error: errorMessage,
    };
    serverCpuCache.value[serverId] = null;
  }

  /** 轻量探测单个服务器节点的真实状态与资源占用 */
  async function probeServerNode(serverId: number) {
    if (probingNodeIds.has(serverId)) return;
    probingNodeIds.add(serverId);
    const seq = (nodeProbeSeq.get(serverId) ?? 0) + 1;
    nodeProbeSeq.set(serverId, seq);

    // 仅首次尚无记录时展示“探测中”，后续后台刷新保持静默更新不闪烁
    if (!serverNodes.value[serverId]) {
      serverNodes.value[serverId] = {
        status: "probing",
        online: false,
        latencyMs: null,
        sampledAt: "",
        hostname: "",
        osName: "",
        cpuCores: null,
        cpuPercent: null,
        memTotalMb: null,
        memUsedMb: null,
        memPercent: null,
        diskPercent: null,
        diskAvailGb: null,
        load1m: null,
        uptimeSecs: null,
        error: null,
      };
    }

    try {
      const metrics = await api.probeServerNode(serverId);
      if (nodeProbeSeq.get(serverId) !== seq) return;
      applyNodeMetrics(metrics);
    } catch (e) {
      if (nodeProbeSeq.get(serverId) !== seq) return;
      markServerNodeOffline(serverId, String(e));
    } finally {
      probingNodeIds.delete(serverId);
    }
  }

  /** 并发探测所有服务器节点（可跳过当前监控页正在实时采样的节点） */
  async function probeAllServerNodes(options?: { skipServerId?: number | null }) {
    const targets = servers.value.filter((s) => s.id !== options?.skipServerId);
    if (targets.length === 0) return;
    probingAllNodes.value = true;
    try {
      await Promise.allSettled(targets.map((s) => probeServerNode(s.id)));
    } finally {
      probingAllNodes.value = false;
    }
  }

  /** 切换服务器节点置顶状态并同步列表顺序 */
  async function toggleServerPin(id: number) {
    const target = servers.value.find((s) => s.id === id);
    if (!target) return;
    const nextPinned = !target.pinned;
    await api.toggleServerPin(id, nextPinned);
    servers.value = await api.listServers();
  }

  /** 拖拽排序服务器节点后立即乐观更新列表，并持久化到 SQLite */
  async function reorderServers(orderedIds: number[]) {
    const byId = new Map(servers.value.map((s) => [s.id, s]));
    const next: Server[] = [];
    orderedIds.forEach((id, idx) => {
      const item = byId.get(id);
      if (item) {
        next.push({ ...item, sort_order: idx });
        byId.delete(id);
      }
    });
    for (const rest of byId.values()) {
      next.push(rest);
    }
    servers.value = next;
    try {
      await api.reorderServers(orderedIds);
    } catch {
      servers.value = await api.listServers();
    }
  }

  /** 切换项目置顶状态并同步列表顺序 */
  async function toggleProjectPin(id: number) {
    const target = projects.value.find((p) => p.id === id);
    if (!target) return;
    const nextPinned = !target.pinned;
    await api.toggleProjectPin(id, nextPinned);
    projects.value = await api.listProjects();
  }

  /** 拖拽排序后立即乐观更新列表，并持久化到 SQLite */
  async function reorderProjects(orderedIds: number[]) {
    const byId = new Map(projects.value.map((p) => [p.id, p]));
    const next: Project[] = [];
    orderedIds.forEach((id, idx) => {
      const item = byId.get(id);
      if (item) {
        next.push({ ...item, sort_order: idx });
        byId.delete(id);
      }
    });
    for (const rest of byId.values()) {
      next.push(rest);
    }
    projects.value = next;
    try {
      await api.reorderProjects(orderedIds);
    } catch {
      projects.value = await api.listProjects();
    }
  }

  return {
    servers,
    projects,
    view,
    loaded,
    projectStatus,
    projectTargets,
    serverTests,
    monitorServerId,
    lastProjectId,
    sidebarCollapsed,
    telemetrySummary,
    serverCpuCache,
    serverNodes,
    probingAllNodes,
    pendingProjectAction,
    pendingTerminalRequest,
    getProjectTarget,
    setProjectTarget,
    removeProjectTarget,
    setProjectStatus,
    requestProjectAction,
    consumeProjectAction,
    requestServerTerminal,
    consumeServerTerminal,
    refresh,
    openProject,
    openDeployView,
    openServerMonitor,
    toggleSidebar,
    updateTelemetrySummary,
    updateServerNodeFromSnapshot,
    markServerNodeOffline,
    probeServerNode,
    probeAllServerNodes,
    toggleServerPin,
    reorderServers,
    toggleProjectPin,
    reorderProjects,
  };
});

if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useAppStore, import.meta.hot));
}
