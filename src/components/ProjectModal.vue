<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from "vue";
import { api, onFileDrop, pickDirectory, pickFile } from "@/ipc";
import { isMac } from "@/platform";
import { useAppStore } from "@/stores/app";
import {
  effectiveDeployMode,
  type DetectResult,
  type Project,
  type ProjectDeployMode,
  type ProjectInput,
  type ProjectSourceType,
  type ProjectType,
  type SuggestedProfileResult,
} from "@/ipc/types";
import UiDialog from "@/components/ui/UiDialog.vue";
import UiCheckbox from "@/components/ui/UiCheckbox.vue";
import UiSelect, { type SelectOption } from "@/components/ui/UiSelect.vue";
import UiSwitch from "@/components/ui/UiSwitch.vue";

const props = defineProps<{
  project: Project | null;
  /** 若传入则进入「克隆项目」模式，预填源项目配置并创建新项目 */
  cloneFrom?: Project | null;
}>();
const emit = defineEmits<{ (e: "close"): void; (e: "saved", created?: Project): void }>();

const isClone = computed(() => !!props.cloneFrom);
const isEdit = computed(() => !!props.project && !props.cloneFrom);
const showServerSection = computed(() => !isClone.value);
const source = props.cloneFrom ?? props.project;
const appStore = useAppStore();

const initialSourceType: ProjectSourceType =
  source?.source_type === "package" ? "package" : "source";
const initialType: ProjectType = source?.type ?? "frontend";
const initialDeployMode: "extract" | "file" = source
  ? effectiveDeployMode(source)
  : initialType === "frontend"
    ? "extract"
    : "file";

const form = reactive({
  name: props.cloneFrom ? `${props.cloneFrom.name}-copy` : (source?.name ?? ""),
  source_type: initialSourceType as ProjectSourceType,
  type: initialType as ProjectType,
  deploy_mode: initialDeployMode as "extract" | "file",
  local_path: source?.local_path ?? "",
  build_command: source?.build_command ?? "npm run build",
  artifact_path: source?.artifact_path ?? (initialSourceType === "package" ? "" : "dist"),
  pre_build_command: source?.pre_build_command ?? "",
});

const copyProfiles = ref(true);
const saving = ref(false);
const error = ref("");
const detected = ref("");

// 智能探测状态
const detecting = ref(false);
const detectResult = ref<DetectResult | null>(null);
const selectedOptionIdx = ref<number>(0);
const autoInstallDeps = ref(false);
/** 编辑或克隆模式默认展开技术参数；新建模式识别成功后自动折叠，降低非技术用户门槛 */
const showAdvanced = ref(!!source);
const nameManuallyEdited = ref(!!source?.name);
const draggingOver = ref(false);

let detectSeq = 0;
let pathDebounceTimer: ReturnType<typeof setTimeout> | null = null;
let lastDetectedPath = source?.local_path?.trim() ?? "";
let unlistenDrop: (() => void) | null = null;

// 新建 / 编辑项目时的「目标部署服务器 + 自动部署配置」状态
const savedTarget = props.project ? appStore.getProjectTarget(props.project.id) : null;
const initialServerId: number | null = (() => {
  if (isClone.value) return null;
  if (savedTarget && appStore.servers.some((s) => s.id === savedTarget.serverId)) {
    return savedTarget.serverId;
  }
  return appStore.servers.length > 0 ? appStore.servers[0].id : null;
})();
const targetEnv = ref<string>(savedTarget?.env || "default");
const selectedServerId = ref<number | null>(initialServerId);
const probingServer = ref(false);
const suggestedProfile = ref<SuggestedProfileResult | null>(null);
const selectedCandidateIdx = ref<number>(0);
const loadedExistingProfile = ref(false);
const showDeployAdvanced = ref(false);
const deployForm = reactive({
  remote_dir: "",
  site_dir: "current",
  jar_name: "",
  restart_command: "",
  health_check_url: "",
  backup_keep: 3,
  is_prod: false,
  strip_root: true,
  log_path: "",
});
let profileProbeSeq = 0;
let profileDebounceTimer: ReturnType<typeof setTimeout> | null = null;

const serverSelectOptions = computed<SelectOption[]>(() => [
  ...appStore.servers.map((s) => ({
    label: s.name,
    value: s.id,
    sub: s.server_type === "bt" ? "宝塔面板" : s.host,
  })),
  { label: "暂不绑定（稍后在项目页配置）", value: null },
]);

const candidateSelectOptions = computed<SelectOption[]>(() =>
  (suggestedProfile.value?.candidates ?? []).map((c, idx) => ({
    label: c.label,
    value: idx,
    sub: c.detail,
  }))
);

function applyRemoteCandidate(idx: number) {
  const c = suggestedProfile.value?.candidates[idx];
  if (!c) return;
  selectedCandidateIdx.value = idx;
  deployForm.remote_dir = c.remote_dir;
  deployForm.site_dir = c.site_dir || "current";
  deployForm.jar_name = c.jar_name;
  deployForm.restart_command = c.restart_command;
  deployForm.log_path = c.log_path;
}

function onRemoteCandidateSelect(val: string | number | null) {
  if (typeof val === "number") {
    applyRemoteCandidate(val);
  }
}

const currentDeployMode = computed<"extract" | "file">(() =>
  form.source_type === "package"
    ? form.deploy_mode
    : form.type === "frontend"
      ? "extract"
      : "file"
);

async function runServerSuggest(force = false) {
  if (!showServerSection.value || selectedServerId.value === null) {
    suggestedProfile.value = null;
    return;
  }
  const projectName = form.name.trim();
  if (!projectName && !force) {
    return;
  }
  const seq = ++profileProbeSeq;
  probingServer.value = true;
  loadedExistingProfile.value = false;
  try {
    const res = await api.suggestDeployProfile({
      server_id: selectedServerId.value,
      project_name: projectName || "app",
      type: form.type,
      deploy_mode: currentDeployMode.value,
      source_type: form.source_type,
    });
    if (seq !== profileProbeSeq) return;
    suggestedProfile.value = res;
    const matchedIdx = res.candidates.findIndex(
      (c) => c.remote_dir === res.remote_dir && c.jar_name === res.jar_name
    );
    selectedCandidateIdx.value = matchedIdx >= 0 ? matchedIdx : 0;
    deployForm.remote_dir = res.remote_dir;
    deployForm.site_dir = res.site_dir || "current";
    deployForm.jar_name = res.jar_name;
    deployForm.restart_command = res.restart_command;
    deployForm.health_check_url = res.health_check_url;
    deployForm.backup_keep = res.backup_keep;
    deployForm.strip_root = res.strip_root;
    deployForm.log_path = res.log_path;
  } catch {
    if (seq !== profileProbeSeq) return;
    /* 探测失败不阻塞创建项目 */
  } finally {
    if (seq === profileProbeSeq) {
      probingServer.value = false;
    }
  }
}

/** 编辑模式下优先加载目标服务器已保存的部署配置，若未配置则自动探测推荐 */
async function loadOrSuggestForServer(srvId: number) {
  if (!isEdit.value || !props.project) {
    await runServerSuggest(true);
    return;
  }
  const seq = ++profileProbeSeq;
  probingServer.value = true;
  try {
    const existing = await api.getProfile(props.project.id, srvId, targetEnv.value);
    if (seq !== profileProbeSeq) return;
    if (existing) {
      loadedExistingProfile.value = true;
      suggestedProfile.value = null;
      deployForm.remote_dir = existing.remote_dir;
      deployForm.site_dir = existing.site_dir || "current";
      deployForm.jar_name = existing.jar_name;
      deployForm.restart_command = existing.restart_command;
      deployForm.health_check_url = existing.health_check_url;
      deployForm.backup_keep = existing.backup_keep;
      deployForm.is_prod = existing.is_prod;
      deployForm.strip_root = existing.strip_root;
      deployForm.log_path = existing.log_path;
      return;
    }
  } catch {
    /* 忽略读取异常，回退智能探测 */
  } finally {
    if (seq === profileProbeSeq) {
      probingServer.value = false;
    }
  }
  await runServerSuggest(true);
}

function scheduleServerSuggest() {
  if (profileDebounceTimer) clearTimeout(profileDebounceTimer);
  // 编辑模式下已加载服务器原有配置时，不随项目名微调自动覆盖原部署目录
  if (isEdit.value && loadedExistingProfile.value) return;
  if (!showServerSection.value || selectedServerId.value === null) {
    suggestedProfile.value = null;
    return;
  }
  if (!form.name.trim()) return;
  profileDebounceTimer = setTimeout(() => {
    void runServerSuggest();
  }, 350);
}

function onTargetServerChange(val: string | number | null) {
  selectedServerId.value = typeof val === "number" ? val : null;
  if (selectedServerId.value === null) {
    suggestedProfile.value = null;
    loadedExistingProfile.value = false;
    showDeployAdvanced.value = false;
    return;
  }
  void loadOrSuggestForServer(selectedServerId.value);
}

watch(
  () => [form.name, form.type, form.source_type, form.deploy_mode] as const,
  () => {
    scheduleServerSuggest();
  }
);

const buildSelectOptions = computed<SelectOption[]>(() => {
  const opts = detectResult.value?.build_options ?? [];
  return opts.map((o, idx) => ({
    label: o.label,
    value: idx,
    sub: o.build_command,
  }));
});

const hasSmartDetection = computed(
  () =>
    !!detectResult.value &&
    (!!detectResult.value.type ||
      detectResult.value.suggested_source_type === "package" ||
      detectResult.value.warnings.length > 0)
);

const isSourceAutoConfigured = computed(
  () =>
    !!detectResult.value &&
    !!detectResult.value.type &&
    detectResult.value.suggested_source_type === "source"
);

function fmtSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1048576) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1048576).toFixed(1)} MB`;
}

function switchSourceType(next: ProjectSourceType) {
  if (form.source_type === next) return;
  form.source_type = next;
  detected.value = "";
  error.value = "";
  if (next === "source") {
    if (form.type === "package") form.type = "frontend";
    if (!form.build_command.trim()) {
      form.build_command = form.type === "java" ? "mvn -DskipTests package" : "npm run build";
    }
    if (!form.artifact_path.trim() || /[\\/]/.test(form.artifact_path)) {
      form.artifact_path = form.type === "java" ? "target/*.jar" : "dist";
    }
    form.deploy_mode = form.type === "frontend" ? "extract" : "file";
  } else {
    // 切换为成品包模式时，清空源码相对产物路径占位，保留用户已填绝对路径
    if (form.artifact_path === "dist" || form.artifact_path === "target/*.jar") {
      form.artifact_path = "";
    }
  }
}

/** 将探测出的第 idx 个构建方案应用到表单 */
function applyBuildOption(idx: number) {
  const opts = detectResult.value?.build_options ?? [];
  const opt = opts[idx];
  if (!opt) return;
  selectedOptionIdx.value = idx;
  form.build_command = opt.build_command;
  form.artifact_path = opt.artifact_path;
  if (!nameManuallyEdited.value && opt.suggested_name) {
    form.name = opt.suggested_name;
  }
}

function onBuildOptionSelect(val: string | number | null) {
  if (typeof val === "number") {
    applyBuildOption(val);
  }
}

/** 对指定源码目录执行深度探测并自动适配当前系统环境 */
async function runDetect(dir: string, force = false) {
  const trimmed = dir.trim();
  if (!trimmed) {
    detectResult.value = null;
    detected.value = "";
    lastDetectedPath = "";
    return;
  }
  if (!force && trimmed === lastDetectedPath && detectResult.value) {
    return;
  }
  const seq = ++detectSeq;
  detecting.value = true;
  detected.value = "";
  try {
    const d = await api.detectProject(trimmed);
    if (seq !== detectSeq) return;
    lastDetectedPath = trimmed;
    detectResult.value = d;
    selectedOptionIdx.value = 0;

    if (d.suggested_source_type === "source" && d.type) {
      form.type = d.type;
      form.deploy_mode = d.type === "frontend" ? "extract" : "file";
      if (d.build_options.length > 0) {
        form.build_command = d.build_options[0].build_command;
        form.artifact_path = d.build_options[0].artifact_path;
      } else {
        form.build_command = d.build_command ?? form.build_command;
        form.artifact_path = d.artifact_path ?? form.artifact_path;
      }
      if (!nameManuallyEdited.value && d.name) {
        form.name = d.name;
      }
      // 缺少 node_modules 时提供一键安装依赖开关，避免强行覆盖已有自定义钩子
      if (d.needs_install && d.pre_build_command) {
        if (!form.pre_build_command.trim()) {
          autoInstallDeps.value = true;
          form.pre_build_command = d.pre_build_command;
        } else {
          autoInstallDeps.value = form.pre_build_command.trim() === d.pre_build_command;
        }
      } else {
        autoInstallDeps.value = false;
      }
      detected.value = d.summary ?? `已识别为${d.type === "java" ? " Java 项目" : "前端项目"}`;
      // 新建模式下识别成功自动折叠技术参数，减少视觉干扰
      if (!isEdit.value && !isClone.value) {
        showAdvanced.value = false;
      }
    } else {
      if (!nameManuallyEdited.value && d.name) {
        form.name = d.name;
      }
      if (d.summary) {
        detected.value = d.summary;
      }
      showAdvanced.value = true;
    }
  } catch {
    if (seq !== detectSeq) return;
    /* 识别失败不阻塞手动填写 */
    showAdvanced.value = true;
  } finally {
    if (seq === detectSeq) {
      detecting.value = false;
    }
  }
}

watch(autoInstallDeps, (checked) => {
  const suggested = detectResult.value?.pre_build_command;
  if (!suggested) return;
  if (checked) {
    if (!form.pre_build_command.trim()) {
      form.pre_build_command = suggested;
    }
  } else if (form.pre_build_command.trim() === suggested) {
    form.pre_build_command = "";
  }
});

/** 手动粘贴或编辑路径后防抖自动识别 */
function onLocalPathInput() {
  if (pathDebounceTimer) clearTimeout(pathDebounceTimer);
  const val = form.local_path.trim();
  if (!val) {
    detectResult.value = null;
    detected.value = "";
    return;
  }
  pathDebounceTimer = setTimeout(() => {
    void runDetect(val);
  }, 500);
}

function onLocalPathBlur() {
  if (pathDebounceTimer) {
    clearTimeout(pathDebounceTimer);
    pathDebounceTimer = null;
  }
  if (form.local_path.trim()) {
    void runDetect(form.local_path);
  }
}

async function browseSourceDir() {
  const dir = await pickDirectory();
  if (!dir) return;
  form.local_path = dir;
  await runDetect(dir, true);
}

/** 纯静态网页目录一键切换为成品包直传 */
async function switchToStaticPackage() {
  const targetDir = form.local_path.trim();
  switchSourceType("package");
  if (targetDir) {
    await inspectAndFillPackage(targetDir);
  }
}

async function inspectAndFillPackage(path: string) {
  form.artifact_path = path;
  detected.value = "";
  try {
    const info = await api.inspectPackage(path);
    form.type = info.suggested_type;
    form.deploy_mode = info.suggested_deploy_mode;
    if (!nameManuallyEdited.value && info.suggested_project_name) {
      form.name = info.suggested_project_name;
    }
    const modeText = info.suggested_deploy_mode === "extract" ? "解压覆盖目录" : "单文件替换";
    detected.value = `已识别：${info.format_label}（${fmtSize(info.size_bytes)}），已推荐「${modeText}」`;
  } catch {
    /* 探测失败不阻塞手动填写 */
  }
}

async function browsePackageFile() {
  const file = await pickFile();
  if (!file) return;
  await inspectAndFillPackage(file);
}

async function browsePackageDir() {
  const dir = await pickDirectory();
  if (!dir) return;
  await inspectAndFillPackage(dir);
}

function onSourceKindChange(kind: "frontend" | "java") {
  form.type = kind;
  if (kind === "java") {
    form.deploy_mode = "file";
    form.build_command = "mvn -DskipTests package";
    form.artifact_path = "target/*.jar";
  } else {
    form.deploy_mode = "extract";
    form.build_command = "npm run build";
    form.artifact_path = "dist";
  }
}

function onPackageKindChange(kind: ProjectType) {
  form.type = kind;
  if (kind === "frontend") {
    form.deploy_mode = "extract";
  } else if (kind === "java") {
    form.deploy_mode = "file";
  }
}

let modalDisposed = false;

onMounted(async () => {
  if (isEdit.value && selectedServerId.value !== null) {
    void loadOrSuggestForServer(selectedServerId.value);
  }
  const unlisten = await onFileDrop((ev) => {
    if (ev.kind === "over") {
      draggingOver.value = true;
    } else if (ev.kind === "leave") {
      draggingOver.value = false;
    } else if (ev.kind === "drop") {
      draggingOver.value = false;
      const dropped = ev.paths[0];
      if (!dropped) return;
      if (form.source_type === "source") {
        form.local_path = dropped;
        void runDetect(dropped, true);
      } else {
        void inspectAndFillPackage(dropped);
      }
    }
  });
  // 防止弹窗在 await 期间已关闭导致原生拖拽监听永久泄漏
  if (modalDisposed) {
    unlisten();
  } else {
    unlistenDrop = unlisten;
  }
});

onBeforeUnmount(() => {
  modalDisposed = true;
  if (pathDebounceTimer) clearTimeout(pathDebounceTimer);
  if (profileDebounceTimer) clearTimeout(profileDebounceTimer);
  if (unlistenDrop) unlistenDrop();
});

async function save() {
  error.value = "";
  if (form.source_type === "source") {
    if (
      !form.name.trim() ||
      !form.local_path.trim() ||
      !form.build_command.trim() ||
      !form.artifact_path.trim()
    ) {
      error.value = "请填写名称、项目路径、构建命令和产物路径";
      showAdvanced.value = true;
      return;
    }
  } else {
    if (!form.name.trim()) {
      error.value = "请填写项目名称";
      return;
    }
  }

  saving.value = true;
  const deployMode: ProjectDeployMode =
    form.source_type === "package"
      ? form.deploy_mode
      : form.type === "frontend"
        ? "extract"
        : "file";
  const input: ProjectInput = {
    id: isClone.value ? undefined : props.project?.id,
    name: form.name.trim(),
    type: form.type,
    source_type: form.source_type,
    deploy_mode: deployMode,
    local_path: form.source_type === "package" ? "" : form.local_path.trim(),
    build_command: form.source_type === "package" ? "" : form.build_command.trim(),
    artifact_path: form.artifact_path.trim(),
    pre_build_command:
      form.source_type === "package" ? null : form.pre_build_command.trim() || null,
  };
  try {
    // 若选择了部署服务器但尚未生成远程目录，保存前自动补跑一次推荐配置
    if (showServerSection.value && selectedServerId.value !== null && !deployForm.remote_dir.trim()) {
      await runServerSuggest(true);
    }
    if (
      showServerSection.value &&
      selectedServerId.value !== null &&
      deployForm.remote_dir.trim() &&
      !deployForm.remote_dir.trim().startsWith("/")
    ) {
      error.value = "远程目录必须是绝对路径（以 / 开头）";
      showDeployAdvanced.value = true;
      saving.value = false;
      return;
    }

    const saved = props.cloneFrom
      ? await api.cloneProject(props.cloneFrom.id, input, copyProfiles.value)
      : await api.saveProject(input);

    if (showServerSection.value && selectedServerId.value !== null && deployForm.remote_dir.trim()) {
      await api.saveProfile({
        project_id: saved.id,
        server_id: selectedServerId.value,
        env_name: targetEnv.value || "default",
        remote_dir: deployForm.remote_dir.trim(),
        site_dir: deployForm.site_dir.trim() || "current",
        jar_name: deployForm.jar_name.trim(),
        restart_command: deployForm.restart_command.trim(),
        health_check_url: deployForm.health_check_url.trim(),
        backup_keep: Number(deployForm.backup_keep) || 3,
        is_prod: deployForm.is_prod,
        strip_root: deployForm.strip_root,
        log_path: deployForm.log_path.trim(),
      });
      appStore.setProjectTarget(saved.id, selectedServerId.value, targetEnv.value || "default");
    }

    emit("saved", saved);
    emit("close");
  } catch (e) {
    error.value = String(e);
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <UiDialog :title="isClone ? '克隆项目' : project ? '编辑项目' : '添加项目'" width="640px" @close="emit('close')">
    <div class="form-grid" :class="{ 'drop-active': draggingOver }">
      <div class="field full">
        <label>项目来源</label>
        <div class="seg">
          <button
            class="btn sm"
            :class="form.source_type === 'source' ? 'primary' : 'ghost'"
            @click="switchSourceType('source')"
          >
            源码构建
          </button>
          <button
            class="btn sm"
            :class="form.source_type === 'package' ? 'primary' : 'ghost'"
            @click="switchSourceType('package')"
          >
            成品包直传
          </button>
        </div>
        <div class="hint">
          {{
            form.source_type === "package"
              ? "无需源码目录和构建命令，直接选择或拖入 .jar / .war / .zip / .tar.gz / 目录 / 任意单文件部署"
              : "选择或拖入本地项目文件夹，自动识别技术栈并按本机环境填写构建命令与产物路径"
          }}
        </div>
      </div>

      <template v-if="form.source_type === 'source'">
        <div class="field full">
          <label>项目路径 <span class="req">*</span></label>
          <div class="input-wrap">
            <input
              v-model="form.local_path"
              class="input mono"
              :placeholder="isMac ? '选择、粘贴或直接拖入项目文件夹，如 /Users/you/projects/my-app' : '选择、粘贴或直接拖入项目文件夹，如 D:\\projects\\my-app'"
              @input="onLocalPathInput"
              @blur="onLocalPathBlur"
            />
            <button class="btn ghost sm" @click="browseSourceDir">选择目录</button>
            <button
              v-if="form.local_path.trim()"
              class="btn ghost sm"
              :disabled="detecting"
              title="重新扫描项目配置与本机环境"
              @click="runDetect(form.local_path, true)"
            >
              {{ detecting ? "识别中" : "重新识别" }}
            </button>
          </div>
          <div v-if="detecting" class="hint" style="color: var(--cyan)">
            正在扫描项目配置并检测当前系统环境…
          </div>
        </div>

        <!-- 智能识别与本机环境体检卡片 -->
        <div v-if="hasSmartDetection && detectResult" class="field full">
          <div class="detect-card">
            <div class="detect-head">
              <div class="detect-badges">
                <span v-if="detectResult.framework" class="detect-pill primary">
                  {{ detectResult.framework }}
                </span>
                <span class="detect-pill neutral">{{ detectResult.os_name }} 环境已适配</span>
              </div>
              <button
                v-if="detectResult.suggested_source_type === 'package'"
                class="btn primary sm"
                @click="switchToStaticPackage"
              >
                切换为成品包直传（免构建）
              </button>
            </div>

            <div v-if="detectResult.summary" class="detect-summary">
              {{ detectResult.summary }}
            </div>

            <!-- 本机工具链体检状态 -->
            <div v-if="detectResult.env_checks.length > 0" class="env-list">
              <div
                v-for="item in detectResult.env_checks"
                :key="item.name"
                class="env-chip"
                :class="item.status"
                :title="item.message"
              >
                <span class="env-dot" />
                <span class="env-name">{{ item.name }}</span>
                <span class="env-msg">{{ item.message }}</span>
              </div>
            </div>

            <!-- 缺少 node_modules 时的一键安装依赖开关 -->
            <div
              v-if="detectResult.needs_install && detectResult.pre_build_command"
              class="detect-install-row"
            >
              <UiCheckbox
                v-model="autoInstallDeps"
                :label="`首次构建前自动安装依赖（自动填入：${detectResult.pre_build_command}）`"
              />
            </div>

            <!-- 告警或子目录引导提示 -->
            <div v-if="detectResult.warnings.length > 0" class="detect-warnings">
              <div v-for="(w, i) in detectResult.warnings" :key="i" class="detect-warn-item">
                {{ w }}
              </div>
            </div>
          </div>
        </div>

        <div class="field" :class="{ full: !(detectResult && detectResult.build_options.length > 1) }">
          <label>项目名称 <span class="req">*</span></label>
          <input
            v-model="form.name"
            class="input"
            placeholder="如：my-vue-app"
            @input="nameManuallyEdited = true"
          />
        </div>

        <!-- 多个前端 build 脚本或 Maven 多模块：提供一键下拉选择，免去手敲命令 -->
        <div v-if="detectResult && detectResult.build_options.length > 1" class="field">
          <label>{{ form.type === "java" ? "选择要部署的子模块" : "选择构建方案" }}</label>
          <UiSelect
            :model-value="selectedOptionIdx"
            :options="buildSelectOptions"
            placeholder="选择构建方案…"
            @change="onBuildOptionSelect"
          />
        </div>

        <!-- 自动识别成功时的折叠摘要条（面向不懂技术的用户直接保存；需要微调时一键展开） -->
        <div v-if="isSourceAutoConfigured" class="field full">
          <div class="adv-card">
            <div class="adv-card-head" @click="showAdvanced = !showAdvanced">
              <span class="adv-title">高级构建参数（已自动填充）</span>
              <button type="button" class="btn ghost sm" @click.stop="showAdvanced = !showAdvanced">
                {{ showAdvanced ? "收起" : "展开修改" }}
              </button>
            </div>
            <div v-if="!showAdvanced" class="adv-preview-rows">
              <div class="adv-row">
                <span class="adv-key">构建命令</span>
                <span class="adv-val mono">{{ form.build_command }}</span>
              </div>
              <div class="adv-row">
                <span class="adv-key">产物路径</span>
                <span class="adv-val mono">{{ form.artifact_path }}</span>
              </div>
            </div>
          </div>
        </div>

        <template v-if="showAdvanced || !isSourceAutoConfigured">
          <div class="field full">
            <label>项目类型</label>
            <div class="seg">
              <button
                class="btn sm"
                :class="form.type === 'frontend' ? 'primary' : 'ghost'"
                @click="onSourceKindChange('frontend')"
              >
                前端
              </button>
              <button
                class="btn sm"
                :class="form.type === 'java' ? 'primary' : 'ghost'"
                @click="onSourceKindChange('java')"
              >
                Java
              </button>
            </div>
          </div>
          <div class="field">
            <label>构建命令 <span class="req">*</span></label>
            <input v-model="form.build_command" class="input mono" placeholder="npm run build" />
          </div>
          <div class="field">
            <label>产物路径 <span class="req">*</span></label>
            <input v-model="form.artifact_path" class="input mono" placeholder="dist 或 target/*.jar" />
          </div>
          <div class="field full">
            <label>构建前钩子（可选）</label>
            <input v-model="form.pre_build_command" class="input mono" placeholder="如：git pull 或 npm install" />
          </div>
        </template>
      </template>

      <template v-else>
        <div class="field full">
          <label>默认成品包路径（可选）</label>
          <div class="input-wrap">
            <input
              v-model="form.artifact_path"
              class="input mono"
              placeholder="可留空，发版时再选择或拖入文件/文件夹"
            />
            <button class="btn ghost sm" @click="browsePackageFile">选择文件</button>
            <button class="btn ghost sm" @click="browsePackageDir">选择目录</button>
          </div>
          <div v-if="detected" class="hint" style="color: var(--green)">{{ detected }}</div>
          <div v-else class="hint">
            支持目录、.zip、.tar.gz / .tgz、.jar、.war 或任意单文件；留空则每次在部署页临时选包或拖入
          </div>
        </div>
        <div class="field full">
          <label>项目名称 <span class="req">*</span></label>
          <input
            v-model="form.name"
            class="input"
            placeholder="如：order-service 或 portal-web"
            @input="nameManuallyEdited = true"
          />
        </div>
        <div class="field">
          <label>包分类</label>
          <div class="seg">
            <button
              class="btn sm"
              :class="form.type === 'frontend' ? 'primary' : 'ghost'"
              @click="onPackageKindChange('frontend')"
            >
              前端
            </button>
            <button
              class="btn sm"
              :class="form.type === 'java' ? 'primary' : 'ghost'"
              @click="onPackageKindChange('java')"
            >
              Java
            </button>
            <button
              class="btn sm"
              :class="form.type === 'package' ? 'primary' : 'ghost'"
              @click="onPackageKindChange('package')"
            >
              通用包
            </button>
          </div>
        </div>
        <div class="field">
          <label>远程部署方式</label>
          <div class="seg">
            <button
              class="btn sm"
              :class="form.deploy_mode === 'extract' ? 'primary' : 'ghost'"
              @click="form.deploy_mode = 'extract'"
            >
              解压覆盖
            </button>
            <button
              class="btn sm"
              :class="form.deploy_mode === 'file' ? 'primary' : 'ghost'"
              @click="form.deploy_mode = 'file'"
            >
              单文件替换
            </button>
          </div>
        </div>
        <div class="field full" style="margin-top: -6px">
          <div class="hint">
            {{
              form.deploy_mode === "extract"
                ? "解压覆盖：适合前端静态目录、.zip、.tar.gz / .tgz，上传后解压并原子替换目标目录"
                : "单文件替换：适合 .jar、.war、二进制程序或脚本，上传后原子替换单个文件并保留可执行权限"
            }}
          </div>
        </div>
      </template>

      <!-- 新建 / 编辑项目时：一键选择或切换目标部署服务器，自动探测并生成部署配置 -->
      <div v-if="showServerSection" class="field full deploy-section">
        <div class="deploy-section-head">
          <label style="margin: 0">部署目标服务器</label>
          <button
            v-if="selectedServerId !== null && form.name.trim()"
            type="button"
            class="btn ghost sm"
            :disabled="probingServer"
            @click="runServerSuggest(true)"
          >
            {{ probingServer ? "探测中" : "重新探测服务器" }}
          </button>
        </div>

        <template v-if="appStore.servers.length > 0">
          <UiSelect
            :model-value="selectedServerId"
            :options="serverSelectOptions"
            placeholder="选择要部署的服务器…"
            @change="onTargetServerChange"
          />

          <div v-if="selectedServerId !== null" class="adv-card" style="margin-top: 8px">
            <div class="adv-card-head" @click="showDeployAdvanced = !showDeployAdvanced">
              <span class="adv-title">
                {{
                  probingServer
                    ? "正在连接服务器自动生成部署配置…"
                    : suggestedProfile
                      ? suggestedProfile.summary
                      : loadedExistingProfile
                        ? "已加载该服务器当前的部署配置"
                        : "输入项目路径或名称后将自动生成部署配置"
                }}
              </span>
              <button
                v-if="deployForm.remote_dir"
                type="button"
                class="btn ghost sm"
                @click.stop="showDeployAdvanced = !showDeployAdvanced"
              >
                {{ showDeployAdvanced ? "收起" : "展开修改" }}
              </button>
            </div>

            <!-- 从服务器真实扫描出的站点 / 运行中服务列表，点选即回填全套配置 -->
            <div v-if="candidateSelectOptions.length > 0" class="candidate-picker">
              <label class="candidate-label">从服务器选择部署位置（共 {{ candidateSelectOptions.length }} 项）</label>
              <UiSelect
                :model-value="selectedCandidateIdx"
                :options="candidateSelectOptions"
                placeholder="选择服务器上的真实目录或运行中服务…"
                @change="onRemoteCandidateSelect"
              />
            </div>

            <div v-if="deployForm.remote_dir && !showDeployAdvanced" class="adv-preview-rows">
              <div class="adv-row">
                <span class="adv-key">远程目录</span>
                <span class="adv-val mono">{{ deployForm.remote_dir }}</span>
              </div>
              <div v-if="currentDeployMode === 'extract'" class="adv-row">
                <span class="adv-key">站点目录</span>
                <span class="adv-val mono">{{ deployForm.remote_dir }}/{{ deployForm.site_dir || "current" }}</span>
              </div>
              <div v-else-if="deployForm.jar_name" class="adv-row">
                <span class="adv-key">目标文件</span>
                <span class="adv-val mono">{{ deployForm.jar_name }}</span>
              </div>
              <div v-if="deployForm.restart_command" class="adv-row">
                <span class="adv-key">重启命令</span>
                <span class="adv-val mono">{{ deployForm.restart_command }}</span>
              </div>
              <div v-if="deployForm.is_prod" class="adv-row">
                <span class="adv-key">环境保护</span>
                <span class="adv-val" style="color: var(--yellow)">已自动开启生产环境部署前二次确认</span>
              </div>
              <div
                v-for="(note, idx) in suggestedProfile?.notes ?? []"
                :key="idx"
                class="deploy-note"
              >
                {{ note }}
              </div>
            </div>

            <div v-if="showDeployAdvanced" class="deploy-adv-grid">
              <div class="field full">
                <label>远程目录 <span class="req">*</span></label>
                <input
                  v-model="deployForm.remote_dir"
                  class="input mono"
                  placeholder="/var/www/myapp 或 /opt/order-service"
                />
              </div>
              <div v-if="currentDeployMode === 'extract'" class="field">
                <label>目标子目录名</label>
                <input v-model="deployForm.site_dir" class="input mono" placeholder="current" />
              </div>
              <div v-else class="field">
                <label>远程目标文件名</label>
                <input v-model="deployForm.jar_name" class="input mono" placeholder="留空沿用原名" />
              </div>
              <div class="field full">
                <label>重启命令（可选）</label>
                <textarea
                  v-model="deployForm.restart_command"
                  class="input mono"
                  rows="3"
                  placeholder="留空则仅替换文件"
                ></textarea>
              </div>
              <div class="field full">
                <label>运行日志路径（可选）</label>
                <input
                  v-model="deployForm.log_path"
                  class="input mono"
                  placeholder="留空时自动嗅探日志"
                />
              </div>
              <div class="field full deploy-switch-row">
                <div>
                  <div class="deploy-switch-label">生产环境二次确认</div>
                  <div class="hint" style="margin-top: 2px">开启后每次部署前弹窗确认，防止误操作线上服务</div>
                </div>
                <UiSwitch v-model="deployForm.is_prod" />
              </div>
            </div>
          </div>
        </template>
        <div v-else class="hint">
          尚未添加服务器，保存项目后可先前往「服务器管理」添加目标服务器
        </div>
      </div>

      <div v-if="isClone" class="field full">
        <UiCheckbox
          v-model="copyProfiles"
          label="同时复制原项目的部署配置（目标服务器、环境、远程目录、重启命令等）"
        />
        <div class="hint">创建后将自动切换到新项目，可按需微调包路径、远程目录或目标文件名</div>
      </div>
    </div>

    <div
      v-if="error"
      style="margin-top: 12px; padding: 8px 12px; border-radius: 7px; font-size: 12px; background: var(--red-dim); color: var(--red)"
    >
      {{ error }}
    </div>

    <template #footer>
      <button class="btn ghost sm" @click="emit('close')">取消</button>
      <button class="btn primary sm" :disabled="saving || detecting" @click="save">
        {{ saving ? "保存中…" : isClone ? "创建克隆" : "保存" }}
      </button>
    </template>
  </UiDialog>
</template>

<style scoped>
.drop-active {
  outline: 1.5px dashed var(--cyan);
  outline-offset: 6px;
  border-radius: 8px;
}

.detect-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--elev);
  border: 1px solid var(--border-light);
}

.detect-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.detect-badges {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.detect-pill {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 500;
}

.detect-pill.primary {
  background: var(--cyan-dim);
  color: var(--cyan);
  border: 1px solid var(--border-accent);
}

.detect-pill.neutral {
  background: var(--hover);
  color: var(--muted);
  border: 1px solid var(--border);
}

.detect-summary {
  font-size: 12px;
  color: var(--text);
  line-height: 1.45;
}

.env-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.env-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 8px;
  border-radius: 6px;
  font-size: 11px;
  border: 1px solid var(--border);
  background: var(--panel);
}

.env-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  flex-shrink: 0;
}

.env-chip.ok .env-dot {
  background: var(--green);
}

.env-chip.warn {
  border-color: rgba(245, 158, 11, 0.32);
  background: var(--yellow-dim);
}

.env-chip.warn .env-dot {
  background: var(--yellow);
}

.env-chip.missing {
  border-color: rgba(244, 63, 94, 0.32);
  background: var(--red-dim);
}

.env-chip.missing .env-dot {
  background: var(--red);
}

.env-name {
  font-weight: 600;
  color: var(--text);
}

.env-msg {
  color: var(--muted);
}

.detect-install-row {
  padding-top: 2px;
}

.detect-warnings {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.detect-warn-item {
  padding: 6px 8px;
  border-radius: 6px;
  font-size: 11.5px;
  line-height: 1.45;
  background: var(--yellow-dim);
  color: var(--yellow);
}

.adv-card {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 9px 12px;
  border-radius: 8px;
  background: var(--elev);
  border: 1px solid var(--border);
}

.adv-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  cursor: pointer;
}

.adv-title {
  font-size: 12px;
  font-weight: 600;
  color: var(--muted);
}

.adv-preview-rows {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding-top: 6px;
  border-top: 1px solid var(--border);
}

.adv-row {
  display: flex;
  align-items: baseline;
  gap: 10px;
  font-size: 11.5px;
  line-height: 1.5;
}

.adv-key {
  color: var(--muted);
  flex-shrink: 0;
  width: 52px;
}

.adv-val {
  color: var(--text);
  word-break: break-all;
}

.deploy-section {
  padding-top: 8px;
  border-top: 1px solid var(--border);
}

.deploy-section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 6px;
}

.candidate-picker {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.candidate-label {
  font-size: 11.5px;
  color: var(--muted);
  font-weight: 500;
}

.deploy-note {
  font-size: 11px;
  color: var(--muted);
  line-height: 1.45;
  padding-top: 2px;
}

.deploy-adv-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
  padding-top: 8px;
  border-top: 1px solid var(--border);
}

.deploy-switch-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.deploy-switch-label {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--text);
}
</style>
