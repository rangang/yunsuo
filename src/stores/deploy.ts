import { acceptHMRUpdate, defineStore } from "pinia";
import { markRaw, reactive, ref } from "vue";
import { api, onDeployEvent } from "@/ipc";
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
  /** 后台执行结束后尚未被用户切回查看（类似 Agent 侧边栏未读完成/失败态） */
  unseen: boolean;
  /** 是否已尝试从 SQLite 历史记录恢复最近一次部署信息 */
  hydrated: boolean;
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
    unseen: false,
    hydrated: false,
    startedAt: null,
    elapsed: 0,
  };
}

/** 按任务类型还原步骤顺序，用于在重启/更新后回显上次部署的步骤进度 */
function stepOrderForKind(kind: "deploy" | "rollback" | "package"): string[] {
  if (kind === "rollback") return ["connect", "rollback"];
  if (kind === "package") return ["prepare", "build", "package"];
  return ["prepare", "build", "package", "connect", "upload", "deploy", "verify"];
}

const FULL_TIMESTAMP_PREFIX_RE = /^\[\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}\]/;
const TIME_ONLY_PREFIX_RE = /^\[(\d{2}):(\d{2}):(\d{2})\](.*)$/;
const STARTED_AT_DATE_RE = /^(\d{4})-(\d{2})-(\d{2})/;

function pad2(value: number): string {
  return String(value).padStart(2, "0");
}

function formatDateYmd(date: Date): string {
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
}

function formatNowTimestamp(): string {
  const now = new Date();
  return `${formatDateYmd(now)} ${pad2(now.getHours())}:${pad2(now.getMinutes())}:${pad2(now.getSeconds())}`;
}

/**
 * 确保实时部署日志带有完整的年月日时分秒前缀
 * @param line 原始日志行
 * @returns 带有 [YYYY-MM-DD HH:MM:SS] 前缀的日志行
 */
function ensureDeployLogTimestamp(line: string): string {
  if (FULL_TIMESTAMP_PREFIX_RE.test(line)) {
    return line;
  }
  const timeOnlyMatch = TIME_ONLY_PREFIX_RE.exec(line);
  if (timeOnlyMatch) {
    return `[${formatDateYmd(new Date())} ${timeOnlyMatch[1]}:${timeOnlyMatch[2]}:${timeOnlyMatch[3]}]${timeOnlyMatch[4]}`;
  }
  return `[${formatNowTimestamp()}] ${line}`;
}

/**
 * 兼容旧版仅记录 [HH:MM:SS] 的历史日志文件，依据部署开始日期补全年月日（处理跨午夜场景）
 * @param lines 日志行列表
 * @param startedAt 历史记录开始时间（YYYY-MM-DD HH:MM:SS）
 * @returns 补全年月日后的日志行列表
 */
export function normalizeHistoryLogLines(lines: string[], startedAt?: string | null): string[] {
  const dateMatch = startedAt ? STARTED_AT_DATE_RE.exec(startedAt.trim()) : null;
  if (!dateMatch) {
    return lines;
  }
  let currentDate = new Date(
    Number(dateMatch[1]),
    Number(dateMatch[2]) - 1,
    Number(dateMatch[3])
  );
  let prevSeconds: number | null = null;

  return lines.map((line) => {
    if (FULL_TIMESTAMP_PREFIX_RE.test(line)) {
      return line;
    }
    const match = TIME_ONLY_PREFIX_RE.exec(line);
    if (!match) {
      return line;
    }
    const hours = Number(match[1]);
    const minutes = Number(match[2]);
    const seconds = Number(match[3]);
    const totalSeconds = hours * 3600 + minutes * 60 + seconds;
    // NOTE: 若当前行时分秒早于上一行，说明部署日志跨过午夜，日期顺延一天
    if (prevSeconds !== null && totalSeconds < prevSeconds) {
      currentDate = new Date(
        currentDate.getFullYear(),
        currentDate.getMonth(),
        currentDate.getDate() + 1
      );
    }
    prevSeconds = totalSeconds;
    return `[${formatDateYmd(currentDate)} ${match[1]}:${match[2]}:${match[3]}]${match[4]}`;
  });
}

function inferLogLevel(line: string): string {
  if (/DEPLOY_OK|✓|成功/.test(line)) return "ok";
  if (/ERROR|FATAL|✕|失败|Exception|panic/i.test(line)) return "error";
  if (/WARN|警告|已取消/i.test(line)) return "stderr";
  return "info";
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
    // NOTE: 日志行对象为不可变快照，使用 markRaw 跳过 Vue 深度响应式代理以降低大日志内存与 GC 开销
    st.logs.push(markRaw({ line: ensureDeployLogTimestamp(line), level }));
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
    st.unseen = false;
    st.hydrated = true;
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
      unseen: st.unseen,
      hydrated: st.hydrated,
      startedAt: st.startedAt,
      elapsed: st.elapsed,
    };
  }

  function restoreState(projectId: number, snap: ProjectDeployState) {
    states[projectId] = snap;
  }

  function failLocal(projectId: number, err: unknown) {
    const st = ensureState(projectId);
    const appStore = useAppStore();
    const isViewing = appStore.view.kind === "project" && appStore.view.id === projectId;
    st.running = false;
    st.unseen = !isViewing;
    st.startedAt = null;
    st.result = { ok: false, cancelled: false, message: String(err), duration_ms: st.elapsed };
    // NOTE: 仅打包属于本地操作，不应覆盖项目在服务器上的部署状态
    if (st.mode !== "package") {
      appStore.setProjectStatus(projectId, "failed");
    }
  }

  /** 用户点进对应项目查看后，清除列表上的未读完成/失败状态 */
  function markSeen(projectId: number) {
    const st = states[projectId];
    if (st && st.unseen) {
      st.unseen = false;
    }
  }

  /**
   * 应用重启、更新或页面刷新后，内存中的运行态会被清空；
   * 自动从历史记录与本地日志文件恢复该项目最近一次部署的结果、步骤与终端日志。
   */
  async function hydrateFromHistory(projectId: number) {
    const st = ensureState(projectId);
    if (st.hydrated || st.running || st.logs.length > 0 || st.result !== null) {
      return;
    }
    st.hydrated = true;
    try {
      const records = await api.listHistory(projectId);
      const latest = records[0];
      if (!latest) return;
      // 若等待 IPC 期间用户已启动新任务，则放弃历史回填
      if (st.running || st.logs.length > 0 || st.result !== null) return;

      st.mode = latest.kind;
      st.serverId = latest.server_id > 0 ? latest.server_id : null;
      st.envName = latest.env_name || null;
      st.elapsed = latest.duration_ms;
      st.unseen = false;

      const steps: Record<string, StepState> = {};
      const order = stepOrderForKind(latest.kind);
      if (latest.status === "success") {
        for (const name of order) {
          steps[name] = { status: "done", detail: null };
        }
      } else if (latest.status === "failed" && latest.failed_step) {
        for (const name of order) {
          if (name === latest.failed_step) {
            steps[name] = { status: "failed", detail: null };
            break;
          }
          steps[name] = { status: "done", detail: null };
        }
      }
      st.engineSteps = steps;

      const fallbackMsg =
        latest.status === "success"
          ? "部署成功"
          : latest.status === "cancelled"
            ? "任务已取消"
            : "部署失败";
      st.result = {
        ok: latest.status === "success",
        cancelled: latest.status === "cancelled",
        message: latest.message?.trim() || fallbackMsg,
        duration_ms: latest.duration_ms,
        output_path: latest.kind === "package" ? latest.remote_dir : null,
        backup_ref: latest.backup_ref,
      };

      if (latest.log_file) {
        try {
          const content = await api.getHistoryLog(latest.id);
          if (st.running || st.logs.length > 0) return;
          const rawLines = content
            .split(/\r?\n/)
            .filter((l, idx, arr) => idx < arr.length - 1 || l.length > 0);
          const lines = normalizeHistoryLogLines(rawLines, latest.started_at);
          const sliced = lines.length > MAX_DEPLOY_LOGS ? lines.slice(-MAX_DEPLOY_LOGS) : lines;
          st.logs = sliced.map((line) => ({ line, level: inferLogLevel(line) }));
          st.logVersion += 1;
        } catch {
          if (!st.running && st.logs.length === 0) {
            st.logs = [
              {
                line: `[${latest.started_at}] 最近一次记录的本地日志文件不存在或已被清理`,
                level: "muted",
              },
            ];
            st.logVersion += 1;
          }
        }
      }
    } catch {
      // 允许后续重试恢复
      st.hydrated = false;
    }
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
      case "finished": {
        const appStore = useAppStore();
        const isViewing = appStore.view.kind === "project" && appStore.view.id === e.project_id;
        st.running = false;
        st.unseen = !isViewing;
        st.startedAt = null;
        if (e.duration_ms > 0) {
          st.elapsed = e.duration_ms;
        }
        if (e.cancelled) {
          for (const key of Object.keys(st.engineSteps)) {
            if (st.engineSteps[key].status === "running") {
              st.engineSteps[key] = { status: "pending", detail: "已取消" };
            }
          }
        }
        st.result = {
          ok: e.ok,
          cancelled: e.cancelled,
          message: e.message,
          duration_ms: e.duration_ms,
          output_path: e.output_path ?? null,
          backup_ref: e.backup_ref ?? null,
        };
        if (st.mode !== "package") {
          const nextStatus = e.ok ? "success" : e.cancelled ? "cancelled" : "failed";
          appStore.setProjectStatus(e.project_id, nextStatus);
        }
        appStore.refresh();
        break;
      }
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
    markSeen,
    hydrateFromHistory,
    pushLog,
    clearState,
    ensureInit,
  };
});

if (import.meta.hot) {
  import.meta.hot.accept(acceptHMRUpdate(useDeployStore, import.meta.hot));
}
