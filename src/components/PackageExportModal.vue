<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { FolderOpen, Package } from "lucide-vue-next";
import { api, pickDirectory } from "@/ipc";
import { effectiveDeployMode, type Project } from "@/ipc/types";
import UiDialog from "@/components/ui/UiDialog.vue";
import UiCheckbox from "@/components/ui/UiCheckbox.vue";

const props = defineProps<{
  project: Project;
}>();

const emit = defineEmits<{
  (e: "close"): void;
  (e: "confirm", payload: { outputDir: string; packageName: string; skipBuild: boolean }): void;
}>();

const outputDir = ref("");
const packageName = ref(props.project.name.trim());
const skipBuild = ref(false);
const error = ref("");

const deployMode = computed(() => effectiveDeployMode(props.project));
const inferredExt = computed(() => {
  const raw = props.project.artifact_path.trim().toLowerCase();
  if (deployMode.value === "extract") {
    if (raw.endsWith(".tar.gz") || raw.endsWith(".tgz")) return "tar.gz";
    return "zip";
  }
  const lastSeg = raw.split(/[\\/]/).pop() ?? "";
  const dotIdx = lastSeg.lastIndexOf(".");
  if (dotIdx > 0 && dotIdx < lastSeg.length - 1) {
    const ext = lastSeg.slice(dotIdx + 1);
    if (!ext.includes("*")) return ext;
  }
  return props.project.type === "java" ? "jar" : "";
});

const previewFileName = computed(() => {
  const base = packageName.value.trim() || props.project.name.trim() || "package";
  const ext = inferredExt.value;
  if (!ext) return base;
  const lower = base.toLowerCase();
  if (lower.endsWith(`.${ext.toLowerCase()}`) || (ext === "tar.gz" && lower.endsWith(".tgz"))) {
    return base;
  }
  return `${base}.${ext}`;
});

const outputFormatHint = computed(() =>
  deployMode.value === "extract"
    ? "将构建产物目录打包为压缩包导出，可直接用于离线环境的「成品包直传」部署"
    : "将构建生成的单文件产物复制到输出目录，可直接用于离线环境的「成品包直传」部署"
);

async function browseOutputDir() {
  const dir = await pickDirectory();
  if (!dir) return;
  outputDir.value = dir;
  error.value = "";
}

function submit() {
  const trimmedDir = outputDir.value.trim();
  if (!trimmedDir) {
    error.value = "请先选择或填写成品包输出目录";
    return;
  }
  const trimmedName = packageName.value.trim() || props.project.name.trim();
  emit("confirm", {
    outputDir: trimmedDir,
    packageName: trimmedName,
    skipBuild: skipBuild.value,
  });
}

onMounted(async () => {
  try {
    const saved = await api.getSetting("package_output_dir", "");
    if (saved.trim()) {
      outputDir.value = saved.trim();
    }
  } catch {
    /* 忽略读取失败，由用户手动选择 */
  }
});
</script>

<template>
  <UiDialog title="仅打包导出成品包" width="540px" @close="emit('close')">
    <div class="form-grid">
      <div class="field full">
        <label>输出目录 <span class="req">*</span></label>
        <div class="input-wrap">
          <input
            v-model="outputDir"
            class="input mono"
            placeholder="请选择打包成品的本地保存目录"
          />
          <button class="btn ghost sm" @click="browseOutputDir">
            <FolderOpen :size="14" :stroke-width="2" />
            选择目录
          </button>
        </div>
        <div class="hint">{{ outputFormatHint }}</div>
      </div>

      <div class="field full">
        <label>成品包名</label>
        <input
          v-model="packageName"
          class="input mono"
          :placeholder="project.name"
        />
        <div class="hint">
          默认使用服务模块名；可自定义，将导出为 <span class="mono">{{ previewFileName }}</span>
        </div>
      </div>

      <div class="field full">
        <UiCheckbox
          v-model="skipBuild"
          label="跳过本地构建（直接打包/导出当前已有产物）"
        />
        <div class="hint">
          {{
            skipBuild
              ? `将跳过构建命令，直接从 ${project.artifact_path} 导出成品包`
              : `将执行构建命令：${project.build_command}`
          }}
        </div>
      </div>

      <div class="field full">
        <div class="pkg-summary">
          <div class="pkg-row">
            <span class="pkg-k">源码目录</span>
            <span class="pkg-v mono">{{ project.local_path }}</span>
          </div>
          <div class="pkg-row">
            <span class="pkg-k">产物路径</span>
            <span class="pkg-v mono">{{ project.artifact_path }}</span>
          </div>
          <div class="pkg-row">
            <span class="pkg-k">导出方式</span>
            <span class="pkg-v">{{ deployMode === "extract" ? "压缩包（.zip / .tar.gz）" : "单文件成品包" }}</span>
          </div>
        </div>
      </div>
    </div>

    <div v-if="error" class="pkg-err">{{ error }}</div>

    <template #footer>
      <button class="btn ghost sm" @click="emit('close')">取消</button>
      <button class="btn primary sm" @click="submit">
        <Package :size="14" :stroke-width="2" />
        开始打包
      </button>
    </template>
  </UiDialog>
</template>

<style scoped>
.pkg-summary {
  background: var(--elev);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 10px 12px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.pkg-row {
  display: flex;
  align-items: baseline;
  gap: 10px;
  font-size: 12px;
}
.pkg-k {
  color: var(--faint);
  flex-shrink: 0;
  width: 58px;
}
.pkg-v {
  color: var(--text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.pkg-err {
  margin-top: 12px;
  padding: 8px 12px;
  border-radius: 7px;
  font-size: 12px;
  background: var(--red-dim);
  color: var(--red);
}
</style>
