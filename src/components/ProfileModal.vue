<script setup lang="ts">
import { computed, onMounted, reactive, ref } from "vue";
import { Share2, Upload } from "lucide-vue-next";
import { api } from "@/ipc";
import { useAppStore } from "@/stores/app";
import {
  effectiveDeployMode,
  type DeployProfile,
  type Project,
  type SuggestedProfileResult,
} from "@/ipc/types";
import type { SharedDeployProfile } from "@/utils/configShare";
import UiDialog from "@/components/ui/UiDialog.vue";
import UiSwitch from "@/components/ui/UiSwitch.vue";
import UiSelect, { type SelectOption } from "@/components/ui/UiSelect.vue";
import ConfigShareModal from "@/components/ConfigShareModal.vue";
import ConfigImportModal from "@/components/ConfigImportModal.vue";

const props = defineProps<{ project: Project; serverId: number; envName: string; profile: DeployProfile | null }>();
const emit = defineEmits<{ (e: "close"): void; (e: "saved", p: DeployProfile): void }>();

const store = useAppStore();
const isBt = computed(() => store.servers.find((s) => s.id === props.serverId)?.server_type === "bt");
const deployMode = computed(() => effectiveDeployMode(props.project));
const defaults = computed(() => {
  if (props.project.type === "java") {
    return {
      restart: `${isBt.value ? "" : "sudo "}systemctl restart ${props.project.name}`,
      health: "http://127.0.0.1:8080/actuator/health",
      targetName: props.project.source_type === "package" ? "" : "app.jar",
    };
  }
  if (deployMode.value === "extract") {
    return {
      restart: isBt.value ? "" : "sudo systemctl reload nginx",
      health: "",
      targetName: "",
    };
  }
  return { restart: "", health: "", targetName: "" };
});

const form = reactive({
  remote_dir: props.profile?.remote_dir ?? "",
  site_dir: props.profile?.site_dir ?? "current",
  jar_name: props.profile?.jar_name ?? defaults.value.targetName,
  restart_command: props.profile?.restart_command ?? defaults.value.restart,
  health_check_url: props.profile?.health_check_url ?? defaults.value.health,
  backup_keep: props.profile?.backup_keep ?? 3,
  is_prod: props.profile?.is_prod ?? false,
  strip_root: props.profile?.strip_root ?? true,
  log_path: props.profile?.log_path ?? "",
});
const saving = ref(false);
const probing = ref(false);
const showShare = ref(false);
const showImport = ref(false);
const suggestInfo = ref<SuggestedProfileResult | null>(null);

const draftProfile = computed<DeployProfile>(() => ({
  project_id: props.project.id,
  server_id: props.serverId,
  env_name: props.envName,
  remote_dir: form.remote_dir.trim(),
  site_dir: form.site_dir.trim() || "current",
  jar_name: form.jar_name.trim(),
  restart_command: form.restart_command.trim(),
  health_check_url: form.health_check_url.trim(),
  backup_keep: Number(form.backup_keep) || 3,
  is_prod: form.is_prod,
  strip_root: form.strip_root,
  log_path: form.log_path.trim(),
}));

function applyImportedProfile(p: SharedDeployProfile) {
  form.remote_dir = p.remote_dir;
  form.site_dir = p.site_dir || "current";
  form.jar_name = p.jar_name;
  form.restart_command = p.restart_command;
  form.health_check_url = p.health_check_url;
  form.backup_keep = Number(p.backup_keep) || 3;
  form.is_prod = p.is_prod;
  form.strip_root = p.strip_root;
  form.log_path = p.log_path;
}
const selectedCandidateIdx = ref<number>(0);
const error = ref("");

const candidateOptions = computed<SelectOption[]>(() =>
  (suggestInfo.value?.candidates ?? []).map((c, idx) => ({
    label: c.label,
    value: idx,
    sub: c.detail,
  }))
);

function onCandidateSelect(val: string | number | null) {
  if (typeof val !== "number") return;
  const c = suggestInfo.value?.candidates[val];
  if (!c) return;
  selectedCandidateIdx.value = val;
  form.remote_dir = c.remote_dir;
  form.site_dir = c.site_dir || "current";
  form.jar_name = c.jar_name;
  form.restart_command = c.restart_command;
  form.log_path = c.log_path;
}

async function autoDetectProfile() {
  probing.value = true;
  error.value = "";
  try {
    const res = await api.suggestDeployProfile({
      server_id: props.serverId,
      project_name: props.project.name,
      type: props.project.type,
      deploy_mode: deployMode.value,
      source_type: props.project.source_type,
    });
    suggestInfo.value = res;
    const matchedIdx = res.candidates.findIndex(
      (c) => c.remote_dir === res.remote_dir && c.jar_name === res.jar_name
    );
    selectedCandidateIdx.value = matchedIdx >= 0 ? matchedIdx : 0;
    form.remote_dir = res.remote_dir;
    form.site_dir = res.site_dir || "current";
    form.jar_name = res.jar_name;
    form.restart_command = res.restart_command;
    form.health_check_url = res.health_check_url;
    form.backup_keep = res.backup_keep;
    form.is_prod = res.is_prod;
    form.strip_root = res.strip_root;
    form.log_path = res.log_path;
  } catch (e) {
    error.value = `智能探测失败：${String(e)}`;
  } finally {
    probing.value = false;
  }
}

onMounted(async () => {
  if (!props.profile) {
    form.backup_keep = Number(await api.getSetting("default_backup_keep", "3")) || 3;
    // 新建配置时自动探测目标服务器并智能填充，免去手动填写
    await autoDetectProfile();
  }
});

async function save() {
  error.value = "";
  if (!form.remote_dir.trim().startsWith("/")) {
    error.value = "远程目录必须是绝对路径（以 / 开头）";
    return;
  }
  saving.value = true;
  try {
    const p = await api.saveProfile({
      project_id: props.project.id,
      server_id: props.serverId,
      env_name: props.envName,
      remote_dir: form.remote_dir.trim(),
      site_dir: form.site_dir.trim() || "current",
      jar_name: form.jar_name.trim(),
      restart_command: form.restart_command.trim(),
      health_check_url: form.health_check_url.trim(),
      backup_keep: Number(form.backup_keep) || 3,
      is_prod: form.is_prod,
      strip_root: form.strip_root,
      log_path: form.log_path.trim(),
    });
    emit("saved", p);
    emit("close");
  } catch (e) {
    error.value = String(e);
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <UiDialog width="580px" @close="emit('close')">
    <template #header>
      <div style="display: flex; align-items: center; gap: 8px">
        <span class="ui-dialog-title">部署配置 — {{ project.name }}</span>
        <span class="tag blue">{{ envName === "default" ? "默认环境" : envName }}</span>
      </div>
    </template>
    <div class="auto-banner">
      <div class="auto-banner-top">
        <div class="auto-banner-body">
          <div class="auto-banner-title">
            {{
              probing
                ? "正在扫描服务器上的真实站点、运行中服务与目录…"
                : suggestInfo
                  ? suggestInfo.summary
                  : "不懂配置？可一键扫描服务器真实站点与服务，点选自动填写"
            }}
          </div>
          <div v-if="suggestInfo && suggestInfo.notes.length > 0" class="auto-banner-notes">
            <div v-for="(note, idx) in suggestInfo.notes" :key="idx">{{ note }}</div>
          </div>
        </div>
        <button
          type="button"
          class="btn ghost sm"
          :disabled="probing"
          @click="autoDetectProfile"
        >
          {{ probing ? "扫描中" : "扫描服务器" }}
        </button>
      </div>
      <div v-if="candidateOptions.length > 0" class="auto-banner-picker">
        <label class="auto-picker-label">从服务器选择部署位置（共 {{ candidateOptions.length }} 项）</label>
        <UiSelect
          :model-value="selectedCandidateIdx"
          :options="candidateOptions"
          placeholder="选择服务器上的真实站点或运行中服务…"
          @change="onCandidateSelect"
        />
      </div>
    </div>

    <div class="form-grid">
        <div class="field full">
          <label>远程目录 <span class="req">*</span></label>
          <input v-model="form.remote_dir" class="input mono" placeholder="/var/www/myapp 或 /opt/order-service" />
          <div class="hint">
            {{
              deployMode === "file"
                ? "产物将部署到该目录下，自动备份存放在 目录/.backups/"
                : "自动备份存放在 目录/.backups/，目标子目录名见下方"
            }}
          </div>
        </div>

        <template v-if="deployMode === 'extract'">
          <div class="field full">
            <label>目标子目录名 <span class="req">*</span></label>
            <input v-model="form.site_dir" class="input mono" placeholder="current" />
            <div class="hint">
              产物解压并原子替换到 远程目录/{{ form.site_dir || "current" }}；仅限字母、数字、. _ -
            </div>
          </div>
        </template>

        <template v-else>
          <div class="field full">
            <label>远程目标文件名（可选）</label>
            <input v-model="form.jar_name" class="input mono" placeholder="留空沿用本地包原名，或固定为 app.jar / server" />
            <div class="hint">
              {{
                form.jar_name.trim()
                  ? `将统一部署为 远程目录/${form.jar_name.trim()}（本地包带版本号也能稳定覆盖）；仅限 ASCII 字母、数字、. _ -`
                  : "留空时保留本地上传包的原始文件名；若原文件名含中文或空格，请在此填写安全英文名"
              }}
            </div>
          </div>
        </template>

        <div class="field full">
          <label>重启命令（可选）</label>
          <textarea
            v-model="form.restart_command"
            class="input mono"
            rows="3"
            :placeholder="defaults.restart || '如：systemctl restart my-service'"
          ></textarea>
          <div v-if="deployMode === 'file' && project.type === 'java' && !form.restart_command.trim()" class="hint" style="color: var(--yellow)">
            未填写重启命令：替换文件后将不会自动重启服务（适合 .war 热部署或仅同步文件场景）
          </div>
          <div v-else class="hint">
            {{
              isBt
                ? "宝塔模式以 root 执行，无需 sudo；备份目录请放在站点根目录之外，避免被公网下载"
                : "需要 sudo 时请为目标命令配置 NOPASSWD，工具不支持交互式输入 sudo 密码"
            }}
          </div>
        </div>

        <div class="field full">
          <label>运行日志路径（可选）</label>
          <input v-model="form.log_path" class="input mono" placeholder="如：/opt/order-service/logs/app.log 或 journalctl:order-service" />
          <div class="hint">配置后可在项目页和服务器监控页一键直达日志；留空时支持自动嗅探项目目录与进程日志</div>
        </div>
        <div class="field full">
          <label>健康检查 URL（可选）</label>
          <input v-model="form.health_check_url" class="input mono" :placeholder="defaults.health || 'https://example.com'" />
          <div class="hint">部署后在服务器上用 curl 检查，HTTP 2xx/3xx 视为通过；失败会提示回滚</div>
        </div>
        <div class="field">
          <label>备份保留份数</label>
          <input v-model.number="form.backup_keep" class="input mono" type="number" min="1" max="20" />
        </div>
      </div>

      <div v-if="deployMode === 'extract'" class="prod-row">
        <div style="flex: 1">
          <div class="p-label">自动剥离单层顶层目录</div>
          <div class="p-desc">压缩包内仅有一个顶层目录（如 dist/index.html）时自动去除外层，防止多套一层目录导致 404</div>
        </div>
        <UiSwitch v-model="form.strip_root" />
      </div>

      <div class="prod-row">
        <div style="flex: 1">
          <div class="p-label">生产环境标记</div>
          <div class="p-desc">开启后每次部署前弹窗二次确认，防止误操作线上服务</div>
        </div>
        <UiSwitch v-model="form.is_prod" />
      </div>

      <div v-if="error" style="margin-top: 12px; padding: 8px 12px; border-radius: 7px; font-size: 12px; background: var(--red-dim); color: var(--red)">{{ error }}</div>
    <template #footer>
      <div style="display: flex; align-items: center; gap: 8px; margin-right: auto">
        <button type="button" class="btn ghost sm" @click="showImport = true">
          <Upload :size="14" :stroke-width="2" />
          导入
        </button>
        <button
          type="button"
          class="btn ghost sm"
          :disabled="!form.remote_dir.trim()"
          @click="showShare = true"
        >
          <Share2 :size="14" :stroke-width="2" />
          分享
        </button>
      </div>
      <button class="btn ghost sm" @click="emit('close')">取消</button>
      <button class="btn primary sm" :disabled="saving" @click="save">{{ saving ? "保存中…" : "保存配置" }}</button>
    </template>
  </UiDialog>
  <ConfigShareModal
    v-if="showShare"
    mode="profile"
    :project="project"
    :profile="draftProfile"
    :servers="store.servers"
    @close="showShare = false"
  />
  <ConfigImportModal
    v-if="showImport"
    mode="profile"
    :servers="store.servers"
    @close="showImport = false"
    @imported-profile="applyImportedProfile"
  />
</template>

<style scoped>
.auto-banner {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  margin-bottom: 14px;
  border-radius: 8px;
  background: var(--elev);
  border: 1px solid var(--border-accent);
}
.auto-banner-top {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}
.auto-banner-picker {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding-top: 6px;
  border-top: 1px solid var(--border);
}
.auto-picker-label {
  font-size: 11.5px;
  color: var(--muted);
  font-weight: 500;
}
.auto-banner-body {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  flex: 1;
}
.auto-banner-title {
  font-size: 12px;
  font-weight: 600;
  color: var(--text);
  line-height: 1.45;
}
.auto-banner-notes {
  font-size: 11.5px;
  color: var(--muted);
  line-height: 1.45;
}
.prod-row {
  display: flex; align-items: center; gap: 12px; margin-top: 14px;
  padding: 12px 14px; background: var(--elev); border: 1px solid var(--border); border-radius: 10px;
}
.prod-row .p-label { font-size: 13.5px; font-weight: 600; }
.prod-row .p-desc { font-size: 11.5px; color: var(--faint); margin-top: 2px; }
.prod-row .toggle { margin-left: auto; flex: none; }
</style>
