import { defineStore } from "pinia";
import { reactive, ref } from "vue";
import { onDeployEvent } from "@/ipc";
import type { DeployEvent } from "@/ipc/types";
import { useAppStore } from "@/stores/app";

export interface StepState {
  status: "pending" | "running" | "done" | "failed";
  detail: string | null;
}

export interface DeployLogLine {
  line: string;
  level: string;
}

export interface DeployProgress {
  uploaded: number;
  total: number;
  speed_bps: number;
}

export interface DeployResult {
  ok: boolean;
  cancelled: boolean;
  message: string;
  duration_ms: number;
  output_path?: string | null;
  backup_ref?: string | null;
}

export interface ProjectDeployState {
  mode: "deploy" | "rollback" | "package";
  serverId: number | null;
  envName: string | null;
  engineSteps: Record<string, StepState>;
  logs: DeployLogLine[];
  logVersion: number;
  progress: DeployProgress | null;
  result: DeployResult | null;
  running: boolean;
  startedAt: number | null;
  elapsed: number;
}

export interface RunTargetMeta {
  serverId?: number | null;
  envName?: string | null;
}

const MAX_DEPLOY_LOGS = 2000;

function createEmptyState(): ProjectDeployState {
  return {
    mode: "deploy",
    serverId: null,
    envName: null,
    engineSteps: {},
    logs: [],
    logVersion: 0,
    progress: null,
    result: null,
    running: false,
    startedAt: null,
    elapsed: 0,
  };
}

/**
 * 全局部署运行时状态 Store：
 * 保持各项目的部署进度、步骤、结果与日志在页面切换时不丢失，
 * 并在后台持续接收 Tauri 部署事件。
 */
export const useDeployStore = defineStore("deploy", () => {
  const states = reactive<Record<number, ProjectDeployState>>({});
  const initialized = ref(false);
  let listening = false;
  let ticker: ReturnType<typeof setInterval> | null = null;

  function ensureState(projectId: number): ProjectDeployState {
    if (!states[projectId]) {
      states[projectId] = createEmptyState();
    }
    return states[projectId];
  }

  function getState(projectId: number): ProjectDeployState {
    return ensureState(projectId);
  }

  function startTickerIfNeeded() {
    if (ticker) return;
    ticker = setInterval(() => {
      let anyRunning = false;
      const now = Date.now();
      for (const st of Object.values(states)) {
        if (st.running && st.startedAt !== null) {
          st.elapsed = Math.max(0, now - st.startedAt);
          anyRunning = true;
        }
      }
      if (!anyRunning && ticker) {
        clearInterval(ticker);
        ticker = null;
      }
    }, 1000);
  }

  function pushLog(projectId: number, line: string, level: string) {
    const st = ensureState(projectId);
    st.logs.push({ line, level });
    if (st.logs.length > MAX_DEPLOY_LOGS) {
      st.logs.splice(0, st.logs.length - MAX_DEPLOY_LOGS);
    }
    st.logVersion += 1;
  }

  function startRun(
    projectId: number,
    mode: "deploy" | "rollback" | "package",
    target?: RunTargetMeta
  ) {
    const st = ensureState(projectId);
    st.mode = mode;
    st.serverId = target?.serverId ?? null;
    st.envName = target?.envName ?? null;
    st.engineSteps = {};
    st.logs = [];
    st.logVersion += 1;
    st.progress = null;
    st.result = null;
    st.elapsed = 0;
    st.startedAt = Date.now();
    st.running = true;
    startTickerIfNeeded();
  }

  /**
   * 备份当前运行状态快照，避免后端同步拒绝新任务（如并发锁冲突）时覆盖原有失败日志
   */
  function snapshotState(projectId: number): ProjectDeployState {
    const st = ensureState(projectId);
    return {
      mode: st.mode,
      serverId: st.serverId,
      envName: st.envName,
      engineSteps: Object.fromEntries(
        Object.entries(st.engineSteps).map(([k, v]) => [k, { ...v }])
      ),
      logs: st.logs.map((l) => ({ ...l })),
      logVersion: st.logVersion,
      progress: st.progress ? { ...st.progress } : null,
      result: st.result ? { ...st.result } : null,
      running: st.running,
      startedAt: st.startedAt,
      elapsed: st.elapsed,
    };
  }

  function restoreState(projectId: number, snap: ProjectDeployState) {
    states[projectId] = snap;
  }

  function failLocal(projectId: number, err: unknown) {
    const st = ensureState(projectId);
    st.running = false;
    st.startedAt = null;
    st.result = { ok: false, cancelled: false, message: String(err), duration_ms: st.elapsed };
  }

  function clearState(projectId: number) {
    delete states[projectId];
  }

  function handleEvent(e: DeployEvent) {
    const st = ensureState(e.project_id);
    switch (e.type) {
      case "step":
        st.engineSteps[e.step] = { status: e.status, detail: e.detail };
        break;
      case "log":
        pushLog(e.project_id, e.line, e.level);
        break;
      case "progress":
        st.progress = { uploaded: e.uploaded, total: e.total, speed_bps: e.speed_bps };
        break;
      case "finished":
        st.running = false;
        st.startedAt = null;
        if (e.duration_ms > 0) {
          st.elapsed = e.duration_ms;
        }
        st.result = {
          ok: e.ok,
          cancelled: e.cancelled,
          message: e.message,
          duration_ms: e.duration_ms,
          output_path: e.output_path ?? null,
          backup_ref: e.backup_ref ?? null,
        };
        useAppStore().refresh();
        break;
    }
  }

  async function ensureInit() {
    if (!listening) {
      listening = true;
      await onDeployEvent(handleEvent);
    }
    initialized.value = true;
  }

  return {
    states,
    initialized,
    getState,
    startRun,
    snapshotState,
    restoreState,
    failLocal,
    pushLog,
    clearState,
    ensureInit,
  };
});
