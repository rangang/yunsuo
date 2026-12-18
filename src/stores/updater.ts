import { computed, ref } from "vue";
import { defineStore } from "pinia";
import { getVersion } from "@tauri-apps/api/app";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { api, isTauri } from "@/ipc";

export type UpdateStatus =
  | "idle"
  | "checking"
  | "available"
  | "latest"
  | "downloading"
  | "installing"
  | "error";

export interface UpdateInfo {
  version: string;
  currentVersion: string;
  date?: string;
  body?: string;
}

// NOTE: Update 实例底层持有 Tauri Resource ID，不能放入 Vue 响应式代理中，否则调用 downloadAndInstall 可能异常
let pendingUpdate: Update | null = null;
let initialized = false;

/**
 * 格式化字节数为人类可读文本（KB / MB）
 */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export const useUpdaterStore = defineStore("updater", () => {
  const currentVersion = ref("0.3.1");
  const status = ref<UpdateStatus>("idle");
  const modalOpen = ref(false);
  const updateInfo = ref<UpdateInfo | null>(null);
  const downloadedBytes = ref(0);
  const totalBytes = ref(0);
  const errorMessage = ref("");
  const lastCheckedAt = ref("");

  const hasUpdate = computed(() => updateInfo.value !== null);
  const isBusy = computed(
    () =>
      status.value === "checking" ||
      status.value === "downloading" ||
      status.value === "installing"
  );
  const progress = computed(() => {
    if (totalBytes.value <= 0) return 0;
    return Math.min(100, Math.round((downloadedBytes.value / totalBytes.value) * 100));
  });

  /**
   * 初始化应用版本号，并在开启自动检查更新时延迟静默检查
   */
  async function init() {
    if (initialized) return;
    initialized = true;

    if (isTauri) {
      try {
        currentVersion.value = await getVersion();
      } catch {
        // 保留默认版本号
      }
    }

    if (!isTauri) return;

    try {
      const enabled = (await api.getSetting("auto_check_update", "1")) === "1";
      if (enabled) {
        // 延迟 3 秒启动静默检查，避免与首屏数据加载争抢资源
        window.setTimeout(() => {
          void checkForUpdates(true);
        }, 3000);
      }
    } catch {
      // 忽略启动静默检查异常
    }
  }

  /**
   * 检查新版本
   * @param silent 为 true 时无更新或网络失败不弹出提示，仅在发现新版本时弹窗
   */
  async function checkForUpdates(silent = false): Promise<boolean> {
    if (status.value === "checking" || status.value === "downloading" || status.value === "installing") {
      return hasUpdate.value;
    }

    if (!isTauri) {
      if (!silent) {
        status.value = "error";
        errorMessage.value = "浏览器调试模式不支持自动更新，请在桌面客户端中使用。";
      }
      return false;
    }

    status.value = "checking";
    errorMessage.value = "";

    try {
      const result = await check();
      lastCheckedAt.value = new Date().toLocaleTimeString("zh-CN", {
        hour: "2-digit",
        minute: "2-digit",
      });

      if (result) {
        // 释放旧的未安装 Update 资源
        if (pendingUpdate) {
          try {
            await pendingUpdate.close();
          } catch {
            // 忽略释放失败
          }
        }
        pendingUpdate = result;
        updateInfo.value = {
          version: result.version,
          currentVersion: result.currentVersion || currentVersion.value,
          date: result.date,
          body: result.body,
        };
        status.value = "available";
        modalOpen.value = true;
        return true;
      }

      updateInfo.value = null;
      status.value = "latest";
      return false;
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (silent) {
        // 静默检查失败不打扰用户，恢复空闲状态
        status.value = hasUpdate.value ? "available" : "idle";
      } else {
        status.value = "error";
        errorMessage.value = `检查更新失败：${msg}`;
      }
      return false;
    }
  }

  /**
   * 下载并安装已检测到的新版本，完成后自动重启应用
   */
  async function downloadAndInstall() {
    if (!pendingUpdate) {
      await checkForUpdates(false);
      if (!pendingUpdate) return;
    }

    status.value = "downloading";
    downloadedBytes.value = 0;
    totalBytes.value = 0;
    errorMessage.value = "";

    try {
      await pendingUpdate.downloadAndInstall((event) => {
        if (event.event === "Started") {
          totalBytes.value = event.data.contentLength ?? 0;
        } else if (event.event === "Progress") {
          downloadedBytes.value += event.data.chunkLength;
        } else if (event.event === "Finished") {
          if (totalBytes.value > 0) {
            downloadedBytes.value = totalBytes.value;
          }
          status.value = "installing";
        }
      });

      status.value = "installing";
      // macOS 等平台需要显式重启以切换到新版本；Windows NSIS passive 模式下安装器会自动重启
      await relaunch();
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      status.value = "error";
      errorMessage.value = `下载或安装更新失败：${msg}`;
    }
  }

  function openModal() {
    if (updateInfo.value) {
      modalOpen.value = true;
    }
  }

  function closeModal() {
    if (status.value === "downloading" || status.value === "installing") return;
    modalOpen.value = false;
  }

  return {
    currentVersion,
    status,
    modalOpen,
    updateInfo,
    downloadedBytes,
    totalBytes,
    progress,
    errorMessage,
    lastCheckedAt,
    hasUpdate,
    isBusy,
    init,
    checkForUpdates,
    downloadAndInstall,
    openModal,
    closeModal,
  };
});
