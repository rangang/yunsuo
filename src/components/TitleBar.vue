<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Download, Minus, Moon, PanelLeft, RotateCw, Square, Sun, X } from "lucide-vue-next";
import { api, isTauri } from "@/ipc";
import { isMac } from "@/platform";
import { applyThemeWithTransition } from "@/theme";
import { useAppStore } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";
import { useLocalRunStore } from "@/stores/localRun";
import { useUpdaterStore } from "@/stores/updater";
import logoUrl from "@/assets/logo.png";

const store = useAppStore();
const deployStore = useDeployStore();
const localRun = useLocalRunStore();
const updater = useUpdaterStore();

const isMaximized = ref(false);
const isDark = ref(true);
let unlistenResize: (() => void) | null = null;

const currentBreadcrumb = computed(() => {
  const v = store.view;
  if (v.kind === "project") {
    const p = v.id !== null ? store.projects.find((x) => x.id === v.id) : null;
    return p ? `一键部署 · ${p.name}` : "一键部署";
  }
  const map: Record<string, string> = {
    "local-run": "本地运行",
    servers: "服务器",
    history: "部署历史",
    settings: "设置",
  };
  return map[v.kind] ?? "";
});

const runningProject = computed(
  () => store.projects.find((p) => deployStore.getState(p.id).running) ?? null
);

function syncThemeFlag() {
  isDark.value = document.documentElement.dataset.theme !== "light";
}

async function toggleTheme(e: MouseEvent) {
  const next = isDark.value ? "light" : "dark";
  applyThemeWithTransition(next, e, async () => {
    syncThemeFlag();
    await nextTick();
  });
  try {
    await api.setSetting("theme", next);
  } catch {
    // 浏览器预览模式忽略持久化错误
  }
}

async function syncMaximized() {
  if (!isTauri) return;
  try {
    isMaximized.value = await getCurrentWindow().isMaximized();
  } catch {
    // 忽略非桌面环境
  }
}

async function onMinimize() {
  if (!isTauri) return;
  await getCurrentWindow().minimize();
}

async function onToggleMaximize() {
  if (!isTauri) return;
  await getCurrentWindow().toggleMaximize();
  await syncMaximized();
}

async function onClose() {
  if (!isTauri) return;
  await getCurrentWindow().close();
}

function onDragMouseDown(e: MouseEvent) {
  if (!isTauri || e.button !== 0) return;
  if (e.detail === 2) {
    onToggleMaximize();
  } else {
    getCurrentWindow().startDragging().catch(() => {});
  }
}

function onGlobalKeydown(e: KeyboardEvent) {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") {
    e.preventDefault();
    store.toggleSidebar();
  }
}

onMounted(async () => {
  syncThemeFlag();
  window.addEventListener("keydown", onGlobalKeydown);
  if (isTauri) {
    await syncMaximized();
    try {
      unlistenResize = await getCurrentWindow().onResized(() => {
        syncMaximized();
      });
    } catch {
      // 忽略监听异常
    }
  }
});

onUnmounted(() => {
  window.removeEventListener("keydown", onGlobalKeydown);
  if (unlistenResize) {
    unlistenResize();
    unlistenResize = null;
  }
});
</script>

<template>
  <header class="titlebar" :class="{ 'is-mac': isMac }" data-tauri-drag-region>
    <div class="tb-left" data-tauri-drag-region @mousedown="onDragMouseDown">
      <div class="tb-brand">
        <img class="tb-logo" :src="logoUrl" alt="云梭" />
        <span class="tb-name">云梭</span>
      </div>
      <span class="tb-sep" aria-hidden="true">/</span>
      <span class="tb-crumb">{{ currentBreadcrumb }}</span>
    </div>

    <!-- 纯净原生拖拽空白区 -->
    <div class="tb-drag" data-tauri-drag-region @mousedown="onDragMouseDown"></div>

    <div class="tb-right">
      <button
        v-if="updater.isReadyToInstall"
        type="button"
        class="tb-status update-ready"
        :title="`新版本 v${updater.updateInfo?.version} 已下载完成，点击查看更新内容并重启更新`"
        @click="updater.openModal()"
      >
        <RotateCw :size="12" :stroke-width="2.2" />
        <span>重启更新</span>
        <span class="mono tb-upd-ver">v{{ updater.updateInfo?.version }}</span>
      </button>

      <button
        v-else-if="updater.status === 'downloading' && updater.updateInfo"
        type="button"
        class="tb-status update-downloading"
        :title="`正在后台静默下载 v${updater.updateInfo.version}，点击查看详情`"
        @click="updater.openModal()"
      >
        <Download :size="12" :stroke-width="2.1" />
        <span>下载更新</span>
        <span v-if="updater.totalBytes > 0" class="mono">{{ updater.progress }}%</span>
      </button>

      <button
        v-if="runningProject"
        type="button"
        class="tb-status deploying"
        title="查看部署中的项目"
        @click="store.openProject(runningProject.id)"
      >
        <span class="dot blue pulse" style="width: 6px; height: 6px"></span>
        <span>部署中 · {{ runningProject.name }}</span>
      </button>

      <button
        v-if="localRun.activeCount > 0"
        type="button"
        class="tb-status running"
        title="查看本地运行服务"
        @click="store.view = { kind: 'local-run' }"
      >
        <span class="dot green pulse" style="width: 6px; height: 6px"></span>
        <span class="mono">{{ localRun.activeCount }}</span>
        <span>本地运行</span>
      </button>

      <button
        type="button"
        class="tb-tool-btn"
        :class="{ active: !store.sidebarCollapsed }"
        :title="store.sidebarCollapsed ? `展开左侧菜单 (${isMac ? '⌘B' : 'Ctrl+B'})` : `折叠左侧菜单 (${isMac ? '⌘B' : 'Ctrl+B'})`"
        :aria-label="store.sidebarCollapsed ? '展开左侧菜单' : '折叠左侧菜单'"
        @click="store.toggleSidebar()"
      >
        <PanelLeft :size="17" :stroke-width="1.9" />
      </button>

      <button
        type="button"
        class="tb-tool-btn theme-btn"
        :title="isDark ? '切换浅色外观' : '切换深色外观'"
        :aria-label="isDark ? '切换浅色外观' : '切换深色外观'"
        @click="toggleTheme"
      >
        <Sun v-if="isDark" :size="17" :stroke-width="1.9" />
        <Moon v-else :size="17" :stroke-width="1.9" />
      </button>

      <!-- NOTE: macOS 使用系统原生 Overlay 红绿灯，仅在非 macOS 平台渲染 Windows 风格窗口按钮 -->
      <template v-if="!isMac">
        <span class="tb-divider" aria-hidden="true"></span>

        <button type="button" class="win-btn" title="最小化" aria-label="最小化" @click="onMinimize">
          <Minus :size="15" :stroke-width="1.8" />
        </button>

        <button
          type="button"
          class="win-btn"
          :title="isMaximized ? '向下还原' : '最大化'"
          :aria-label="isMaximized ? '向下还原' : '最大化'"
          @click="onToggleMaximize"
        >
          <Copy v-if="isMaximized" :size="13" :stroke-width="1.8" />
          <Square v-else :size="13" :stroke-width="1.8" />
        </button>

        <button type="button" class="win-btn close" title="关闭" aria-label="关闭" @click="onClose">
          <X :size="16" :stroke-width="1.8" />
        </button>
      </template>
    </div>
  </header>
</template>

<style scoped>
.titlebar {
  height: 36px;
  flex: none;
  display: flex;
  align-items: center;
  background: var(--chrome);
  border-bottom: 1px solid var(--border);
  user-select: none;
  -webkit-app-region: drag;
  position: relative;
  z-index: 50;
}

.tb-left {
  display: flex;
  align-items: center;
  gap: 8px;
  padding-left: 12px;
  height: 100%;
  flex: none;
}
/* 为 macOS 原生红绿灯预留左侧空间，并给右侧工具按钮增加贴边留白 */
.titlebar.is-mac .tb-left {
  padding-left: 78px;
}
.titlebar.is-mac .tb-right {
  padding-right: 10px;
}
.tb-brand {
  display: flex;
  align-items: center;
  gap: 7px;
}
.tb-logo {
  width: 18px;
  height: 18px;
  border-radius: 5px;
  display: block;
}
.tb-name {
  font-size: 12.5px;
  font-weight: 700;
  letter-spacing: 0.2px;
  color: var(--text);
}
.tb-sep {
  color: var(--faint);
  font-size: 12px;
  opacity: 0.45;
}
.tb-crumb {
  font-size: 12px;
  color: var(--muted);
  max-width: 280px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.tb-drag {
  flex: 1;
  height: 100%;
  min-width: 48px;
}

.tb-right {
  display: flex;
  align-items: center;
  height: 100%;
  flex: none;
  -webkit-app-region: no-drag;
}

.tb-status {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 0 9px;
  height: 22px;
  margin-right: 6px;
  border-radius: 11px;
  border: none;
  font-size: 11px;
  font-weight: 500;
  font-family: inherit;
  cursor: pointer;
  transition: opacity 0.14s;
}
.tb-status:hover {
  opacity: 0.85;
}
.tb-status.deploying {
  color: var(--cyan);
  background: var(--cyan-dim);
}
.tb-status.running {
  color: var(--green);
  background: var(--green-dim);
}
.tb-status.update-ready {
  color: var(--cyan);
  background: var(--cyan-dim);
  border: 1px solid var(--border-accent);
  box-shadow: 0 0 10px rgba(56, 189, 248, 0.16);
}
.tb-status.update-ready:hover {
  opacity: 1;
  border-color: var(--cyan);
  background: rgba(56, 189, 248, 0.2);
}
.tb-status.update-downloading {
  color: var(--muted);
  background: var(--elev);
  border: 1px solid var(--border);
}
.tb-status.update-downloading:hover {
  opacity: 1;
  color: var(--text);
  border-color: var(--border-light);
}
.tb-upd-ver {
  opacity: 0.85;
  font-size: 10.5px;
}

.tb-tool-btn {
  width: 30px;
  height: 26px;
  margin-right: 3px;
  border-radius: 6px;
  border: none;
  background: transparent;
  color: var(--muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.14s, color 0.14s;
}
.tb-tool-btn:hover {
  background: var(--hover);
  color: var(--text);
}
.tb-tool-btn.active {
  color: var(--text);
}

.tb-divider {
  width: 1px;
  height: 14px;
  background: var(--border);
  margin: 0 3px 0 4px;
}

.win-btn {
  width: 42px;
  height: 100%;
  border: none;
  background: transparent;
  color: var(--muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.12s, color 0.12s;
}
.win-btn:hover {
  background: var(--hover);
  color: var(--text);
}
.win-btn.close:hover {
  background: #e11d48;
  color: #ffffff;
}
</style>
