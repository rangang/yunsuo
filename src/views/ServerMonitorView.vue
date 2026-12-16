<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref, watch } from "vue";
import { Plus, RefreshCw } from "lucide-vue-next";
import { api } from "@/ipc";
import { useAppStore } from "@/stores/app";
import { useDialogs } from "@/stores/dialogs";
import {
  parseLogSpec,
  type DockerContainer,
  type LinkedProjectStatus,
  type LogDiscoverRequest,
  type LogSource,
  type RemoteProcess,
  type RemoteService,
  type RemoteServiceStatus,
  type ServerActionRequest,
  type ServerActionResult,
  type ServerSnapshot,
  type ServiceCategory,
  type SystemdService,
} from "@/ipc/types";
import RemoteServiceModal, { type RemoteServicePrefill } from "@/components/RemoteServiceModal.vue";
import RemoteLogDrawer from "@/components/RemoteLogDrawer.vue";
import TelemetryOscilloscope, { type TelemetrySample } from "@/components/TelemetryOscilloscope.vue";
import TelemetryKpiCard from "@/components/TelemetryKpiCard.vue";
import UiCheckbox from "@/components/ui/UiCheckbox.vue";

type TabKind = "services" | "processes" | "systemd" | "docker";

const MAX_SAMPLES = 40;

const store = useAppStore();
const dialogs = useDialogs();

const selectedServerId = computed({
  get: () => store.monitorServerId,
  set: (v) => {
    store.monitorServerId = v;
  },
});

const currentServer = computed(
  () => store.servers.find((s) => s.id === selectedServerId.value) ?? null
);
const isBtServer = computed(() => currentServer.value?.server_type === "bt");

const snapshot = ref<ServerSnapshot | null>(null);
const loading = ref(false);
const pulsing = ref(false);
const acting = ref(false);
const error = ref("");
const activeTab = ref<TabKind>("services");
const autoRefreshSec = ref(5);

// 按服务器 ID 隔离保存真实采样历史，切换节点不丢失波形
const sampleMap = reactive<Record<number, TelemetrySample[]>>({});

const currentSamples = computed<TelemetrySample[]>(() => {
  const sid = selectedServerId.value;
  if (!sid) return [];
  return sampleMap[sid] ?? [];
});

function pushSample(sid: number, snap: ServerSnapshot) {
  if (!sampleMap[sid]) sampleMap[sid] = [];
  const arr = sampleMap[sid];
  // 截取 HH:MM:SS 紧凑时间展示
  const shortTs = snap.sampled_at.includes(" ")
    ? snap.sampled_at.split(" ").pop() || snap.sampled_at
    : snap.sampled_at;
  arr.push({
    ts: shortTs,
    cpu: snap.system.cpu_percent,
    mem: snap.system.mem_percent,
  });
  if (arr.length > MAX_SAMPLES) arr.shift();
}

const isLiveStreaming = computed(
  () => !isBtServer.value && autoRefreshSec.value > 0 && !!snapshot.value
);

const actionBanner = ref<(ServerActionResult & { showOutput: boolean }) | null>(null);

/* ---------- 进程与 Systemd 筛选 ---------- */
const procCategory = ref<"all" | ServiceCategory>("all");
const procQuery = ref("");
const showSystemProcs = ref(false);
const expandedPid = ref<number | null>(null);

const systemdFilter = ref<"all" | "active" | "failed" | "inactive">("all");
const systemdQuery = ref("");
const systemdHideSystem = ref(true);

/* ---------- 固定服务弹窗 & 远程日志抽屉 ---------- */
const serviceModal = ref<{
  service: RemoteService | null;
  prefill: RemoteServicePrefill | null;
} | null>(null);

const logDrawer = ref<{
  title: string;
  discoverReq: LogDiscoverRequest;
  initialSource: LogSource | null;
  savedDefaultSpec: string;
  canSaveDefault: boolean;
  onSaveDefault?: (spec: string) => Promise<boolean>;
} | null>(null);

// 窄屏打开日志抽屉时自动折叠左侧上下文栏，关闭后恢复
let autoCollapsedForLog = false;
watch(logDrawer, (next, prev) => {
  if (next && !prev && window.innerWidth < 1320 && !store.sidebarCollapsed) {
    store.sidebarCollapsed = true;
    autoCollapsedForLog = true;
  } else if (!next && prev && autoCollapsedForLog) {
    store.sidebarCollapsed = false;
    autoCollapsedForLog = false;
  }
});

let refreshSeq = 0;
let refreshInFlight = false;
let actionSeq = 0;
let pollTimer: ReturnType<typeof setInterval> | null = null;
let reloadTimer: ReturnType<typeof setTimeout> | null = null;
let disposed = false;
let hasPickedInitialTab = false;

const categoryMeta: Record<ServiceCategory, { label: string; tagClass: string }> = {
  nginx: { label: "Nginx", tagClass: "green" },
  nacos: { label: "Nacos", tagClass: "cyan" },
  java: { label: "Java", tagClass: "purple" },
  python: { label: "Python", tagClass: "yellow" },
  node: { label: "Node", tagClass: "blue" },
  database: { label: "DB", tagClass: "red" },
  other: { label: "其他", tagClass: "gray" },
};

const categoryOrder: ServiceCategory[] = [
  "nginx",
  "nacos",
  "java",
  "python",
  "node",
  "database",
  "other",
];

const refreshOptions = [
  { label: "3s", sec: 3 },
  { label: "5s", sec: 5 },
  { label: "10s", sec: 10 },
  { label: "暂停", sec: 0 },
];

function clearTimers() {
  if (pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
  if (reloadTimer) {
    clearTimeout(reloadTimer);
    reloadTimer = null;
  }
}

function resetAutoRefresh() {
  if (pollTimer) {
    clearInterval(pollTimer);
    pollTimer = null;
  }
  if (disposed || !selectedServerId.value || isBtServer.value || autoRefreshSec.value <= 0) {
    return;
  }
  pollTimer = setInterval(() => {
    if (!refreshInFlight && !loading.value && !acting.value && !serviceModal.value) {
      refresh(true);
    }
  }, autoRefreshSec.value * 1000);
}

function syncGlobalStatus(snap: ServerSnapshot) {
  const srv = currentServer.value;
  if (!srv) return;
  store.updateTelemetrySummary({
    serverId: srv.id,
    serverName: srv.name,
    host: srv.server_type === "bt" ? (srv.panel_url ?? "") : `${srv.host}:${srv.port}`,
    protocol: srv.server_type === "bt" ? "BT API" : "SSH",
    latencyMs: snap.latency_ms,
    sampledAt: snap.sampled_at.includes(" ")
      ? snap.sampled_at.split(" ").pop() || snap.sampled_at
      : snap.sampled_at,
    live: !isBtServer.value && autoRefreshSec.value > 0,
    cpuPercent: snap.system.cpu_percent,
  });
}

async function refresh(silent = false) {
  const sid = selectedServerId.value;
  if (!sid) return;
  const seq = ++refreshSeq;
  refreshInFlight = true;
  if (silent) {
    pulsing.value = true;
  } else {
    loading.value = true;
    error.value = "";
  }
  try {
    const snap = await api.getServerSnapshot(sid);
    if (disposed || seq !== refreshSeq || sid !== selectedServerId.value) return;
    snapshot.value = snap;
    pushSample(sid, snap);
    syncGlobalStatus(snap);
    error.value = "";
    if (!hasPickedInitialTab) {
      hasPickedInitialTab = true;
      activeTab.value =
        snap.remote_services.length > 0 || snap.linked_projects.length > 0
          ? "services"
          : "processes";
    }
    if (activeTab.value === "systemd" && !snap.has_systemd) activeTab.value = "processes";
    if (activeTab.value === "docker" && (!snap.has_docker || snap.docker_containers.length === 0)) {
      activeTab.value = "processes";
    }
  } catch (e) {
    if (disposed || seq !== refreshSeq || sid !== selectedServerId.value) return;
    error.value = String(e);
  } finally {
    if (!disposed && seq === refreshSeq) {
      refreshInFlight = false;
      loading.value = false;
      pulsing.value = false;
    }
  }
}

function initSelectedServer() {
  if (store.servers.length === 0) {
    selectedServerId.value = null;
    snapshot.value = null;
    return;
  }
  const preferred = store.monitorServerId;
  const valid = preferred && store.servers.some((s) => s.id === preferred);
  const nextId = valid ? preferred : store.servers[0].id;
  if (selectedServerId.value !== nextId) {
    selectedServerId.value = nextId;
  } else if (nextId && !snapshot.value && !loading.value) {
    const srv = store.servers.find((s) => s.id === nextId);
    autoRefreshSec.value = srv?.server_type === "bt" ? 0 : 5;
    refresh(false);
    resetAutoRefresh();
  }
}

watch(selectedServerId, (id, prev) => {
  if (id === prev) return;
  clearTimers();
  refreshInFlight = false;
  actionSeq += 1;
  acting.value = false;
  const srv = store.servers.find((s) => s.id === id);
  autoRefreshSec.value = srv?.server_type === "bt" ? 0 : 5;
  snapshot.value = null;
  error.value = "";
  actionBanner.value = null;
  logDrawer.value = null;
  expandedPid.value = null;
  procCategory.value = "all";
  procQuery.value = "";
  hasPickedInitialTab = false;
  if (id) {
    refresh(false);
    resetAutoRefresh();
  }
});

watch(autoRefreshSec, () => {
  if (isBtServer.value && autoRefreshSec.value !== 0) {
    autoRefreshSec.value = 0;
    return;
  }
  resetAutoRefresh();
  if (snapshot.value) syncGlobalStatus(snapshot.value);
});

watch(
  () => store.servers.length,
  () => {
    if (!selectedServerId.value || !store.servers.some((s) => s.id === selectedServerId.value)) {
      initSelectedServer();
    }
  }
);

/* ---------- 派生筛选列表 ---------- */
const visibleBaseProcs = computed(() => {
  const list = snapshot.value?.processes ?? [];
  return showSystemProcs.value ? list : list.filter((p) => !p.is_system);
});

const categoryCounts = computed(() => {
  const counts: Record<string, number> = { all: visibleBaseProcs.value.length };
  for (const c of categoryOrder) counts[c] = 0;
  for (const p of visibleBaseProcs.value) {
    counts[p.category] = (counts[p.category] ?? 0) + 1;
  }
  return counts;
});

const filteredProcs = computed(() => {
  const q = procQuery.value.trim().toLowerCase();
  return visibleBaseProcs.value.filter((p) => {
    if (procCategory.value !== "all" && p.category !== procCategory.value) return false;
    if (!q) return true;
    return (
      p.display_name.toLowerCase().includes(q) ||
      p.comm.toLowerCase().includes(q) ||
      p.args.toLowerCase().includes(q) ||
      p.user.toLowerCase().includes(q) ||
      p.cwd.toLowerCase().includes(q) ||
      String(p.pid).includes(q) ||
      p.ports.some((port) => String(port).includes(q)) ||
      (p.systemd_unit?.toLowerCase().includes(q) ?? false)
    );
  });
});

const filteredSystemd = computed(() => {
  const list = snapshot.value?.systemd_services ?? [];
  const q = systemdQuery.value.trim().toLowerCase();
  return list.filter((s) => {
    if (systemdHideSystem.value && s.is_system) return false;
    if (systemdFilter.value === "active" && s.active_state !== "active") return false;
    if (systemdFilter.value === "failed" && s.active_state !== "failed") return false;
    if (systemdFilter.value === "inactive" && (s.active_state === "active" || s.active_state === "failed")) {
      return false;
    }
    if (!q) return true;
    return s.unit.toLowerCase().includes(q) || s.description.toLowerCase().includes(q);
  });
});

/* ---------- 格式化 ---------- */
function fmtMemMb(mb: number): string {
  if (mb >= 1024) return `${(mb / 1024).toFixed(1)} GB`;
  return `${mb} MB`;
}

function fmtRssKb(kb: number): string {
  if (kb >= 1048576) return `${(kb / 1048576).toFixed(2)} GB`;
  if (kb >= 1024) return `${(kb / 1024).toFixed(1)} MB`;
  return `${kb} KB`;
}

function fmtUptime(secs: number | null): string {
  if (secs === null || secs <= 0) return "-";
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${Math.max(1, m)}m`;
}

function isProtectedSystemdUnit(unit: string): boolean {
  const lower = unit.toLowerCase();
  return (
    lower === "ssh.service" ||
    lower === "sshd.service" ||
    lower === "bt.service" ||
    lower === "bt-panel.service"
  );
}

/* ---------- 运维动作执行与安全确认 ---------- */
async function runAction(
  action: ServerActionRequest,
  confirm?: { title: string; message: string; danger?: boolean }
) {
  const sid = selectedServerId.value;
  if (!sid || acting.value) return;

  if (confirm) {
    const prodPrefix = snapshot.value?.is_prod_server ? "【生产服务器】" : "";
    const prodHint = snapshot.value?.is_prod_server
      ? "\n\n⚠ 该服务器关联了生产环境项目，请务必确认影响范围！"
      : "";
    const ok = await dialogs.confirm(`${confirm.message}${prodHint}`, {
      title: `${prodPrefix}${confirm.title}`,
      danger: confirm.danger,
    });
    if (!ok || disposed || sid !== selectedServerId.value || acting.value) return;
  }

  const seq = ++actionSeq;
  acting.value = true;
  actionBanner.value = null;
  try {
    const res = await api.executeServerAction(sid, action);
    if (disposed || seq !== actionSeq || sid !== selectedServerId.value) return;
    actionBanner.value = { ...res, showOutput: !res.ok && !!res.output };
    if (reloadTimer) clearTimeout(reloadTimer);
    reloadTimer = setTimeout(() => {
      if (!disposed && sid === selectedServerId.value) {
        refresh(true);
      }
    }, 800);
  } catch (e) {
    if (disposed || seq !== actionSeq || sid !== selectedServerId.value) return;
    actionBanner.value = {
      ok: false,
      exit_code: -1,
      output: String(e),
      duration_ms: 0,
      summary: "操作执行失败",
      showOutput: true,
    };
  } finally {
    if (!disposed && seq === actionSeq) {
      acting.value = false;
    }
  }
}

function onProcessSignal(p: RemoteProcess, signal: "term" | "kill") {
  const isKill = signal === "kill";
  const portsText = p.ports.length ? `\n监听端口：${p.ports.map((x) => ":" + x).join(" ")}` : "";
  runAction(
    { kind: "process_signal", pid: p.pid, signal },
    {
      title: isKill ? "强制终止进程 (kill -9)" : "优雅停止进程 (SIGTERM)",
      message: `服务器：${currentServer.value?.name}\n进程：${p.display_name}（PID ${p.pid}）${portsText}\n\n${
        isKill ? "强制终止会立即结束进程，可能导致未落盘数据丢失。确定继续？" : "将发送 SIGTERM 信号通知进程优雅退出。确定继续？"
      }`,
      danger: isKill,
    }
  );
}

function onNginxReload() {
  runAction(
    { kind: "nginx_reload" },
    {
      title: "校验并重载 Nginx",
      message: `服务器：${currentServer.value?.name}\n先执行 nginx -t 校验语法，通过后执行 reload。确定继续？`,
      danger: false,
    }
  );
}

function onSystemdOp(unit: string, op: "start" | "stop" | "restart" | "reload") {
  const needConfirm = op === "stop" || op === "restart";
  const opText = { start: "启动", stop: "停止", restart: "重启", reload: "重载配置" }[op];
  runAction(
    { kind: "systemd", unit, op },
    needConfirm
      ? {
          title: `${opText} Systemd 服务`,
          message: `服务器：${currentServer.value?.name}\n服务：${unit}\n动作：systemctl ${op}\n\n确定执行？`,
          danger: op === "stop",
        }
      : undefined
  );
}

function canStopRemoteService(item: RemoteServiceStatus): { enabled: boolean; mode: "cmd" | "pid" | "disabled"; tip: string } {
  const svc = item.service;
  if (svc.stop_command.trim() || svc.match_type === "systemd") {
    return { enabled: true, mode: "cmd", tip: "执行停止命令" };
  }
  if (item.pids.length === 1) {
    const proc = snapshot.value?.processes.find((p) => p.pid === item.pids[0]);
    if (proc && !proc.protected) {
      return { enabled: true, mode: "pid", tip: `向 PID ${proc.pid} 发送优雅停止信号` };
    }
  }
  if (item.pids.length > 1) {
    return { enabled: false, mode: "disabled", tip: "匹配到多个进程且未配置停止命令，请编辑填写停止命令或按 PID 操作" };
  }
  return { enabled: false, mode: "disabled", tip: "未配置停止命令" };
}

function onRemoteServiceOp(item: RemoteServiceStatus, op: "start" | "stop" | "restart") {
  const svc = item.service;
  if (op === "stop") {
    const check = canStopRemoteService(item);
    if (!check.enabled) return;
    if (check.mode === "pid" && item.pids.length === 1) {
      const proc = snapshot.value?.processes.find((p) => p.pid === item.pids[0]);
      if (proc) {
        onProcessSignal(proc, "term");
        return;
      }
    }
  }
  const opText = { start: "启动", stop: "停止", restart: "重启" }[op];
  runAction(
    { kind: "remote_service_op", service_id: svc.id, op },
    op === "start"
      ? undefined
      : {
          title: `${opText}固定服务`,
          message: `服务器：${currentServer.value?.name}\n服务：${svc.name}\n\n确定执行${opText}操作？`,
          danger: op === "stop",
        }
  );
}

async function onDeleteRemoteService(svc: RemoteService) {
  const ok = await dialogs.confirm(`确定移除固定服务「${svc.name}」？（仅删除本地配置，不影响服务器进程）`, {
    title: "移除固定服务",
    danger: true,
  });
  if (!ok) return;
  await api.deleteRemoteService(svc.id);
  refresh(true);
}

function onProjectRestart(item: LinkedProjectStatus) {
  runAction(
    { kind: "project_restart", project_id: item.project_id, env_name: item.env_name },
    {
      title: "重启关联项目",
      message: `服务器：${currentServer.value?.name}\n项目：${item.project_name}（${item.env_name === "default" ? "默认" : item.env_name}）\n将执行：${item.restart_command}\n\n确定继续？`,
      danger: item.is_prod,
    }
  );
}

function onDockerOp(c: DockerContainer, op: "start" | "stop" | "restart") {
  const opText = { start: "启动", stop: "停止", restart: "重启" }[op];
  runAction(
    { kind: "docker", container_id: c.id, op },
    op === "start"
      ? undefined
      : {
          title: `${opText} Docker 容器`,
          message: `服务器：${currentServer.value?.name}\n容器：${c.name}（${c.id}）\n镜像：${c.image}\n\n确定${opText}？`,
          danger: op === "stop",
        }
  );
}

function pinFromProcess(p: RemoteProcess) {
  const prefill: RemoteServicePrefill = {
    name: p.display_name,
    category: p.category,
    match_type: p.systemd_unit ? "systemd" : p.ports.length > 0 ? "port" : "keyword",
    match_value: p.systemd_unit ?? (p.ports.length > 0 ? String(p.ports[0]) : p.display_name),
    work_dir: p.cwd,
  };
  serviceModal.value = { service: null, prefill };
}

function pinFromProject(item: LinkedProjectStatus) {
  const isExtract = item.deploy_mode === "extract";
  const prefill: RemoteServicePrefill = {
    name: item.project_name,
    category: item.project_type === "java" ? "java" : isExtract ? "nginx" : "other",
    match_type: isExtract ? "systemd" : "keyword",
    match_value: isExtract ? "nginx.service" : item.jar_name || item.remote_dir,
    work_dir: item.remote_dir,
    restart_command: item.restart_command,
    log_path: item.log_path,
  };
  serviceModal.value = { service: null, prefill };
}

function openRemoteServiceLog(item: RemoteServiceStatus) {
  const svc = item.service;
  const fallbackUnit =
    item.matched_unit ?? (svc.match_type === "systemd" ? svc.match_value : null);
  const parsed = parseLogSpec(svc.log_path);
  logDrawer.value = {
    title: svc.name,
    discoverReq: {
      base_dir: svc.work_dir || null,
      pid: item.pids[0] ?? null,
      systemd_unit: fallbackUnit,
      restart_command: svc.restart_command || null,
      configured_log_path: svc.log_path || null,
    },
    initialSource:
      parsed ??
      (fallbackUnit
        ? { kind: "systemd", unit: fallbackUnit.endsWith(".service") ? fallbackUnit : `${fallbackUnit}.service` }
        : null),
    savedDefaultSpec: svc.log_path,
    canSaveDefault: true,
    onSaveDefault: async (spec: string): Promise<boolean> => {
      await api.saveRemoteService({
        id: svc.id,
        server_id: svc.server_id,
        name: svc.name,
        category: svc.category,
        match_type: svc.match_type,
        match_value: svc.match_value,
        start_command: svc.start_command,
        stop_command: svc.stop_command,
        restart_command: svc.restart_command,
        log_path: spec,
        work_dir: svc.work_dir,
        sort_order: svc.sort_order,
      });
      item.service.log_path = spec;
      if (logDrawer.value) logDrawer.value.savedDefaultSpec = spec;
      refresh(true);
      return true;
    },
  };
}

function openLinkedProjectLog(proj: LinkedProjectStatus) {
  const sid = selectedServerId.value;
  logDrawer.value = {
    title: `${proj.project_name}（${proj.env_name === "default" ? "默认" : proj.env_name}）`,
    discoverReq: {
      base_dir: proj.remote_dir || null,
      pid: proj.pids[0] ?? null,
      restart_command: proj.restart_command || null,
      configured_log_path: proj.log_path || null,
    },
    initialSource: parseLogSpec(proj.log_path),
    savedDefaultSpec: proj.log_path,
    canSaveDefault: true,
    onSaveDefault: async (spec: string): Promise<boolean> => {
      if (!sid) return false;
      const existing = await api.getProfile(proj.project_id, sid, proj.env_name);
      if (!existing) {
        throw new Error("未找到对应的项目部署配置，无法写入默认日志路径");
      }
      await api.saveProfile({ ...existing, log_path: spec });
      proj.log_path = spec;
      if (logDrawer.value) logDrawer.value.savedDefaultSpec = spec;
      refresh(true);
      return true;
    },
  };
}

function openProcessLog(p: RemoteProcess) {
  logDrawer.value = {
    title: `${p.display_name}（PID ${p.pid}）`,
    discoverReq: {
      base_dir: p.cwd || null,
      pid: p.pid,
      systemd_unit: p.systemd_unit,
    },
    initialSource: null,
    savedDefaultSpec: "",
    canSaveDefault: false,
  };
}

function openSystemdLog(u: SystemdService) {
  logDrawer.value = {
    title: u.unit,
    discoverReq: { systemd_unit: u.unit },
    initialSource: { kind: "systemd", unit: u.unit },
    savedDefaultSpec: "",
    canSaveDefault: false,
  };
}

function openDockerLog(c: DockerContainer) {
  logDrawer.value = {
    title: `容器 ${c.name}`,
    discoverReq: { docker_id: c.id },
    initialSource: { kind: "docker", container_id: c.id },
    savedDefaultSpec: "",
    canSaveDefault: false,
  };
}

onMounted(() => {
  initSelectedServer();
});

onUnmounted(() => {
  disposed = true;
  refreshSeq += 1;
  refreshInFlight = false;
  actionSeq += 1;
  clearTimers();
  if (autoCollapsedForLog) {
    store.sidebarCollapsed = false;
  }
});
</script>

<template>
  <div class="main monitor-main">
    <!-- 无服务器空态 -->
    <div v-if="store.loaded && store.servers.length === 0" class="empty-state">
      <div class="e-title">尚未配置服务器</div>
      <div class="e-desc">添加 SSH 服务器或宝塔面板后，即可开启实时遥测与服务运维。</div>
      <button class="btn primary" @click="store.view = { kind: 'servers' }">添加服务器</button>
    </div>

    <template v-else-if="selectedServerId && currentServer">
      <!-- 顶部紧凑控制条 -->
      <div class="mon-head">
        <div class="mon-title-group">
          <span class="page-title">{{ currentServer.name }}</span>
          <span class="tag cyan mono">{{ currentServer.server_type === "bt" ? "BT API" : "SSH" }}</span>
          <span v-if="snapshot?.is_prod_server" class="tag red mono">PROD</span>
          <span class="host-txt mono">
            {{ currentServer.server_type === "bt" ? currentServer.panel_url : `${currentServer.host}:${currentServer.port}` }}
          </span>
        </div>

        <div class="mon-actions">
          <div v-if="!isBtServer" class="live-seg" role="group" aria-label="实时采样频率">
            <span class="live-indicator" :class="{ active: isLiveStreaming }">
              <i class="live-dot"></i>
              LIVE
            </span>
            <button
              v-for="opt in refreshOptions"
              :key="opt.sec"
              type="button"
              class="seg-btn mono"
              :class="{ active: autoRefreshSec === opt.sec }"
              @click="autoRefreshSec = opt.sec"
            >
              {{ opt.label }}
            </button>
          </div>
          <span v-else class="tag gray">宝塔手动采样</span>

          <button type="button" class="btn ghost sm" :disabled="loading" @click="refresh(false)">
            <RefreshCw :size="15" :stroke-width="2" class="spin-icon" :class="{ spinning: loading || pulsing }" />
            刷新
          </button>

          <button
            type="button"
            class="btn primary sm"
            :disabled="acting"
            @click="serviceModal = { service: null, prefill: null }"
          >
            <Plus :size="15" :stroke-width="2.2" />
            固定服务
          </button>
        </div>
      </div>

      <!-- 采集报错 -->
      <div v-if="error" class="result-banner fail">
        <b>✕</b>
        <span style="flex: 1; word-break: break-all">{{ error }}</span>
        <button class="btn ghost sm" @click="refresh(false)">重试</button>
      </div>

      <!-- 操作执行回显 -->
      <div v-if="actionBanner" class="action-banner" :class="actionBanner.ok ? 'ok' : 'fail'">
        <div class="ab-head">
          <b>{{ actionBanner.ok ? "✓" : "✕" }}</b>
          <span>{{ actionBanner.summary }}</span>
          <span class="mono" style="opacity: 0.75; font-size: 11px">{{ actionBanner.duration_ms }}ms</span>
          <button
            v-if="actionBanner.output"
            class="link-btn"
            style="margin-left: auto"
            @click="actionBanner.showOutput = !actionBanner.showOutput"
          >
            {{ actionBanner.showOutput ? "收起" : "输出" }}
          </button>
          <button
            class="link-btn"
            :style="{ marginLeft: actionBanner.output ? '10px' : 'auto' }"
            @click="actionBanner = null"
          >
            关闭
          </button>
        </div>
        <pre v-if="actionBanner.showOutput && actionBanner.output" class="ab-out">{{ actionBanner.output }}</pre>
      </div>

      <!-- 首次采样加载 -->
      <div v-if="loading && !snapshot" class="empty-state">
        <div class="loader-ring"></div>
        <div class="e-title">正在建立遥测连接…</div>
      </div>

      <template v-else-if="snapshot">
        <!-- 核心遥测舞台：左 60fps 双通道示波器 + 右 2x2 精密数字矩阵 -->
        <div class="telemetry-stage">
          <TelemetryOscilloscope
            :samples="currentSamples"
            :cpu-current="snapshot.system.cpu_percent"
            :mem-current="snapshot.system.mem_percent"
            :live="isLiveStreaming"
            :interval-sec="autoRefreshSec"
          />

          <div class="kpi-stack">
            <TelemetryKpiCard
              label="CPU 负载"
              :value="snapshot.system.cpu_percent"
              :badge="`${snapshot.system.cpu_cores} CORES`"
              :subtitle="`Load ${snapshot.system.load_avg.map((v) => v.toFixed(2)).join(' / ')}`"
            />

            <TelemetryKpiCard
              label="内存占用"
              :value="snapshot.system.mem_percent"
              :badge="fmtMemMb(snapshot.system.mem_total_mb)"
              :subtitle="`${fmtMemMb(snapshot.system.mem_used_mb)} / ${fmtMemMb(snapshot.system.mem_total_mb)}`"
            />

            <TelemetryKpiCard
              label="系统磁盘"
              :value="snapshot.system.disk_percent"
              :badge="snapshot.system.disk_mount || '/'"
              :subtitle="`${snapshot.system.disk_used_gb.toFixed(1)} / ${snapshot.system.disk_total_gb.toFixed(1)} GB`"
            />

            <div class="node-tile">
              <div class="nt-head">
                <span class="nt-label">节点态势</span>
                <span
                  class="tag mono"
                  :class="snapshot.latency_ms >= 500 ? 'yellow' : 'green'"
                  style="font-size: 10px"
                >
                  {{ snapshot.latency_ms }}ms
                </span>
              </div>
              <div class="nt-nums">
                <div>
                  <div class="nt-k">业务进程</div>
                  <div class="nt-v mono accent">{{ snapshot.active_business_procs }}</div>
                </div>
                <div>
                  <div class="nt-k">监听端口</div>
                  <div class="nt-v mono">{{ snapshot.total_listening_ports }}</div>
                </div>
              </div>
              <div class="nt-sub mono" :title="`${snapshot.system.hostname} · ${snapshot.system.os_name}`">
                运行 {{ fmtUptime(snapshot.system.uptime_secs) }} · {{ snapshot.system.os_name || "Linux" }}
              </div>
            </div>
          </div>
        </div>

        <!-- 页签切换栏 -->
        <div class="tabs-bar">
          <div class="tabs">
            <button class="tab-btn" :class="{ active: activeTab === 'services' }" @click="activeTab = 'services'">
              服务
              <span class="tab-cnt mono">{{ snapshot.remote_services.length + snapshot.linked_projects.length }}</span>
            </button>
            <button class="tab-btn" :class="{ active: activeTab === 'processes' }" @click="activeTab = 'processes'">
              进程
              <span class="tab-cnt mono">{{ snapshot.active_business_procs }}</span>
            </button>
            <button
              v-if="snapshot.has_systemd"
              class="tab-btn"
              :class="{ active: activeTab === 'systemd' }"
              @click="activeTab = 'systemd'"
            >
              Systemd
              <span class="tab-cnt mono">{{ snapshot.systemd_services.filter((s) => !s.is_system).length }}</span>
            </button>
            <button
              v-if="snapshot.has_docker && snapshot.docker_containers.length > 0"
              class="tab-btn"
              :class="{ active: activeTab === 'docker' }"
              @click="activeTab = 'docker'"
            >
              Docker
              <span class="tab-cnt mono">{{ snapshot.docker_containers.length }}</span>
            </button>
          </div>
        </div>

        <!-- Tab 1: 服务 -->
        <div v-if="activeTab === 'services'" class="tab-pane">
          <div class="sec-head">
            <span>固定服务</span>
            <span class="sec-cnt mono">{{ snapshot.remote_services.length }}</span>
          </div>
          <div v-if="snapshot.remote_services.length" class="svc-list">
            <div v-for="item in snapshot.remote_services" :key="item.service.id" class="svc-card">
              <div class="svc-left">
                <div class="svc-title-row">
                  <span
                    class="dot"
                    :class="item.status === 'running' ? 'green pulse' : item.status === 'failed' ? 'red' : 'gray'"
                  ></span>
                  <span class="svc-name">{{ item.service.name }}</span>
                  <span class="tag" :class="categoryMeta[item.service.category]?.tagClass ?? 'gray'">
                    {{ categoryMeta[item.service.category]?.label ?? item.service.category }}
                  </span>
                  <span v-for="port in item.ports" :key="port" class="port-pill mono">:{{ port }}</span>
                </div>
                <div class="svc-meta mono">
                  <span>{{ item.service.match_type }}={{ item.service.match_value }}</span>
                  <span v-if="item.pids.length">PID {{ item.pids.join(",") }}</span>
                  <span v-if="item.status === 'running'" class="metric-hl">
                    CPU {{ item.cpu_percent.toFixed(1) }}% · {{ fmtRssKb(item.rss_kb) }}
                  </span>
                </div>
              </div>
              <div class="svc-ops">
                <button class="btn ghost sm" :disabled="acting" @click="openRemoteServiceLog(item)">日志</button>
                <button
                  v-if="item.service.category === 'nginx'"
                  class="btn ghost sm"
                  :disabled="acting"
                  @click="onNginxReload"
                >
                  重载
                </button>
                <button
                  v-if="item.status !== 'running'"
                  class="btn primary sm"
                  :disabled="acting || (!item.service.start_command && item.service.match_type !== 'systemd')"
                  :title="!item.service.start_command && item.service.match_type !== 'systemd' ? '请先配置启动命令' : ''"
                  @click="onRemoteServiceOp(item, 'start')"
                >
                  启动
                </button>
                <button
                  class="btn ghost sm"
                  :disabled="
                    acting ||
                    (!item.service.restart_command &&
                      !(item.service.stop_command && item.service.start_command) &&
                      item.service.match_type !== 'systemd')
                  "
                  @click="onRemoteServiceOp(item, 'restart')"
                >
                  重启
                </button>
                <button
                  v-if="item.status === 'running'"
                  class="btn danger-ghost sm"
                  :disabled="acting || !canStopRemoteService(item).enabled"
                  :title="canStopRemoteService(item).tip"
                  @click="onRemoteServiceOp(item, 'stop')"
                >
                  停止
                </button>
                <button
                  class="btn ghost sm"
                  :disabled="acting"
                  @click="serviceModal = { service: item.service, prefill: null }"
                >
                  编辑
                </button>
                <button class="btn danger-ghost sm" :disabled="acting" @click="onDeleteRemoteService(item.service)">
                  移除
                </button>
              </div>
            </div>
          </div>
          <div v-else class="panel-empty">暂无固定服务</div>

          <div class="sec-head" style="margin-top: 10px">
            <span>关联项目</span>
            <span class="sec-cnt mono">{{ snapshot.linked_projects.length }}</span>
          </div>
          <div v-if="snapshot.linked_projects.length" class="svc-list">
            <div v-for="proj in snapshot.linked_projects" :key="`${proj.project_id}-${proj.env_name}`" class="svc-card">
              <div class="svc-left">
                <div class="svc-title-row">
                  <span
                    class="dot"
                    :class="proj.status === 'running' || proj.status === 'nginx_running' ? 'green pulse' : proj.status === 'failed' ? 'red' : 'gray'"
                  ></span>
                  <span class="svc-name">{{ proj.project_name }}</span>
                  <span class="tag blue">{{ proj.env_name === "default" ? "默认" : proj.env_name }}</span>
                  <span v-if="proj.is_prod" class="tag red">PROD</span>
                  <span
                    class="tag"
                    :class="proj.status === 'running' || proj.status === 'nginx_running' ? 'green' : proj.status === 'failed' ? 'red' : 'gray'"
                  >
                    {{
                      proj.status === "running"
                        ? "运行中"
                        : proj.status === "nginx_running"
                          ? "Nginx"
                          : proj.status === "failed"
                            ? "异常"
                            : "未运行"
                    }}
                  </span>
                  <span v-for="port in proj.ports" :key="port" class="port-pill mono">:{{ port }}</span>
                </div>
                <div class="svc-meta mono">
                  <span>{{ proj.detail }}</span>
                  <span>{{ proj.remote_dir }}</span>
                </div>
              </div>
              <div class="svc-ops">
                <button class="btn ghost sm" :disabled="acting" @click="openLinkedProjectLog(proj)">日志</button>
                <button
                  v-if="proj.deploy_mode === 'extract'"
                  class="btn ghost sm"
                  :disabled="acting"
                  @click="onNginxReload"
                >
                  Nginx 重载
                </button>
                <button
                  class="btn ghost sm"
                  :disabled="acting || !proj.restart_command"
                  :title="proj.restart_command || '未配置重启命令'"
                  @click="onProjectRestart(proj)"
                >
                  重启
                </button>
                <button class="btn ghost sm" :disabled="acting" @click="pinFromProject(proj)">固定</button>
              </div>
            </div>
          </div>
          <div v-else class="panel-empty">暂无关联项目</div>
        </div>

        <!-- Tab 2: 进程 -->
        <div v-else-if="activeTab === 'processes'" class="tab-pane">
          <div class="filter-bar">
            <div class="cat-pills">
              <button class="pill" :class="{ active: procCategory === 'all' }" @click="procCategory = 'all'">
                全部 <span class="mono">{{ categoryCounts.all }}</span>
              </button>
              <button
                v-for="c in categoryOrder"
                :key="c"
                class="pill"
                :class="{ active: procCategory === c }"
                @click="procCategory = c"
              >
                {{ categoryMeta[c].label }} <span class="mono">{{ categoryCounts[c] }}</span>
              </button>
            </div>
            <div class="filter-right">
              <input v-model="procQuery" class="input sm-input" placeholder="筛选进程 / 端口 / PID…" />
              <UiCheckbox v-model="showSystemProcs" label="系统进程" />
            </div>
          </div>

          <div v-if="filteredProcs.length" class="tbl-wrap">
            <table class="mon-table">
              <thead>
                <tr>
                  <th>进程</th>
                  <th>端口</th>
                  <th>PID / 用户</th>
                  <th>CPU / 内存</th>
                  <th>时长</th>
                  <th style="text-align: right">操作</th>
                </tr>
              </thead>
              <tbody>
                <template v-for="p in filteredProcs" :key="p.pid">
                  <tr
                    class="proc-row"
                    :class="{ expanded: expandedPid === p.pid, sys: p.is_system }"
                    @click="expandedPid = expandedPid === p.pid ? null : p.pid"
                  >
                    <td>
                      <div class="p-title-cell">
                        <span class="tag" :class="categoryMeta[p.category]?.tagClass ?? 'gray'">
                          {{ categoryMeta[p.category]?.label ?? p.category }}
                        </span>
                        <span class="p-main-name mono">{{ p.display_name }}</span>
                        <span v-if="p.worker_count > 0" class="tag gray">+{{ p.worker_count }}w</span>
                        <span v-if="p.systemd_unit" class="unit-badge mono">{{ p.systemd_unit }}</span>
                        <span v-if="p.protected" class="tag red">受保护</span>
                      </div>
                    </td>
                    <td>
                      <div class="port-cell">
                        <span v-for="port in p.ports" :key="port" class="port-pill mono">:{{ port }}</span>
                        <span v-if="p.ports.length === 0" class="muted">-</span>
                      </div>
                    </td>
                    <td class="mono">
                      <div>{{ p.pid }}</div>
                      <div class="sub-txt">{{ p.user }}</div>
                    </td>
                    <td class="mono">
                      <div :class="{ 'cpu-hot': p.cpu_percent >= 50 }">{{ p.cpu_percent.toFixed(1) }}%</div>
                      <div class="sub-txt">{{ fmtRssKb(p.rss_kb) }}</div>
                    </td>
                    <td class="mono muted">{{ fmtUptime(p.uptime_secs) }}</td>
                    <td class="ops-cell" @click.stop>
                      <button class="btn ghost sm" :disabled="acting" @click="openProcessLog(p)">日志</button>
                      <button
                        v-if="p.category === 'nginx'"
                        class="btn ghost sm"
                        :disabled="acting"
                        @click="onNginxReload"
                      >
                        重载
                      </button>
                      <button
                        v-if="p.systemd_unit && !p.protected"
                        class="btn ghost sm"
                        :disabled="acting"
                        @click="onSystemdOp(p.systemd_unit, 'restart')"
                      >
                        重启
                      </button>
                      <button class="btn ghost sm" :disabled="acting || p.protected" @click="onProcessSignal(p, 'term')">
                        停止
                      </button>
                      <button
                        class="btn danger-ghost sm"
                        :disabled="acting || p.protected"
                        @click="onProcessSignal(p, 'kill')"
                      >
                        强杀
                      </button>
                      <button class="btn ghost sm" :disabled="acting" @click="pinFromProcess(p)">固定</button>
                    </td>
                  </tr>
                  <tr v-if="expandedPid === p.pid" class="detail-row">
                    <td colspan="6">
                      <div class="detail-box mono">
                        <div><span class="dk">CMD</span> {{ p.args }}</div>
                        <div v-if="p.cwd"><span class="dk">CWD</span> {{ p.cwd }}</div>
                        <div v-if="p.systemd_unit"><span class="dk">UNIT</span> {{ p.systemd_unit }}</div>
                      </div>
                    </td>
                  </tr>
                </template>
              </tbody>
            </table>
          </div>
          <div v-else class="panel-empty">无匹配进程</div>
        </div>

        <!-- Tab 3: Systemd -->
        <div v-else-if="activeTab === 'systemd'" class="tab-pane">
          <div class="filter-bar">
            <div class="cat-pills">
              <button class="pill" :class="{ active: systemdFilter === 'all' }" @click="systemdFilter = 'all'">全部</button>
              <button class="pill" :class="{ active: systemdFilter === 'active' }" @click="systemdFilter = 'active'">运行中</button>
              <button class="pill" :class="{ active: systemdFilter === 'failed' }" @click="systemdFilter = 'failed'">失败</button>
              <button class="pill" :class="{ active: systemdFilter === 'inactive' }" @click="systemdFilter = 'inactive'">已停止</button>
            </div>
            <div class="filter-right">
              <input v-model="systemdQuery" class="input sm-input" placeholder="筛选服务名…" />
              <UiCheckbox v-model="systemdHideSystem" label="隐藏系统底座" />
            </div>
          </div>

          <div v-if="filteredSystemd.length" class="tbl-wrap">
            <table class="mon-table">
              <thead>
                <tr>
                  <th>服务单元</th>
                  <th>状态</th>
                  <th>说明</th>
                  <th style="text-align: right">操作</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="u in filteredSystemd" :key="u.unit">
                  <td class="mono">
                    <div class="p-title-cell">
                      <span class="tag" :class="categoryMeta[u.category]?.tagClass ?? 'gray'">
                        {{ categoryMeta[u.category]?.label ?? u.category }}
                      </span>
                      <span class="p-main-name">{{ u.unit }}</span>
                      <span v-if="isProtectedSystemdUnit(u.unit)" class="tag red">受保护</span>
                    </div>
                  </td>
                  <td>
                    <span
                      class="tag mono"
                      :class="u.active_state === 'active' ? 'green' : u.active_state === 'failed' ? 'red' : 'gray'"
                    >
                      {{ u.active_state }} · {{ u.sub_state }}
                    </span>
                  </td>
                  <td class="muted">{{ u.description || "-" }}</td>
                  <td class="ops-cell">
                    <button class="btn ghost sm" :disabled="acting" @click="openSystemdLog(u)">日志</button>
                    <button
                      v-if="u.active_state !== 'active'"
                      class="btn primary sm"
                      :disabled="acting"
                      @click="onSystemdOp(u.unit, 'start')"
                    >
                      启动
                    </button>
                    <button class="btn ghost sm" :disabled="acting" @click="onSystemdOp(u.unit, 'restart')">重启</button>
                    <button
                      v-if="u.active_state === 'active'"
                      class="btn ghost sm"
                      :disabled="acting"
                      @click="onSystemdOp(u.unit, 'reload')"
                    >
                      重载
                    </button>
                    <button
                      v-if="u.active_state === 'active'"
                      class="btn danger-ghost sm"
                      :disabled="acting || isProtectedSystemdUnit(u.unit)"
                      @click="onSystemdOp(u.unit, 'stop')"
                    >
                      停止
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <div v-else class="panel-empty">无匹配服务</div>
        </div>

        <!-- Tab 4: Docker -->
        <div v-else-if="activeTab === 'docker'" class="tab-pane">
          <div class="tbl-wrap">
            <table class="mon-table">
              <thead>
                <tr>
                  <th>容器</th>
                  <th>镜像</th>
                  <th>状态</th>
                  <th>端口</th>
                  <th style="text-align: right">操作</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="c in snapshot.docker_containers" :key="c.id">
                  <td class="mono">
                    <div class="p-main-name">{{ c.name }}</div>
                    <div class="sub-txt">{{ c.id }}</div>
                  </td>
                  <td class="mono muted">{{ c.image }}</td>
                  <td>
                    <span class="tag" :class="c.running ? 'green' : 'gray'">{{ c.status }}</span>
                  </td>
                  <td class="mono muted" style="font-size: 11.5px">{{ c.ports || "-" }}</td>
                  <td class="ops-cell">
                    <button class="btn ghost sm" :disabled="acting" @click="openDockerLog(c)">日志</button>
                    <button v-if="!c.running" class="btn primary sm" :disabled="acting" @click="onDockerOp(c, 'start')">启动</button>
                    <button class="btn ghost sm" :disabled="acting" @click="onDockerOp(c, 'restart')">重启</button>
                    <button v-if="c.running" class="btn danger-ghost sm" :disabled="acting" @click="onDockerOp(c, 'stop')">停止</button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>
      </template>

      <RemoteServiceModal
        v-if="serviceModal && selectedServerId"
        :server-id="selectedServerId"
        :service="serviceModal.service"
        :prefill="serviceModal.prefill"
        @close="serviceModal = null"
        @saved="refresh(true)"
      />
      <RemoteLogDrawer
        v-if="logDrawer && currentServer"
        :server-id="currentServer.id"
        :server-name="currentServer.name"
        :server-type="currentServer.server_type"
        :title="logDrawer.title"
        :discover-req="logDrawer.discoverReq"
        :initial-source="logDrawer.initialSource"
        :saved-default-spec="logDrawer.savedDefaultSpec"
        :can-save-default="logDrawer.canSaveDefault"
        :save-default="logDrawer.onSaveDefault"
        @close="logDrawer = null"
      />
    </template>
  </div>
</template>

<style scoped>
.monitor-main {
  gap: 14px;
}

.mon-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  flex-shrink: 0;
}
.mon-title-group {
  display: flex;
  align-items: center;
  gap: 9px;
  min-width: 0;
}
.host-txt {
  font-size: 11.5px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.mon-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

/* 实时频率分段器 */
.live-seg {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 7px;
}
.live-indicator {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 7px 0 7px;
  font-family: var(--mono);
  font-size: 10.5px;
  font-weight: 700;
  letter-spacing: 0.5px;
  color: var(--faint);
}
.live-indicator.active {
  color: var(--green);
}
.live-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--faint);
}
.live-indicator.active .live-dot {
  background: var(--green);
  box-shadow: 0 0 7px var(--green-glow);
  animation: pulse-live 1.6s ease-in-out infinite;
}
.seg-btn {
  padding: 3px 7px;
  border-radius: 5px;
  border: none;
  background: transparent;
  color: var(--muted);
  font-size: 11px;
  font-weight: 600;
  cursor: pointer;
  transition: background 0.14s, color 0.14s;
}
.seg-btn:hover {
  color: var(--text);
}
.seg-btn.active {
  background: var(--cyan-dim);
  color: var(--cyan);
}

.spin-icon.spinning {
  animation: spin-cw 0.85s linear infinite;
}
@keyframes spin-cw {
  from { transform: rotate(0deg); }
  to { transform: rotate(360deg); }
}

/* 核心遥测舞台 */
.telemetry-stage {
  display: grid;
  grid-template-columns: 1.55fr 1fr;
  gap: 12px;
  flex-shrink: 0;
}
@media (max-width: 1080px) {
  .telemetry-stage {
    grid-template-columns: 1fr;
  }
}

.kpi-stack {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}

.node-tile {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 12px 14px;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  gap: 7px;
}
.nt-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.nt-label {
  font-size: 11px;
  font-weight: 600;
  color: var(--muted);
}
.nt-nums {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
}
.nt-k {
  font-size: 10px;
  color: var(--faint);
}
.nt-v {
  font-size: 17px;
  font-weight: 700;
  color: var(--text);
  line-height: 1.2;
}
.nt-v.accent {
  color: var(--cyan);
}
.nt-sub {
  font-size: 10.8px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.loader-ring {
  width: 28px;
  height: 28px;
  border-radius: 50%;
  border: 2px solid var(--border-light);
  border-top-color: var(--cyan);
  animation: spin-cw 0.8s linear infinite;
}

.action-banner {
  border-radius: 8px;
  padding: 9px 13px;
  font-size: 12.2px;
  flex-shrink: 0;
}
.action-banner.ok {
  background: var(--green-dim);
  border: 1px solid rgba(16, 185, 129, 0.35);
  color: var(--green);
}
.action-banner.fail {
  background: var(--red-dim);
  border: 1px solid rgba(244, 63, 94, 0.38);
  color: var(--red);
}
.ab-head {
  display: flex;
  align-items: center;
  gap: 8px;
}
.ab-out {
  margin-top: 8px;
  padding: 9px 11px;
  border-radius: 6px;
  background: var(--term);
  color: #cbd5e1;
  font-family: var(--mono);
  font-size: 11.5px;
  white-space: pre-wrap;
  word-break: break-all;
  max-height: 160px;
  overflow-y: auto;
  user-select: text;
}
.link-btn {
  background: none;
  border: none;
  padding: 0;
  color: inherit;
  text-decoration: underline;
  font-size: 11.5px;
  cursor: pointer;
  font-family: inherit;
}

/* 页签栏 */
.tabs-bar {
  display: flex;
  align-items: center;
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
}
.tabs {
  display: flex;
  align-items: center;
  gap: 4px;
}
.tab-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 7px 13px;
  background: transparent;
  border: none;
  border-bottom: 2px solid transparent;
  color: var(--muted);
  font-size: 12.8px;
  font-weight: 600;
  cursor: pointer;
  font-family: inherit;
  transition: color 0.14s, border-color 0.14s;
}
.tab-btn:hover {
  color: var(--text);
}
.tab-btn.active {
  color: var(--text);
  border-bottom-color: var(--cyan);
}
.tab-cnt {
  padding: 1px 6px;
  border-radius: 4px;
  font-size: 10.5px;
  background: var(--elev);
  color: var(--muted);
}
.tab-btn.active .tab-cnt {
  background: var(--cyan-dim);
  color: var(--cyan);
}

/* NOTE: 外层 .main 为纵向滚动容器，此处自然撑开避免锁死滚动 */
.tab-pane {
  display: flex;
  flex-direction: column;
  gap: 9px;
  flex: none;
  padding-bottom: 14px;
}
.sec-head {
  display: flex;
  align-items: center;
  gap: 7px;
  font-size: 11.8px;
  font-weight: 700;
  color: var(--muted);
}
.sec-cnt {
  font-size: 11px;
  color: var(--faint);
}

.svc-list {
  display: flex;
  flex-direction: column;
  gap: 7px;
}
.svc-card {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 14px;
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 9px;
  transition: border-color 0.15s;
}
.svc-card:hover {
  border-color: var(--border-light);
}
.svc-left {
  flex: 1;
  min-width: 0;
}
.svc-title-row {
  display: flex;
  align-items: center;
  gap: 7px;
  flex-wrap: wrap;
}
.svc-name {
  font-size: 13px;
  font-weight: 700;
  color: var(--text);
}
.svc-meta {
  display: flex;
  align-items: center;
  gap: 14px;
  flex-wrap: wrap;
  font-size: 11px;
  color: var(--faint);
  margin-top: 4px;
}
.metric-hl {
  color: var(--cyan);
}
.svc-ops {
  display: flex;
  align-items: center;
  gap: 5px;
  flex: none;
  flex-wrap: wrap;
}

.filter-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
}
.cat-pills {
  display: flex;
  align-items: center;
  gap: 5px;
  flex-wrap: wrap;
}
.pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 4px 10px;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--panel);
  color: var(--muted);
  font-size: 11.5px;
  font-weight: 600;
  cursor: pointer;
  font-family: inherit;
  transition: border-color 0.14s, color 0.14s, background 0.14s;
}
.pill:hover {
  border-color: var(--border-light);
  color: var(--text);
}
.pill.active {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
  color: var(--cyan);
}
.pill span {
  font-size: 10.5px;
  opacity: 0.78;
}

.filter-right {
  display: flex;
  align-items: center;
  gap: 10px;
}
.sm-input {
  width: 210px;
  padding: 5px 10px;
  font-size: 12px;
}
.chk-inline {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--muted);
  cursor: pointer;
  white-space: nowrap;
}
.chk-inline input {
  width: 13px;
  height: 13px;
  accent-color: var(--cyan);
}

.tbl-wrap {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 9px;
  overflow-x: auto;
}
.mon-table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12.2px;
}
.mon-table th {
  text-align: left;
  padding: 8px 12px;
  font-size: 11px;
  font-weight: 600;
  color: var(--faint);
  background: var(--elev);
  border-bottom: 1px solid var(--border);
}
.mon-table td {
  padding: 9px 12px;
  border-bottom: 1px solid var(--border);
  vertical-align: middle;
}
.mon-table tr:last-child td {
  border-bottom: none;
}
.proc-row {
  cursor: pointer;
  transition: background 0.12s;
}
.proc-row:hover {
  background: var(--hover);
}
.proc-row.sys {
  opacity: 0.65;
}
.p-title-cell {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.p-main-name {
  font-weight: 600;
  color: var(--text);
}
.unit-badge {
  font-size: 10.5px;
  padding: 1px 5px;
  border-radius: 4px;
  background: var(--elev);
  border: 1px solid var(--border);
  color: var(--muted);
}
.port-cell {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}
.port-pill {
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 4px;
  background: var(--cyan-dim);
  color: var(--cyan);
  font-weight: 600;
}
.cpu-hot {
  color: var(--yellow);
  font-weight: 700;
}
.sub-txt {
  font-size: 10.5px;
  color: var(--faint);
  margin-top: 2px;
}
.muted {
  color: var(--muted);
}
.ops-cell {
  text-align: right;
  white-space: nowrap;
}
.ops-cell .btn {
  margin-left: 4px;
}

.detail-row td {
  background: var(--term);
  padding: 9px 14px;
}
.detail-box {
  font-size: 11.5px;
  color: #cbd5e1;
  line-height: 1.65;
  user-select: text;
  word-break: break-all;
}
.detail-box .dk {
  color: var(--cyan);
  font-weight: 700;
  margin-right: 6px;
}

.panel-empty {
  padding: 18px;
  text-align: center;
  color: var(--faint);
  font-size: 12.2px;
  background: var(--panel);
  border: 1px dashed var(--border);
  border-radius: 9px;
}
</style>
