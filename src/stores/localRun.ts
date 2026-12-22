import { defineStore } from "pinia";
import { computed, markRaw, ref } from "vue";
import { api, onLocalRunEvent } from "@/ipc";
import type {
  LocalLogLine,
  LocalRunEvent,
  LocalService,
  LocalServiceState,
} from "@/ipc/types";

const MAX_FRONT_LOGS = 2000;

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
  /** 每个运行中服务的实时物理内存占用（MB） */
  const memoryMap = ref<Record<number, number>>({});
  /** 每个服务的日志版本号：即使达到 2000 行上限被裁切，新日志仍会递增版本号以触发自动滚底 */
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
  const totalMemoryMb = computed(() =>
    Object.values(memoryMap.value).reduce((sum, mb) => sum + mb, 0),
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
      if (e.state.status === "stopped" || e.state.status === "error") {
        delete memoryMap.value[e.state.service_id];
      }
    } else if (e.type === "log") {
      const list = logs.value[e.service_id] ?? (logs.value[e.service_id] = []);
      // NOTE: 日志行只读不可变，使用 markRaw 避免 Vue 为上万行日志创建响应式 Proxy 占用 V8 内存
      list.push(markRaw(e.line));
      if (list.length > MAX_FRONT_LOGS) {
        list.splice(0, list.length - MAX_FRONT_LOGS);
      }
      bumpLogVersion(e.service_id);
    } else if (e.type === "log_batch") {
      if (e.lines.length === 0) return;
      const list = logs.value[e.service_id] ?? (logs.value[e.service_id] = []);
      list.push(...e.lines.map((l) => markRaw(l)));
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
        logs.value[serviceId] = buffered.map((l) => markRaw(l));
        bumpLogVersion(serviceId);
      }
    }
  }

  async function refreshMemoryUsage() {
    if (activeCount.value === 0) {
      memoryMap.value = {};
      return;
    }
    try {
      memoryMap.value = await api.getLocalMemoryUsage();
    } catch {
      // 采样失败不影响主流程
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

  /** 切换本地运行服务置顶状态并同步列表顺序 */
  async function toggleServicePin(id: number) {
    const target = services.value.find((s) => s.id === id);
    if (!target) return;
    await api.toggleLocalServicePin(id, !target.pinned);
    services.value = await api.listLocalServices();
  }

  /** 拖拽排序后立即乐观更新列表顺序，并持久化到 SQLite（同时生效于批量按序启动） */
  async function reorderServices(orderedIds: number[]) {
    const byId = new Map(services.value.map((s) => [s.id, s]));
    const next: LocalService[] = [];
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
    services.value = next;
    try {
      await api.reorderLocalServices(orderedIds);
    } catch {
      services.value = await api.listLocalServices();
    }
  }

  return {
    services,
    states,
    logs,
    memoryMap,
    totalMemoryMb,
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
    refreshMemoryUsage,
    selectService,
    startService,
    stopService,
    startBatch,
    stopBatch,
    stopAll,
    clearLogs,
    toggleServicePin,
    reorderServices,
  };
});
