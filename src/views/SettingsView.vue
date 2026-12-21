<script setup lang="ts">
import { onMounted, ref, type Component } from "vue";
import { Bell, Info, RefreshCw, Rocket, Shield, SlidersHorizontal } from "lucide-vue-next";
import { api, autostart, isTauri } from "@/ipc";
import { useDialogs } from "@/stores/dialogs";
import { useUpdaterStore } from "@/stores/updater";
import { applyTheme } from "@/theme";
import { credStore, osName } from "@/platform";
import logoUrl from "@/assets/logo.png";
import UiSelect, { type SelectOption } from "@/components/ui/UiSelect.vue";
import UiSwitch from "@/components/ui/UiSwitch.vue";

const langOptions: SelectOption[] = [{ label: "简体中文", value: "zh-CN" }];
const hourOptions: SelectOption[] = Array.from({ length: 24 }, (_, i) => ({
  label: `${String(i).padStart(2, "0")}:00`,
  value: i,
}));

const themeOptions: SelectOption[] = [
  { label: "深色", value: "dark" },
  { label: "浅色", value: "light" },
  { label: "跟随系统", value: "system" },
];
const closeTrayOptions: SelectOption[] = [
  { label: "最小化到托盘", value: "1" },
  { label: "退出应用", value: "0" },
];
const retryOptions: SelectOption[] = [
  { label: "不重试", value: "0" },
  { label: "1 次", value: "1" },
  { label: "2 次", value: "2" },
  { label: "3 次", value: "3" },
];
const timeoutOptions: SelectOption[] = [
  { label: "5 秒", value: "5" },
  { label: "10 秒", value: "10" },
  { label: "15 秒", value: "15" },
  { label: "30 秒", value: "30" },
];

const dialogs = useDialogs();
const updater = useUpdaterStore();
const section = ref("general");
const navs: { id: string; name: string; icon: Component }[] = [
  { id: "general", name: "通用", icon: SlidersHorizontal },
  { id: "deploy", name: "部署默认值", icon: Rocket },
  { id: "notify", name: "通知", icon: Bell },
  { id: "security", name: "安全与数据", icon: Shield },
  { id: "about", name: "关于", icon: Info },
];

const theme = ref("dark");
const autoStart = ref(false);
const autoCheckUpdate = ref(true);
const closeToTray = ref(true);
const backupKeep = ref(3);
const autoHealth = ref(true);
const uploadRetry = ref("2");
const sshTimeout = ref("10");
const mavenPath = ref("");
const notifySuccess = ref(true);
const notifyFailure = ref(true);
const quietStart = ref(0);
const quietEnd = ref(0);
const logMasking = ref(true);
const cleaning = ref(false);

async function set(key: string, value: string) {
  await api.setSetting(key, value);
}

async function changeTheme(v: string) {
  theme.value = v;
  applyTheme(v);
  await set("theme", v);
}

async function changeAutostart(nextVal: boolean) {
  autoStart.value = nextVal;
  try {
    await autostart.setEnabled(autoStart.value);
  } catch (e) {
    autoStart.value = !nextVal;
    await dialogs.alert(String(e), "设置自启动失败");
  }
}

async function changeCloseToTray(v: string) {
  closeToTray.value = v === "1";
  await set("close_to_tray", v);
}

async function changeAutoCheckUpdate(nextVal: boolean) {
  autoCheckUpdate.value = nextVal;
  await set("auto_check_update", nextVal ? "1" : "0");
}

async function manualCheckUpdate() {
  await updater.checkForUpdates(false);
}

async function cleanLogs() {
  const ok = await dialogs.confirm("清理 90 天前的部署日志文件？\n历史记录会保留，仅删除过期日志文件。", { title: "清理日志" });
  if (!ok) return;
  cleaning.value = true;
  try {
    const n = await api.cleanupOldLogs(90);
    await dialogs.alert(`已清理 ${n} 个过期日志文件`, "清理完成");
  } finally {
    cleaning.value = false;
  }
}

const hours = Array.from({ length: 24 }, (_, i) => i);

onMounted(async () => {
  theme.value = await api.getSetting("theme", "dark");
  autoCheckUpdate.value = (await api.getSetting("auto_check_update", "1")) === "1";
  closeToTray.value = (await api.getSetting("close_to_tray", "1")) === "1";
  backupKeep.value = Number(await api.getSetting("default_backup_keep", "3")) || 3;
  autoHealth.value = (await api.getSetting("auto_health_check", "1")) === "1";
  uploadRetry.value = await api.getSetting("upload_retry", "2");
  sshTimeout.value = await api.getSetting("ssh_timeout", "10");
  mavenPath.value = await api.getSetting("maven_path", "");
  notifySuccess.value = (await api.getSetting("notify_success", "1")) === "1";
  notifyFailure.value = (await api.getSetting("notify_failure", "1")) === "1";
  quietStart.value = Number(await api.getSetting("quiet_start", "0"));
  quietEnd.value = Number(await api.getSetting("quiet_end", "0"));
  logMasking.value = (await api.getSetting("log_masking", "1")) === "1";
  try { autoStart.value = await autostart.isEnabled(); } catch { /* 忽略 */ }
});
</script>

<template>
  <div class="main">
    <div class="page-head">
      <div class="page-title">设置</div>
    </div>

    <div class="settings-wrap">
      <div class="settings-nav">
        <div
          v-for="n in navs"
          :key="n.id"
          class="sn-item"
          :class="{ active: section === n.id }"
          @click="section = n.id"
        >
          <component :is="n.icon" :size="17" :stroke-width="1.9" />
          {{ n.name }}
        </div>
      </div>

      <div class="settings-body">
        <!-- 通用 -->
        <div v-if="section === 'general'" class="set-card">
          <div class="set-row">
            <div><div class="r-label">主题</div><div class="r-desc">深色 / 浅色 / 跟随系统</div></div>
            <div class="r-ctrl">
              <UiSelect
                :model-value="theme"
                :options="themeOptions"
                width="140px"
                @update:model-value="(v) => { if (typeof v === 'string') changeTheme(v); }"
              />
            </div>
          </div>
          <div class="set-row">
            <div><div class="r-label">界面语言</div><div class="r-desc">更多语言后续版本支持</div></div>
            <div class="r-ctrl"><UiSelect model-value="zh-CN" :options="langOptions" width="140px" disabled /></div>
          </div>
          <div class="set-row">
            <div><div class="r-label">开机自启动</div><div class="r-desc">登录 {{ osName }} 后自动运行</div></div>
            <div class="r-ctrl"><UiSwitch :model-value="autoStart" @update:model-value="changeAutostart" /></div>
          </div>
          <div class="set-row">
            <div><div class="r-label">启动时自动检查更新</div><div class="r-desc">优先通过国内加速节点检测新版本，失败自动切换 GitHub</div></div>
            <div class="r-ctrl"><UiSwitch :model-value="autoCheckUpdate" @update:model-value="changeAutoCheckUpdate" /></div>
          </div>
          <div class="set-row">
            <div><div class="r-label">关闭主窗口时</div><div class="r-desc">部署进行中始终最小化到托盘继续执行</div></div>
            <div class="r-ctrl">
              <UiSelect
                :model-value="closeToTray ? '1' : '0'"
                :options="closeTrayOptions"
                width="156px"
                @update:model-value="(v) => { if (typeof v === 'string') changeCloseToTray(v); }"
              />
            </div>
          </div>
        </div>

        <!-- 部署默认值 -->
        <div v-if="section === 'deploy'" class="set-card">
          <div class="set-row">
            <div><div class="r-label">备份保留份数</div><div class="r-desc">新建部署配置时的默认值，每个配置可单独覆盖</div></div>
            <div class="r-ctrl">
              <input v-model.number="backupKeep" type="number" min="1" max="20" class="input mono" style="width: 90px" @change="set('default_backup_keep', String(backupKeep || 3))" />
            </div>
          </div>
          <div class="set-row">
            <div><div class="r-label">部署后自动健康检查</div><div class="r-desc">配置了检查 URL 的项目部署后自动执行</div></div>
            <div class="r-ctrl"><UiSwitch v-model="autoHealth" @change="(v) => set('auto_health_check', v ? '1' : '0')" /></div>
          </div>
          <div class="set-row">
            <div><div class="r-label">上传失败自动重试</div><div class="r-desc">SFTP 中断后的重试次数</div></div>
            <div class="r-ctrl">
              <UiSelect
                :model-value="uploadRetry"
                :options="retryOptions"
                width="116px"
                @update:model-value="(v) => { if (typeof v === 'string') { uploadRetry = v; set('upload_retry', v); } }"
              />
            </div>
          </div>
          <div class="set-row">
            <div><div class="r-label">SSH 连接超时</div><div class="r-desc">部署与回滚时建立 SSH 连接的等待上限</div></div>
            <div class="r-ctrl">
              <UiSelect
                :model-value="sshTimeout"
                :options="timeoutOptions"
                width="116px"
                @update:model-value="(v) => { if (typeof v === 'string') { sshTimeout = v; set('ssh_timeout', v); } }"
              />
            </div>
          </div>
          <div class="set-row">
            <div style="flex: 1">
              <div class="r-label">Maven 路径（可选）</div>
              <div class="r-desc">留空自动探测：PATH → MAVEN_HOME → IDEA 内置 Maven；也可填 mvn.cmd 完整路径</div>
              <input v-model="mavenPath" class="input mono" style="margin-top: 8px" placeholder="如 D:\software\IntelliJ IDEA 2026.2\plugins\maven-plugin\lib\maven3\bin\mvn.cmd" @change="set('maven_path', mavenPath.trim())" />
            </div>
          </div>
        </div>

        <!-- 通知 -->
        <div v-if="section === 'notify'" class="set-card">
          <div class="set-row">
            <div><div class="r-label">部署/回滚成功通知</div><div class="r-desc">任务完成时发送 {{ osName }} 桌面通知</div></div>
            <div class="r-ctrl"><UiSwitch v-model="notifySuccess" @change="(v) => set('notify_success', v ? '1' : '0')" /></div>
          </div>
          <div class="set-row">
            <div><div class="r-label">部署/回滚失败通知</div><div class="r-desc">失败时及时提醒，便于快速回滚</div></div>
            <div class="r-ctrl"><UiSwitch v-model="notifyFailure" @change="(v) => set('notify_failure', v ? '1' : '0')" /></div>
          </div>
          <div class="set-row">
            <div><div class="r-label">通知免打扰时段</div><div class="r-desc">起止相同 = 关闭；时段内仅记录不弹通知</div></div>
            <div class="r-ctrl" style="display: flex; gap: 6px; align-items: center">
              <UiSelect
                :model-value="quietStart"
                :options="hourOptions"
                width="92px"
                @update:model-value="(v) => { if (typeof v === 'number') { quietStart = v; set('quiet_start', String(v)); } }"
              />
              <span style="color: var(--faint)">至</span>
              <UiSelect
                :model-value="quietEnd"
                :options="hourOptions"
                width="92px"
                @update:model-value="(v) => { if (typeof v === 'number') { quietEnd = v; set('quiet_end', String(v)); } }"
              />
            </div>
          </div>
        </div>

        <!-- 安全与数据 -->
        <div v-if="section === 'security'" class="set-card">
          <div class="set-row">
            <div><div class="r-label">凭据存储</div><div class="r-desc">密码与私钥口令保存在 {{ credStore }}，不落明文盘</div></div>
            <div class="r-ctrl"><span class="tag green">已启用</span></div>
          </div>
          <div class="set-row">
            <div><div class="r-label">日志敏感信息脱敏</div><div class="r-desc">密码等字符串在日志中替换为 ***</div></div>
            <div class="r-ctrl"><UiSwitch v-model="logMasking" @change="(v) => set('log_masking', v ? '1' : '0')" /></div>
          </div>
          <div class="set-row">
            <div><div class="r-label">日志保存目录</div><div class="r-desc mono" style="font-size: 11px">%APPDATA%\com.deploypilot.app\logs</div></div>
            <div class="r-ctrl"><button class="btn ghost sm" @click="api.openLogDir()">打开目录</button></div>
          </div>
          <div class="set-row">
            <div><div class="r-label">清理过期日志</div><div class="r-desc">删除 90 天前的日志文件，历史记录保留</div></div>
            <div class="r-ctrl"><button class="btn ghost sm" :disabled="cleaning" @click="cleanLogs">{{ cleaning ? "清理中…" : "立即清理" }}</button></div>
          </div>
        </div>

        <!-- 关于 -->
        <div v-if="section === 'about'" class="set-card about-box">
          <div class="a-mark">
            <img :src="logoUrl" alt="云梭" />
          </div>
          <div style="font-size: 17px; font-weight: 700">云梭 <span class="mono" style="color: var(--cyan); font-weight: 600; font-size: 12px">v{{ updater.currentVersion }}</span></div>
          <div style="font-size: 12.5px; color: var(--muted); margin-top: 6px">一键打包部署 · 让发版像穿梭一样快</div>
          <div style="font-size: 12px; color: var(--faint); margin-top: 10px">Tauri 2 · Rust · Vue 3　|　{{ isTauri ? "桌面应用" : "浏览器调试模式" }}</div>

          <div class="about-update">
            <button
              v-if="updater.hasUpdate"
              class="btn primary sm"
              @click="updater.openModal()"
            >
              发现新版本 v{{ updater.updateInfo?.version }}，立即更新
            </button>
            <button
              v-else
              class="btn ghost sm"
              :disabled="updater.isBusy"
              @click="manualCheckUpdate"
            >
              <RefreshCw :size="13" :class="{ 'about-spin': updater.status === 'checking' }" />
              {{ updater.status === "checking" ? "正在检查更新…" : "检查更新" }}
            </button>
            <div v-if="updater.status === 'latest'" class="about-update-tip ok">
              当前已是最新版本{{ updater.lastCheckedAt ? `（${updater.lastCheckedAt} 已检查）` : "" }}
            </div>
            <div v-else-if="updater.status === 'error' && updater.errorMessage" class="about-update-tip err">
              {{ updater.errorMessage }}
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.settings-wrap { display: flex; gap: 22px; flex: 1; min-height: 0; }
.settings-nav { width: 168px; flex: none; display: flex; flex-direction: column; gap: 4px; }
.sn-item {
  position: relative;
  display: flex; align-items: center; gap: 10px; padding: 10px 14px;
  border-radius: 8px; border: 1px solid transparent; font-size: 13.5px; color: var(--muted); cursor: pointer;
  transition: background 0.14s var(--ease), border-color 0.14s var(--ease), color 0.14s var(--ease);
}
.sn-item:hover { background: var(--hover); color: var(--text); }
.sn-item.active {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
  color: var(--text);
  font-weight: 600;
}
.sn-item.active:hover {
  background: var(--cyan-dim);
  border-color: var(--cyan);
}
.sn-item.active::before {
  content: "";
  position: absolute;
  left: -1px;
  top: 8px;
  bottom: 8px;
  width: 3px;
  border-radius: 0 3px 3px 0;
  background: var(--cyan);
  box-shadow: 0 0 8px var(--cyan-glow);
}
.settings-body { flex: 1; max-width: 680px; }
.set-card { background: var(--panel); border: 1px solid var(--border); border-radius: 12px; padding: 8px 20px; }
.set-row { display: flex; align-items: center; gap: 16px; padding: 16px 0; border-bottom: 1px solid var(--border); }
.set-row:last-child { border-bottom: none; }
.set-row .r-label { font-size: 13.5px; font-weight: 600; }
.set-row .r-desc { font-size: 12px; color: var(--faint); margin-top: 3px; }
.set-row .r-ctrl { margin-left: auto; flex: none; }
.about-box { text-align: center; padding: 40px 20px; }
.about-box .a-mark {
  width: 64px; height: 64px; border-radius: 18px;
  margin: 0 auto 16px; display: flex; align-items: center; justify-content: center;
  overflow: hidden;
}
.about-box .a-mark img { width: 100%; height: 100%; display: block; }
.about-update {
  margin-top: 22px;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
}
.about-update-tip {
  font-size: 12px;
  max-width: 420px;
  line-height: 1.5;
  word-break: break-word;
}
.about-update-tip.ok { color: var(--green); }
.about-update-tip.err { color: var(--red); }
.about-spin { animation: aboutSpin 1s linear infinite; }
@keyframes aboutSpin {
  from { transform: rotate(0deg); }
  to { transform: rotate(360deg); }
}
</style>