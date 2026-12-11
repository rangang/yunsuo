<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { useAppStore } from "@/stores/app";
import { useDeployStore, type StepState } from "@/stores/deploy";
import { useDialogs } from "@/stores/dialogs";
import { api, exportTextFile, onFileDrop, pickDirectory, pickFile } from "@/ipc";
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
import RemoteLogDrawer from "@/components/RemoteLogDrawer.vue";

const store = useAppStore();
const deployStore = useDeployStore();
const dialogs = useDialogs();
const project = computed(() =>
  store.view.kind === "project" ? store.projects.find((p) => p.id === (store.view as { id: number }).id) : undefined
);
const isPkg = computed(() => (project.value ? isPackageProject(project.value) : false));
const deployMode = computed(() => (project.value ? effectiveDeployMode(project.value) : "extract"));

const editing = ref(false);
const cloning = ref(false);
const showProfile = ref(false);
const showConfirm = ref(false);
const showRemoteLog = ref(false);

/* ---------- 成品包 / 跳过构建状态（随组件按项目 ID 隔离挂载，绝不跨项目串联） ---------- */
const packageOverride = ref<string | null>(null);
const skipBuild = ref(false);
const pkgInfo = ref<PackageInspectResult | null>(null);
const pkgInspecting = ref(false);
const pkgInspectError = ref("");
const dragOver = ref(false);
const savingDefaultPkg = ref(false);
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
const canSetAsDefault = computed(
  () =>
    isPkg.value &&
    hasOverride.value &&
    packageOverride.value!.trim() !== (project.value?.artifact_path.trim() ?? "")
);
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

async function choosePackageFile() {
  const path = await pickFile();
  if (path) packageOverride.value = path;
}

async function choosePackageDir() {
  const path = await pickDirectory();
  if (path) packageOverride.value = path;
}

function clearOverride() {
  packageOverride.value = null;
}

async function setOverrideAsDefault() {
  if (!project.value || !packageOverride.value?.trim()) return;
  savingDefaultPkg.value = true;
  try {
    const p = project.value;
    await api.saveProject({
      id: p.id,
      name: p.name,
      type: p.type,
      source_type: p.source_type,
      deploy_mode: p.deploy_mode,
      local_path: p.local_path,
      build_command: p.build_command,
      artifact_path: packageOverride.value.trim(),
      pre_build_command: p.pre_build_command,
    });
    packageOverride.value = null;
    await store.refresh();
  } catch (e) {
    deployStore.pushLog(project.value.id, `更新默认包路径失败: ${String(e)}`, "error");
  } finally {
    savingDefaultPkg.value = false;
  }
}

/* ---------- 部署配置 ---------- */
const serverId = ref<number | null>(null);
const envs = ref<string[]>(["default"]);
const env = ref("default");
const remoteDir = ref("");
const profile = ref<DeployProfile | null>(null);
const currentServer = computed(() => store.servers.find((s) => s.id === serverId.value) ?? null);
let restoringTarget = false;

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

async function newEnv() {
  const name = (await dialogs.prompt("新环境名称（如：测试 / 预发 / 生产）", "", "新建环境"))?.trim();
  if (!name) return;
  if (envs.value.includes(name)) {
    env.value = name;
    return;
  }
  envs.value.push(name);
  env.value = name;
  profile.value = null;
  remoteDir.value = "";
  showProfile.value = true;
}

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
const elapsed = computed(() => deployState.value.elapsed);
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

const typeLabel = computed(() => {
  if (!project.value) return "";
  if (project.value.type === "java") return "Java";
  if (project.value.type === "frontend") return "前端";
  return "通用包";
});

const typeTagClass = computed(() => {
  if (!project.value) return "blue";
  if (project.value.type === "java") return "purple";
  if (project.value.type === "frontend") return "blue";
  return "yellow";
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
  deployStore.startRun(project.value.id, "deploy");
  try {
    await api.startDeploy(project.value.id, serverId.value, env.value, remoteDir.value.trim(), {
      skip_build: !isPkg.value && skipBuild.value,
      package_override: packageOverride.value?.trim() || null,
    });
  } catch (e) {
    deployStore.failLocal(project.value.id, e);
  }
}

async function rollbackLatest() {
  if (!project.value || !serverId.value) return;
  const ok = await dialogs.confirm("确定回滚到上一版本？\n将恢复最近一次备份并重启服务。", { title: "回滚确认", danger: true });
  if (!ok) return;
  deployStore.startRun(project.value.id, "rollback");
  try {
    await api.rollback(project.value.id, serverId.value, env.value, null);
  } catch (e) {
    deployStore.failLocal(project.value.id, e);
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

onMounted(async () => {
  await deployStore.ensureInit();
  await initTarget();
  if (disposed) return;
  if (logs.value.length > 0) {
    scrollTermToBottom();
  }
  const unlisten = await onFileDrop((ev) => {
    const blocked =
      running.value || editing.value || cloning.value || showProfile.value || showConfirm.value || showRemoteLog.value;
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
  <div class="main" style="position: relative" v-if="project">
    <div v-if="dragOver" class="drop-overlay">
      <div class="drop-box">
        <div class="drop-title">松开鼠标即可选为本次待部署成品包</div>
        <div class="drop-sub">支持文件夹、.zip、.tar.gz / .tgz、.jar、.war 或任意单文件</div>
      </div>
    </div>

    <div class="page-head">
      <div>
        <div style="display: flex; align-items: center; gap: 10px">
          <span class="page-title">{{ project.name }}</span>
          <span class="tag" :class="typeTagClass">{{ typeLabel }}</span>
          <span v-if="isPkg" class="tag green">成品包</span>
          <span v-if="profile?.is_prod" class="tag red">生产</span>
          <span v-if="result" class="tag" :class="result.ok ? 'green' : result.cancelled ? 'yellow' : 'red'">
            {{ result.ok ? (mode === "rollback" ? "回滚成功" : "部署成功") : result.cancelled ? "已取消" : (mode === "rollback" ? "回滚失败" : "部署失败") }}
          </span>
        </div>
        <div class="page-sub mono">
          {{ isPkg ? (project.artifact_path || "未固定默认包 · 发版前点击选择或直接拖拽包到窗口") : project.local_path }}
        </div>
      </div>
      <div class="head-right">
        <button class="btn ghost sm" :disabled="!serverId" @click="showRemoteLog = true">运行日志</button>
        <button class="btn ghost sm" :disabled="running || !serverId" @click="showProfile = true">部署配置</button>
        <button class="btn ghost sm" :disabled="running" @click="editing = true">编辑项目</button>
        <button class="btn ghost sm" :disabled="running" @click="cloning = true">克隆</button>
        <button class="btn danger-ghost sm" :disabled="running" @click="remove">删除</button>
      </div>
    </div>

    <div class="target-card">
      <div class="t-row">
        <span class="t-label">目标服务器</span>
        <select v-model="serverId" class="input" style="flex: 1" :disabled="running">
          <option v-for="s in store.servers" :key="s.id" :value="s.id">
            {{ s.name }}（{{ s.server_type === "bt" ? s.panel_url : `${s.username}@${s.host}:${s.port}` }}）
          </option>
        </select>
        <span class="t-label" style="margin-left: 14px">环境</span>
        <select v-model="env" class="input" style="width: 130px" :disabled="running">
          <option v-for="e in envs" :key="e" :value="e">{{ e === "default" ? "默认" : e }}</option>
        </select>
        <button class="btn ghost sm" :disabled="running" title="新建环境" @click="newEnv">＋</button>
      </div>
      <div class="t-row">
        <span class="t-label">远程目录</span>
        <input v-model="remoteDir" class="input mono" style="flex: 1" placeholder="/var/www/myapp" :disabled="running" />
      </div>

      <!-- 成品包直传项目：待部署成品包卡片条 -->
      <div v-if="isPkg" class="pkg-bar" :class="{ missing: !!pkgInspectError || (pkgInfo && !pkgInfo.exists), empty: !effectivePackagePath }">
        <div class="pkg-main">
          <template v-if="effectivePackagePath">
            <div class="pkg-head">
              <span class="pkg-name mono">{{ pkgInfo?.name ?? effectivePackagePath }}</span>
              <span v-if="pkgInfo" class="tag blue">{{ pkgInfo.format_label }}</span>
              <span v-if="hasOverride" class="tag yellow">本次临时包</span>
              <span v-else class="tag gray">默认包</span>
              <span v-if="pkgInfo?.exists" class="pkg-meta mono">
                {{ fmtSize(pkgInfo.size_bytes) }}<template v-if="pkgInfo.modified_at"> · {{ pkgInfo.modified_at }}</template>
              </span>
              <span v-else-if="pkgInspecting" class="pkg-meta">读取中…</span>
              <span v-else-if="pkgInspectError" class="pkg-err">探测失败：{{ pkgInspectError }}</span>
              <span v-else-if="pkgInfo && !pkgInfo.exists" class="pkg-err">文件或目录不存在，请重新选择</span>
            </div>
            <div class="pkg-path mono">{{ effectivePackagePath }}</div>
          </template>
          <template v-else>
            <div class="pkg-empty-tip">尚未选择待部署成品包 — 点击右侧按钮选择，或直接将文件 / 文件夹拖入窗口</div>
          </template>
        </div>
        <div class="pkg-actions">
          <button class="btn ghost sm" :disabled="running" @click="choosePackageFile">选文件…</button>
          <button class="btn ghost sm" :disabled="running" @click="choosePackageDir">选目录…</button>
          <button
            v-if="canSetAsDefault"
            class="btn ghost sm"
            :disabled="running || savingDefaultPkg"
            @click="setOverrideAsDefault"
          >
            {{ savingDefaultPkg ? "保存中…" : "设为默认" }}
          </button>
          <button v-if="hasOverride" class="btn ghost sm" :disabled="running" @click="clearOverride">
            {{ project.artifact_path ? "恢复默认" : "清除" }}
          </button>
        </div>
      </div>

      <!-- 源码项目：临时包覆写提示条（仅在用户临时选包或拖入包时展示） -->
      <div v-else-if="hasOverride" class="pkg-bar" :class="{ missing: !!pkgInspectError || (pkgInfo && !pkgInfo.exists) }">
        <div class="pkg-main">
          <div class="pkg-head">
            <span class="tag yellow">本次临时包（自动跳过构建）</span>
            <span class="pkg-name mono">{{ pkgInfo?.name ?? packageOverride }}</span>
            <span v-if="pkgInfo?.exists" class="pkg-meta mono">
              {{ pkgInfo.format_label }} · {{ fmtSize(pkgInfo.size_bytes) }}
            </span>
            <span v-else-if="pkgInspecting" class="pkg-meta">读取中…</span>
            <span v-else-if="pkgInspectError" class="pkg-err">探测失败：{{ pkgInspectError }}</span>
            <span v-else-if="pkgInfo && !pkgInfo.exists" class="pkg-err">路径不存在</span>
          </div>
          <div class="pkg-path mono">{{ packageOverride }}</div>
        </div>
        <div class="pkg-actions">
          <button class="btn ghost sm" :disabled="running" @click="choosePackageFile">换文件…</button>
          <button class="btn ghost sm" :disabled="running" @click="choosePackageDir">换目录…</button>
          <button class="btn ghost sm" :disabled="running" @click="clearOverride">恢复源码构建</button>
        </div>
      </div>

      <div class="t-row t-meta">
        <template v-if="isPkg">
          <span>部署方式 <b>{{ deployMode === "extract" ? "解压覆盖目录" : "单文件原子替换" }}</b></span>
          <span v-if="deployMode === 'extract'">目标子目录 <b class="mono">{{ profile?.site_dir || "current" }}</b></span>
          <span v-else>目标文件名 <b class="mono">{{ profile?.jar_name || pkgInfo?.name || "沿用原文件名" }}</b></span>
        </template>
        <template v-else>
          <span>构建命令 <b class="mono">{{ project.build_command }}</b></span>
          <span>产物 <b class="mono">{{ project.artifact_path }}</b></span>
          <label class="skip-check" :class="{ disabled: running || hasOverride }">
            <input v-model="skipBuild" type="checkbox" :disabled="running || hasOverride" />
            跳过构建（直接部署已有产物）
          </label>
          <button v-if="!hasOverride" class="link-btn" :disabled="running" @click="choosePackageFile">临时选包…</button>
        </template>
        <span v-if="running || elapsed" style="margin-left: auto">已用时 <b class="mono">{{ fmtElapsed(elapsed) }}</b></span>
      </div>
    </div>

    <div class="steps">
      <template v-for="(s, i) in uiSteps" :key="s.label">
        <div class="step" :class="s.status">
          <div class="s-circle">{{ s.status === "done" ? "✓" : s.status === "failed" ? "✕" : i + 1 }}</div>
          <div class="s-label">{{ s.label }}</div>
          <div class="s-state">{{ s.detail ?? (s.status === "running" ? "进行中" : s.status === "pending" ? "等待" : "") }}</div>
        </div>
        <div v-if="i < uiSteps.length - 1" class="step-line" :class="{ done: s.status === 'done' }"></div>
      </template>
    </div>

    <div v-if="result" class="result-banner" :class="result.ok ? 'ok' : result.cancelled ? 'cancel' : 'fail'">
      <b>{{ result.ok ? "✓" : result.cancelled ? "○" : "✕" }}</b>
      <span>{{ result.message }}</span>
      <button v-if="!result.ok && !result.cancelled && mode === 'deploy'" class="btn danger-ghost sm" style="margin-left: auto" @click="rollbackLatest">立即回滚</button>
      <span v-else-if="result.duration_ms" style="margin-left: auto" class="mono">{{ fmtElapsed(result.duration_ms) }}</span>
    </div>

    <div class="terminal" style="flex: 1; min-height: 220px">
      <div class="term-head">
        <span class="t-dot" style="background: #f85149"></span>
        <span class="t-dot" style="background: #d29922"></span>
        <span class="t-dot" style="background: #3fb950"></span>
        <span style="margin-left: 6px">实时日志{{ mode === "rollback" && running ? " — 回滚" : "" }}</span>
        <span style="margin-left: auto; display: flex; gap: 12px; align-items: center">
          <span class="link" :style="{ opacity: logs.length ? 1 : 0.4 }" @click="exportLogs">导出</span>
          <span style="color: var(--faint)">{{ logs.length }} 行</span>
        </span>
      </div>
      <div ref="termRef" class="term-body">
        <div v-if="logs.length === 0" class="ln lv-muted">
          {{
            isPkg
              ? "选择成品包与目标服务器后，点击「一键部署」，上传与部署日志将在此实时显示。"
              : "选择目标服务器与远程目录后，点击「一键部署」，构建、上传与部署日志将在此实时显示。"
          }}
        </div>
        <div v-for="(l, i) in logs" :key="i" class="ln" :class="'lv-' + l.level">{{ l.line }}</div>
      </div>
    </div>

    <div v-if="progress" class="card" style="margin-top: 14px; padding: 13px 18px">
      <div class="progress-row">
        <span style="font-size: 12.5px; color: var(--muted); width: 130px">
          {{ pct >= 100 ? "上传完成" : "产物上传中" }}
        </span>
        <div class="progress-track">
          <div class="progress-fill" :class="{ green: pct >= 100 }" :style="{ width: pct + '%' }"></div>
        </div>
        <span class="mono" style="font-size: 12.5px; width: 210px; text-align: right" :style="{ color: pct >= 100 ? 'var(--green)' : 'var(--blue)' }">
          {{ fmtBytes(progress.uploaded) }} / {{ fmtBytes(progress.total) }}<template v-if="pct < 100"> · {{ fmtBytes(progress.speed_bps) }}/s</template>
        </span>
      </div>
    </div>

    <div style="display: flex; align-items: center; gap: 12px; margin-top: 16px">
      <button
        class="btn primary lg"
        :disabled="running || !serverId || !remoteDir.trim() || !canDeployPackage"
        @click="start"
      >
        {{ running && mode === "deploy" ? "部署中…" : result ? "再次部署" : "一键部署" }}
      </button>
      <button v-if="running" class="btn danger-ghost lg" @click="cancel">取消</button>
      <button class="btn ghost lg" :disabled="running || !serverId || !remoteDir.trim()" @click="rollbackLatest">
        {{ running && mode === "rollback" ? "回滚中…" : "回滚上一版本" }}
      </button>
      <span style="margin-left: auto; font-size: 12.5px; color: var(--faint)">
        {{
          store.servers.length === 0
            ? "请先在「服务器」页添加服务器"
            : !canDeployPackage
              ? "请先选择有效的成品包文件或文件夹"
              : "备份 → 原子替换 → 重启 → 健康检查，失败可一键回滚"
        }}
      </span>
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
.target-card {
  background: var(--panel); border: 1px solid var(--border); border-radius: 10px;
  padding: 14px 16px; margin-bottom: 16px; display: flex; flex-direction: column; gap: 10px;
}
.t-row { display: flex; align-items: center; gap: 10px; }
.t-label { font-size: 12.5px; color: var(--muted); font-weight: 600; width: 70px; flex: none; }
.t-meta { font-size: 12px; color: var(--faint); gap: 18px; padding-top: 6px; border-top: 1px dashed var(--border); flex-wrap: wrap; }
.t-meta b { color: var(--muted); font-weight: 600; }

.pkg-bar {
  display: flex; align-items: center; gap: 12px;
  padding: 10px 12px; border-radius: 8px;
  background: var(--elev); border: 1px dashed var(--border-light);
}
.pkg-bar.empty { border-color: rgba(88, 166, 255, 0.45); }
.pkg-bar.missing { border-color: rgba(248, 81, 73, 0.55); background: var(--red-dim); }
.pkg-main { flex: 1; min-width: 0; }
.pkg-head { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.pkg-name { font-size: 13px; font-weight: 600; color: var(--text); }
.pkg-meta { font-size: 11.5px; color: var(--muted); }
.pkg-err { font-size: 12px; color: var(--red); font-weight: 600; }
.pkg-path { font-size: 11.5px; color: var(--faint); margin-top: 3px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.pkg-empty-tip { font-size: 12.5px; color: var(--muted); }
.pkg-actions { display: flex; align-items: center; gap: 6px; flex: none; }

.skip-check {
  display: inline-flex; align-items: center; gap: 6px;
  color: var(--muted); cursor: pointer; user-select: none;
}
.skip-check input { width: 14px; height: 14px; accent-color: var(--blue); cursor: pointer; }
.skip-check.disabled { opacity: 0.5; cursor: not-allowed; }
.link-btn {
  background: none; border: none; padding: 0; color: var(--blue);
  font-size: 12px; cursor: pointer; font-family: inherit;
}
.link-btn:hover:not(:disabled) { text-decoration: underline; }
.link-btn:disabled { opacity: 0.45; cursor: not-allowed; }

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
