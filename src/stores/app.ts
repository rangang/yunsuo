import { defineStore } from "pinia";
import { ref } from "vue";
import { api } from "@/ipc";
import type { Project, Server, TestResult } from "@/ipc/types";

export type View =
  | { kind: "project"; id: number }
  | { kind: "local-run" }
  | { kind: "monitor" }
  | { kind: "servers" }
  | { kind: "history" }
  | { kind: "settings" };

export interface ProjectTarget {
  serverId: number;
  env: string;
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
  const view = ref<View>({ kind: "servers" });
  const loaded = ref(false);
  /** 各项目最近一次部署/回滚状态（success/failed/cancelled） */
  const projectStatus = ref<Record<number, string>>({});
  /** 各项目上次选中的目标服务器与环境（跨切换、跨重启保留） */
  const projectTargets = ref<Record<number, ProjectTarget>>(loadSavedTargets());
  /** 服务器连接测试结果（跨页面保留） */
  const serverTests = ref<Record<number, { status: "testing" | "done"; result?: TestResult }>>({});
  /** 服务器监控页当前选中的服务器 ID */
  const monitorServerId = ref<number | null>(null);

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
    if (view.value.kind === "project" && !p.some((x) => x.id === (view.value as { id: number }).id)) {
      view.value = p.length ? { kind: "project", id: p[0].id } : { kind: "servers" };
    }
  }

  function openProject(id: number) {
    view.value = { kind: "project", id };
  }

  function openServerMonitor(serverId: number) {
    monitorServerId.value = serverId;
    view.value = { kind: "monitor" };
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
    getProjectTarget,
    setProjectTarget,
    removeProjectTarget,
    refresh,
    openProject,
    openServerMonitor,
  };
});