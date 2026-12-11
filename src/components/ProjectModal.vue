<script setup lang="ts">
import { computed, reactive, ref } from "vue";
import { api, pickDirectory, pickFile } from "@/ipc";
import {
  effectiveDeployMode,
  type Project,
  type ProjectDeployMode,
  type ProjectInput,
  type ProjectSourceType,
  type ProjectType,
} from "@/ipc/types";

const props = defineProps<{
  project: Project | null;
  /** 若传入则进入「克隆项目」模式，预填源项目配置并创建新项目 */
  cloneFrom?: Project | null;
}>();
const emit = defineEmits<{ (e: "close"): void; (e: "saved", created?: Project): void }>();

const isClone = computed(() => !!props.cloneFrom);
const source = props.cloneFrom ?? props.project;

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

async function browseSourceDir() {
  const dir = await pickDirectory();
  if (!dir) return;
  form.local_path = dir;
  detected.value = "";
  try {
    const d = await api.detectProject(dir);
    if (d.type) {
      form.type = d.type;
      form.deploy_mode = d.type === "frontend" ? "extract" : "file";
      form.build_command = d.build_command ?? form.build_command;
      form.artifact_path = d.artifact_path ?? form.artifact_path;
      if (!form.name && d.name) form.name = d.name;
      detected.value = `已识别为${d.type === "java" ? " Java 项目" : "前端项目"}，构建命令与产物路径已自动填写`;
    } else if (d.name && !form.name) {
      form.name = d.name;
    }
  } catch {
    /* 识别失败不阻塞手动填写 */
  }
}

async function inspectAndFillPackage(path: string) {
  form.artifact_path = path;
  detected.value = "";
  try {
    const info = await api.inspectPackage(path);
    form.type = info.suggested_type;
    form.deploy_mode = info.suggested_deploy_mode;
    if (!form.name.trim() && info.suggested_project_name) {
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

async function save() {
  error.value = "";
  if (form.source_type === "source") {
    if (!form.name.trim() || !form.local_path.trim() || !form.build_command.trim() || !form.artifact_path.trim()) {
      error.value = "请填写名称、项目路径、构建命令和产物路径";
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
    const saved = props.cloneFrom
      ? await api.cloneProject(props.cloneFrom.id, input, copyProfiles.value)
      : await api.saveProject(input);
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
  <div class="overlay">
    <div class="modal">
      <div class="m-title">{{ isClone ? "克隆项目" : project ? "编辑项目" : "添加项目" }}</div>
      <div class="form-grid">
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
                : "从本地源码目录执行构建命令并自动打包上传产物"
            }}
          </div>
        </div>

        <template v-if="form.source_type === 'source'">
          <div class="field full">
            <label>项目路径 <span class="req">*</span></label>
            <div class="input-wrap">
              <input v-model="form.local_path" class="input mono" placeholder="D:\projects\my-app" />
              <button class="btn ghost sm" @click="browseSourceDir">浏览…</button>
            </div>
            <div v-if="detected" class="hint" style="color: var(--green)">{{ detected }}</div>
          </div>
          <div class="field">
            <label>项目名称 <span class="req">*</span></label>
            <input v-model="form.name" class="input" placeholder="如：my-vue-app" />
          </div>
          <div class="field">
            <label>项目类型</label>
            <div class="seg">
              <button class="btn sm" :class="form.type === 'frontend' ? 'primary' : 'ghost'" @click="onSourceKindChange('frontend')">前端</button>
              <button class="btn sm" :class="form.type === 'java' ? 'primary' : 'ghost'" @click="onSourceKindChange('java')">Java</button>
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
            <input v-model="form.pre_build_command" class="input mono" placeholder="如：git pull" />
          </div>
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
              <button class="btn ghost sm" @click="browsePackageFile">选文件…</button>
              <button class="btn ghost sm" @click="browsePackageDir">选目录…</button>
            </div>
            <div v-if="detected" class="hint" style="color: var(--green)">{{ detected }}</div>
            <div v-else class="hint">支持目录、.zip、.tar.gz / .tgz、.jar、.war 或任意单文件；留空则每次在部署页临时选包或拖入</div>
          </div>
          <div class="field full">
            <label>项目名称 <span class="req">*</span></label>
            <input v-model="form.name" class="input" placeholder="如：order-service 或 portal-web" />
          </div>
          <div class="field">
            <label>包分类</label>
            <div class="seg">
              <button class="btn sm" :class="form.type === 'frontend' ? 'primary' : 'ghost'" @click="onPackageKindChange('frontend')">前端</button>
              <button class="btn sm" :class="form.type === 'java' ? 'primary' : 'ghost'" @click="onPackageKindChange('java')">Java</button>
              <button class="btn sm" :class="form.type === 'package' ? 'primary' : 'ghost'" @click="onPackageKindChange('package')">通用包</button>
            </div>
          </div>
          <div class="field">
            <label>远程部署方式</label>
            <div class="seg">
              <button class="btn sm" :class="form.deploy_mode === 'extract' ? 'primary' : 'ghost'" @click="form.deploy_mode = 'extract'">解压覆盖</button>
              <button class="btn sm" :class="form.deploy_mode === 'file' ? 'primary' : 'ghost'" @click="form.deploy_mode = 'file'">单文件替换</button>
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

        <div v-if="isClone" class="field full">
          <label style="display: flex; align-items: center; gap: 8px; cursor: pointer; font-weight: 500; color: var(--text)">
            <input v-model="copyProfiles" type="checkbox" style="width: 15px; height: 15px; accent-color: var(--blue)" />
            同时复制原项目的部署配置（目标服务器、环境、远程目录、重启命令等）
          </label>
          <div class="hint">创建后将自动切换到新项目，可按需微调包路径、远程目录或目标文件名</div>
        </div>
      </div>
      <div v-if="error" class="m-error">{{ error }}</div>
      <div class="m-actions">
        <button class="btn ghost" @click="emit('close')">取消</button>
        <button class="btn primary" :disabled="saving" @click="save">
          {{ saving ? "保存中…" : isClone ? "创建克隆" : "保存" }}
        </button>
      </div>
    </div>
  </div>
</template>
