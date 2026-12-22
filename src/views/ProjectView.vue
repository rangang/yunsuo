<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { Copy, FolderOpen, MoreHorizontal, Package, Pencil, Play, Plus, RotateCcw, ScrollText, Server as ServerIcon, Settings2, Share2, Sparkles, Square, Trash2, Upload } from "lucide-vue-next";
import {
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuPortal,
  DropdownMenuRoot,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "reka-ui";
import { useAppStore } from "@/stores/app";
import { useDeployStore, type StepState } from "@/stores/deploy";
import { useDialogs } from "@/stores/dialogs";
import { api, exportTextFile, onFileDrop } from "@/ipc";
import {
  effectiveDeployMode,
  isPackageProject,
  parseLogSpec,
  type DeployProfile,
  type PackageInspectResult,
  type Project,
} from "@/ipc/types";
import ProjectModal from "@/components/ProjectModal.vue";
import ProfileModal from "@/components/ProfileModal.vue";
import ConfirmDeployModal from "@/components/ConfirmDeployModal.vue";
import PackageExportModal from "@/components/PackageExportModal.vue";
import RemoteLogDrawer from "@/components/RemoteLogDrawer.vue";
import ConfigShareModal from "@/components/ConfigShareModal.vue";
import ConfigImportModal from "@/components/ConfigImportModal.vue";
import BorderBeam from "@/components/ui/BorderBeam.vue";
import UiSelect, { type SelectOption } from "@/components/ui/UiSelect.vue";

const store = useAppStore();
const deployStore = useDeployStore();
const dialogs = useDialogs();
const emit = defineEmits<{ (e: "add-project"): void }>();
const project = computed(() =>
  store.view.kind === "project" && store.view.id !== null
    ? store.projects.find((p) => p.id === (store.view as { id: number | null }).id)
    : undefined
);
const isPkg = computed(() => (project.value ? isPackageProject(project.value) : false));

const editing = ref(false);
const cloning = ref(false);
const showProfile = ref(false);
const showConfirm = ref(false);
const showPackageModal = ref(false);
const showRemoteLog = ref(false);
const showShare = ref(false);
const showImport = ref(false);

/* ---------- 成品包 / 跳过构建状态（随组件按项目 ID 隔离挂载，绝不跨项目串联） ---------- */
const packageOverride = ref<string | null>(null);
const skipBuild = ref(false);
const pkgInfo = ref<PackageInspectResult | null>(null);
const pkgInspecting = ref(false);
const pkgInspectError = ref("");
const dragOver = ref(false);
let inspectSeq = 0;
let unlistenDrop: (() => void) | null = null;
let disposed = false;

const effectivePackagePath = computed(() => {
  if (packageOverride.value?.trim()) return packageOverride.value.trim();
  if (isPkg.value && project.value?.artifact_path.trim()) {
    return project.value.artifact_path.trim();
  }
  return "";
});

const hasOverride = computed(() => !!packageOverride.value?.trim());
const canDeployPackage = computed(() => {
  if (isPkg.value || hasOverride.value) {
    return (
      !!effectivePackagePath.value &&
      !pkgInspecting.value &&
      !pkgInspectError.value &&
      pkgInfo.value?.exists === true
    );
  }
  return true;
});

watch(
  effectivePackagePath,
  async (path) => {
    const seq = ++inspectSeq;
    pkgInfo.value = null;
    pkgInspectError.value = "";
    if (!path) {
      pkgInspecting.value = false;
      return;
    }
    pkgInspecting.value = true;
    try {
      const info = await api.inspectPackage(path);
      if (seq === inspectSeq) {
        pkgInfo.value = info;
      }
    } catch (e) {
      if (seq === inspectSeq) {
        pkgInfo.value = null;
        pkgInspectError.value = String(e);
      }
    } finally {
      if (seq === inspectSeq) {
        pkgInspecting.value = false;
      }
    }
  },
  { immediate: true }
);

function fmtSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1048576) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1048576).toFixed(1)} MB`;
}

/* ---------- 部署配置 ---------- */
const serverId = ref<number | null>(null);
const envs = ref<string[]>(["default"]);
const env = ref("default");
const remoteDir = ref("");
const profile = ref<DeployProfile | null>(null);
const autoConfiguring = ref(false);
const currentServer = computed(() => store.servers.find((s) => s.id === serverId.value) ?? null);
const serverOptions = computed<SelectOption[]>(() =>
  store.servers.map((s) => ({
    label: s.name,
    value: s.id,
    sub: s.server_type === "bt" ? "宝塔面板" : s.host,
  }))
);
let restoringTarget = false;

function onSelectServer(val: string | number | null) {
  if (typeof val === "number") {
    serverId.value = val;
  }
}

/** 切换到尚未配置过的新服务器时，一键自动探测并保存默认部署配置 */
async function quickAutoConfigure() {
  if (!project.value || !serverId.value || autoConfiguring.value) return;
  autoConfiguring.value = true;
  try {
    const suggested = await api.suggestDeployProfile({
      server_id: serverId.value,
      project_name: project.value.name,
      type: project.value.type,
      deploy_mode: effectiveDeployMode(project.value),
      source_type: project.value.source_type,
    });
    const saved = await api.saveProfile({
      project_id: project.value.id,
      server_id: serverId.value,
      env_name: env.value,
      remote_dir: suggested.remote_dir,
      site_dir: suggested.site_dir || "current",
      jar_name: suggested.jar_name,
      restart_command: suggested.restart_command,
      health_check_url: suggested.health_check_url,
      backup_keep: suggested.backup_keep,
      is_prod: suggested.is_prod,
      strip_root: suggested.strip_root,
      log_path: suggested.log_path,
    });
    profile.value = saved;
    remoteDir.value = saved.remote_dir;
  } catch (e) {
    await dialogs.alert(`自动配置失败：${String(e)}`, "自动配置失败");
  } finally {
    autoConfiguring.value = false;
  }
}

async function loadProfile() {
  if (serverId.value && project.value) {
    profile.value = await api.getProfile(project.value.id, serverId.value, env.value);
    remoteDir.value = profile.value?.remote_dir ?? "";
  }
}

async function initTarget() {
  if (!project.value || store.servers.length === 0) return;
  restoringTarget = true;
  try {
    const saved = store.getProjectTarget(project.value.id);
    const validSavedServer = saved && store.servers.some((s) => s.id === saved.serverId);
    const targetServerId = validSavedServer ? saved.serverId : store.servers[0].id;
    const preferredEnv = validSavedServer ? saved.env : "default";

    serverId.value = targetServerId;
    const list = await api.listEnvironments(project.value.id, targetServerId);
    envs.value = list.length ? list : ["default"];
    env.value = envs.value.includes(preferredEnv) ? preferredEnv : envs.value[0];
    store.setProjectTarget(project.value.id, targetServerId, env.value);
    await loadProfile();
  } finally {
    restoringTarget = false;
  }
}

watch(serverId, async (id) => {
  if (restoringTarget) return;
  if (id && project.value) {
    const list = await api.listEnvironments(project.value.id, id);
    envs.value = list.length ? list : ["default"];
    if (!envs.value.includes(env.value)) env.value = envs.value[0];
    store.setProjectTarget(project.value.id, id, env.value);
    await loadProfile();
  }
});

watch(env, async (val) => {
  if (restoringTarget) return;
  if (serverId.value && project.value) {
    store.setProjectTarget(project.value.id, serverId.value, val);
  }
  await loadProfile();
});

watch(
  () => store.servers.length,
  (len) => {
    if (len > 0 && serverId.value === null) {
      initTarget();
    }
  }
);

async function exportLogs() {
  if (!project.value || logs.value.length === 0) return;
  const content = logs.value.map((l) => l.line).join("\n");
  await exportTextFile(`${project.value.name}_${env.value}_${Date.now()}.log`, content);
}

function onProfileSaved(p: DeployProfile) {
  profile.value = p;
  remoteDir.value = p.remote_dir;
}

async function onSaveProjectLogDefault(logSpec: string): Promise<boolean> {
  if (!project.value || !serverId.value) return false;
  if (!profile.value) {
    await dialogs.alert(
      "当前环境尚未保存部署配置，请先点击「部署配置」保存远程目录后再设置默认日志路径。",
      "请先保存部署配置"
    );
    return false;
  }
  const saved = await api.saveProfile({ ...profile.value, log_path: logSpec });
  profile.value = saved;
  return true;
}

watch([env, serverId], () => {
  showRemoteLog.value = false;
});

/* ---------- 部署状态（由全局 deployStore 持久维护，切换项目不丢失） ---------- */
const deployState = computed(() => deployStore.getState(project.value?.id ?? -1));
const engineSteps = computed(() => deployState.value.engineSteps);
const logs = computed(() => deployState.value.logs);
const progress = computed(() => deployState.value.progress);
const result = computed(() => deployState.value.result);
const running = computed(() => deployState.value.running);
const mode = computed(() => deployState.value.mode);
const termRef = ref<HTMLElement | null>(null);

function scrollTermToBottom() {
  nextTick(() => {
    if (termRef.value) termRef.value.scrollTop = termRef.value.scrollHeight;
  });
}

watch(
  () => deployState.value.logVersion,
  () => scrollTermToBottom(),
  { flush: "post" }
);

function mergeSteps(...names: string[]): StepState {
  const list = names.map((n) => engineSteps.value[n]).filter(Boolean) as StepState[];
  if (list.some((s) => s.status === "failed")) return { status: "failed", detail: list.find((s) => s.status === "failed")!.detail };
  if (list.some((s) => s.status === "running")) return { status: "running", detail: null };
  if (list.length && list.every((s) => s.status === "done")) return { status: "done", detail: list[list.length - 1].detail };
  return { status: "pending", detail: null };
}

const uiSteps = computed(() => {
  if (mode.value === "rollback") {
    return [
      { label: "连接服务器", ...mergeSteps("connect") },
      { label: "恢复备份并重启", ...mergeSteps("rollback") },
    ];
  }
  if (mode.value === "package") {
    return [
      { label: "本地构建", ...mergeSteps("prepare", "build") },
      { label: "导出成品包", ...mergeSteps("package") },
    ];
  }
  if (isPkg.value) {
    return [
      { label: "产物准备", ...mergeSteps("prepare", "package") },
      { label: "上传服务器", ...mergeSteps("connect", "upload") },
      { label: "远程部署", ...mergeSteps("deploy", "rollback") },
      { label: "健康检查", ...mergeSteps("verify") },
    ];
  }
  return [
    { label: "本地构建", ...mergeSteps("prepare", "build") },
    { label: "产物打包", ...mergeSteps("package") },
    { label: "上传服务器", ...mergeSteps("connect", "upload") },
    { label: "远程部署", ...mergeSteps("deploy", "rollback") },
    { label: "健康检查", ...mergeSteps("verify") },
  ];
});

// NOTE: 仅在同目标服务器/环境下、且本次失败部署已在远程生成备份时显示「立即回滚」，防止本地构建失败或切换服务器后误回滚线上版本
const canRollbackAfterFailure = computed(() => {
  if (!result.value || result.value.ok || result.value.cancelled || mode.value !== "deploy") {
    return false;
  }
  if (!serverId.value || !remoteDir.value.trim()) {
    return false;
  }
  if (
    deployState.value.serverId !== serverId.value ||
    deployState.value.envName !== env.value
  ) {
    return false;
  }
  return !!result.value.backup_ref;
});

const typeLabel = computed(() => {
  if (!project.value) return "";
  if (project.value.type === "java") return "Java";
  if (project.value.type === "frontend") return "前端";
  return "通用包";
});

const typeTagClass = computed(() => {
  if (!project.value) return "blue";
  if (project.value.type === "java") return "orange";
  if (project.value.type === "frontend") return "blue";
  return "violet";
});

const confirmPackageLabel = computed(() => {
  if (pkgInfo.value) {
    return `${pkgInfo.value.name}（${pkgInfo.value.format_label} · ${fmtSize(pkgInfo.value.size_bytes)}）`;
  }
  if (effectivePackagePath.value) {
    return effectivePackagePath.value;
  }
  if (skipBuild.value && project.value) {
    return `本地已有产物（${project.value.artifact_path}）`;
  }
  return undefined;
});

const pct = computed(() =>
  progress.value && progress.value.total > 0 ? Math.min(100, (progress.value.uploaded / progress.value.total) * 100) : 0
);

function fmtBytes(n: number): string { return (n / 1048576).toFixed(1) + " MB"; }
function fmtElapsed(ms: number): string {
  const s = Math.floor(ms / 1000);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

function start() {
  if (!project.value || !serverId.value || !remoteDir.value.trim() || !canDeployPackage.value) return;
  if (profile.value?.is_prod) {
    showConfirm.value = true;
    return;
  }
  doStart();
}

async function doStart() {
  showConfirm.value = false;
  if (!project.value || !serverId.value) return;
  deployStore.startRun(project.value.id, "deploy", {
    serverId: serverId.value,
    envName: env.value,
  });
  try {
    await api.startDeploy(project.value.id, serverId.value, env.value, remoteDir.value.trim(), {
      skip_build: !isPkg.value && skipBuild.value,
      package_override: packageOverride.value?.trim() || null,
    });
  } catch (e) {
    deployStore.failLocal(project.value.id, e);
  }
}

async function doStartPackage(payload: { outputDir: string; packageName: string; skipBuild: boolean }) {
  showPackageModal.value = false;
  if (!project.value) return;
  deployStore.startRun(project.value.id, "package", { serverId: null, envName: null });
  try {
    await api.startPackage(project.value.id, payload.outputDir, {
      skip_build: payload.skipBuild,
      package_name: payload.packageName || null,
    });
  } catch (e) {
    deployStore.failLocal(project.value.id, e);
  }
}

async function openOutputLocation(path: string) {
  try {
    await api.revealPath(path);
  } catch (e) {
    await dialogs.alert(String(e), "无法打开文件位置");
  }
}

async function rollbackLatest(backupTs: string | null = null) {
  if (!project.value || !serverId.value || !remoteDir.value.trim()) return;
  const confirmMsg = backupTs
    ? `确定回滚到本次部署前的备份（${backupTs}）？\n将恢复该备份并重启服务。`
    : "确定回滚到上一版本？\n将恢复最近一次备份并重启服务。";
  const ok = await dialogs.confirm(confirmMsg, { title: "回滚确认", danger: true });
  if (!ok) return;
  const prevState = deployStore.snapshotState(project.value.id);
  deployStore.startRun(project.value.id, "rollback", {
    serverId: serverId.value,
    envName: env.value,
  });
  try {
    await api.rollback(project.value.id, serverId.value, env.value, backupTs);
  } catch (e) {
    deployStore.restoreState(project.value.id, prevState);
    await dialogs.alert(String(e), "回滚失败");
  }
}

async function cancel() {
  if (!project.value) return;
  try { await api.cancelDeploy(); } catch (e) { deployStore.pushLog(project.value.id, String(e), "error"); }
}

async function remove() {
  if (!project.value) return;
  const ok = await dialogs.confirm(`确定删除项目「${project.value.name}」？\n相关部署配置将一并删除（不影响服务器上的文件）。`, {
    title: "删除项目",
    danger: true,
  });
  if (!ok) return;
  const id = project.value.id;
  await api.deleteProject(id);
  deployStore.clearState(id);
  store.removeProjectTarget(id);
  await store.refresh();
}

async function onProjectEdited() {
  packageOverride.value = null;
  skipBuild.value = false;
  await store.refresh();
  await initTarget();
}

async function onProjectCloned(created?: Project) {
  if (created && serverId.value) {
    store.setProjectTarget(created.id, serverId.value, env.value);
  }
  await store.refresh();
  if (created) {
    store.openProject(created.id);
  }
}

async function onProjectImported(created: Project, importedServerId: number | null, envName: string) {
  if (importedServerId !== null) {
    store.setProjectTarget(created.id, importedServerId, envName || "default");
  }
  await store.refresh();
  store.openProject(created.id);
}

onMounted(async () => {
  await deployStore.ensureInit();
  await initTarget();
  if (disposed) return;
  if (logs.value.length > 0) {
    scrollTermToBottom();
  }
  const unlisten = await onFileDrop((ev) => {
    const blocked =
      running.value ||
      editing.value ||
      cloning.value ||
      showProfile.value ||
      showConfirm.value ||
      showPackageModal.value ||
      showRemoteLog.value ||
      showShare.value ||
      showImport.value;
    if (blocked) {
      dragOver.value = false;
      return;
    }
    if (ev.kind === "over") {
      dragOver.value = true;
    } else if (ev.kind === "leave") {
      dragOver.value = false;
    } else if (ev.kind === "drop") {
      dragOver.value = false;
      if (ev.paths.length > 0) {
        packageOverride.value = ev.paths[0];
      }
    }
  });
  if (disposed) {
    unlisten();
  } else {
    unlistenDrop = unlisten;
  }
});

onUnmounted(() => {
  disposed = true;
  if (unlistenDrop) {
    unlistenDrop();
    unlistenDrop = null;
  }
});
</script>

<template>
  <div v-if="!project && store.loaded" class="main">
    <div class="empty-state">
      <div class="e-title">暂无部署项目</div>
      <div class="e-desc">添加前端、Java 或成品包项目后，即可一键构建、上传与原子发布</div>
      <div style="display: flex; gap: 10px">
        <button class="btn ghost" @click="showImport = true">
          <Upload :size="15" :stroke-width="2" />
          导入配置
        </button>
        <button class="btn primary" @click="emit('add-project')">
          <Plus :size="16" :stroke-width="2.2" />
          添加项目
        </button>
      </div>
    </div>
    <ConfigImportModal
      v-if="showImport"
      mode="project"
      :servers="store.servers"
      @close="showImport = false"
      @imported-project="onProjectImported"
    />
  </div>

  <div class="main deploy-main" style="position: relative" v-else-if="project">
    <div v-if="dragOver" class="drop-overlay">
      <div class="drop-box">
        <div class="drop-title">松开即可载入待部署包</div>
        <div class="drop-sub mono">DIR · .zip · .tar.gz · .jar · .war</div>
      </div>
    </div>

    <div class="page-head" style="margin-bottom: 10px">
      <div style="min-width: 0">
        <div style="display: flex; align-items: center; gap: 8px; flex-wrap: wrap">
          <span class="page-title">{{ project.name }}</span>
          <span class="tag" :class="typeTagClass">{{ typeLabel }}</span>
          <span v-if="isPkg" class="tag green">成品包</span>
          <span v-if="profile?.is_prod" class="tag red">PROD</span>
          <span v-if="result" class="tag" :class="result.ok ? 'green' : result.cancelled ? 'yellow' : 'red'">
            {{
              result.ok
                ? mode === "rollback"
                  ? "回滚成功"
                  : mode === "package"
                    ? "打包成功"
                    : "部署成功"
                : result.cancelled
                  ? "已取消"
                  : mode === "rollback"
                    ? "回滚失败"
                    : mode === "package"
                      ? "打包失败"
                      : "部署失败"
            }}
          </span>
        </div>
        <div class="page-sub mono" style="white-space: nowrap; overflow: hidden; text-overflow: ellipsis">
          {{ isPkg ? (project.artifact_path || "未指定默认包 · 可选包或直接拖入窗口") : project.local_path }}
        </div>
      </div>
      <div class="head-right">
        <button v-if="!isPkg" class="btn ghost sm" :disabled="running" @click="showPackageModal = true">
          <Package :size="15" :stroke-width="2" />
          {{ running && mode === "package" ? "打包中…" : "仅打包" }}
        </button>
        <button class="btn ghost sm" :disabled="running || !serverId || !remoteDir.trim()" @click="rollbackLatest(null)">
          <RotateCcw :size="15" :stroke-width="2" />
          {{ running && mode === "rollback" ? "回滚中…" : "回滚" }}
        </button>
        <button v-if="running" class="btn danger-ghost sm" @click="cancel">
          <Square :size="13" fill="currentColor" :stroke-width="2" />
          取消
        </button>
        <button
          class="btn primary sm"
          :disabled="running || !serverId || !remoteDir.trim() || !canDeployPackage"
          @click="start"
        >
          <Play :size="14" fill="currentColor" :stroke-width="2" />
          {{ running && mode === "deploy" ? "部署中…" : result ? "再次部署" : "一键部署" }}
        </button>
        <DropdownMenuRoot>
          <DropdownMenuTrigger as-child>
            <button class="btn ghost sm icon-only" title="更多操作" aria-label="更多操作">
              <MoreHorizontal :size="18" :stroke-width="2" />
            </button>
          </DropdownMenuTrigger>
          <DropdownMenuPortal>
            <DropdownMenuContent class="deploy-more-menu" :side-offset="6" align="end">
              <DropdownMenuItem class="deploy-more-item" :disabled="!serverId" @select="showRemoteLog = true">
                <ScrollText :size="15" :stroke-width="1.9" />
                <span>运行日志</span>
              </DropdownMenuItem>
              <DropdownMenuItem class="deploy-more-item" :disabled="running || !serverId" @select="showProfile = true">
                <Settings2 :size="15" :stroke-width="1.9" />
                <span>部署配置</span>
              </DropdownMenuItem>
              <DropdownMenuItem class="deploy-more-item" :disabled="running" @select="editing = true">
                <Pencil :size="15" :stroke-width="1.9" />
                <span>编辑项目</span>
              </DropdownMenuItem>
              <DropdownMenuItem class="deploy-more-item" :disabled="running" @select="cloning = true">
                <Copy :size="15" :stroke-width="1.9" />
                <span>克隆项目</span>
              </DropdownMenuItem>
              <DropdownMenuItem class="deploy-more-item" :disabled="running" @select="showShare = true">
                <Share2 :size="15" :stroke-width="1.9" />
                <span>分享配置</span>
              </DropdownMenuItem>
              <DropdownMenuItem class="deploy-more-item" :disabled="running" @select="showImport = true">
                <Upload :size="15" :stroke-width="1.9" />
                <span>导入配置</span>
              </DropdownMenuItem>
              <DropdownMenuSeparator class="deploy-more-sep" />
              <DropdownMenuItem class="deploy-more-item danger" :disabled="running" @select="remove">
                <Trash2 :size="15" :stroke-width="1.9" />
                <span>删除项目</span>
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenuPortal>
        </DropdownMenuRoot>
      </div>
    </div>

    <!-- 部署目标栏：一眼看清当前部署的服务器与远程目录，支持一键切换与自动配置 -->
    <div class="target-bar" style="margin-bottom: 10px">
      <div class="target-bar-item">
        <ServerIcon :size="14" :stroke-width="2" class="target-bar-icon" />
        <span class="target-bar-label">目标服务器</span>
        <template v-if="store.servers.length > 0">
          <UiSelect
            :model-value="serverId"
            :options="serverOptions"
            :disabled="running"
            placeholder="选择服务器"
            width="210px"
            @change="onSelectServer"
          />
        </template>
        <button
          v-else
          type="button"
          class="btn ghost sm"
          @click="store.view = { kind: 'servers' }"
        >
          去添加服务器
        </button>
      </div>

      <div v-if="serverId" class="target-bar-meta">
        <template v-if="remoteDir.trim()">
          <span class="target-bar-label">远程目录</span>
          <span class="target-bar-path mono" :title="remoteDir">{{ remoteDir }}</span>
        </template>
        <template v-else>
          <span class="target-bar-warn">该服务器尚未配置部署目录</span>
          <button
            type="button"
            class="btn primary sm"
            :disabled="running || autoConfiguring"
            @click="quickAutoConfigure"
          >
            <Sparkles :size="13" :stroke-width="2" />
            {{ autoConfiguring ? "自动配置中" : "一键自动配置" }}
          </button>
        </template>
      </div>

      <div v-if="serverId" class="target-bar-actions">
        <button
          type="button"
          class="btn ghost sm"
          :disabled="running"
          @click="showProfile = true"
        >
          <Settings2 :size="14" :stroke-width="2" />
          部署配置
        </button>
      </div>
    </div>

    <div class="steps" style="margin-bottom: 12px">
      <BorderBeam :active="running" :duration="5" />
      <template v-for="(s, i) in uiSteps" :key="s.label">
        <div class="step" :class="s.status">
          <div class="s-circle">{{ s.status === "done" ? "✓" : s.status === "failed" ? "✕" : i + 1 }}</div>
          <div class="s-label">{{ s.label }}</div>
          <div v-if="s.detail" class="s-state">{{ s.detail }}</div>
        </div>
        <div
          v-if="i < uiSteps.length - 1"
          class="step-line"
          :class="{ done: s.status === 'done', running: s.status === 'running' }"
        ></div>
      </template>
      <div v-if="progress" class="upload-rail" aria-hidden="true">
        <div class="upload-rail-fill" :class="{ done: pct >= 100 }" :style="{ width: pct + '%' }"></div>
      </div>
    </div>

    <div v-if="result" class="result-banner" style="margin-bottom: 12px" :class="result.ok ? 'ok' : result.cancelled ? 'cancel' : 'fail'">
      <b>{{ result.ok ? "✓" : result.cancelled ? "○" : "✕" }}</b>
      <span>{{ result.message }}</span>
      <button
        v-if="result.ok && mode === 'package' && result.output_path"
        class="btn ghost sm"
        style="margin-left: auto"
        @click="openOutputLocation(result.output_path)"
      >
        <FolderOpen :size="14" :stroke-width="2" />
        打开所在目录
      </button>
      <button v-else-if="canRollbackAfterFailure" class="btn danger-ghost sm" style="margin-left: auto" @click="rollbackLatest(result.backup_ref ?? null)">立即回滚</button>
      <span v-if="result.duration_ms" :style="{ marginLeft: (result.ok && mode === 'package' && result.output_path) || canRollbackAfterFailure ? '8px' : 'auto' }" class="mono">{{ fmtElapsed(result.duration_ms) }}</span>
    </div>

    <div class="terminal" style="flex: 1; min-height: 240px">
      <div class="term-head">
        <span class="dot" :class="running ? 'blue pulse' : logs.length ? 'green' : 'gray'"></span>
        <span class="mono" style="font-weight: 600; letter-spacing: 0.4px">
          {{ mode === "rollback" ? "ROLLBACK STREAM" : mode === "package" ? "PACKAGE STREAM" : "DEPLOY STREAM" }}
        </span>
        <span v-if="progress" class="mono" style="margin-left: 10px; font-size: 11px; color: var(--cyan)">
          {{ fmtBytes(progress.uploaded) }} / {{ fmtBytes(progress.total) }}
          <template v-if="pct < 100"> · {{ fmtBytes(progress.speed_bps) }}/s</template>
        </span>
        <span style="margin-left: auto; display: flex; gap: 12px; align-items: center">
          <span v-if="store.servers.length === 0 || !canDeployPackage" style="font-size: 11.5px; color: var(--yellow)">
            {{ store.servers.length === 0 ? (isPkg ? "请先添加服务器" : "未添加服务器（可仅打包）") : "请先选择有效成品包" }}
          </span>
          <span class="link" :style="{ opacity: logs.length ? 1 : 0.4 }" @click="exportLogs">导出</span>
          <span class="mono" style="color: var(--faint)">{{ logs.length }} 行</span>
        </span>
      </div>
      <div ref="termRef" class="term-body">
        <div v-if="logs.length === 0" class="ln lv-muted">就绪 · 等待部署指令</div>
        <div v-for="(l, i) in logs" :key="i" class="ln" :class="'lv-' + l.level">{{ l.line }}</div>
      </div>
    </div>

    <ProjectModal v-if="editing" :project="project" @close="editing = false" @saved="onProjectEdited" />
    <ProjectModal v-if="cloning" :project="null" :clone-from="project" @close="cloning = false" @saved="onProjectCloned" />
    <ProfileModal
      v-if="showProfile && serverId"
      :project="project"
      :server-id="serverId"
      :env-name="env"
      :profile="profile"
      @close="showProfile = false"
      @saved="onProfileSaved"
    />
    <ConfirmDeployModal
      v-if="showConfirm && currentServer && profile"
      :project="project"
      :server="currentServer"
      :profile="{ ...profile, remote_dir: remoteDir }"
      :skip-build="!isPkg && skipBuild"
      :package-label="confirmPackageLabel"
      :package-target-name="pkgInfo?.name"
      @cancel="showConfirm = false"
      @confirm="doStart"
    />
    <PackageExportModal
      v-if="showPackageModal"
      :project="project"
      @close="showPackageModal = false"
      @confirm="doStartPackage"
    />
    <ConfigShareModal
      v-if="showShare && project"
      mode="project"
      :project="project"
      :servers="store.servers"
      @close="showShare = false"
    />
    <ConfigImportModal
      v-if="showImport"
      mode="project"
      :servers="store.servers"
      @close="showImport = false"
      @imported-project="onProjectImported"
    />
    <RemoteLogDrawer
      v-if="showRemoteLog && currentServer"
      :server-id="currentServer.id"
      :server-name="currentServer.name"
      :server-type="currentServer.server_type"
      :title="`${project.name}（${env === 'default' ? '默认环境' : env}）`"
      :discover-req="{
        base_dir: remoteDir.trim() || profile?.remote_dir || null,
        restart_command: profile?.restart_command || null,
        configured_log_path: profile?.log_path || null,
      }"
      :initial-source="parseLogSpec(profile?.log_path)"
      :saved-default-spec="profile?.log_path ?? ''"
      :can-save-default="!!profile"
      :save-default="onSaveProjectLogDefault"
      @close="showRemoteLog = false"
    />
  </div>
</template>

<style scoped>
.target-bar {
  display: flex;
  align-items: center;
  gap: 12px;
  flex-wrap: wrap;
  padding: 8px 12px;
  border-radius: 9px;
  background: var(--panel);
  border: 1px solid var(--border);
}

.target-bar-item {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

.target-bar-icon {
  color: var(--cyan);
  flex-shrink: 0;
}

.target-bar-label {
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
}

.target-bar-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  flex: 1;
}

.target-bar-path {
  font-size: 12px;
  color: var(--text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.target-bar-warn {
  font-size: 12px;
  color: var(--yellow);
  white-space: nowrap;
}

.target-bar-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-left: auto;
  flex-shrink: 0;
}

.icon-only {
  padding: 0;
  width: 30px;
  justify-content: center;
}

.upload-rail {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  height: 3px;
  background: var(--elev);
}
.upload-rail-fill {
  height: 100%;
  background: linear-gradient(90deg, var(--blue-deep), var(--cyan));
  transition: width 0.16s linear;
}
.upload-rail-fill.done {
  background: var(--green);
}

.drop-overlay {
  position: absolute; inset: 12px; z-index: 40;
  background: rgba(11, 15, 20, 0.72); backdrop-filter: blur(2px);
  border: 2px dashed var(--blue); border-radius: 12px;
  display: flex; align-items: center; justify-content: center;
  pointer-events: none;
}
.drop-box {
  background: var(--panel); border: 1px solid var(--border-light);
  border-radius: 12px; padding: 24px 36px; text-align: center;
}
.drop-title { font-size: 16px; font-weight: 700; color: var(--blue); }
.drop-sub { font-size: 12.5px; color: var(--muted); margin-top: 6px; }
</style>

<style>
.deploy-more-menu {
  z-index: 200;
  min-width: 148px;
  padding: 4px;
  background: var(--panel);
  border: 1px solid var(--border-light);
  border-radius: 9px;
  box-shadow: 0 14px 40px rgba(0, 0, 0, 0.36);
  animation: deployMoreIn 0.14s cubic-bezier(0.22, 1, 0.36, 1);
}
@keyframes deployMoreIn {
  from {
    opacity: 0;
    transform: translateY(-4px) scale(0.98);
  }
  to {
    opacity: 1;
    transform: translateY(0) scale(1);
  }
}
.deploy-more-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 10px;
  border-radius: 6px;
  font-size: 12.5px;
  color: var(--muted);
  cursor: pointer;
  outline: none;
  user-select: none;
  transition: background 0.1s, color 0.1s;
}
.deploy-more-item[data-highlighted] {
  background: var(--hover);
  color: var(--text);
}
.deploy-more-item[data-disabled] {
  opacity: 0.4;
  cursor: not-allowed;
  pointer-events: none;
}
.deploy-more-item.danger {
  color: var(--red);
}
.deploy-more-item.danger[data-highlighted] {
  background: var(--red-dim);
  color: var(--red);
}
.deploy-more-sep {
  height: 1px;
  margin: 4px 6px;
  background: var(--border);
}
</style>
