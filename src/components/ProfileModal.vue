<script setup lang="ts">
import { computed, onMounted, reactive, ref } from "vue";
import { api } from "@/ipc";
import { useAppStore } from "@/stores/app";
import { effectiveDeployMode, type DeployProfile, type Project } from "@/ipc/types";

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
const error = ref("");

onMounted(async () => {
  if (!props.profile) {
    form.backup_keep = Number(await api.getSetting("default_backup_keep", "3")) || 3;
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
  <div class="overlay">
    <div class="modal">
      <div class="m-title">
        部署配置 — {{ project.name }}
        <span class="tag blue" style="vertical-align: 2px">{{ envName === "default" ? "默认环境" : envName }}</span>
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
          <input v-model="form.restart_command" class="input mono" :placeholder="defaults.restart || '如：systemctl restart my-service'" />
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
        <div>
          <div class="p-label">自动剥离单层顶层目录</div>
          <div class="p-desc">压缩包内仅有一个顶层目录（如 dist/index.html）时自动去除外层，防止多套一层目录导致 404</div>
        </div>
        <button class="toggle" :class="{ on: form.strip_root }" @click="form.strip_root = !form.strip_root"></button>
      </div>

      <div class="prod-row">
        <div>
          <div class="p-label">生产环境标记</div>
          <div class="p-desc">开启后每次部署前弹窗二次确认，防止误操作线上服务</div>
        </div>
        <button class="toggle" :class="{ on: form.is_prod }" @click="form.is_prod = !form.is_prod"></button>
      </div>

      <div v-if="error" class="m-error">{{ error }}</div>
      <div class="m-actions">
        <button class="btn ghost" @click="emit('close')">取消</button>
        <button class="btn primary" :disabled="saving" @click="save">{{ saving ? "保存中…" : "保存配置" }}</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.prod-row {
  display: flex; align-items: center; gap: 12px; margin-top: 14px;
  padding: 12px 14px; background: var(--elev); border: 1px solid var(--border); border-radius: 10px;
}
.prod-row .p-label { font-size: 13.5px; font-weight: 600; }
.prod-row .p-desc { font-size: 11.5px; color: var(--faint); margin-top: 2px; }
.prod-row .toggle { margin-left: auto; flex: none; }
</style>
