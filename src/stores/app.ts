import { defineStore } from "pinia";
import { ref } from "vue";
import { api } from "@/ipc";
import type { Project, Server, TestResult } from "@/ipc/types";

export type View =
  | { kind: "project"; id: number | null }
  | { kind: "local-run" }
  | { kind: "monitor" }
  | { kind: "servers" }
  | { kind: "history" }
  | { kind: "settings" };

export interface ProjectTarget {
  serverId: number;
  env: string;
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

const TARGET_STORAGE_KEY = "yunsuo_project_targets";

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
  const view = ref<View>({ kind: "monitor" });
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
  /** 动态上下文侧栏是否折叠 */
  const sidebarCollapsed = ref(false);
  /** 供底部状态栏与节点列表复用的最新遥测摘要 */
  const telemetrySummary = ref<TelemetrySummary | null>(null);
  /** 各节点最近一次采样 CPU%（用于侧栏迷你读数展示） */
  const serverCpuCache = ref<Record<number, number | null>>({});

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
    const [s, p, h] = await Promise.all([api.listServers(), api.listProjects(), api.listHistory(null)]);
    servers.value = s;
    projects.value = p;
    const map: Record<number, string> = {};
    for (const r of h) {
      if (!(r.project_id in map)) map[r.project_id] = r.status;
    }
    projectStatus.value = map;
    loaded.value = true;

    if (!monitorServerId.value && s.length > 0) {
      monitorServerId.value = s[0].id;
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

  function openServerMonitor(serverId: number) {
    monitorServerId.value = serverId;
    view.value = { kind: "monitor" };
  }

  function toggleSidebar() {
    sidebarCollapsed.value = !sidebarCollapsed.value;
  }

  function updateTelemetrySummary(summary: TelemetrySummary | null) {
    telemetrySummary.value = summary;
    if (summary) {
      serverCpuCache.value[summary.serverId] = summary.cpuPercent;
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
    getProjectTarget,
    setProjectTarget,
    removeProjectTarget,
    refresh,
    openProject,
    openDeployView,
    openServerMonitor,
    toggleSidebar,
    updateTelemetrySummary,
    toggleProjectPin,
    reorderProjects,
  };
});
