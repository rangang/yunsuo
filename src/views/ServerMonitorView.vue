<script setup lang="ts">
import { computed, defineAsyncComponent, onMounted, onUnmounted, ref, watch } from "vue";
import {
  FolderSearch,
  HardDrive,
  Pencil,
  Plus,
  RefreshCw,
  Search,
  Server as ServerIcon,
  Terminal as TerminalIcon,
  Trash2,
} from "lucide-vue-next";
import { api } from "@/ipc";
import { useAppStore } from "@/stores/app";
import { useDialogs } from "@/stores/dialogs";
import type {
  DiskMount,
  DockerContainer,
  LogDiscoverRequest,
  LogSource,
  PortBinding,
  RemoteProcess,
  ServerActionRequest,
  ServerActionResult,
  ServerSnapshot,
  ServiceCategory,
  SystemdService,
} from "@/ipc/types";
import RemoteLogDrawer from "@/components/RemoteLogDrawer.vue";
import ServerModal from "@/components/ServerModal.vue";
const RemoteTerminalDrawer = defineAsyncComponent(() => import("@/components/RemoteTerminalDrawer.vue"));
import UiCheckbox from "@/components/ui/UiCheckbox.vue";

type TabKind = "ports" | "processes" | "systemd" | "docker";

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

const currentHostLabel = computed(() => {
  const srv = currentServer.value;
  if (!srv) return "";
  if (srv.server_type === "bt") {
    const raw = (srv.panel_url || "").trim();
    try {
      return new URL(raw).host || raw;
    } catch {
      return raw || "宝塔面板";
    }
  }
  return `${srv.host}:${srv.port}`;
});

const snapshot = ref<ServerSnapshot | null>(null);
const loading = ref(false);
const pulsing = ref(false);
const acting = ref(false);
const error = ref("");
const activeTab = ref<TabKind>("processes");
const autoRefreshSec = ref(5);

const isLiveStreaming = computed(
  () => !isBtServer.value && autoRefreshSec.value > 0 && !!snapshot.value
);

const actionBanner = ref<(ServerActionResult & { showOutput: boolean }) | null>(null);

/* ---------- 端口速查、进程与 Systemd 筛选 ---------- */
const portQuery = ref("");
const procCategory = ref<"all" | ServiceCategory>("all");
const procQuery = ref("");
const showSystemProcs = ref(false);
const expandedPid = ref<number | null>(null);

const systemdFilter = ref<"all" | "active" | "failed" | "inactive">("all");
const systemdQuery = ref("");
const systemdHideSystem = ref(true);

/* ---------- 弹窗与抽屉状态 ---------- */
const showAddServerModal = ref(false);
const showEditServerModal = ref(false);

const terminalDrawer = ref<{ initialDir: string | null } | null>(null);

const logDrawer = ref<{
  title: string;
  discoverReq: LogDiscoverRequest;
  initialSource: LogSource | null;
  savedDefaultSpec: string;
  canSaveDefault: boolean;
  onSaveDefault?: (spec: string) => Promise<boolean>;
} | null>(null);

// 窄屏打开抽屉时自动折叠左侧菜单栏，关闭后恢复
let autoCollapsedForDrawer = false;
watch(
  () => Boolean(logDrawer.value || terminalDrawer.value),
  (open, prev) => {
    if (open && !prev && window.innerWidth < 1320 && !store.sidebarCollapsed) {
      store.sidebarCollapsed = true;
      autoCollapsedForDrawer = true;
    } else if (!open && prev && autoCollapsedForDrawer) {
      store.sidebarCollapsed = false;
      autoCollapsedForDrawer = false;
    }
  }
);

let refreshSeq = 0;
let refreshInFlight = false;
let actionSeq = 0;
let pollTimer: ReturnType<typeof setInterval> | null = null;
let reloadTimer: ReturnType<typeof setTimeout> | null = null;
let disposed = false;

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
    if (!refreshInFlight && !loading.value && !acting.value) {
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
    host: currentHostLabel.value,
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
    store.updateServerNodeFromSnapshot(snap);
    syncGlobalStatus(snap);
    error.value = "";
    if (activeTab.value === "systemd" && !snap.has_systemd) activeTab.value = "processes";
    if (activeTab.value === "docker" && (!snap.has_docker || snap.docker_containers.length === 0)) {
      activeTab.value = "processes";
    }
  } catch (e) {
    if (disposed || seq !== refreshSeq || sid !== selectedServerId.value) return;
    const msg = String(e);
    error.value = msg;
    store.markServerNodeOffline(sid, msg);
  } finally {
    if (!disposed && seq === refreshSeq) {
      refreshInFlight = false;
      loading.value = false;
      pulsing.value = false;
    }
  }
}

function consumePendingTerminal() {
  const sid = selectedServerId.value;
  if (!sid) return;
  const req = store.consumeServerTerminal(sid);
  if (req) {
    logDrawer.value = null;
    terminalDrawer.value = { initialDir: req.initialDir };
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
    consumePendingTerminal();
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
  terminalDrawer.value = null;
  expandedPid.value = null;
  portQuery.value = "";
  procCategory.value = "all";
  procQuery.value = "";
  if (id) {
    refresh(false);
    resetAutoRefresh();
    consumePendingTerminal();
  }
});

watch(
  () => store.pendingTerminalRequest,
  () => consumePendingTerminal()
);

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

/* ---------- 派生数据与筛选 ---------- */
const displayDisks = computed<DiskMount[]>(() => {
  const sys = snapshot.value?.system;
  if (!sys) return [];
  if (sys.disks && sys.disks.length > 0) return sys.disks;
  if (sys.disk_total_gb > 0) {
    return [
      {
        filesystem: "",
        mount: sys.disk_mount || "/",
        total_gb: sys.disk_total_gb,
        used_gb: sys.disk_used_gb,
        avail_gb: Math.max(0, Number((sys.disk_total_gb - sys.disk_used_gb).toFixed(1))),
        percent: sys.disk_percent,
      },
    ];
  }
  return [];
});

/** 收集关联在此服务器上的去重部署目录，供磁盘满时一键清理旧备份 */
const linkedBackupDirs = computed<Array<{ remoteDir: string; projectName: string; keep: number }>>(() => {
  const list = snapshot.value?.linked_projects ?? [];
  const seen = new Set<string>();
  const out: Array<{ remoteDir: string; projectName: string; keep: number }> = [];
  for (const item of list) {
    const dir = item.remote_dir.trim();
    if (dir && !seen.has(dir)) {
      seen.add(dir);
      out.push({ remoteDir: dir, projectName: item.project_name, keep: 2 });
    }
  }
  return out;
});

const filteredPorts = computed<PortBinding[]>(() => {
  const list = snapshot.value?.listening_ports ?? [];
  const q = portQuery.value.trim().toLowerCase().replace(/^:/, "");
  if (!q) return list;
  const isPureNum = /^\d+$/.test(q);
  return list.filter((b) => {
    if (isPureNum && String(b.port).includes(q)) return true;
    return (
      String(b.port).includes(q) ||
      b.process_name.toLowerCase().includes(q) ||
      b.listen_addr.toLowerCase().includes(q) ||
      b.cwd.toLowerCase().includes(q) ||
      b.args.toLowerCase().includes(q) ||
      (b.pid !== null && String(b.pid).includes(q)) ||
      (b.systemd_unit?.toLowerCase().includes(q) ?? false)
    );
  });
});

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

function fmtNetRate(kbps: number | null): string {
  if (kbps === null) return "--";
  if (kbps >= 1024) return `${(kbps / 1024).toFixed(2)} MB/s`;
  return `${kbps.toFixed(1)} KB/s`;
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

function meterClass(pct: number | null): string {
  const v = pct ?? 0;
  if (v >= 85) return "danger";
  if (v >= 70) return "warn";
  return "ok";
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

/* ---------- 排障动作执行与安全确认 ---------- */
async function runAction(
  action: ServerActionRequest,
  options?: {
    confirm?: { title: string; message: string; danger?: boolean };
    autoExpandOutput?: boolean;
  }
) {
  const sid = selectedServerId.value;
  if (!sid || acting.value) return;

  if (options?.confirm) {
    const prodPrefix = snapshot.value?.is_prod_server ? "【生产服务器】" : "";
    const prodHint = snapshot.value?.is_prod_server
      ? "\n\n⚠ 该服务器关联了生产环境项目，请务必确认影响范围！"
      : "";
    const ok = await dialogs.confirm(`${options.confirm.message}${prodHint}`, {
      title: `${prodPrefix}${options.confirm.title}`,
      danger: options.confirm.danger,
    });
    if (!ok || disposed || sid !== selectedServerId.value || acting.value) return;
  }

  const seq = ++actionSeq;
  acting.value = true;
  actionBanner.value = null;
  try {
    const res = await api.executeServerAction(sid, action);
    if (disposed || seq !== actionSeq || sid !== selectedServerId.value) return;
    actionBanner.value = {
      ...res,
      showOutput: Boolean((options?.autoExpandOutput || !res.ok) && res.output),
    };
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

function onScanDiskLargeDirs(mountPath: string) {
  runAction(
    { kind: "scan_large_dirs", path: mountPath },
    { autoExpandOutput: true }
  );
}

function onCleanProjectBackups(remoteDir: string, projectName: string, keep = 2) {
  runAction(
    { kind: "clean_deploy_backups", remote_dir: remoteDir, keep },
    {
      autoExpandOutput: true,
      confirm: {
        title: "清理历史部署备份",
        message: `服务器：${currentServer.value?.name}\n项目：${projectName}\n目录：${remoteDir}/backups\n\n将仅保留最新 ${keep} 份备份并删除更早的旧备份以释放磁盘空间。确定继续？`,
        danger: false,
      },
    }
  );
}

function onProcessSignalByPid(
  pid: number,
  displayName: string,
  ports: number[],
  signal: "term" | "kill"
) {
  const isKill = signal === "kill";
  const portsText = ports.length ? `\n监听端口：${ports.map((x) => ":" + x).join(" ")}` : "";
  runAction(
    { kind: "process_signal", pid, signal },
    {
      confirm: {
        title: isKill ? "强制终止进程 (kill -9)" : "优雅停止进程 (SIGTERM)",
        message: `服务器：${currentServer.value?.name}\n进程：${displayName}（PID ${pid}）${portsText}\n\n${
          isKill ? "强制终止会立即结束进程并释放端口，可能导致未落盘数据丢失。确定继续？" : "将发送 SIGTERM 信号通知进程优雅退出并释放端口。确定继续？"
        }`,
        danger: isKill,
      },
    }
  );
}

function onNginxReload() {
  runAction(
    { kind: "nginx_reload" },
    {
      confirm: {
        title: "校验并重载 Nginx",
        message: `服务器：${currentServer.value?.name}\n先执行 nginx -t 校验语法，通过后执行 reload。确定继续？`,
        danger: false,
      },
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
          confirm: {
            title: `${opText} Systemd 服务`,
            message: `服务器：${currentServer.value?.name}\n服务：${unit}\n动作：systemctl ${op}\n\n确定执行？`,
            danger: op === "stop",
          },
        }
      : undefined
  );
}

function onDockerOp(c: DockerContainer, op: "start" | "stop" | "restart") {
  const opText = { start: "启动", stop: "停止", restart: "重启" }[op];
  runAction(
    { kind: "docker", container_id: c.id, op },
    op === "start"
      ? undefined
      : {
          confirm: {
            title: `${opText} Docker 容器`,
            message: `服务器：${currentServer.value?.name}\n容器：${c.name}（${c.id}）\n镜像：${c.image}\n\n确定${opText}？`,
            danger: op === "stop",
          },
        }
  );
}

/* ---------- 终端与日志联动 ---------- */
function openTerminal(initialDir: string | null = null) {
  logDrawer.value = null;
  terminalDrawer.value = { initialDir: initialDir?.trim() || null };
}

function jumpToPortLookup(port: number) {
  activeTab.value = "ports";
  portQuery.value = String(port);
}

function openProcessLog(p: RemoteProcess) {
  terminalDrawer.value = null;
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

function openPortLog(b: PortBinding) {
  terminalDrawer.value = null;
  logDrawer.value = {
    title: `端口 :${b.port} · ${b.process_name}`,
    discoverReq: {
      base_dir: b.cwd || null,
      pid: b.pid,
      systemd_unit: b.systemd_unit,
    },
    initialSource: b.systemd_unit
      ? {
          kind: "systemd",
          unit: b.systemd_unit.endsWith(".service") ? b.systemd_unit : `${b.systemd_unit}.service`,
        }
      : null,
    savedDefaultSpec: "",
    canSaveDefault: false,
  };
}

function openSystemdLog(u: SystemdService) {
  terminalDrawer.value = null;
  logDrawer.value = {
    title: u.unit,
    discoverReq: { systemd_unit: u.unit },
    initialSource: { kind: "systemd", unit: u.unit },
    savedDefaultSpec: "",
    canSaveDefault: false,
  };
}

function openDockerLog(c: DockerContainer) {
  terminalDrawer.value = null;
  logDrawer.value = {
    title: `容器 ${c.name}`,
    discoverReq: { docker_id: c.id },
    initialSource: { kind: "docker", container_id: c.id },
    savedDefaultSpec: "",
    canSaveDefault: false,
  };
}

async function onServerEdited() {
  const sid = selectedServerId.value;
  await store.refresh();
  if (sid) {
    refresh(false);
    void store.probeServerNode(sid);
  }
}

async function onServerAdded() {
  await store.refresh();
  initSelectedServer();
}

onMounted(() => {
  initSelectedServer();
  consumePendingTerminal();
});

onUnmounted(() => {
  disposed = true;
  refreshSeq += 1;
  refreshInFlight = false;
  actionSeq += 1;
  clearTimers();
  if (autoCollapsedForDrawer) {
    store.sidebarCollapsed = false;
  }
});
</script>

<template>
  <div class="main monitor-main">
    <!-- 无服务器空态（合并服务器管理入口，直接在此添加首台服务器） -->
    <div v-if="store.loaded && store.servers.length === 0" class="empty-state">
      <div class="e-icon">
        <ServerIcon :size="42" :stroke-width="1.5" />
      </div>
      <div class="e-title">尚未添加服务器</div>
      <div class="e-desc">支持 SSH（密码 / 私钥）与宝塔面板 API 接入，一站式完成发版、端口排障与内置终端运维。</div>
      <button class="btn primary" @click="showAddServerModal = true">
        <Plus :size="16" :stroke-width="2.2" />
        添加服务器
      </button>
    </div>

    <template v-else-if="selectedServerId && currentServer">
      <!-- 顶部紧凑控制条 -->
      <div class="mon-head">
        <div class="mon-title-group">
          <span class="page-title">{{ currentServer.name }}</span>
          <span class="tag cyan mono">{{ isBtServer ? "宝塔 API" : "SSH" }}</span>
          <span v-if="snapshot?.is_prod_server" class="tag red">生产</span>
          <span class="host-txt mono">{{ currentHostLabel }}</span>
          <span
            v-if="snapshot?.system.os_name || snapshot?.system.hostname"
            class="os-txt mono"
            :title="`${snapshot.system.hostname} · ${snapshot.system.os_name}`"
          >
            {{ snapshot.system.hostname ? `${snapshot.system.hostname} · ` : "" }}{{ snapshot.system.os_name || "未知系统" }}
          </span>
        </div>

        <div class="mon-actions">
          <div v-if="!isBtServer" class="live-seg" role="group" aria-label="实时采样频率">
            <span class="live-indicator" :class="{ active: isLiveStreaming }">
              <i class="live-dot"></i>
              实时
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
          <span v-else class="tag gray">宝塔按需采样</span>

          <button type="button" class="btn ghost sm" :disabled="loading" @click="refresh(false)">
            <RefreshCw :size="14" :stroke-width="2" class="spin-icon" :class="{ spinning: loading || pulsing }" />
            刷新
          </button>

          <button
            type="button"
            class="btn ghost sm"
            title="编辑当前服务器连接配置"
            @click="showEditServerModal = true"
          >
            <Pencil :size="14" :stroke-width="2" />
            配置
          </button>

          <button
            type="button"
            class="btn primary sm"
            @click="openTerminal(null)"
          >
            <TerminalIcon :size="15" :stroke-width="2.1" />
            {{ isBtServer ? "远程控制台" : "SSH 终端" }}
          </button>
        </div>
      </div>

      <!-- 采集报错 -->
      <div v-if="error" class="result-banner fail">
        <b>✕</b>
        <span style="flex: 1; word-break: break-all">{{ error }}</span>
        <button class="btn ghost sm" @click="showEditServerModal = true">检查连接配置</button>
        <button class="btn ghost sm" @click="refresh(false)">重试</button>
      </div>

      <!-- 操作执行回显（大目录扫描、清理旧备份、服务操作结果） -->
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
            {{ actionBanner.showOutput ? "收起详情" : "查看输出" }}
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
        <div class="e-title">正在采集服务器真实运行状态…</div>
      </div>

      <template v-else-if="snapshot">
        <!-- 紧凑高密度真实排障态势条（无虚高大图，一眼定位瓶颈） -->
        <div class="ops-kpi-strip">
          <!-- 1. CPU & 系统负载 -->
          <div class="ops-kpi-card">
            <div class="ok-head">
              <span class="ok-label">CPU 与负载</span>
              <span class="ok-badge mono">{{ snapshot.system.cpu_cores }} 核 · 运行 {{ fmtUptime(snapshot.system.uptime_secs) }}</span>
            </div>
            <div class="ok-main">
              <span class="ok-val mono" :class="meterClass(snapshot.system.cpu_percent)">
                {{ snapshot.system.cpu_percent !== null ? `${snapshot.system.cpu_percent.toFixed(1)}%` : "--" }}
              </span>
              <span class="ok-sub mono">
                Load {{ snapshot.system.load_avg.map((v) => v.toFixed(2)).join(" / ") }}
              </span>
            </div>
            <div class="ok-bar">
              <div
                class="ok-bar-fill"
                :class="meterClass(snapshot.system.cpu_percent)"
                :style="{ width: `${Math.min(100, snapshot.system.cpu_percent ?? 0)}%` }"
              ></div>
            </div>
          </div>

          <!-- 2. 物理内存 & Swap -->
          <div class="ops-kpi-card">
            <div class="ok-head">
              <span class="ok-label">内存与 Swap</span>
              <span class="ok-badge mono">
                {{
                  snapshot.system.swap_total_mb > 0
                    ? `Swap ${fmtMemMb(snapshot.system.swap_used_mb)}/${fmtMemMb(snapshot.system.swap_total_mb)}`
                    : "Swap 未开启"
                }}
              </span>
            </div>
            <div class="ok-main">
              <span class="ok-val mono" :class="meterClass(snapshot.system.mem_percent)">
                {{ snapshot.system.mem_percent.toFixed(1) }}%
              </span>
              <span class="ok-sub mono">
                {{ fmtMemMb(snapshot.system.mem_used_mb) }} / {{ fmtMemMb(snapshot.system.mem_total_mb) }}
              </span>
            </div>
            <div class="ok-bar">
              <div
                class="ok-bar-fill"
                :class="meterClass(snapshot.system.mem_percent)"
                :style="{ width: `${Math.min(100, snapshot.system.mem_percent)}%` }"
              ></div>
            </div>
          </div>

          <!-- 3. 实时网络吞吐 & TCP 连接状态 -->
          <div class="ops-kpi-card">
            <div class="ok-head">
              <span class="ok-label">网络吞吐与连接态</span>
              <span class="ok-badge mono" :class="snapshot.latency_ms >= 500 ? 'text-warn' : 'text-ok'">
                延迟 {{ snapshot.latency_ms }}ms
              </span>
            </div>
            <div class="ok-net-row mono">
              <span>↓ <b>{{ fmtNetRate(snapshot.system.net_rx_kbps) }}</b></span>
              <span>↑ <b>{{ fmtNetRate(snapshot.system.net_tx_kbps) }}</b></span>
            </div>
            <div class="ok-tcp-row mono">
              <span title="活跃已建立 TCP 连接数">ESTAB <b>{{ snapshot.system.tcp.established }}</b></span>
              <span
                :class="{ 'text-warn': snapshot.system.tcp.time_wait >= 2000 }"
                title="TIME_WAIT 连接数（过高可能耗尽临时端口）"
              >
                TW <b>{{ snapshot.system.tcp.time_wait }}</b>
              </span>
              <span
                :class="{ 'text-danger': snapshot.system.tcp.close_wait >= 20 }"
                title="CLOSE_WAIT 连接数（持续偏高通常意味着应用连接未关闭泄漏）"
              >
                CW <b>{{ snapshot.system.tcp.close_wait }}</b>
              </span>
            </div>
          </div>
        </div>

        <!-- 全挂载点真实磁盘透视 & 空间救急工具栏 -->
        <div v-if="displayDisks.length > 0" class="disks-panel">
          <div class="dp-head">
            <div class="dp-title">
              <HardDrive :size="14" :stroke-width="2" />
              <span>磁盘分区空间（{{ displayDisks.length }}）</span>
            </div>
            <div v-if="linkedBackupDirs.length > 0" class="dp-clean-ops">
              <button
                v-for="b in linkedBackupDirs"
                :key="b.remoteDir"
                type="button"
                class="btn ghost sm"
                :disabled="acting"
                :title="`清理 ${b.remoteDir}/backups 下的历史旧备份（保留最新 ${b.keep} 份）`"
                @click="onCleanProjectBackups(b.remoteDir, b.projectName, b.keep)"
              >
                <Trash2 :size="12" :stroke-width="2" />
                清理「{{ b.projectName }}」旧备份
              </button>
            </div>
          </div>

          <div class="disks-grid">
            <div
              v-for="d in displayDisks"
              :key="d.mount"
              class="disk-card"
              :class="{ 'is-hot': d.percent >= 85 }"
            >
              <div class="dc-top">
                <span class="dc-mount mono" :title="d.filesystem ? `${d.filesystem} -> ${d.mount}` : d.mount">
                  {{ d.mount }}
                </span>
                <span class="dc-pct mono" :class="meterClass(d.percent)">{{ d.percent.toFixed(1) }}%</span>
              </div>
              <div class="ok-bar">
                <div
                  class="ok-bar-fill"
                  :class="meterClass(d.percent)"
                  :style="{ width: `${Math.min(100, d.percent)}%` }"
                ></div>
              </div>
              <div class="dc-foot">
                <span class="dc-cap mono">
                  已用 {{ d.used_gb.toFixed(1) }}G / {{ d.total_gb.toFixed(1) }}G（剩 <b>{{ d.avail_gb.toFixed(1) }}G</b>）
                </span>
                <div class="dc-actions">
                  <button
                    type="button"
                    class="dc-btn"
                    :disabled="acting"
                    :title="`扫描 ${d.mount} 下占用空间最大的目录与 >50MB 大文件`"
                    @click="onScanDiskLargeDirs(d.mount)"
                  >
                    <FolderSearch :size="12" :stroke-width="2" />
                    扫大目录
                  </button>
                  <button
                    type="button"
                    class="dc-btn"
                    :title="`在远程终端打开 ${d.mount}`"
                    @click="openTerminal(d.mount)"
                  >
                    <TerminalIcon :size="12" :stroke-width="2" />
                    终端
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>

        <!-- 页签切换栏 + 快捷端口定位输入框 -->
        <div class="tabs-bar">
          <div class="tabs">
            <button class="tab-btn" :class="{ active: activeTab === 'processes' }" @click="activeTab = 'processes'">
              运行进程
              <span class="tab-cnt mono">{{ snapshot.active_business_procs }}</span>
            </button>
            <button class="tab-btn" :class="{ active: activeTab === 'ports' }" @click="activeTab = 'ports'">
              端口速查
              <span class="tab-cnt mono">{{ snapshot.total_listening_ports }}</span>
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

          <!-- 顶栏右侧快速查端口冲突 -->
          <div class="quick-port-box">
            <Search :size="13" :stroke-width="2.1" class="qp-icon" />
            <input
              v-model="portQuery"
              class="qp-input mono"
              placeholder="查端口号（如 8080）…"
              @focus="activeTab = 'ports'"
            />
          </div>
        </div>

        <!-- Tab 1: 运行进程 -->
        <div v-if="activeTab === 'processes'" class="tab-pane">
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
              <input v-model="procQuery" class="input sm-input" placeholder="筛选进程 / 端口 / 目录 / PID…" />
              <UiCheckbox v-model="showSystemProcs" label="系统进程" />
            </div>
          </div>

          <div v-if="filteredProcs.length" class="tbl-wrap">
            <table class="mon-table">
              <thead>
                <tr>
                  <th>进程</th>
                  <th>监听端口</th>
                  <th>PID / 用户</th>
                  <th>CPU / 内存</th>
                  <th>时长</th>
                  <th style="text-align: right">排障操作</th>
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
                    <td @click.stop>
                      <div class="port-cell">
                        <button
                          v-for="port in p.ports"
                          :key="port"
                          type="button"
                          class="port-pill port-btn mono"
                          :title="`点击在端口速查中定位 :${port}`"
                          @click="jumpToPortLookup(port)"
                        >
                          :{{ port }}
                        </button>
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
                        class="btn ghost sm"
                        :title="p.cwd ? `打开终端并进入 ${p.cwd}` : '打开远程终端'"
                        @click="openTerminal(p.cwd || null)"
                      >
                        终端
                      </button>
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
                      <button
                        class="btn ghost sm"
                        :disabled="acting || p.protected"
                        @click="onProcessSignalByPid(p.pid, p.display_name, p.ports, 'term')"
                      >
                        停止
                      </button>
                      <button
                        class="btn danger-ghost sm"
                        :disabled="acting || p.protected"
                        @click="onProcessSignalByPid(p.pid, p.display_name, p.ports, 'kill')"
                      >
                        强杀
                      </button>
                    </td>
                  </tr>
                  <tr v-if="expandedPid === p.pid" class="detail-row">
                    <td colspan="6">
                      <div class="detail-box mono">
                        <div><span class="dk">启动命令</span> {{ p.args }}</div>
                        <div v-if="p.cwd"><span class="dk">工作目录</span> {{ p.cwd }}</div>
                        <div v-if="p.systemd_unit"><span class="dk">服务单元</span> {{ p.systemd_unit }}</div>
                      </div>
                    </td>
                  </tr>
                </template>
              </tbody>
            </table>
          </div>
          <div v-else class="panel-empty">无匹配进程</div>
        </div>

        <!-- Tab 2: 端口占用速查 -->
        <div v-else-if="activeTab === 'ports'" class="tab-pane">
          <div class="filter-bar">
            <div style="display: flex; align-items: center; gap: 8px; flex: 1; min-width: 240px">
              <input
                v-model="portQuery"
                class="input sm-input mono"
                style="width: 320px; max-width: 100%"
                placeholder="输入端口号（如 8080、3306、80）、进程名或目录定位占用…"
              />
              <button v-if="portQuery" type="button" class="btn ghost sm" @click="portQuery = ''">清空</button>
            </div>
            <span class="muted mono" style="font-size: 11.5px">
              共匹配 {{ filteredPorts.length }} / {{ snapshot.listening_ports.length }} 个监听端口
            </span>
          </div>

          <div v-if="filteredPorts.length > 0" class="tbl-wrap">
            <table class="mon-table">
              <thead>
                <tr>
                  <th>端口</th>
                  <th>占用进程</th>
                  <th>PID / 用户</th>
                  <th>工作目录 / 启动命令</th>
                  <th style="text-align: right">一键排障</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="b in filteredPorts" :key="`${b.proto}-${b.port}-${b.pid ?? 'na'}`">
                  <td class="mono">
                    <div style="display: flex; align-items: center; gap: 6px">
                      <span class="port-pill mono" style="font-size: 12.5px; font-weight: 700">:{{ b.port }}</span>
                      <span class="tag gray">{{ b.proto.toUpperCase() }}</span>
                    </div>
                    <div class="sub-txt">{{ b.listen_addr }}</div>
                  </td>
                  <td>
                    <div class="p-title-cell">
                      <span class="tag" :class="categoryMeta[b.category]?.tagClass ?? 'gray'">
                        {{ categoryMeta[b.category]?.label ?? b.category }}
                      </span>
                      <span class="p-main-name mono">{{ b.process_name }}</span>
                      <span v-if="b.systemd_unit" class="unit-badge mono">{{ b.systemd_unit }}</span>
                      <span v-if="b.protected" class="tag red">受保护</span>
                    </div>
                  </td>
                  <td class="mono">
                    <div>{{ b.pid ?? "-" }}</div>
                    <div class="sub-txt">{{ b.user }}</div>
                  </td>
                  <td class="mono" style="max-width: 340px">
                    <div v-if="b.cwd" class="trunc-line" :title="b.cwd">{{ b.cwd }}</div>
                    <div v-if="b.args" class="sub-txt trunc-line" :title="b.args">{{ b.args }}</div>
                    <span v-if="!b.cwd && !b.args" class="muted">-</span>
                  </td>
                  <td class="ops-cell">
                    <button
                      v-if="b.pid !== null || b.systemd_unit"
                      class="btn ghost sm"
                      :disabled="acting"
                      @click="openPortLog(b)"
                    >
                      日志
                    </button>
                    <button
                      class="btn ghost sm"
                      :title="b.cwd ? `打开终端并进入 ${b.cwd}` : '打开远程终端'"
                      @click="openTerminal(b.cwd || null)"
                    >
                      终端
                    </button>
                    <button
                      v-if="b.systemd_unit && !b.protected"
                      class="btn ghost sm"
                      :disabled="acting"
                      @click="onSystemdOp(b.systemd_unit, 'restart')"
                    >
                      重启
                    </button>
                    <button
                      v-if="b.pid !== null"
                      class="btn ghost sm"
                      :disabled="acting || b.protected"
                      @click="onProcessSignalByPid(b.pid, b.process_name, [b.port], 'term')"
                    >
                      释放
                    </button>
                    <button
                      v-if="b.pid !== null"
                      class="btn danger-ghost sm"
                      :disabled="acting || b.protected"
                      @click="onProcessSignalByPid(b.pid, b.process_name, [b.port], 'kill')"
                    >
                      强杀
                    </button>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <div v-else class="panel-empty">
            {{ portQuery ? `未检测到监听端口「${portQuery}」（该端口当前空闲可用）` : "未采集到监听端口" }}
          </div>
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

      <RemoteTerminalDrawer
        v-if="terminalDrawer && currentServer"
        :server-id="currentServer.id"
        :server-name="currentServer.name"
        :server-type="currentServer.server_type"
        :host-label="currentHostLabel"
        :initial-dir="terminalDrawer.initialDir"
        @close="terminalDrawer = null"
      />

      <ServerModal
        v-if="showEditServerModal && currentServer"
        :server="currentServer"
        @close="showEditServerModal = false"
        @saved="onServerEdited"
      />
    </template>

    <ServerModal
      v-if="showAddServerModal"
      :server="null"
      @close="showAddServerModal = false"
      @saved="onServerAdded"
    />
  </div>
</template>

<style scoped>
.monitor-main {
  gap: 11px;
}

.mon-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
  flex-shrink: 0;
}
.mon-title-group {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  flex-wrap: wrap;
}
.host-txt {
  font-size: 11.5px;
  color: var(--muted);
}
.os-txt {
  font-size: 11px;
  color: var(--faint);
  max-width: 280px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.mon-actions {
  display: flex;
  align-items: center;
  gap: 7px;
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
  padding: 0 7px;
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

/* 紧凑高密度排障态势条 */
.ops-kpi-strip {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 10px;
  flex-shrink: 0;
}
@media (max-width: 960px) {
  .ops-kpi-strip {
    grid-template-columns: 1fr;
  }
}

.ops-kpi-card {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 9px;
  padding: 10px 13px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.ok-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.ok-label {
  font-size: 11px;
  font-weight: 600;
  color: var(--muted);
}
.ok-badge {
  font-size: 10.5px;
  color: var(--faint);
}

.ok-main {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}
.ok-val {
  font-size: 18px;
  font-weight: 700;
  color: var(--text);
  line-height: 1.1;
}
.ok-val.warn,
.dc-pct.warn,
.text-warn {
  color: var(--yellow);
}
.ok-val.danger,
.dc-pct.danger,
.text-danger {
  color: var(--red);
}
.text-ok {
  color: var(--green);
}
.ok-sub {
  font-size: 11px;
  color: var(--faint);
}

.ok-bar {
  height: 5px;
  border-radius: 999px;
  background: var(--elev);
  overflow: hidden;
}
.ok-bar-fill {
  height: 100%;
  border-radius: 999px;
  background: var(--cyan);
  transition: width 0.25s ease;
}
.ok-bar-fill.warn {
  background: var(--yellow);
}
.ok-bar-fill.danger {
  background: var(--red);
}

.ok-net-row,
.ok-tcp-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 11.5px;
  color: var(--muted);
}
.ok-net-row b {
  color: var(--text);
}
.ok-tcp-row {
  font-size: 10.8px;
  color: var(--faint);
}
.ok-tcp-row b {
  color: var(--text);
}

/* 全挂载点磁盘面板 */
.disks-panel {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 9px;
  padding: 10px 13px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  flex-shrink: 0;
}
.dp-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
}
.dp-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  font-weight: 700;
  color: var(--muted);
}
.dp-clean-ops {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.disks-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
  gap: 8px;
}
.disk-card {
  padding: 8px 11px;
  border-radius: 8px;
  background: var(--elev);
  border: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.disk-card.is-hot {
  border-color: rgba(244, 63, 94, 0.45);
  background: rgba(244, 63, 94, 0.05);
}
.dc-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.dc-mount {
  font-size: 12px;
  font-weight: 700;
  color: var(--text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.dc-pct {
  font-size: 12px;
  font-weight: 700;
  color: var(--cyan);
}
.dc-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  flex-wrap: wrap;
}
.dc-cap {
  font-size: 10.5px;
  color: var(--faint);
}
.dc-cap b {
  color: var(--text);
}
.dc-actions {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}
.dc-btn {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 2px 7px;
  border-radius: 5px;
  border: 1px solid var(--border-light);
  background: var(--panel);
  color: var(--muted);
  font-size: 10.5px;
  cursor: pointer;
  transition: color 0.14s, border-color 0.14s;
}
.dc-btn:hover:not(:disabled) {
  color: var(--cyan);
  border-color: var(--border-accent);
}
.dc-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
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
  max-height: 210px;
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

/* 页签栏与快捷查端口 */
.tabs-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  border-bottom: 1px solid var(--border);
  flex-shrink: 0;
  flex-wrap: wrap;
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

.quick-port-box {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 3px 9px;
  margin-bottom: 4px;
  border-radius: 6px;
  border: 1px solid var(--border);
  background: var(--panel);
}
.qp-icon {
  color: var(--faint);
}
.qp-input {
  width: 148px;
  border: none;
  outline: none;
  background: transparent;
  color: var(--text);
  font-size: 11.5px;
}

.tab-pane {
  display: flex;
  flex-direction: column;
  gap: 9px;
  flex: none;
  padding-bottom: 14px;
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
  transition: all 0.14s;
}
.pill:hover {
  color: var(--text);
  border-color: var(--border-light);
}
.pill.active {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
  color: var(--cyan);
}
.filter-right {
  display: flex;
  align-items: center;
  gap: 10px;
}
.sm-input {
  width: 220px;
  padding: 5px 10px;
  font-size: 12px;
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
  padding: 9px 12px;
  font-size: 11px;
  font-weight: 600;
  color: var(--muted);
  border-bottom: 1px solid var(--border);
  background: rgba(255, 255, 255, 0.015);
  white-space: nowrap;
}
.mon-table td {
  padding: 8px 12px;
  border-bottom: 1px solid var(--border);
  vertical-align: middle;
}
.mon-table tbody tr:last-child td {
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
  opacity: 0.75;
}
.p-title-cell {
  display: flex;
  align-items: center;
  gap: 7px;
  flex-wrap: wrap;
}
.p-main-name {
  font-weight: 600;
  color: var(--text);
}
.unit-badge {
  font-size: 10.5px;
  padding: 1px 6px;
  border-radius: 4px;
  background: var(--elev);
  color: var(--muted);
}
.port-cell {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}
.port-pill {
  display: inline-block;
  padding: 1px 6px;
  border-radius: 4px;
  font-size: 11px;
  background: var(--cyan-dim);
  color: var(--cyan);
  border: 1px solid rgba(56, 189, 248, 0.22);
}
.port-btn {
  cursor: pointer;
  font-family: var(--mono);
  transition: background 0.12s, border-color 0.12s;
}
.port-btn:hover {
  border-color: var(--cyan);
}
.sub-txt {
  font-size: 10.8px;
  color: var(--faint);
  margin-top: 2px;
}
.trunc-line {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 340px;
}
.muted {
  color: var(--faint);
}
.cpu-hot {
  color: var(--red);
  font-weight: 700;
}
.ops-cell {
  text-align: right;
  white-space: nowrap;
}
.ops-cell .btn + .btn {
  margin-left: 5px;
}
.detail-row td {
  background: var(--elev);
  padding: 9px 14px;
}
.detail-box {
  font-size: 11.3px;
  color: var(--muted);
  display: flex;
  flex-direction: column;
  gap: 4px;
  word-break: break-all;
  user-select: text;
}
.dk {
  display: inline-block;
  min-width: 58px;
  color: var(--faint);
  font-weight: 700;
}
.panel-empty {
  padding: 26px 14px;
  text-align: center;
  font-size: 12.5px;
  color: var(--faint);
  background: var(--panel);
  border: 1px dashed var(--border);
  border-radius: 9px;
}
</style>
