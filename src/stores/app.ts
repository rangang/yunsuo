import { acceptHMRUpdate, defineStore } from "pinia";
import { ref } from "vue";
import { api } from "@/ipc";
import type { Project, Server, TestResult } from "@/ipc/types";

export type View =
  | { kind: "project"; id: number | null }
  | { kind: "local-run" }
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

export interface PendingTerminalRequest {
  serverId: number;
  initialDir: string | null;
  nonce: number;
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
  /** 上次选中的项目 ID，便于从图标轨一键回到部署页 */
  const lastProjectId = ref<number | null>(null);
  /** 左侧主导航菜单栏是否折叠为仅图标态 */
  const sidebarCollapsed = ref(loadSavedSidebarCollapsed());
  /** 由侧边栏「更多操作」发起、需在 ProjectView 中执行的待处理动作 */
  const pendingProjectAction = ref<PendingProjectAction | null>(null);
  /** 由部署页等位置发起、在服务器管理页自动打开 SSH 终端的请求 */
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

    // 清理已删除服务器的测试缓存
    const validServerIds = new Set(s.map((item) => item.id));
    for (const key of Object.keys(serverTests.value)) {
      const sid = Number(key);
      if (!validServerIds.has(sid)) {
        delete serverTests.value[sid];
      }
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

  function openServersView() {
    view.value = { kind: "servers" };
  }

  function requestServerTerminal(serverId: number, initialDir: string | null = null) {
    view.value = { kind: "servers" };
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
    lastProjectId,
    sidebarCollapsed,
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
    openServersView,
    toggleSidebar,
    toggleServerPin,
    reorderServers,
    toggleProjectPin,
    reorderProjects,
  };
});

if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useAppStore, import.meta.hot));
}
