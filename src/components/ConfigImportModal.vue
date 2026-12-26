<script setup lang="ts">
import { computed, ref } from "vue";
import { ClipboardPaste, FolderOpen, ShieldAlert, Upload } from "lucide-vue-next";
import { api, pickDirectory, pickJsonFileContent } from "@/ipc";
import type { LocalService, Project, Server } from "@/ipc/types";
import {
  parseSharePayload,
  sharedProjectToInput,
  sharedServiceToInput,
  type AnyShareBundle,
  type SharedDeployProfile,
} from "@/utils/configShare";
import UiDialog from "@/components/ui/UiDialog.vue";
import UiCheckbox from "@/components/ui/UiCheckbox.vue";
import UiSelect, { type SelectOption } from "@/components/ui/UiSelect.vue";

const props = defineProps<{
  /** 期望导入的配置类型：project 支持项目包，profile 支持部署配置/项目包中的部署配置，local 支持本地服务包 */
  mode: "project" | "profile" | "local";
  servers?: Server[];
  existingLocalServices?: LocalService[];
}>();

const emit = defineEmits<{
  (e: "close"): void;
  (e: "imported-project", project: Project, serverId: number | null, envName: string): void;
  (e: "imported-profile", profile: SharedDeployProfile): void;
  (e: "imported-local", services: LocalService[]): void;
}>();

const rawText = ref("");
const fileName = ref("");
const error = ref("");
const saving = ref(false);
const bundle = ref<AnyShareBundle | null>(null);

// 项目导入覆盖字段
const projectName = ref("");
const projectLocalPath = ref("");
const targetServerId = ref<number | null>(null);
const importProfiles = ref(true);

// 部署配置导入（多条时供选择）
const selectedProfileIdx = ref(0);

// 本地服务导入选项
const selectedServiceIndices = ref<number[]>([]);
const overrideWorkDir = ref("");
const overrideGroupName = ref("");

const serverOptions = computed<SelectOption[]>(() => [
  ...(props.servers ?? []).map((s) => ({
    label: s.name,
    value: s.id,
    sub: s.server_type === "bt" ? "宝塔面板" : s.host,
  })),
  { label: "暂不绑定服务器", value: null },
]);

const profileOptions = computed<SelectOption[]>(() => {
  if (!bundle.value || bundle.value.kind === "local_services") return [];
  return bundle.value.profiles.map((p, idx) => ({
    label: `${p.env_name === "default" ? "默认环境" : p.env_name}${p.server_name_hint ? `（原：${p.server_name_hint}）` : ""}`,
    value: idx,
    sub: p.remote_dir,
  }));
});

const DANGEROUS_ENV_RE =
  /^(LD_PRELOAD|LD_AUDIT|LD_LIBRARY_PATH|DYLD_INSERT_LIBRARIES|DYLD_LIBRARY_PATH|DYLD_FRAMEWORK_PATH|JAVA_TOOL_OPTIONS|_JAVA_OPTIONS|JDK_JAVA_OPTIONS|NODE_OPTIONS|PYTHONPATH|RUBYOPT)$/i;

/** 检测本地服务环境变量中是否包含可能导致代码或动态库注入的高危键 */
function findRiskyEnvKeys(envVars: string): string[] {
  if (!envVars.trim()) return [];
  const hits = new Set<string>();
  for (const line of envVars.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const eqIdx = trimmed.indexOf("=");
    if (eqIdx <= 0) continue;
    const key = trimmed.slice(0, eqIdx).trim();
    if (DANGEROUS_ENV_RE.test(key)) hits.add(key);
  }
  return Array.from(hits);
}

const importRiskSummary = computed<{ commands: string[]; riskyEnvKeys: string[] }>(() => {
  const b = bundle.value;
  if (!b) return { commands: [], riskyEnvKeys: [] };
  const commands: string[] = [];
  const riskySet = new Set<string>();

  if (b.kind === "project_bundle" && props.mode === "project") {
    if (b.project.pre_build_command?.trim()) commands.push("构建前命令");
    if (b.project.build_command.trim()) commands.push("构建命令");
    if (b.profiles.some((p) => p.restart_command.trim())) commands.push("远程重启命令");
  } else if (b.kind !== "local_services" && props.mode === "profile") {
    if (selectedSharedProfile.value?.restart_command.trim()) commands.push("远程重启命令");
  } else if (b.kind === "local_services" && props.mode === "local") {
    const selected = b.services.filter((_, i) => selectedServiceIndices.value.includes(i));
    if (selected.some((s) => s.build_command.trim())) commands.push("本地构建命令");
    if (selected.some((s) => s.run_command.trim())) commands.push("本地启动命令");
    for (const s of selected) {
      for (const k of findRiskyEnvKeys(s.env_vars)) riskySet.add(k);
    }
  }
  return { commands, riskyEnvKeys: Array.from(riskySet) };
});

const selectedSharedProfile = computed<SharedDeployProfile | null>(() => {
  if (!bundle.value || bundle.value.kind === "local_services") return null;
  return bundle.value.profiles[selectedProfileIdx.value] ?? bundle.value.profiles[0] ?? null;
});

function matchDefaultServer(hint?: string): number | null {
  const list = props.servers ?? [];
  if (list.length === 0) return null;
  if (hint) {
    const exact = list.find((s) => s.name.trim().toLowerCase() === hint.trim().toLowerCase());
    if (exact) return exact.id;
  }
  return list[0].id;
}

function parseCurrent() {
  error.value = "";
  const res = parseSharePayload(rawText.value);
  if (!res.ok) {
    bundle.value = null;
    error.value = res.error;
    return;
  }
  const b = res.bundle;
  if (props.mode === "project" && b.kind !== "project_bundle") {
    bundle.value = null;
    error.value =
      b.kind === "local_services"
        ? "这是一份「本地运行配置」，请在「本地运行」页面中导入"
        : "这是一份「部署配置」，请在「部署配置」弹窗中导入";
    return;
  }
  if (props.mode === "local" && b.kind !== "local_services") {
    bundle.value = null;
    error.value = "这不是「本地运行配置」，请在「项目部署」页面中导入";
    return;
  }
  if (props.mode === "profile" && b.kind === "local_services") {
    bundle.value = null;
    error.value = "这是一份「本地运行配置」，无法导入到部署配置表单";
    return;
  }
  if (props.mode === "profile" && b.kind === "project_bundle" && b.profiles.length === 0) {
    bundle.value = null;
    error.value = "该项目分享包中不包含任何部署配置";
    return;
  }

  bundle.value = b;
  if (b.kind === "project_bundle") {
    projectName.value = b.project.name;
    projectLocalPath.value = b.project.local_path ?? "";
    importProfiles.value = b.profiles.length > 0;
    targetServerId.value = matchDefaultServer(b.profiles[0]?.server_name_hint);
  } else if (b.kind === "deploy_profile") {
    selectedProfileIdx.value = 0;
  } else if (b.kind === "local_services") {
    selectedServiceIndices.value = b.services.map((_, i) => i);
    const firstDir = b.services.find((s) => s.work_dir)?.work_dir ?? "";
    overrideWorkDir.value = firstDir;
    overrideGroupName.value = "";
  }
}

async function pasteFromClipboard() {
  error.value = "";
  try {
    const text = await navigator.clipboard.readText();
    rawText.value = text;
    fileName.value = "";
    parseCurrent();
  } catch (e) {
    error.value = `读取剪贴板失败，请手动粘贴到下方文本框：${String(e)}`;
  }
}

async function chooseFile() {
  error.value = "";
  try {
    const res = await pickJsonFileContent();
    if (!res) return;
    fileName.value = res.name;
    rawText.value = res.content;
    parseCurrent();
  } catch (e) {
    error.value = `读取文件失败：${String(e)}`;
  }
}

async function browseProjectDir() {
  const dir = await pickDirectory();
  if (dir) projectLocalPath.value = dir;
}

async function browseWorkDir() {
  const dir = await pickDirectory();
  if (dir) overrideWorkDir.value = dir;
}

function toggleServiceIdx(idx: number, checked: boolean) {
  if (checked) {
    if (!selectedServiceIndices.value.includes(idx)) {
      selectedServiceIndices.value = [...selectedServiceIndices.value, idx].sort((a, b) => a - b);
    }
  } else {
    selectedServiceIndices.value = selectedServiceIndices.value.filter((i) => i !== idx);
  }
}

const dialogTitle = computed(() => {
  if (props.mode === "project") return "导入项目与部署配置";
  if (props.mode === "profile") return "导入部署配置";
  return "导入本地运行配置";
});

const canConfirm = computed(() => {
  if (!bundle.value || saving.value) return false;
  if (bundle.value.kind === "project_bundle" && props.mode === "project") {
    return !!projectName.value.trim();
  }
  if (props.mode === "profile") {
    return !!selectedSharedProfile.value;
  }
  if (bundle.value.kind === "local_services") {
    return selectedServiceIndices.value.length > 0 && !!overrideWorkDir.value.trim();
  }
  return false;
});

async function confirmImport() {
  if (!bundle.value || !canConfirm.value) return;
  error.value = "";

  if (props.mode === "profile") {
    if (selectedSharedProfile.value) {
      emit("imported-profile", selectedSharedProfile.value);
      emit("close");
    }
    return;
  }

  saving.value = true;
  try {
    if (bundle.value.kind === "project_bundle") {
      const input = sharedProjectToInput(bundle.value.project, {
        name: projectName.value,
        local_path: projectLocalPath.value,
      });
      const created = await api.saveProject(input);
      let firstEnv = "default";
      if (importProfiles.value && targetServerId.value !== null && bundle.value.profiles.length > 0) {
        firstEnv = bundle.value.profiles[0].env_name || "default";
        // 同一项目+服务器+环境唯一约束：若导入包里存在多个同名 env，后续条目覆盖前者或仅导入最后一条
        for (const p of bundle.value.profiles) {
          await api.saveProfile({
            project_id: created.id,
            server_id: targetServerId.value,
            env_name: p.env_name || "default",
            remote_dir: p.remote_dir,
            site_dir: p.site_dir || "current",
            jar_name: p.jar_name,
            restart_command: p.restart_command,
            health_check_url: p.health_check_url,
            backup_keep: p.backup_keep,
            is_prod: p.is_prod,
            strip_root: p.strip_root,
            log_path: p.log_path,
          });
        }
      }
      emit("imported-project", created, targetServerId.value, firstEnv);
      emit("close");
      return;
    }

    if (bundle.value.kind === "local_services") {
      const baseSort = (props.existingLocalServices?.length ?? 0) + 1;
      const inputs = selectedServiceIndices.value.map((idx, offset) => {
        const svc = bundle.value!.kind === "local_services" ? bundle.value!.services[idx] : null;
        return sharedServiceToInput(svc!, {
          work_dir: overrideWorkDir.value.trim() || svc!.work_dir || "",
          group_name: overrideGroupName.value.trim() || undefined,
          sort_order: baseSort + offset,
        });
      });
      const saved = await api.batchSaveLocalServices(inputs);
      emit("imported-local", saved);
      emit("close");
    }
  } catch (e) {
    error.value = `导入失败：${String(e)}`;
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <UiDialog width="600px" @close="emit('close')">
    <template #header>
      <span class="ui-dialog-title">{{ dialogTitle }}</span>
    </template>

    <!-- 输入区 -->
    <div class="input-actions">
      <button type="button" class="btn ghost sm" @click="pasteFromClipboard">
        <ClipboardPaste :size="14" :stroke-width="2" />
        从剪贴板读取
      </button>
      <button type="button" class="btn ghost sm" @click="chooseFile">
        <Upload :size="14" :stroke-width="2" />
        选择 JSON 文件
      </button>
      <span v-if="fileName" class="file-chip mono">{{ fileName }}</span>
    </div>

    <textarea
      v-model="rawText"
      class="raw-input mono"
      placeholder="在此粘贴云梭分享的 JSON 配置文本，或点击上方按钮读取剪贴板 / 文件…"
      @input="parseCurrent"
    />

    <!-- 预览：项目包导入 -->
    <div v-if="bundle && bundle.kind === 'project_bundle' && mode === 'project'" class="preview-card">
      <div class="pc-head">
        <span class="tag green">已解析项目配置</span>
        <span class="tag blue">{{ bundle.project.type === "java" ? "Java" : bundle.project.type === "package" ? "成品包" : "前端" }}</span>
        <span v-if="bundle.profiles.length > 0" class="tag purple">含 {{ bundle.profiles.length }} 份部署配置</span>
      </div>

      <div v-if="importRiskSummary.commands.length > 0" class="security-warn">
        <ShieldAlert :size="14" :stroke-width="2" class="sw-icon" />
        <span>
          此配置包含可执行命令（{{ importRiskSummary.commands.join("、") }}）。请仅导入来源可信的配置，并在保存或运行前核对下方命令内容。
        </span>
      </div>

      <div class="kv-list cmd-preview">
        <div v-if="bundle.project.pre_build_command?.trim()" class="kv-row">
          <span class="k">构建前命令</span>
          <span class="v mono">{{ bundle.project.pre_build_command }}</span>
        </div>
        <div v-if="bundle.project.build_command.trim()" class="kv-row">
          <span class="k">构建命令</span>
          <span class="v mono">{{ bundle.project.build_command }}</span>
        </div>
        <template v-for="(p, idx) in bundle.profiles" :key="idx">
          <div v-if="p.restart_command.trim()" class="kv-row">
            <span class="k">重启命令</span>
            <span class="v mono">{{ p.restart_command }}</span>
          </div>
        </template>
      </div>

      <div class="form-grid" style="margin-top: 10px">
        <div class="field full">
          <label>项目名称 <span class="req">*</span></label>
          <input v-model="projectName" class="input" placeholder="输入导入后的项目名称" />
        </div>
        <div class="field full">
          <label>本机项目目录（可选）</label>
          <div class="path-row">
            <input v-model="projectLocalPath" class="input mono" placeholder="可现在选择，或导入后在项目编辑中补填" />
            <button type="button" class="btn ghost sm" @click="browseProjectDir">
              <FolderOpen :size="14" :stroke-width="2" />
              浏览
            </button>
          </div>
        </div>
        <div v-if="bundle.profiles.length > 0" class="field full">
          <label class="inline-check">
            <UiCheckbox v-model="importProfiles" />
            <span>同时导入附带的 {{ bundle.profiles.length }} 份部署配置并绑定到本机服务器</span>
          </label>
          <div v-if="importProfiles" style="margin-top: 8px">
            <UiSelect
              :model-value="targetServerId"
              :options="serverOptions"
              placeholder="选择要绑定的本机服务器"
              @change="(v) => (targetServerId = typeof v === 'number' ? v : null)"
            />
          </div>
        </div>
      </div>
    </div>

    <!-- 预览：部署配置导入（覆盖表单） -->
    <div v-else-if="bundle && bundle.kind !== 'local_services' && mode === 'profile' && selectedSharedProfile" class="preview-card">
      <div class="pc-head">
        <span class="tag green">已解析部署配置</span>
        <span v-if="bundle.profiles.length > 1" class="tag blue">共 {{ bundle.profiles.length }} 份</span>
      </div>

      <div v-if="bundle.profiles.length > 1" class="field" style="margin-bottom: 10px">
        <label>选择要应用到当前表单的配置</label>
        <UiSelect
          :model-value="selectedProfileIdx"
          :options="profileOptions"
          @change="(v) => (selectedProfileIdx = typeof v === 'number' ? v : 0)"
        />
      </div>

      <div v-if="importRiskSummary.commands.length > 0" class="security-warn">
        <ShieldAlert :size="14" :stroke-width="2" class="sw-icon" />
        <span>此部署配置包含远程重启命令，请确认来源可信后再应用到表单。</span>
      </div>

      <div class="kv-list">
        <div class="kv-row"><span class="k">远程目录</span><span class="v mono">{{ selectedSharedProfile.remote_dir }}</span></div>
        <div class="kv-row"><span class="k">目标子目录</span><span class="v mono">{{ selectedSharedProfile.site_dir }}</span></div>
        <div v-if="selectedSharedProfile.jar_name" class="kv-row"><span class="k">目标文件名</span><span class="v mono">{{ selectedSharedProfile.jar_name }}</span></div>
        <div v-if="selectedSharedProfile.restart_command" class="kv-row"><span class="k">重启命令</span><span class="v mono">{{ selectedSharedProfile.restart_command }}</span></div>
        <div v-if="selectedSharedProfile.health_check_url" class="kv-row"><span class="k">健康检查</span><span class="v mono">{{ selectedSharedProfile.health_check_url }}</span></div>
        <div v-if="selectedSharedProfile.log_path" class="kv-row"><span class="k">日志路径</span><span class="v mono">{{ selectedSharedProfile.log_path }}</span></div>
      </div>
    </div>

    <!-- 预览：本地运行配置导入 -->
    <div v-else-if="bundle && bundle.kind === 'local_services' && mode === 'local'" class="preview-card">
      <div class="pc-head">
        <span class="tag green">已解析 {{ bundle.services.length }} 个本地服务</span>
        <span class="tag blue">已选 {{ selectedServiceIndices.length }}</span>
      </div>

      <div
        v-if="importRiskSummary.commands.length > 0 || importRiskSummary.riskyEnvKeys.length > 0"
        class="security-warn"
      >
        <ShieldAlert :size="14" :stroke-width="2" class="sw-icon" />
        <span>
          请核对即将导入的命令与环境变量。
          <template v-if="importRiskSummary.riskyEnvKeys.length > 0">
            检测到高危环境变量：<strong>{{ importRiskSummary.riskyEnvKeys.join("、") }}</strong>（动态库注入类变量在运行时会被自动拦截）。
          </template>
        </span>
      </div>

      <div class="svc-check-list">
        <label
          v-for="(svc, idx) in bundle.services"
          :key="idx"
          class="svc-check-item"
        >
          <UiCheckbox
            :model-value="selectedServiceIndices.includes(idx)"
            @update:model-value="(v) => toggleServiceIdx(idx, !!v)"
          />
          <div class="sc-info">
            <div class="sc-top">
              <span class="sc-name">{{ svc.name }}</span>
              <span class="tag blue sm">{{ svc.run_mode === "maven" ? "Maven" : svc.run_mode === "jar" ? "JAR" : "命令" }}</span>
              <span v-if="svc.port > 0" class="mono sc-port">:{{ svc.port }}</span>
              <span v-if="svc.group_name" class="sc-grp">{{ svc.group_name }}</span>
            </div>
            <div v-if="svc.module_path" class="sc-sub mono">模块: {{ svc.module_path }}</div>
            <div v-if="svc.build_command.trim()" class="sc-detail mono">构建: {{ svc.build_command }}</div>
            <div v-if="svc.run_command.trim()" class="sc-detail mono">启动: {{ svc.run_command }}</div>
            <div v-if="svc.jvm_args.trim()" class="sc-detail mono">JVM: {{ svc.jvm_args }}</div>
            <div v-if="svc.env_vars.trim()" class="sc-detail mono sc-env">ENV: {{ svc.env_vars }}</div>
          </div>
        </label>
      </div>

      <div class="form-grid" style="margin-top: 10px">
        <div class="field full">
          <label>本机工作目录（work_dir）<span class="req">*</span></label>
          <div class="path-row">
            <input v-model="overrideWorkDir" class="input mono" placeholder="选择这批服务在本机对应的项目根目录" />
            <button type="button" class="btn ghost sm" @click="browseWorkDir">
              <FolderOpen :size="14" :stroke-width="2" />
              浏览
            </button>
          </div>
        </div>
        <div class="field full">
          <label>覆盖分组名（可选）</label>
          <input v-model="overrideGroupName" class="input" placeholder="留空则沿用分享包中的原分组名" />
        </div>
      </div>
    </div>

    <div v-if="error" class="hint-err">{{ error }}</div>

    <template #footer>
      <button class="btn ghost sm" @click="emit('close')">取消</button>
      <button class="btn primary sm" :disabled="!canConfirm" @click="confirmImport">
        {{
          saving
            ? "导入中…"
            : mode === "profile"
              ? "应用到表单"
              : mode === "local"
                ? `导入 ${selectedServiceIndices.length} 个服务`
                : "确认导入项目"
        }}
      </button>
    </template>
  </UiDialog>
</template>

<style scoped>
.input-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 8px;
  flex-wrap: wrap;
}
.file-chip {
  font-size: 11.5px;
  color: var(--faint);
  padding: 2px 8px;
  border-radius: 6px;
  background: var(--elev);
  border: 1px solid var(--border);
}
.raw-input {
  width: 100%;
  height: 112px;
  padding: 8px 10px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--elev);
  color: var(--text);
  font-size: 11.5px;
  line-height: 1.45;
  resize: vertical;
  box-sizing: border-box;
}
.raw-input:focus {
  outline: none;
  border-color: var(--accent);
}
.preview-card {
  margin-top: 12px;
  padding: 12px;
  border-radius: 8px;
  background: var(--elev);
  border: 1px solid var(--border);
}
.pc-head {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  margin-bottom: 10px;
}
.form-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}
.field {
  display: flex;
  flex-direction: column;
  gap: 5px;
}
.field.full {
  grid-column: 1 / -1;
}
.field label {
  font-size: 12px;
  color: var(--text-sub, var(--text));
}
.req {
  color: var(--red);
}
.path-row {
  display: flex;
  gap: 8px;
  align-items: center;
}
.path-row .input {
  flex: 1;
}
.inline-check {
  display: flex;
  align-items: center;
  gap: 8px;
  cursor: pointer;
}
.kv-list {
  display: flex;
  flex-direction: column;
  gap: 5px;
}
.kv-row {
  display: flex;
  gap: 10px;
  font-size: 12px;
}
.kv-row .k {
  width: 72px;
  flex: none;
  color: var(--faint);
}
.kv-row .v {
  flex: 1;
  min-width: 0;
  color: var(--text);
  word-break: break-all;
}
.svc-check-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 150px;
  overflow-y: auto;
}
.svc-check-item {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 7px 9px;
  border-radius: 7px;
  background: var(--bg-card, var(--bg));
  border: 1px solid var(--border);
  cursor: pointer;
}
.sc-info {
  flex: 1;
  min-width: 0;
}
.sc-top {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.sc-name {
  font-size: 12.5px;
  font-weight: 500;
  color: var(--text);
}
.sc-port,
.sc-grp {
  font-size: 11px;
  color: var(--faint);
}
.sc-sub {
  font-size: 11px;
  color: var(--faint);
  margin-top: 2px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.sc-detail {
  font-size: 11px;
  color: var(--text-sub, var(--text));
  margin-top: 3px;
  word-break: break-all;
  white-space: pre-wrap;
}
.sc-env {
  color: var(--faint);
}
.cmd-preview {
  margin-top: 8px;
}
.security-warn {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  margin-bottom: 8px;
  padding: 7px 10px;
  border-radius: 7px;
  font-size: 11.5px;
  line-height: 1.45;
  background: var(--amber-dim, rgba(245, 158, 11, 0.12));
  color: var(--amber, #b45309);
  border: 1px solid rgba(245, 158, 11, 0.25);
}
.sw-icon {
  flex: none;
  margin-top: 2px;
}
.hint-err {
  margin-top: 10px;
  padding: 7px 10px;
  border-radius: 7px;
  font-size: 12px;
  background: var(--red-dim);
  color: var(--red);
}
</style>
