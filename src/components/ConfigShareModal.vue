<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { Check, Copy, Download, ShieldAlert } from "lucide-vue-next";
import { api, exportJsonFile } from "@/ipc";
import type { DeployProfile, LocalService, Project, Server } from "@/ipc/types";
import {
  buildLocalServicesShareBundle,
  buildProfileShareBundle,
  buildProjectShareBundle,
  hasSensitiveEnvVars,
  sanitizeFileName,
  stringifyShareBundle,
} from "@/utils/configShare";
import UiDialog from "@/components/ui/UiDialog.vue";
import UiSwitch from "@/components/ui/UiSwitch.vue";
import UiCheckbox from "@/components/ui/UiCheckbox.vue";

const props = defineProps<{
  mode: "project" | "profile" | "local";
  /** mode === "project" 时必填 */
  project?: Project | null;
  /** mode === "profile" 时传入当前编辑中的部署配置 */
  profile?: DeployProfile | null;
  /** mode === "local" 时传入全部本地服务列表 */
  localServices?: LocalService[];
  /** mode === "local" 时默认选中的单个服务 ID（若传入则默认只分享该服务） */
  initialServiceId?: number | null;
  /** mode === "local" 时可选默认分组名 */
  initialGroupName?: string;
  /** 服务器列表（仅用于附加 server_name_hint，绝不导出凭据） */
  servers?: Server[];
}>();

const emit = defineEmits<{ (e: "close"): void }>();

const loading = ref(false);
const copied = ref(false);
const exportedHint = ref("");
const error = ref("");
const showPreview = ref(false);

// 项目分享选项
const includeLocalPath = ref(false);
const allProjectProfiles = ref<DeployProfile[]>([]);
const selectedProfileKeys = ref<string[]>([]);

// 本地服务分享选项
const localScope = ref<"single" | "group" | "all">(
  props.initialServiceId ? "single" : "all"
);
const includeWorkDir = ref(false);
const includeEnvVars = ref(true);
const maskSecrets = ref(true);

function profileKey(p: DeployProfile): string {
  return `${p.server_id}::${p.env_name}`;
}

function serverNameById(id: number): string {
  return props.servers?.find((s) => s.id === id)?.name ?? `服务器 #${id}`;
}

onMounted(async () => {
  if (props.mode === "project" && props.project) {
    loading.value = true;
    try {
      const list = await api.listProfilesByProject(props.project.id);
      allProjectProfiles.value = list;
      selectedProfileKeys.value = list.map(profileKey);
    } catch (e) {
      error.value = `读取部署配置失败：${String(e)}`;
    } finally {
      loading.value = false;
    }
  }
});

const selectedLocalServices = computed<LocalService[]>(() => {
  const all = props.localServices ?? [];
  if (props.mode !== "local") return [];
  if (localScope.value === "single" && props.initialServiceId) {
    const hit = all.find((s) => s.id === props.initialServiceId);
    return hit ? [hit] : [];
  }
  if (localScope.value === "group" && props.initialGroupName !== undefined) {
    const target = props.initialGroupName.trim();
    return all.filter((s) => s.group_name.trim() === target);
  }
  return all;
});

const singleService = computed(() =>
  props.initialServiceId
    ? (props.localServices ?? []).find((s) => s.id === props.initialServiceId) ?? null
    : null
);

const groupCount = computed(() => {
  if (props.initialGroupName === undefined) return 0;
  const target = props.initialGroupName.trim();
  return (props.localServices ?? []).filter((s) => s.group_name.trim() === target).length;
});

const hasAnySensitiveEnv = computed(() =>
  selectedLocalServices.value.some((s) => hasSensitiveEnvVars(s.env_vars))
);

const selectedProfiles = computed<DeployProfile[]>(() => {
  if (props.mode === "profile") {
    return props.profile ? [props.profile] : [];
  }
  const keySet = new Set(selectedProfileKeys.value);
  return allProjectProfiles.value.filter((p) => keySet.has(profileKey(p)));
});

const shareJson = computed(() => {
  const servers = props.servers ?? [];
  if (props.mode === "project" && props.project) {
    return stringifyShareBundle(
      buildProjectShareBundle(props.project, selectedProfiles.value, servers, {
        includeLocalPath: includeLocalPath.value,
      })
    );
  }
  if (props.mode === "profile" && props.profile) {
    return stringifyShareBundle(
      buildProfileShareBundle([props.profile], servers, props.project?.name)
    );
  }
  return stringifyShareBundle(
    buildLocalServicesShareBundle(selectedLocalServices.value, {
      includeWorkDir: includeWorkDir.value,
      includeEnvVars: includeEnvVars.value,
      maskSecrets: maskSecrets.value,
    })
  );
});

const canShare = computed(() => {
  if (loading.value) return false;
  if (props.mode === "project") return !!props.project;
  if (props.mode === "profile") return !!props.profile && !!props.profile.remote_dir.trim();
  return selectedLocalServices.value.length > 0;
});

const dialogTitle = computed(() => {
  if (props.mode === "project") return `分享项目配置 — ${props.project?.name ?? ""}`;
  if (props.mode === "profile") return `分享部署配置 — ${props.project?.name ?? ""}`;
  return "分享本地运行配置";
});

const defaultFileName = computed(() => {
  if (props.mode === "project" && props.project) {
    return `${sanitizeFileName(props.project.name)}.yunsuo.json`;
  }
  if (props.mode === "profile" && props.project && props.profile) {
    return `${sanitizeFileName(props.project.name)}-${sanitizeFileName(props.profile.env_name)}.profile.yunsuo.json`;
  }
  if (localScope.value === "single" && singleService.value) {
    return `${sanitizeFileName(singleService.value.name)}.local.yunsuo.json`;
  }
  if (localScope.value === "group" && props.initialGroupName) {
    return `${sanitizeFileName(props.initialGroupName)}.local.yunsuo.json`;
  }
  return "local-services.yunsuo.json";
});

function toggleProfile(p: DeployProfile, checked: boolean) {
  const k = profileKey(p);
  if (checked) {
    if (!selectedProfileKeys.value.includes(k)) {
      selectedProfileKeys.value = [...selectedProfileKeys.value, k];
    }
  } else {
    selectedProfileKeys.value = selectedProfileKeys.value.filter((x) => x !== k);
  }
}

async function copyShareText() {
  if (!canShare.value) return;
  error.value = "";
  try {
    await navigator.clipboard.writeText(shareJson.value);
    copied.value = true;
    setTimeout(() => {
      copied.value = false;
    }, 2000);
  } catch (e) {
    error.value = `复制失败：${String(e)}`;
  }
}

async function exportFile() {
  if (!canShare.value) return;
  error.value = "";
  try {
    const ok = await exportJsonFile(defaultFileName.value, shareJson.value);
    if (ok) {
      exportedHint.value = `已导出：${defaultFileName.value}`;
      setTimeout(() => {
        exportedHint.value = "";
      }, 2600);
    }
  } catch (e) {
    error.value = `导出失败：${String(e)}`;
  }
}
</script>

<template>
  <UiDialog width="580px" @close="emit('close')">
    <template #header>
      <div style="display: flex; align-items: center; gap: 8px">
        <span class="ui-dialog-title">{{ dialogTitle }}</span>
        <span class="tag blue">
          {{ mode === "project" ? "项目 + 部署" : mode === "profile" ? "部署配置" : "本地运行" }}
        </span>
      </div>
    </template>

    <!-- 项目模式 -->
    <template v-if="mode === 'project' && project">
      <div class="safe-banner">
        <ShieldAlert :size="15" :stroke-width="2" style="flex: none" />
        <span>分享包自动剔除服务器 IP、账号、密码、私钥与 API Key，接收者导入后绑定自己的服务器即可。</span>
      </div>

      <div class="opt-row">
        <div style="flex: 1">
          <div class="o-label">包含本机项目目录路径</div>
          <div class="o-desc">关闭后对方导入时需自行选择本机目录（推荐跨电脑分享时保持关闭）</div>
        </div>
        <UiSwitch v-model="includeLocalPath" />
      </div>

      <div class="section-block">
        <div class="sec-head">
          <span>附带部署配置（{{ selectedProfiles.length }}/{{ allProjectProfiles.length }}）</span>
        </div>
        <div v-if="loading" class="sec-empty">正在读取部署配置…</div>
        <div v-else-if="allProjectProfiles.length === 0" class="sec-empty">
          该项目暂未保存任何部署配置，仅导出项目基础与构建配置。
        </div>
        <div v-else class="profile-check-list">
          <label
            v-for="p in allProjectProfiles"
            :key="profileKey(p)"
            class="profile-check-item"
          >
            <UiCheckbox
              :model-value="selectedProfileKeys.includes(profileKey(p))"
              @update:model-value="(v) => toggleProfile(p, !!v)"
            />
            <div class="pc-info">
              <div class="pc-top">
                <span class="tag blue sm">{{ p.env_name === "default" ? "默认环境" : p.env_name }}</span>
                <span class="pc-srv">{{ serverNameById(p.server_id) }}</span>
                <span v-if="p.is_prod" class="tag red sm">PROD</span>
              </div>
              <div class="pc-dir mono">{{ p.remote_dir }}</div>
            </div>
          </label>
        </div>
      </div>
    </template>

    <!-- 仅部署配置模式 -->
    <template v-else-if="mode === 'profile' && profile">
      <div class="safe-banner">
        <ShieldAlert :size="15" :stroke-width="2" style="flex: none" />
        <span>仅导出部署参数（远程目录、重启命令、健康检查等），不含服务器连接凭据。</span>
      </div>

      <div class="profile-preview-card">
        <div class="pp-row">
          <span class="pp-k">环境名称</span>
          <span class="pp-v mono">{{ profile.env_name === "default" ? "default（默认）" : profile.env_name }}</span>
        </div>
        <div class="pp-row">
          <span class="pp-k">远程目录</span>
          <span class="pp-v mono">{{ profile.remote_dir || "未填写" }}</span>
        </div>
        <div v-if="profile.jar_name" class="pp-row">
          <span class="pp-k">目标文件名</span>
          <span class="pp-v mono">{{ profile.jar_name }}</span>
        </div>
        <div v-if="profile.restart_command" class="pp-row">
          <span class="pp-k">重启命令</span>
          <span class="pp-v mono">{{ profile.restart_command }}</span>
        </div>
        <div v-if="profile.health_check_url" class="pp-row">
          <span class="pp-k">健康检查</span>
          <span class="pp-v mono">{{ profile.health_check_url }}</span>
        </div>
      </div>
    </template>

    <!-- 本地运行模式 -->
    <template v-else-if="mode === 'local'">
      <div class="scope-tabs">
        <button
          v-if="singleService"
          type="button"
          class="scope-tab"
          :class="{ active: localScope === 'single' }"
          @click="localScope = 'single'"
        >
          当前服务（{{ singleService.name }}）
        </button>
        <button
          v-if="groupCount > 0 && initialGroupName"
          type="button"
          class="scope-tab"
          :class="{ active: localScope === 'group' }"
          @click="localScope = 'group'"
        >
          当前分组（{{ initialGroupName }} · {{ groupCount }}）
        </button>
        <button
          type="button"
          class="scope-tab"
          :class="{ active: localScope === 'all' }"
          @click="localScope = 'all'"
        >
          全部服务（{{ (localServices ?? []).length }}）
        </button>
      </div>

      <div class="opt-row">
        <div style="flex: 1">
          <div class="o-label">包含本机工作目录（work_dir）</div>
          <div class="o-desc">不同电脑代码目录通常不同，建议关闭并在导入时重新指定</div>
        </div>
        <UiSwitch v-model="includeWorkDir" />
      </div>

      <div class="opt-row">
        <div style="flex: 1">
          <div class="o-label">包含环境变量（env_vars）</div>
          <div class="o-desc">关闭后将清空导出配置中的环境变量</div>
        </div>
        <UiSwitch v-model="includeEnvVars" />
      </div>

      <div v-if="includeEnvVars" class="opt-row">
        <div style="flex: 1">
          <div class="o-label">自动脱敏疑似敏感环境变量</div>
          <div class="o-desc">将包含 PASSWORD / SECRET / TOKEN / KEY 等键名的值替换为 &lt;请填写&gt;</div>
        </div>
        <UiSwitch v-model="maskSecrets" />
      </div>

      <div v-if="includeEnvVars && hasAnySensitiveEnv && !maskSecrets" class="warn-banner">
        <ShieldAlert :size="15" :stroke-width="2" style="flex: none" />
        <span>检测到环境变量中包含疑似敏感字段（如密码或密钥），当前未开启脱敏，请确认分享范围安全！</span>
      </div>
    </template>

    <!-- JSON 预览（按需展开） -->
    <div class="preview-wrap">
      <button type="button" class="preview-toggle" @click="showPreview = !showPreview">
        {{ showPreview ? "隐藏 JSON 预览" : "查看 JSON 预览" }}
      </button>
      <textarea
        v-if="showPreview"
        class="json-preview mono"
        readonly
        :value="shareJson"
      />
    </div>

    <div v-if="exportedHint" class="hint-ok">{{ exportedHint }}</div>
    <div v-if="error" class="hint-err">{{ error }}</div>

    <template #footer>
      <button class="btn ghost sm" @click="emit('close')">关闭</button>
      <button class="btn ghost sm" :disabled="!canShare" @click="exportFile">
        <Download :size="14" :stroke-width="2" />
        导出 JSON 文件
      </button>
      <button class="btn primary sm" :disabled="!canShare" @click="copyShareText">
        <Check v-if="copied" :size="14" :stroke-width="2.2" />
        <Copy v-else :size="14" :stroke-width="2" />
        {{ copied ? "已复制分享文本" : "复制分享文本" }}
      </button>
    </template>
  </UiDialog>
</template>

<style scoped>
.safe-banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 9px 12px;
  border-radius: 8px;
  font-size: 12px;
  line-height: 1.5;
  background: var(--accent-dim);
  color: var(--accent-text, var(--text));
  border: 1px solid var(--border-accent);
  margin-bottom: 12px;
}
.warn-banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 9px 12px;
  border-radius: 8px;
  font-size: 12px;
  line-height: 1.5;
  background: var(--yellow-dim, rgba(245, 158, 11, 0.14));
  color: var(--yellow);
  margin-top: 8px;
}
.opt-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 9px 0;
  border-bottom: 1px solid var(--border);
}
.o-label {
  font-size: 13px;
  font-weight: 500;
  color: var(--text);
}
.o-desc {
  font-size: 11.5px;
  color: var(--faint);
  margin-top: 2px;
}
.section-block {
  margin-top: 12px;
}
.sec-head {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--text-sub, var(--text));
  margin-bottom: 8px;
}
.sec-empty {
  font-size: 12px;
  color: var(--faint);
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--elev);
}
.profile-check-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 180px;
  overflow-y: auto;
}
.profile-check-item {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--elev);
  border: 1px solid var(--border);
  cursor: pointer;
}
.profile-check-item:hover {
  border-color: var(--border-accent);
}
.pc-info {
  flex: 1;
  min-width: 0;
}
.pc-top {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}
.pc-srv {
  font-size: 12px;
  color: var(--text);
}
.pc-dir {
  font-size: 11.5px;
  color: var(--faint);
  margin-top: 3px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.profile-preview-card {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--elev);
  border: 1px solid var(--border);
}
.pp-row {
  display: flex;
  gap: 10px;
  font-size: 12px;
}
.pp-k {
  width: 72px;
  flex: none;
  color: var(--faint);
}
.pp-v {
  flex: 1;
  min-width: 0;
  color: var(--text);
  word-break: break-all;
}
.scope-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-bottom: 10px;
}
.scope-tab {
  padding: 6px 10px;
  border-radius: 7px;
  font-size: 12px;
  border: 1px solid var(--border);
  background: var(--elev);
  color: var(--text);
  cursor: pointer;
}
.scope-tab.active {
  border-color: var(--accent);
  background: var(--accent-dim);
  color: var(--accent);
  font-weight: 500;
}
.preview-wrap {
  margin-top: 12px;
}
.preview-toggle {
  background: transparent;
  border: none;
  padding: 0;
  font-size: 12px;
  color: var(--accent);
  cursor: pointer;
}
.json-preview {
  width: 100%;
  height: 150px;
  margin-top: 6px;
  padding: 8px 10px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--bg-deep, var(--elev));
  color: var(--text);
  font-size: 11.5px;
  line-height: 1.45;
  resize: vertical;
  box-sizing: border-box;
}
.hint-ok {
  margin-top: 10px;
  padding: 7px 10px;
  border-radius: 7px;
  font-size: 12px;
  background: rgba(34, 197, 94, 0.14);
  color: var(--green);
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
