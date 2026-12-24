<script setup lang="ts">
import { computed, onMounted, ref, type Component } from "vue";
import {
  Bell,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Download,
  History,
  Info,
  RefreshCw,
  Rocket,
  RotateCw,
  Shield,
  SlidersHorizontal,
  Sparkles,
  XCircle,
} from "lucide-vue-next";
import { api, autostart, isTauri } from "@/ipc";
import { useDialogs } from "@/stores/dialogs";
import { useUpdaterStore } from "@/stores/updater";
import { applyTheme } from "@/theme";
import { credStore, isMac, osName } from "@/platform";
import { CHANGELOG_ENTRIES, findChangelogByVersion } from "@/utils/changelog";
import logoUrl from "@/assets/logo.png";
import ReleaseNotesView from "@/components/ReleaseNotesView.vue";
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
const desktopNotifyModeOptions: SelectOption[] = [
  { label: "始终发送（推荐）", value: "always" },
  { label: "仅后台 / 托盘时", value: "background" },
  { label: "关闭系统通知", value: "off" },
];
const notifySoundModeOptions: SelectOption[] = [
  { label: "系统默认提示音", value: "default" },
  { label: "柔和提示音", value: "gentle" },
  { label: "静音", value: "silent" },
];

const dialogs = useDialogs();
const updater = useUpdaterStore();
const section = ref("general");
const navs: { id: string; name: string; icon: Component }[] = [
  { id: "general", name: "通用", icon: SlidersHorizontal },
  { id: "deploy", name: "部署默认值", icon: Rocket },
  { id: "notify", name: "通知", icon: Bell },
  { id: "security", name: "安全与数据", icon: Shield },
  { id: "changelog", name: "更新日志", icon: History },
  { id: "about", name: "关于", icon: Info },
];

/** 更新日志视图模式：current=当前版本，all=全部历史版本 */
const changelogTab = ref<"current" | "all">("current");
/** 全部历史版本模式下处于展开状态的版本号集合（默认展开最新 2 个版本） */
const expandedVersions = ref<Set<string>>(
  new Set(CHANGELOG_ENTRIES.slice(0, 2).map((item) => item.version))
);

const currentChangelog = computed(
  () => findChangelogByVersion(updater.currentVersion) ?? CHANGELOG_ENTRIES[0] ?? null
);

const allExpanded = computed(
  () =>
    CHANGELOG_ENTRIES.length > 0 &&
    CHANGELOG_ENTRIES.every((entry) => expandedVersions.value.has(entry.version))
);

function toggleVersionExpand(version: string) {
  const next = new Set(expandedVersions.value);
  if (next.has(version)) {
    next.delete(version);
  } else {
    next.add(version);
  }
  expandedVersions.value = next;
}

function toggleExpandAllVersions() {
  if (allExpanded.value) {
    expandedVersions.value = new Set(CHANGELOG_ENTRIES.slice(0, 1).map((item) => item.version));
  } else {
    expandedVersions.value = new Set(CHANGELOG_ENTRIES.map((item) => item.version));
  }
}

function isCurrentVersion(version: string): boolean {
  return version === updater.currentVersion.trim().replace(/^v/i, "");
}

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
const notifyDesktopMode = ref("always");
const notifySoundMode = ref("default");
const notifyFlashTaskbar = ref(true);
const quietStart = ref(0);
const quietEnd = ref(0);
const logMasking = ref(true);
const cleaning = ref(false);
const testingNotify = ref<"success" | "error" | null>(null);

const isInQuietHours = computed(() => {
  if (quietStart.value === quietEnd.value) return false;
  const h = new Date().getHours();
  return quietStart.value < quietEnd.value
    ? h >= quietStart.value && h < quietEnd.value
    : h >= quietStart.value || h < quietEnd.value;
});

const quietStatusText = computed(() => {
  if (quietStart.value === quietEnd.value) return "已关闭";
  const range = `${String(quietStart.value).padStart(2, "0")}:00 - ${String(quietEnd.value).padStart(2, "0")}:00`;
  return isInQuietHours.value ? `${range} 生效中` : range;
});

async function sendTestNotify(kind: "success" | "error") {
  if (!isTauri) {
    await dialogs.alert("浏览器调试模式下无法弹出系统桌面通知，请在桌面端测试。", "提示");
    return;
  }
  testingNotify.value = kind;
  try {
    await api.sendTestNotification(kind);
  } catch (e) {
    await dialogs.alert(String(e), "发送系统桌面通知失败");
  } finally {
    testingNotify.value = null;
  }
}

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
  // 并发拉取所有设置项，替代原先 16 次串行 IPC 往返
  const [
    vTheme,
    vAutoCheck,
    vCloseTray,
    vBackupKeep,
    vAutoHealth,
    vUploadRetry,
    vSshTimeout,
    vMavenPath,
    vNotifySuccess,
    vNotifyFailure,
    vNotifyDesktopMode,
    vNotifySoundMode,
    vNotifyFlashTaskbar,
    vQuietStart,
    vQuietEnd,
    vLogMasking,
    vAutoStart,
  ] = await Promise.all([
    api.getSetting("theme", "dark"),
    api.getSetting("auto_check_update", "1"),
    api.getSetting("close_to_tray", "1"),
    api.getSetting("default_backup_keep", "3"),
    api.getSetting("auto_health_check", "1"),
    api.getSetting("upload_retry", "2"),
    api.getSetting("ssh_timeout", "10"),
    api.getSetting("maven_path", ""),
    api.getSetting("notify_success", "1"),
    api.getSetting("notify_failure", "1"),
    api.getSetting("notify_desktop_mode", "always"),
    api.getSetting("notify_sound_mode", "default"),
    api.getSetting("notify_flash_taskbar", "1"),
    api.getSetting("quiet_start", "0"),
    api.getSetting("quiet_end", "0"),
    api.getSetting("log_masking", "1"),
    autostart.isEnabled().catch(() => false),
  ]);
  theme.value = vTheme;
  autoCheckUpdate.value = vAutoCheck === "1";
  closeToTray.value = vCloseTray === "1";
  backupKeep.value = Number(vBackupKeep) || 3;
  autoHealth.value = vAutoHealth === "1";
  uploadRetry.value = vUploadRetry;
  sshTimeout.value = vSshTimeout;
  mavenPath.value = vMavenPath;
  notifySuccess.value = vNotifySuccess === "1";
  notifyFailure.value = vNotifyFailure === "1";
  notifyDesktopMode.value = vNotifyDesktopMode;
  notifySoundMode.value = vNotifySoundMode;
  notifyFlashTaskbar.value = vNotifyFlashTaskbar === "1";
  quietStart.value = Number(vQuietStart);
  quietEnd.value = Number(vQuietEnd);
  logMasking.value = vLogMasking === "1";
  autoStart.value = vAutoStart;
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
            <div><div class="r-label">启动时自动检查并静默下载更新</div><div class="r-desc">发现新版本后自动在后台静默下载，完成后在右上角提示重启更新</div></div>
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
              <div class="r-desc">
                留空自动探测：PATH → MAVEN_HOME → IDEA 内置 Maven；也可填 {{ isMac ? "mvn" : "mvn.cmd" }} 完整路径
              </div>
              <input
                v-model="mavenPath"
                class="input mono"
                style="margin-top: 8px"
                :placeholder="isMac ? '如 /opt/homebrew/bin/mvn 或 /Applications/IntelliJ IDEA.app/.../bin/mvn' : '如 D:\\software\\IntelliJ IDEA 2026.2\\plugins\\maven-plugin\\lib\\maven3\\bin\\mvn.cmd'"
                @change="set('maven_path', mavenPath.trim())"
              />
            </div>
          </div>
        </div>

        <!-- 通知 -->
        <div v-if="section === 'notify'" class="notify-stack">
          <div class="set-card">
            <div class="set-row">
              <div>
                <div class="r-label">部署 / 打包 / 回滚成功通知</div>
                <div class="r-desc">任务顺利完成时发送 {{ osName }} 系统桌面通知，支持点击直达项目或打开产物目录</div>
              </div>
              <div class="r-ctrl">
                <UiSwitch v-model="notifySuccess" @change="(v) => set('notify_success', v ? '1' : '0')" />
              </div>
            </div>
            <div class="set-row">
              <div>
                <div class="r-label">部署 / 打包 / 回滚失败通知</div>
                <div class="r-desc">标明失败阶段与报错摘要并延长停留时间，点击可直接查看日志或回滚</div>
              </div>
              <div class="r-ctrl">
                <UiSwitch v-model="notifyFailure" @change="(v) => set('notify_failure', v ? '1' : '0')" />
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="set-row">
              <div>
                <div class="r-label">系统通知触发时机</div>
                <div class="r-desc">可选择始终发送，或仅在窗口最小化 / 隐藏到托盘时发送</div>
              </div>
              <div class="r-ctrl">
                <UiSelect
                  :model-value="notifyDesktopMode"
                  :options="desktopNotifyModeOptions"
                  width="176px"
                  @update:model-value="
                    (v) => {
                      if (typeof v === 'string') {
                        notifyDesktopMode = v;
                        set('notify_desktop_mode', v);
                      }
                    }
                  "
                />
              </div>
            </div>

            <div class="set-row">
              <div>
                <div class="r-label">系统通知提示音</div>
                <div class="r-desc">使用 {{ osName }} 原生通知音效（失败通知默认采用更醒目的提醒音）</div>
              </div>
              <div class="r-ctrl">
                <UiSelect
                  :model-value="notifySoundMode"
                  :options="notifySoundModeOptions"
                  width="160px"
                  @update:model-value="
                    (v) => {
                      if (typeof v === 'string') {
                        notifySoundMode = v;
                        set('notify_sound_mode', v);
                      }
                    }
                  "
                />
              </div>
            </div>

            <div class="set-row">
              <div>
                <div class="r-label">{{ isMac ? "后台 Dock 图标跳动提醒" : "后台任务栏高亮提醒" }}</div>
                <div class="r-desc">
                  {{ isMac ? "窗口未聚焦时弹跳 Dock 图标，避免专注模式下漏看结果" : "窗口未聚焦时闪烁任务栏图标，避免系统勿扰模式漏看结果" }}
                </div>
              </div>
              <div class="r-ctrl">
                <UiSwitch
                  v-model="notifyFlashTaskbar"
                  @change="(v) => set('notify_flash_taskbar', v ? '1' : '0')"
                />
              </div>
            </div>

            <div class="set-row">
              <div>
                <div class="r-label">
                  通知免打扰时段
                  <span class="notify-quiet-pill" :class="{ active: isInQuietHours }">
                    {{ quietStatusText }}
                  </span>
                </div>
                <div class="r-desc">起止相同 = 关闭；时段内仅记录部署历史，不弹系统通知</div>
              </div>
              <div class="r-ctrl" style="display: flex; gap: 6px; align-items: center">
                <UiSelect
                  :model-value="quietStart"
                  :options="hourOptions"
                  width="92px"
                  @update:model-value="
                    (v) => {
                      if (typeof v === 'number') {
                        quietStart = v;
                        set('quiet_start', String(v));
                      }
                    }
                  "
                />
                <span style="color: var(--faint)">至</span>
                <UiSelect
                  :model-value="quietEnd"
                  :options="hourOptions"
                  width="92px"
                  @update:model-value="
                    (v) => {
                      if (typeof v === 'number') {
                        quietEnd = v;
                        set('quiet_end', String(v));
                      }
                    }
                  "
                />
              </div>
            </div>
          </div>

          <div class="set-card">
            <div class="set-row">
              <div>
                <div class="r-label">系统桌面通知测试</div>
                <div class="r-desc">立即发送一条真实系统通知，验证图标、排版、提示音与按钮交互</div>
              </div>
              <div class="r-ctrl notify-test-btns">
                <button
                  type="button"
                  class="btn ghost sm"
                  :disabled="testingNotify !== null"
                  @click="sendTestNotify('success')"
                >
                  <CheckCircle2 :size="13" :stroke-width="2" style="color: var(--green)" />
                  测试成功通知
                </button>
                <button
                  type="button"
                  class="btn ghost sm"
                  :disabled="testingNotify !== null"
                  @click="sendTestNotify('error')"
                >
                  <XCircle :size="13" :stroke-width="2" style="color: var(--red)" />
                  测试失败通知
                </button>
              </div>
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
            <div>
              <div class="r-label">日志保存目录</div>
              <div class="r-desc mono" style="font-size: 11px">
                {{ isMac ? "~/Library/Application Support/com.deploypilot.app/logs" : "%APPDATA%\\com.deploypilot.app\\logs" }}
              </div>
            </div>
            <div class="r-ctrl"><button class="btn ghost sm" @click="api.openLogDir()">打开目录</button></div>
          </div>
          <div class="set-row">
            <div><div class="r-label">清理过期日志</div><div class="r-desc">删除 90 天前的日志文件，历史记录保留</div></div>
            <div class="r-ctrl"><button class="btn ghost sm" :disabled="cleaning" @click="cleanLogs">{{ cleaning ? "清理中…" : "立即清理" }}</button></div>
          </div>
        </div>

        <!-- 更新日志 -->
        <div v-if="section === 'changelog'" class="cl-wrap">
          <div class="cl-toolbar">
            <div class="cl-tabs">
              <button
                type="button"
                class="cl-tab"
                :class="{ active: changelogTab === 'current' }"
                @click="changelogTab = 'current'"
              >
                当前版本 <span class="mono cl-tab-ver">v{{ updater.currentVersion }}</span>
              </button>
              <button
                type="button"
                class="cl-tab"
                :class="{ active: changelogTab === 'all' }"
                @click="changelogTab = 'all'"
              >
                全部历史版本 <span class="mono cl-tab-cnt">{{ CHANGELOG_ENTRIES.length }}</span>
              </button>
            </div>
            <button
              v-if="changelogTab === 'all' && CHANGELOG_ENTRIES.length > 1"
              type="button"
              class="btn ghost sm"
              @click="toggleExpandAllVersions"
            >
              {{ allExpanded ? "仅保留最新展开" : "全部展开" }}
            </button>
          </div>

          <!-- 若检测到待更新的新版本，顶部展示快捷卡片 -->
          <div v-if="updater.hasUpdate && updater.updateInfo" class="cl-card cl-card-new">
            <div class="cl-card-head">
              <div class="cl-head-left">
                <Sparkles :size="15" class="cl-new-icon" />
                <span class="cl-ver mono">v{{ updater.updateInfo.version }}</span>
                <span class="cl-pill" :class="updater.isReadyToInstall ? 'green' : 'cyan'">
                  {{
                    updater.isReadyToInstall
                      ? "已下载就绪"
                      : updater.status === "downloading"
                        ? `后台下载中 ${updater.totalBytes > 0 ? `${updater.progress}%` : ""}`
                        : "发现新版本"
                  }}
                </span>
              </div>
              <button
                type="button"
                class="btn primary sm"
                @click="updater.openModal()"
              >
                <RotateCw v-if="updater.isReadyToInstall" :size="13" />
                <Download v-else :size="13" />
                {{ updater.isReadyToInstall ? "立即重启更新" : "查看更新详情" }}
              </button>
            </div>
            <div class="cl-card-body">
              <ReleaseNotesView :content="updater.updateInfo.body" />
            </div>
          </div>

          <!-- 当前版本视图 -->
          <template v-if="changelogTab === 'current'">
            <div v-if="currentChangelog" class="cl-card">
              <div class="cl-card-head">
                <div class="cl-head-left">
                  <span class="cl-ver mono">v{{ currentChangelog.version }}</span>
                  <span class="cl-pill cyan">当前版本</span>
                  <span v-if="currentChangelog.date" class="cl-date mono">{{ currentChangelog.date }}</span>
                </div>
              </div>
              <div class="cl-card-body">
                <ReleaseNotesView :content="currentChangelog.body" />
              </div>
            </div>
            <div v-else class="set-card cl-empty">暂无当前版本的更新记录</div>
          </template>

          <!-- 全部历史版本视图 -->
          <template v-else>
            <div
              v-for="entry in CHANGELOG_ENTRIES"
              :key="entry.version"
              class="cl-card"
              :class="{ 'is-collapsed': !expandedVersions.has(entry.version) }"
            >
              <button
                type="button"
                class="cl-card-head cl-head-toggle"
                @click="toggleVersionExpand(entry.version)"
              >
                <div class="cl-head-left">
                  <ChevronDown v-if="expandedVersions.has(entry.version)" :size="15" class="cl-chevron" />
                  <ChevronRight v-else :size="15" class="cl-chevron" />
                  <span class="cl-ver mono">v{{ entry.version }}</span>
                  <span v-if="isCurrentVersion(entry.version)" class="cl-pill cyan">当前版本</span>
                </div>
                <span v-if="entry.date" class="cl-date mono">{{ entry.date }}</span>
              </button>
              <div v-if="expandedVersions.has(entry.version)" class="cl-card-body">
                <ReleaseNotesView :content="entry.body" />
              </div>
            </div>
          </template>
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
            <div class="about-actions">
              <button
                v-if="updater.isReadyToInstall"
                class="btn primary sm"
                @click="updater.openModal()"
              >
                <RotateCw :size="13" />
                重启以更新至 v{{ updater.updateInfo?.version }}
              </button>
              <button
                v-else-if="updater.status === 'downloading' && updater.updateInfo"
                class="btn ghost sm"
                @click="updater.openModal()"
              >
                <Download :size="13" />
                正在后台下载 v{{ updater.updateInfo.version }}{{ updater.totalBytes > 0 ? ` (${updater.progress}%)` : "…" }}
              </button>
              <button
                v-else-if="updater.hasUpdate"
                class="btn primary sm"
                @click="updater.openModal()"
              >
                <Download :size="13" />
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
              <button
                class="btn ghost sm"
                @click="section = 'changelog'"
              >
                <History :size="13" />
                查看更新日志
              </button>
            </div>
            <div v-if="updater.isReadyToInstall" class="about-update-tip ok">
              新版本 v{{ updater.updateInfo?.version }} 已静默下载完成，可随时重启更新
            </div>
            <div v-else-if="updater.status === 'latest'" class="about-update-tip ok">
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
.settings-wrap { display: flex; gap: 22px; flex: 1; min-height: 0; align-items: flex-start; }
.settings-nav { width: 168px; flex: none; display: flex; flex-direction: column; gap: 4px; position: sticky; top: 0; }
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
.settings-body { flex: 1; max-width: 740px; padding-bottom: 24px; }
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
.about-actions {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  flex-wrap: wrap;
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

/* ===== 更新日志面板 ===== */
.cl-wrap {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.cl-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}
.cl-tabs {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 3px;
  border-radius: 9px;
  background: var(--panel);
  border: 1px solid var(--border);
}
.cl-tab {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 5px 12px;
  border-radius: 6px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--muted);
  font-size: 12.5px;
  font-weight: 500;
  font-family: inherit;
  cursor: pointer;
  transition: background 0.14s var(--ease), color 0.14s var(--ease), border-color 0.14s var(--ease);
}
.cl-tab:hover {
  color: var(--text);
  background: var(--hover);
}
.cl-tab.active {
  color: var(--text);
  font-weight: 600;
  background: var(--cyan-dim);
  border-color: var(--border-accent);
}
.cl-tab-ver {
  font-size: 11.5px;
  color: var(--cyan);
}
.cl-tab-cnt {
  font-size: 11px;
  padding: 0 5px;
  border-radius: 999px;
  background: var(--elev);
  color: var(--muted);
}
.cl-card {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 12px;
  overflow: hidden;
}
.cl-card-new {
  border-color: var(--border-accent);
  box-shadow: 0 0 0 1px rgba(56, 189, 248, 0.08);
}
.cl-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 13px 18px;
  border-bottom: 1px solid var(--border);
  background: var(--elev);
}
.cl-card.is-collapsed .cl-card-head {
  border-bottom: none;
}
.cl-head-toggle {
  width: 100%;
  border: none;
  border-bottom: 1px solid var(--border);
  text-align: left;
  font-family: inherit;
  cursor: pointer;
  transition: background 0.14s var(--ease);
}
.cl-head-toggle:hover {
  background: var(--hover);
}
.cl-head-left {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.cl-chevron {
  color: var(--muted);
  flex: none;
}
.cl-new-icon {
  color: var(--cyan);
  flex: none;
}
.cl-ver {
  font-size: 14px;
  font-weight: 700;
  color: var(--text);
}
.cl-date {
  font-size: 12px;
  color: var(--faint);
  flex: none;
}
.cl-pill {
  display: inline-flex;
  align-items: center;
  padding: 1px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 600;
  line-height: 1.5;
  border: 1px solid transparent;
}
.cl-pill.cyan {
  color: var(--cyan);
  background: var(--cyan-dim);
  border-color: var(--border-accent);
}
.cl-pill.green {
  color: var(--green);
  background: var(--green-dim);
  border-color: rgba(16, 185, 129, 0.28);
}
.cl-card-body {
  padding: 16px 18px;
}
.cl-empty {
  padding: 28px 20px;
  text-align: center;
  font-size: 13px;
  color: var(--muted);
}

.notify-stack {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.notify-sound-ctrl {
  display: flex;
  align-items: center;
  gap: 8px;
}
.notify-test-btns {
  display: flex;
  align-items: center;
  gap: 8px;
}
.notify-quiet-pill {
  display: inline-flex;
  align-items: center;
  margin-left: 8px;
  padding: 1px 7px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 500;
  color: var(--muted);
  background: var(--elev);
  border: 1px solid var(--border);
  vertical-align: middle;
}
.notify-quiet-pill.active {
  color: var(--violet);
  background: var(--violet-dim);
  border-color: var(--violet-border);
}
</style>