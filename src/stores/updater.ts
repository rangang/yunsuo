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
  | "ready"
  | "installing"
  | "error";

export interface UpdateInfo {
  version: string;
  currentVersion: string;
  date?: string;
  body?: string;
}

// NOTE: Update 实例底层持有 Tauri Resource ID，不能放入 Vue 响应式代理中，否则调用 download / install 可能异常
let pendingUpdate: Update | null = null;
// 记录当前 pendingUpdate 已完成下载的版本号，避免重复检查时丢弃已下好的安装包
let downloadedVersion: string | null = null;
// 复用进行中的下载 Promise，防止 installAndRestart 与后台静默下载发生竞态
let downloadPromise: Promise<boolean> | null = null;
let initialized = false;

/**
 * 格式化字节数为人类可读文本（KB / MB）
 * @param bytes 字节数
 * @returns 格式化后的大小文本
 */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export const useUpdaterStore = defineStore("updater", () => {
  const currentVersion = ref("0.4.1");
  const status = ref<UpdateStatus>("idle");
  const modalOpen = ref(false);
  const updateInfo = ref<UpdateInfo | null>(null);
  const downloadedBytes = ref(0);
  const totalBytes = ref(0);
  const errorMessage = ref("");
  const lastCheckedAt = ref("");

  const hasUpdate = computed(() => updateInfo.value !== null);
  const isReadyToInstall = computed(() => status.value === "ready" && updateInfo.value !== null);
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
   * 释放旧的未安装 Update 资源
   */
  async function releasePendingUpdate() {
    if (!pendingUpdate) return;
    const old = pendingUpdate;
    pendingUpdate = null;
    downloadedVersion = null;
    downloadPromise = null;
    try {
      await old.close();
    } catch {
      // 忽略底层资源释放失败
    }
  }

  /**
   * 初始化应用版本号，并在开启自动检查更新时延迟静默检查与静默下载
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
   * 静默下载已检测到的更新包（仅下载，不立即安装或重启）
   * @param silent 为 true 时下载失败不弹窗打扰，回退至 available 状态等待手动重试
   * @returns 是否下载就绪
   */
  async function downloadUpdate(silent = false): Promise<boolean> {
    if (!pendingUpdate || !updateInfo.value) return false;
    if (status.value === "installing") return false;
    // 若已有下载任务进行中，直接复用同一 Promise，避免 installAndRestart 误判失败而中止
    if (downloadPromise) {
      return downloadPromise;
    }
    if (status.value === "ready" && downloadedVersion === updateInfo.value.version) {
      return true;
    }

    const targetVersion = updateInfo.value.version;
    status.value = "downloading";
    downloadedBytes.value = 0;
    totalBytes.value = 0;
    errorMessage.value = "";

    const task = (async () => {
      try {
        await pendingUpdate!.download((event) => {
          if (event.event === "Started") {
            totalBytes.value = event.data.contentLength ?? 0;
          } else if (event.event === "Progress") {
            downloadedBytes.value += event.data.chunkLength;
          } else if (event.event === "Finished") {
            if (totalBytes.value > 0) {
              downloadedBytes.value = totalBytes.value;
            }
          }
        });

        downloadedVersion = targetVersion;
        status.value = "ready";
        return true;
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        if (silent) {
          // 静默下载失败不强制弹窗，但保留可用更新信息，供用户手动点击下载
          status.value = "available";
          errorMessage.value = "";
        } else {
          status.value = "error";
          errorMessage.value = `下载更新包失败：${msg}`;
        }
        return false;
      } finally {
        downloadPromise = null;
      }
    })();

    downloadPromise = task;
    return task;
  }

  /**
   * 检查新版本；发现新版本后自动在后台静默下载，下载完成后由右上角提示重启更新
   * @param silent 为 true 时全程不主动弹窗（静默检查 + 静默下载）；为 false 时手动触发
   * @returns 是否发现新版本
   */
  async function checkForUpdates(silent = false): Promise<boolean> {
    if (status.value === "checking" || status.value === "downloading" || status.value === "installing") {
      if (!silent && updateInfo.value) {
        modalOpen.value = true;
      }
      return hasUpdate.value;
    }

    if (!isTauri) {
      if (!silent) {
        status.value = "error";
        errorMessage.value = "浏览器调试模式不支持自动更新，请在桌面客户端中使用。";
      }
      return false;
    }

    const prevStatus = status.value;
    status.value = "checking";
    errorMessage.value = "";

    try {
      const result = await check();
      lastCheckedAt.value = new Date().toLocaleTimeString("zh-CN", {
        hour: "2-digit",
        minute: "2-digit",
      });

      if (result) {
        // 若该版本已经在后台下载完成，直接复用已下载资源，避免重复下载
        if (pendingUpdate && downloadedVersion === result.version) {
          try {
            await result.close();
          } catch {
            // 忽略冗余资源关闭失败
          }
          status.value = "ready";
          if (!silent) {
            modalOpen.value = true;
          }
          return true;
        }

        await releasePendingUpdate();
        pendingUpdate = result;
        updateInfo.value = {
          version: result.version,
          currentVersion: result.currentVersion || currentVersion.value,
          date: result.date,
          body: result.body,
        };
        status.value = "available";

        // 手动检查发现新版本时展示弹窗，同时立即开始后台下载；静默检查则不弹窗直接后台静默下载
        if (!silent) {
          modalOpen.value = true;
        }
        void downloadUpdate(silent);
        return true;
      }

      await releasePendingUpdate();
      updateInfo.value = null;
      status.value = "latest";
      return false;
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      if (silent) {
        // 静默检查失败不打扰用户，恢复此前状态
        status.value =
          prevStatus === "ready" && downloadedVersion
            ? "ready"
            : hasUpdate.value
              ? "available"
              : "idle";
      } else {
        status.value = "error";
        errorMessage.value = `检查更新失败：${msg}`;
      }
      return false;
    }
  }

  /**
   * 安装已下载的更新包并重启应用；若尚未下载则先下载再安装
   */
  async function installAndRestart() {
    if (status.value === "installing") return;

    if (!pendingUpdate) {
      await checkForUpdates(false);
      if (!pendingUpdate) return;
    }

    // 尚未下载完成时先执行下载
    if (status.value !== "ready" || !downloadedVersion) {
      const ok = await downloadUpdate(false);
      if (!ok || !pendingUpdate) return;
    }

    status.value = "installing";
    errorMessage.value = "";

    try {
      await pendingUpdate.install();
      // macOS 等平台需要显式重启以切换到新版本；Windows NSIS passive 模式下安装器会自动重启
      await relaunch();
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      status.value = "error";
      errorMessage.value = `安装更新失败：${msg}`;
    }
  }

  function openModal() {
    if (updateInfo.value) {
      modalOpen.value = true;
    }
  }

  function closeModal() {
    // 仅在真正执行安装覆盖时禁止关闭弹窗；下载阶段允许关闭弹窗转入后台静默下载
    if (status.value === "installing") return;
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
    isReadyToInstall,
    isBusy,
    init,
    checkForUpdates,
    downloadUpdate,
    installAndRestart,
    openModal,
    closeModal,
  };
});
