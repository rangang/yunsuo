import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { api, onLocalRunEvent } from "@/ipc";
import type {
  LocalLogLine,
  LocalRunEvent,
  LocalService,
  LocalServiceState,
} from "@/ipc/types";

const MAX_FRONT_LOGS = 5000;

export function defaultState(serviceId: number): LocalServiceState {
  return {
    service_id: serviceId,
    status: "stopped",
    pid: null,
    detected_port: null,
    started_at: null,
    exit_code: null,
    port_conflict: false,
    stale_target: false,
    message: null,
  };
}

export const useLocalRunStore = defineStore("localRun", () => {
  const services = ref<LocalService[]>([]);
  const states = ref<Record<number, LocalServiceState>>({});
  const logs = ref<Record<number, LocalLogLine[]>>({});
  /** 每个服务的日志版本号：即使达到 5000 行上限被裁切，新日志仍会递增版本号以触发自动滚底 */
  const logVersions = ref<Record<number, number>>({});
  const selectedId = ref<number | null>(null);
  const initialized = ref(false);
  let listening = false;

  const runningCount = computed(
    () => Object.values(states.value).filter((s) => s.status === "running").length,
  );
  const activeCount = computed(
    () =>
      Object.values(states.value).filter((s) =>
        ["building", "starting", "running"].includes(s.status),
      ).length,
  );
  const startingCount = computed(
    () =>
      Object.values(states.value).filter((s) =>
        ["building", "starting"].includes(s.status),
      ).length,
  );
  const errorCount = computed(
    () => Object.values(states.value).filter((s) => s.status === "error").length,
  );

  function getState(id: number): LocalServiceState {
    return states.value[id] ?? defaultState(id);
  }

  function bumpLogVersion(serviceId: number) {
    logVersions.value[serviceId] = (logVersions.value[serviceId] ?? 0) + 1;
  }

  function handleEvent(e: LocalRunEvent) {
    if (e.type === "state") {
      states.value[e.state.service_id] = e.state;
    } else if (e.type === "log") {
      const list = logs.value[e.service_id] ?? (logs.value[e.service_id] = []);
      list.push(e.line);
      if (list.length > MAX_FRONT_LOGS) {
        list.splice(0, list.length - MAX_FRONT_LOGS);
      }
      bumpLogVersion(e.service_id);
    } else if (e.type === "log_batch") {
      if (e.lines.length === 0) return;
      const list = logs.value[e.service_id] ?? (logs.value[e.service_id] = []);
      list.push(...e.lines);
      if (list.length > MAX_FRONT_LOGS) {
        list.splice(0, list.length - MAX_FRONT_LOGS);
      }
      bumpLogVersion(e.service_id);
    } else if (e.type === "cleared") {
      logs.value[e.service_id] = [];
      bumpLogVersion(e.service_id);
    }
  }

  async function ensureInit() {
    if (!listening) {
      listening = true;
      await onLocalRunEvent(handleEvent);
    }
    await refresh();
    initialized.value = true;
  }

  async function refresh() {
    const [list, stateList] = await Promise.all([
      api.listLocalServices(),
      api.listLocalStates(),
    ]);
    services.value = list;
    const nextStates: Record<number, LocalServiceState> = {};
    for (const st of stateList) {
      nextStates[st.service_id] = st;
    }
    states.value = nextStates;

    if (selectedId.value === null || !list.some((s) => s.id === selectedId.value)) {
      selectedId.value = list.length > 0 ? list[0].id : null;
    }
    if (selectedId.value !== null) {
      await loadLogsIfEmpty(selectedId.value);
    }
  }

  async function loadLogsIfEmpty(serviceId: number) {
    if (!logs.value[serviceId] || logs.value[serviceId].length === 0) {
      const buffered = await api.getLocalLogs(serviceId);
      if (buffered.length > 0) {
        logs.value[serviceId] = buffered;
        bumpLogVersion(serviceId);
      }
    }
  }

  async function selectService(id: number) {
    selectedId.value = id;
    await loadLogsIfEmpty(id);
  }

  async function startService(id: number, withBuild = false, cleanTarget = false) {
    selectedId.value = id;
    await api.startLocalService(id, withBuild, cleanTarget);
  }

  async function stopService(id: number) {
    await api.stopLocalService(id);
  }

  /** 按组内 sort_order 顺序依次启动多个服务 */
  async function startBatch(ids: number[], withBuild = false) {
    const ordered = services.value
      .filter((s) => ids.includes(s.id))
      .sort((a, b) => a.sort_order - b.sort_order || a.id - b.id);
    for (const svc of ordered) {
      const st = getState(svc.id);
      if (["running", "starting", "building"].includes(st.status)) continue;
      await api.startLocalService(svc.id, withBuild);
      // 微服务批量拉起稍微错峰 350ms，避免同时抢占 CPU/磁盘
      await new Promise((r) => setTimeout(r, 350));
    }
  }

  async function stopBatch(ids: number[]) {
    await Promise.all(ids.map((id) => api.stopLocalService(id)));
  }

  async function stopAll() {
    await api.stopAllLocalServices();
  }

  async function clearLogs(id: number) {
    await api.clearLocalLogs(id);
  }

  return {
    services,
    states,
    logs,
    logVersions,
    selectedId,
    initialized,
    runningCount,
    activeCount,
    startingCount,
    errorCount,
    getState,
    ensureInit,
    refresh,
    selectService,
    startService,
    stopService,
    startBatch,
    stopBatch,
    stopAll,
    clearLogs,
  };
});
