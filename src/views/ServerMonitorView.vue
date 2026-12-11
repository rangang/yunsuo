<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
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

type TabKind = "services" | "processes" | "systemd" | "docker";

const store = useAppStore();
const dialogs = useDialogs();

const selectedServerId = ref<number | null>(null);
const currentServer = computed(
  () => store.servers.find((s) => s.id === selectedServerId.value) ?? null
);
const isBtServer = computed(() => currentServer.value?.server_type === "bt");

const snapshot = ref<ServerSnapshot | null>(null);
const loading = ref(false);
const acting = ref(false);
const error = ref("");
const activeTab = ref<TabKind>("services");
const autoRefreshSec = ref(0);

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

let refreshSeq = 0;
let refreshInFlight = false;
let actionSeq = 0;
let pollTimer: ReturnType<typeof setInterval> | null = null;
let reloadTimer: ReturnType<typeof setTimeout> | null = null;
let disposed = false;
let hasPickedInitialTab = false;

const categoryMeta: Record<ServiceCategory, { label: string; tagClass: string }> = {
  nginx: { label: "Nginx", tagClass: "green" },
  nacos: { label: "Nacos", tagClass: "blue" },
  java: { label: "Java", tagClass: "purple" },
  python: { label: "Python", tagClass: "yellow" },
  node: { label: "Node·前端", tagClass: "blue" },
  database: { label: "数据库", tagClass: "red" },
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

async function refresh(silent = false) {
  const sid = selectedServerId.value;
  if (!sid) return;
  const seq = ++refreshSeq;
  refreshInFlight = true;
  if (!silent) {
    loading.value = true;
    error.value = "";
  }
  try {
    const snap = await api.getServerSnapshot(sid);
    if (disposed || seq !== refreshSeq || sid !== selectedServerId.value) return;
    snapshot.value = snap;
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
  selectedServerId.value = valid ? preferred : store.servers[0].id;
}

watch(selectedServerId, (id, prev) => {
  if (id === prev) return;
  clearTimers();
  refreshInFlight = false;
  actionSeq += 1;
  acting.value = false;
  autoRefreshSec.value = 0;
  snapshot.value = null;
  error.value = "";
  actionBanner.value = null;
  logDrawer.value = null;
  expandedPid.value = null;
  procCategory.value = "all";
  procQuery.value = "";
  hasPickedInitialTab = false;
  if (id) {
    store.monitorServerId = id;
    refresh(false);
  }
});

watch(autoRefreshSec, () => {
  if (isBtServer.value && autoRefreshSec.value !== 0) {
    autoRefreshSec.value = 0;
    return;
  }
  resetAutoRefresh();
});

watch(
  () => store.servers.length,
  () => {
    if (!selectedServerId.value || !store.servers.some((s) => s.id === selectedServerId.value)) {
      initSelectedServer();
    }
  }
);

watch(
  () => store.monitorServerId,
  (id) => {
    if (id && id !== selectedServerId.value && store.servers.some((s) => s.id === id)) {
      selectedServerId.value = id;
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
  if (d > 0) return `${d}天 ${h}小时`;
  if (h > 0) return `${h}小时 ${m}分`;
  return `${Math.max(1, m)}分钟`;
}

function barLevel(pct: number): string {
  if (pct >= 85) return "danger";
  if (pct >= 70) return "warn";
  return "normal";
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
      message: `服务器：${currentServer.value?.name}\n将先执行 nginx -t 校验语法，通过后执行 reload（无语法错误不会中断连接）。确定继续？`,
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
    return { enabled: false, mode: "disabled", tip: "匹配到多个进程且未配置停止命令，请编辑填写停止命令或到运行进程页按 PID 操作" };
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
          title: `${opText}常用服务`,
          message: `服务器：${currentServer.value?.name}\n服务：${svc.name}\n\n确定执行${opText}操作？`,
          danger: op === "stop",
        }
  );
}

async function onDeleteRemoteService(svc: RemoteService) {
  const ok = await dialogs.confirm(`确定移除固定服务「${svc.name}」？（仅删除云梭本地配置，不影响服务器进程）`, {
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
      message: `服务器：${currentServer.value?.name}\n项目：${item.project_name}（${item.env_name === "default" ? "默认环境" : item.env_name}）\n将执行：${item.restart_command}\n\n确定继续？`,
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
      // 立即同步更新本地快照与抽屉默认态，避免宝塔刷新耗时期间重开抽屉仍带入旧路径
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
    title: `${proj.project_name}（${proj.env_name === "default" ? "默认环境" : proj.env_name}）`,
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
});
</script>

<template>
  <div class="main">
    <div class="page-head">
      <div>
        <div style="display: flex; align-items: center; gap: 10px">
          <span class="page-title">服务器监控</span>
          <span v-if="currentServer" class="tag blue">{{ currentServer.server_type === "bt" ? "宝塔 API" : "SSH" }}</span>
          <span v-if="snapshot?.is_prod_server" class="tag red">生产服务器</span>
        </div>
        <div class="page-sub">
          可视化查看服务器系统资源、Nginx / Nacos / Java / Python / Node 等业务进程与端口，直接启停与重载服务
        </div>
      </div>
      <div class="head-right">
        <button
          v-if="selectedServerId"
          class="btn primary sm"
          :disabled="acting"
          @click="serviceModal = { service: null, prefill: null }"
        >
          ＋ 添加固定服务
        </button>
      </div>
    </div>

    <!-- 无服务器空态 -->
    <div v-if="store.loaded && store.servers.length === 0" class="empty-state">
      <div class="e-title">还没有配置服务器</div>
      <div class="e-desc">先添加一台 SSH 服务器或宝塔面板，即可在此直观查看服务器进程、端口与资源状态并进行可视化运维。</div>
      <button class="btn primary" @click="store.view = { kind: 'servers' }">前往添加服务器</button>
    </div>

    <template v-else-if="selectedServerId">
      <!-- 顶栏：服务器切换 + 刷新控制 -->
      <div class="mon-toolbar">
        <select v-model="selectedServerId" class="input" style="min-width: 280px; max-width: 420px; flex: 1">
          <option v-for="s in store.servers" :key="s.id" :value="s.id">
            {{ s.name }}（{{ s.server_type === "bt" ? s.panel_url : `${s.username}@${s.host}:${s.port}` }}）
          </option>
        </select>

        <button class="btn ghost sm" :disabled="loading" @click="refresh(false)">
          {{ loading ? "采集中…" : "立即刷新" }}
        </button>

        <div class="auto-box">
          <span class="auto-label">自动刷新</span>
          <select
            v-model.number="autoRefreshSec"
            class="input sm-select"
            :disabled="isBtServer"
            :title="isBtServer ? '宝塔 API 模式通过计划任务采集，仅支持手动刷新' : 'SSH 模式支持定时自动刷新'"
          >
            <option :value="0">关闭</option>
            <option :value="5">5 秒</option>
            <option :value="10">10 秒</option>
            <option :value="30">30 秒</option>
          </select>
          <span v-if="isBtServer" class="bt-tip">宝塔仅手动</span>
        </div>

        <span v-if="snapshot" class="sample-meta mono">
          {{ snapshot.sampled_at }} · {{ snapshot.latency_ms }}ms
        </span>
      </div>

      <!-- 采集报错提示 -->
      <div v-if="error" class="result-banner fail" style="margin-bottom: 14px">
        <b>✕</b>
        <span style="flex: 1; word-break: break-all">{{ error }}</span>
        <button class="btn ghost sm" @click="refresh(false)">重试</button>
      </div>

      <!-- 操作执行结果回显条 -->
      <div v-if="actionBanner" class="action-banner" :class="actionBanner.ok ? 'ok' : 'fail'">
        <div class="ab-head">
          <b>{{ actionBanner.ok ? "✓" : "✕" }}</b>
          <span>{{ actionBanner.summary }}</span>
          <span class="mono" style="opacity: 0.75; font-size: 11.5px">{{ actionBanner.duration_ms }}ms</span>
          <button
            v-if="actionBanner.output"
            class="link-btn"
            style="margin-left: auto"
            @click="actionBanner.showOutput = !actionBanner.showOutput"
          >
            {{ actionBanner.showOutput ? "收起输出" : "查看输出" }}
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

      <!-- 首次加载中 -->
      <div v-if="loading && !snapshot" class="empty-state">
        <div class="e-title">正在连接服务器采集运行状态…</div>
        <div class="e-desc">
          {{ isBtServer ? "宝塔 API 通道约需 2~3 秒返回完整快照" : "正在读取系统资源、监听端口、业务进程与服务列表" }}
        </div>
      </div>

      <template v-else-if="snapshot">
        <!-- 4 张资源概览卡 -->
        <div class="stat-grid">
          <div class="stat-card">
            <div class="st-top">
              <span class="st-label">CPU</span>
              <span class="st-val mono">
                {{ snapshot.system.cpu_percent !== null ? `${snapshot.system.cpu_percent.toFixed(1)}%` : "--" }}
              </span>
            </div>
            <div class="st-bar">
              <div
                class="st-fill"
                :class="barLevel(snapshot.system.cpu_percent ?? 0)"
                :style="{ width: `${Math.min(100, snapshot.system.cpu_percent ?? 0)}%` }"
              ></div>
            </div>
            <div class="st-sub mono">
              {{ snapshot.system.cpu_cores }} 核 · 负载 {{ snapshot.system.load_avg.map((v) => v.toFixed(2)).join(" / ") }}
            </div>
          </div>

          <div class="stat-card">
            <div class="st-top">
              <span class="st-label">内存</span>
              <span class="st-val mono">{{ snapshot.system.mem_percent.toFixed(1) }}%</span>
            </div>
            <div class="st-bar">
              <div
                class="st-fill"
                :class="barLevel(snapshot.system.mem_percent)"
                :style="{ width: `${Math.min(100, snapshot.system.mem_percent)}%` }"
              ></div>
            </div>
            <div class="st-sub mono">
              {{ fmtMemMb(snapshot.system.mem_used_mb) }} / {{ fmtMemMb(snapshot.system.mem_total_mb) }}
            </div>
          </div>

          <div class="stat-card">
            <div class="st-top">
              <span class="st-label">磁盘（{{ snapshot.system.disk_mount || "/" }}）</span>
              <span class="st-val mono">{{ snapshot.system.disk_percent.toFixed(1) }}%</span>
            </div>
            <div class="st-bar">
              <div
                class="st-fill"
                :class="barLevel(snapshot.system.disk_percent)"
                :style="{ width: `${Math.min(100, snapshot.system.disk_percent)}%` }"
              ></div>
            </div>
            <div class="st-sub mono">
              {{ snapshot.system.disk_used_gb.toFixed(1) }} GB / {{ snapshot.system.disk_total_gb.toFixed(1) }} GB
            </div>
          </div>

          <div class="stat-card">
            <div class="st-top">
              <span class="st-label">{{ snapshot.system.hostname || "系统摘要" }}</span>
              <span class="tag green">{{ snapshot.active_business_procs }} 业务进程</span>
            </div>
            <div class="st-sub" style="margin-top: 6px; color: var(--text)">
              {{ snapshot.system.os_name || "Linux" }}
            </div>
            <div class="st-sub mono">
              运行 {{ fmtUptime(snapshot.system.uptime_secs) }} · 监听 {{ snapshot.total_listening_ports }} 端口
            </div>
          </div>
        </div>

        <!-- 页签切换栏 -->
        <div class="tabs">
          <button class="tab-btn" :class="{ active: activeTab === 'services' }" @click="activeTab = 'services'">
            关注与项目服务
            <span class="tab-cnt">{{ snapshot.remote_services.length + snapshot.linked_projects.length }}</span>
          </button>
          <button class="tab-btn" :class="{ active: activeTab === 'processes' }" @click="activeTab = 'processes'">
            运行进程
            <span class="tab-cnt">{{ snapshot.active_business_procs }}</span>
          </button>
          <button
            v-if="snapshot.has_systemd"
            class="tab-btn"
            :class="{ active: activeTab === 'systemd' }"
            @click="activeTab = 'systemd'"
          >
            Systemd 服务
            <span class="tab-cnt">{{ snapshot.systemd_services.filter((s) => !s.is_system).length }}</span>
          </button>
          <button
            v-if="snapshot.has_docker && snapshot.docker_containers.length > 0"
            class="tab-btn"
            :class="{ active: activeTab === 'docker' }"
            @click="activeTab = 'docker'"
          >
            Docker 容器
            <span class="tab-cnt">{{ snapshot.docker_containers.length }}</span>
          </button>
        </div>

        <!-- Tab 1: 关注与项目服务 -->
        <div v-if="activeTab === 'services'" class="tab-pane">
          <div class="sec-head">
            <span>固定常用服务（停机也能一键启动）</span>
            <button class="btn ghost sm" @click="serviceModal = { service: null, prefill: null }">＋ 添加固定服务</button>
          </div>
          <div v-if="snapshot.remote_services.length" class="svc-list">
            <div v-for="item in snapshot.remote_services" :key="item.service.id" class="svc-card">
              <div class="svc-left">
                <div class="svc-title-row">
                  <span
                    class="dot"
                    :class="item.status === 'running' ? 'green' : item.status === 'failed' ? 'red' : 'gray'"
                  ></span>
                  <span class="svc-name">{{ item.service.name }}</span>
                  <span class="tag" :class="categoryMeta[item.service.category]?.tagClass ?? 'gray'">
                    {{ categoryMeta[item.service.category]?.label ?? item.service.category }}
                  </span>
                  <span class="tag" :class="item.status === 'running' ? 'green' : item.status === 'failed' ? 'red' : 'gray'">
                    {{ item.status === "running" ? "运行中" : item.status === "failed" ? "异常" : "已停止" }}
                  </span>
                  <span v-for="port in item.ports" :key="port" class="port-pill mono">:{{ port }}</span>
                </div>
                <div class="svc-meta mono">
                  <span>匹配：{{ item.service.match_type }}={{ item.service.match_value }}</span>
                  <span v-if="item.pids.length">PID {{ item.pids.join(",") }}</span>
                  <span v-if="item.status === 'running'">CPU {{ item.cpu_percent.toFixed(1) }}% · 内存 {{ fmtRssKb(item.rss_kb) }}</span>
                  <span v-if="item.service.log_path" title="已配置运行日志路径，点击右侧「日志」即可直接查看">日志 {{ item.service.log_path }}</span>
                </div>
              </div>
              <div class="svc-ops">
                <button class="btn ghost sm" :disabled="acting" @click="openRemoteServiceLog(item)">
                  日志
                </button>
                <button
                  v-if="item.service.category === 'nginx'"
                  class="btn ghost sm"
                  :disabled="acting"
                  @click="onNginxReload"
                >
                  校验重载
                </button>
                <button
                  v-if="item.status !== 'running'"
                  class="btn primary sm"
                  :disabled="acting || (!item.service.start_command && item.service.match_type !== 'systemd')"
                  :title="!item.service.start_command && item.service.match_type !== 'systemd' ? '请先编辑配置启动命令' : ''"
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
          <div v-else class="panel-empty">
            暂无固定服务。你可以点击上方「＋ 添加固定服务」，或在「运行进程」页签中一键固定正在运行的服务。
          </div>

          <div class="sec-head" style="margin-top: 18px">
            <span>云梭已关联项目（自动读取部署配置）</span>
          </div>
          <div v-if="snapshot.linked_projects.length" class="svc-list">
            <div v-for="proj in snapshot.linked_projects" :key="`${proj.project_id}-${proj.env_name}`" class="svc-card">
              <div class="svc-left">
                <div class="svc-title-row">
                  <span
                    class="dot"
                    :class="proj.status === 'running' || proj.status === 'nginx_running' ? 'green' : proj.status === 'failed' ? 'red' : 'gray'"
                  ></span>
                  <span class="svc-name">{{ proj.project_name }}</span>
                  <span class="tag blue">{{ proj.env_name === "default" ? "默认环境" : proj.env_name }}</span>
                  <span v-if="proj.is_prod" class="tag red">生产</span>
                  <span
                    class="tag"
                    :class="proj.status === 'running' || proj.status === 'nginx_running' ? 'green' : proj.status === 'failed' ? 'red' : 'gray'"
                  >
                    {{
                      proj.status === "running"
                        ? "运行中"
                        : proj.status === "nginx_running"
                          ? "Nginx 托管中"
                          : proj.status === "failed"
                            ? "异常"
                            : "未运行"
                    }}
                  </span>
                  <span v-for="port in proj.ports" :key="port" class="port-pill mono">:{{ port }}</span>
                </div>
                <div class="svc-meta mono">
                  <span>{{ proj.detail }}</span>
                  <span>目录 {{ proj.remote_dir }}</span>
                </div>
              </div>
              <div class="svc-ops">
                <button class="btn ghost sm" :disabled="acting" @click="openLinkedProjectLog(proj)">
                  日志
                </button>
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
                  执行重启
                </button>
                <button class="btn ghost sm" :disabled="acting" @click="pinFromProject(proj)">固定为服务</button>
              </div>
            </div>
          </div>
          <div v-else class="panel-empty">
            暂无云梭项目配置部署到此服务器。
          </div>
        </div>

        <!-- Tab 2: 运行进程 -->
        <div v-else-if="activeTab === 'processes'" class="tab-pane">
          <div class="filter-bar">
            <div class="cat-pills">
              <button
                class="pill"
                :class="{ active: procCategory === 'all' }"
                @click="procCategory = 'all'"
              >
                全部 <span>{{ categoryCounts.all }}</span>
              </button>
              <button
                v-for="c in categoryOrder"
                :key="c"
                class="pill"
                :class="{ active: procCategory === c }"
                @click="procCategory = c"
              >
                {{ categoryMeta[c].label }} <span>{{ categoryCounts[c] }}</span>
              </button>
            </div>
            <div class="filter-right">
              <input
                v-model="procQuery"
                class="input sm-input"
                placeholder="搜索进程名 / 端口 / PID / 命令行…"
              />
              <label class="chk-inline">
                <input v-model="showSystemProcs" type="checkbox" />
                显示系统进程
              </label>
            </div>
          </div>

          <div v-if="filteredProcs.length" class="tbl-wrap">
            <table class="mon-table">
              <thead>
                <tr>
                  <th>服务 / 进程</th>
                  <th>监听端口</th>
                  <th>PID / 用户</th>
                  <th>CPU / 内存</th>
                  <th>运行时长</th>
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
                        <span v-if="p.worker_count > 0" class="tag gray">master + {{ p.worker_count }} workers</span>
                        <span v-if="p.systemd_unit" class="unit-badge mono">{{ p.systemd_unit }}</span>
                        <span v-if="p.protected" class="tag red" title="受保护的关键进程，禁止终止">受保护</span>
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
                      <div>{{ p.cpu_percent.toFixed(1) }}%</div>
                      <div class="sub-txt">{{ fmtRssKb(p.rss_kb) }}</div>
                    </td>
                    <td class="mono muted">{{ fmtUptime(p.uptime_secs) }}</td>
                    <td class="ops-cell" @click.stop>
                      <button class="btn ghost sm" :disabled="acting" @click="openProcessLog(p)">
                        日志
                      </button>
                      <button
                        v-if="p.category === 'nginx'"
                        class="btn ghost sm"
                        :disabled="acting"
                        @click="onNginxReload"
                      >
                        校验重载
                      </button>
                      <button
                        v-if="p.systemd_unit && !p.protected"
                        class="btn ghost sm"
                        :disabled="acting"
                        @click="onSystemdOp(p.systemd_unit, 'restart')"
                      >
                        重启
                      </button>
                      <button
                        class="btn ghost sm"
                        :disabled="acting || p.protected"
                        :title="p.protected ? '系统/面板关键进程禁止停止' : '发送 SIGTERM 优雅停止'"
                        @click="onProcessSignal(p, 'term')"
                      >
                        停止
                      </button>
                      <button
                        class="btn danger-ghost sm"
                        :disabled="acting || p.protected"
                        :title="p.protected ? '系统/面板关键进程禁止终止' : '发送 SIGKILL 强制终止'"
                        @click="onProcessSignal(p, 'kill')"
                      >
                        强杀
                      </button>
                      <button class="btn ghost sm" :disabled="acting" @click="pinFromProcess(p)">
                        固定
                      </button>
                    </td>
                  </tr>
                  <tr v-if="expandedPid === p.pid" class="detail-row">
                    <td colspan="6">
                      <div class="detail-box mono">
                        <div><span class="dk">完整命令：</span>{{ p.args }}</div>
                        <div v-if="p.cwd"><span class="dk">工作目录：</span>{{ p.cwd }}</div>
                        <div v-if="p.systemd_unit"><span class="dk">Systemd 单元：</span>{{ p.systemd_unit }}</div>
                      </div>
                    </td>
                  </tr>
                </template>
              </tbody>
            </table>
          </div>
          <div v-else class="panel-empty">没有匹配当前筛选条件的运行进程。</div>
        </div>

        <!-- Tab 3: Systemd 服务 -->
        <div v-else-if="activeTab === 'systemd'" class="tab-pane">
          <div class="filter-bar">
            <div class="cat-pills">
              <button class="pill" :class="{ active: systemdFilter === 'all' }" @click="systemdFilter = 'all'">全部</button>
              <button class="pill" :class="{ active: systemdFilter === 'active' }" @click="systemdFilter = 'active'">运行中</button>
              <button class="pill" :class="{ active: systemdFilter === 'failed' }" @click="systemdFilter = 'failed'">失败</button>
              <button class="pill" :class="{ active: systemdFilter === 'inactive' }" @click="systemdFilter = 'inactive'">已停止</button>
            </div>
            <div class="filter-right">
              <input v-model="systemdQuery" class="input sm-input" placeholder="搜索服务名或描述…" />
              <label class="chk-inline">
                <input v-model="systemdHideSystem" type="checkbox" />
                隐藏系统底座服务
              </label>
            </div>
          </div>

          <div v-if="filteredSystemd.length" class="tbl-wrap">
            <table class="mon-table">
              <thead>
                <tr>
                  <th>服务单元</th>
                  <th>状态</th>
                  <th>描述</th>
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
                      <span v-if="isProtectedSystemdUnit(u.unit)" class="tag red" title="远程访问关键服务，禁止停止">受保护</span>
                    </div>
                  </td>
                  <td>
                    <span
                      class="tag"
                      :class="u.active_state === 'active' ? 'green' : u.active_state === 'failed' ? 'red' : 'gray'"
                    >
                      {{ u.active_state }} ({{ u.sub_state }})
                    </span>
                  </td>
                  <td class="muted">{{ u.description || "-" }}</td>
                  <td class="ops-cell">
                    <button class="btn ghost sm" :disabled="acting" @click="openSystemdLog(u)">
                      日志
                    </button>
                    <button
                      v-if="u.active_state !== 'active'"
                      class="btn primary sm"
                      :disabled="acting"
                      @click="onSystemdOp(u.unit, 'start')"
                    >
                      启动
                    </button>
                    <button class="btn ghost sm" :disabled="acting" @click="onSystemdOp(u.unit, 'restart')">
                      重启
                    </button>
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
                      :title="isProtectedSystemdUnit(u.unit) ? '禁止停止远程访问关键服务，防止服务器失联' : ''"
                      @click="onSystemdOp(u.unit, 'stop')"
                    >
                      停止
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <div v-else class="panel-empty">没有匹配的 Systemd 服务。</div>
        </div>

        <!-- Tab 4: Docker 容器 -->
        <div v-else-if="activeTab === 'docker'" class="tab-pane">
          <div class="tbl-wrap">
            <table class="mon-table">
              <thead>
                <tr>
                  <th>容器名称</th>
                  <th>镜像</th>
                  <th>状态</th>
                  <th>端口映射</th>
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
                  <td class="mono muted" style="font-size: 12px">{{ c.ports || "-" }}</td>
                  <td class="ops-cell">
                    <button class="btn ghost sm" :disabled="acting" @click="openDockerLog(c)">
                      日志
                    </button>
                    <button v-if="!c.running" class="btn primary sm" :disabled="acting" @click="onDockerOp(c, 'start')">
                      启动
                    </button>
                    <button class="btn ghost sm" :disabled="acting" @click="onDockerOp(c, 'restart')">
                      重启
                    </button>
                    <button v-if="c.running" class="btn danger-ghost sm" :disabled="acting" @click="onDockerOp(c, 'stop')">
                      停止
                    </button>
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
.mon-toolbar {
  display: flex; align-items: center; gap: 10px; flex-wrap: wrap; flex-shrink: 0;
  padding: 12px 14px; background: var(--panel); border: 1px solid var(--border);
  border-radius: 10px; margin-bottom: 14px;
}
.auto-box { display: flex; align-items: center; gap: 8px; }
.auto-label { font-size: 12.5px; color: var(--muted); }
.sm-select { width: 92px; padding: 5px 8px; font-size: 12.5px; }
.bt-tip { font-size: 11.5px; color: var(--faint); }
.sample-meta { margin-left: auto; font-size: 12px; color: var(--faint); }

.action-banner {
  border-radius: 10px; padding: 11px 14px; margin-bottom: 14px; font-size: 13px; flex-shrink: 0;
}
.action-banner.ok { background: var(--green-dim); border: 1px solid rgba(63, 185, 80, 0.45); color: var(--green); }
.action-banner.fail { background: var(--red-dim); border: 1px solid rgba(248, 81, 73, 0.45); color: var(--red); }
.ab-head { display: flex; align-items: center; gap: 8px; }
.ab-out {
  margin-top: 8px; padding: 10px 12px; border-radius: 6px;
  background: var(--term); color: #c9d1d9; font-family: var(--mono);
  font-size: 12px; white-space: pre-wrap; word-break: break-all;
  max-height: 180px; overflow-y: auto; user-select: text;
}
.link-btn {
  background: none; border: none; padding: 0; color: inherit;
  text-decoration: underline; font-size: 12px; cursor: pointer; font-family: inherit;
}

.stat-grid {
  display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 12px; margin-bottom: 16px; flex-shrink: 0;
}
@media (max-width: 1180px) {
  .stat-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); }
}
.stat-card {
  background: var(--panel); border: 1px solid var(--border); border-radius: 10px; padding: 13px 15px;
}
.st-top { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
.st-label { font-size: 12.5px; color: var(--muted); font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.st-val { font-size: 17px; font-weight: 700; color: var(--text); }
.st-bar { height: 6px; border-radius: 4px; background: var(--elev); margin: 9px 0 7px; overflow: hidden; }
.st-fill { height: 100%; border-radius: 4px; transition: width 0.25s; }
.st-fill.normal { background: linear-gradient(90deg, #1f6feb, #58a6ff); }
.st-fill.warn { background: var(--yellow); }
.st-fill.danger { background: var(--red); }
.st-sub { font-size: 11.5px; color: var(--faint); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

.tabs {
  display: flex; align-items: center; gap: 6px; border-bottom: 1px solid var(--border); margin-bottom: 14px; flex-shrink: 0;
}
.tab-btn {
  display: inline-flex; align-items: center; gap: 6px; padding: 9px 14px;
  background: transparent; border: none; border-bottom: 2px solid transparent;
  color: var(--muted); font-size: 13.5px; font-weight: 600; cursor: pointer; font-family: inherit;
}
.tab-btn:hover { color: var(--text); }
.tab-btn.active { color: var(--blue); border-bottom-color: var(--blue); }
.tab-cnt {
  padding: 1px 7px; border-radius: 10px; font-size: 11px;
  background: var(--elev); color: var(--muted);
}
.tab-btn.active .tab-cnt { background: rgba(88, 166, 255, 0.16); color: var(--blue); }

/* NOTE: 外层 .main 是纵向 flex 且自带 overflow-y: auto，此处必须按内容自然撑开（不能 flex:1 + min-height:0），否则会锁死高度导致监控列表无法滚动 */
.tab-pane { display: flex; flex-direction: column; gap: 10px; flex: none; padding-bottom: 16px; }
.sec-head {
  display: flex; align-items: center; justify-content: space-between;
  font-size: 13px; font-weight: 600; color: var(--muted);
}

.svc-list { display: flex; flex-direction: column; gap: 9px; }
.svc-card {
  display: flex; align-items: center; gap: 14px; padding: 12px 15px;
  background: var(--panel); border: 1px solid var(--border); border-radius: 10px;
}
.svc-left { flex: 1; min-width: 0; }
.svc-title-row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.svc-name { font-size: 14px; font-weight: 700; color: var(--text); }
.svc-meta {
  display: flex; align-items: center; gap: 16px; flex-wrap: wrap;
  font-size: 11.5px; color: var(--faint); margin-top: 6px;
}
.svc-ops { display: flex; align-items: center; gap: 6px; flex: none; flex-wrap: wrap; }
.dot { width: 8px; height: 8px; border-radius: 50%; flex: none; }

.filter-bar { display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap; }
.cat-pills { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
.pill {
  display: inline-flex; align-items: center; gap: 5px; padding: 5px 11px;
  border-radius: 16px; border: 1px solid var(--border-light); background: var(--panel);
  color: var(--muted); font-size: 12px; font-weight: 600; cursor: pointer; font-family: inherit;
}
.pill:hover { border-color: var(--blue); color: var(--text); }
.pill.active { background: rgba(31, 111, 235, 0.16); border-color: var(--blue); color: var(--blue); }
.pill span { font-size: 11px; opacity: 0.8; }

.filter-right { display: flex; align-items: center; gap: 10px; }
.sm-input { width: 220px; padding: 6px 10px; font-size: 12.5px; }
.chk-inline { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--muted); cursor: pointer; white-space: nowrap; }
.chk-inline input { width: 14px; height: 14px; accent-color: var(--blue); }

.tbl-wrap {
  background: var(--panel); border: 1px solid var(--border); border-radius: 10px; overflow-x: auto;
}
.mon-table { width: 100%; border-collapse: collapse; font-size: 12.8px; }
.mon-table th {
  text-align: left; padding: 10px 12px; font-size: 11.5px; font-weight: 600;
  color: var(--faint); background: var(--elev); border-bottom: 1px solid var(--border);
}
.mon-table td { padding: 10px 12px; border-bottom: 1px solid var(--border); vertical-align: middle; }
.mon-table tr:last-child td { border-bottom: none; }
.proc-row { cursor: pointer; transition: background 0.1s; }
.proc-row:hover { background: var(--hover); }
.proc-row.sys { opacity: 0.72; }
.p-title-cell { display: flex; align-items: center; gap: 7px; flex-wrap: wrap; }
.p-main-name { font-weight: 600; color: var(--text); }
.unit-badge {
  font-size: 11px; padding: 1px 6px; border-radius: 4px;
  background: var(--elev); border: 1px solid var(--border-light); color: var(--muted);
}
.port-cell { display: flex; align-items: center; gap: 5px; flex-wrap: wrap; }
.port-pill {
  font-size: 11.5px; padding: 1px 6px; border-radius: 5px;
  background: rgba(88, 166, 255, 0.14); color: var(--blue); font-weight: 600;
}
.sub-txt { font-size: 11px; color: var(--faint); margin-top: 2px; }
.muted { color: var(--muted); }
.ops-cell { text-align: right; white-space: nowrap; }
.ops-cell .btn { margin-left: 5px; }

.detail-row td { background: var(--term); padding: 10px 14px; }
.detail-box { font-size: 12px; color: #c9d1d9; line-height: 1.7; user-select: text; word-break: break-all; }
.detail-box .dk { color: var(--blue); font-weight: 600; }

.panel-empty {
  padding: 24px; text-align: center; color: var(--faint); font-size: 13px;
  background: var(--panel); border: 1px dashed var(--border); border-radius: 10px;
}
</style>
