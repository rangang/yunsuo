<script setup lang="ts">
import { computed } from "vue";
import { AlertTriangle, ArrowRight, CheckCircle2, Download, RefreshCw, RotateCw, Sparkles } from "lucide-vue-next";
import UiDialog from "@/components/ui/UiDialog.vue";
import ReleaseNotesView from "@/components/ReleaseNotesView.vue";
import { useAppStore } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";
import { formatBytes, useUpdaterStore } from "@/stores/updater";

const store = useAppStore();
const deployStore = useDeployStore();
const updater = useUpdaterStore();

const formattedDate = computed(() => {
  const raw = updater.updateInfo?.date;
  if (!raw) return "";
  const d = new Date(raw);
  if (Number.isNaN(d.getTime())) return raw;
  return d.toLocaleDateString("zh-CN", { year: "numeric", month: "2-digit", day: "2-digit" });
});

/** 当前是否有正在进行的部署任务，重启前温和提醒避免中断发版 */
const hasRunningDeploy = computed(() =>
  store.projects.some((p) => deployStore.getState(p.id).running)
);

// 仅在正在覆盖安装阶段禁止关闭弹窗；下载阶段允许关闭并在后台继续静默下载
const canClose = computed(() => updater.status !== "installing");

const modalTitle = computed(() => {
  if (updater.status === "ready") return "更新已就绪，重启即可完成";
  if (updater.status === "downloading") return "正在后台下载新版本";
  if (updater.status === "installing") return "正在安装更新";
  return "发现新版本";
});

const secondaryButtonText = computed(() => {
  if (updater.status === "downloading") return "后台下载";
  if (updater.status === "ready") return "稍后重启";
  return "稍后提醒";
});

const primaryButtonText = computed(() => {
  if (updater.status === "downloading") return "下载中…";
  if (updater.status === "installing") return "安装并重启中…";
  if (updater.status === "ready") return "立即重启更新";
  if (updater.status === "error") return "重试更新";
  return "立即下载并更新";
});
</script>

<template>
  <UiDialog
    v-if="updater.modalOpen && updater.updateInfo"
    :open="updater.modalOpen"
    width="560px"
    :closable="canClose"
    @close="updater.closeModal()"
  >
    <template #header>
      <div class="upd-head">
        <span class="upd-icon" :class="{ ready: updater.status === 'ready' }">
          <CheckCircle2 v-if="updater.status === 'ready'" :size="16" :stroke-width="2" />
          <Sparkles v-else :size="16" :stroke-width="2" />
        </span>
        <div>
          <div class="upd-title">{{ modalTitle }}</div>
          <div class="upd-ver mono">
            <span>v{{ updater.updateInfo.currentVersion }}</span>
            <ArrowRight :size="12" />
            <span class="upd-ver-new">v{{ updater.updateInfo.version }}</span>
            <span v-if="formattedDate" class="upd-date">· {{ formattedDate }}</span>
          </div>
        </div>
      </div>
    </template>

    <div class="upd-body">
      <div class="upd-notes-label">更新内容</div>
      <div class="upd-notes">
        <ReleaseNotesView :content="updater.updateInfo.body" />
      </div>

      <div v-if="updater.status === 'ready'" class="upd-ready-banner">
        <CheckCircle2 :size="15" :stroke-width="2" />
        <span>更新包已在后台静默下载完成，点击「立即重启更新」即可完成升级。</span>
      </div>

      <div v-if="hasRunningDeploy && (updater.status === 'ready' || updater.status === 'available')" class="upd-warn-banner">
        <AlertTriangle :size="14" :stroke-width="2" />
        <span>当前有部署任务正在执行，建议等待部署完成后再重启更新。</span>
      </div>

      <div v-if="updater.status === 'downloading' || updater.status === 'installing'" class="upd-progress-box">
        <div class="upd-progress-head">
          <span>
            {{ updater.status === "installing" ? "正在安装并准备重启…" : "正在后台静默下载更新包…" }}
          </span>
          <span class="mono">
            <template v-if="updater.totalBytes > 0">
              {{ formatBytes(updater.downloadedBytes) }} / {{ formatBytes(updater.totalBytes) }} ({{ updater.progress }}%)
            </template>
            <template v-else-if="updater.downloadedBytes > 0">
              {{ formatBytes(updater.downloadedBytes) }}
            </template>
          </span>
        </div>
        <div class="upd-bar">
          <div
            class="upd-bar-fill"
            :class="{ indeterminate: updater.totalBytes <= 0 && updater.status === 'downloading' }"
            :style="{ width: updater.status === 'installing' ? '100%' : `${updater.progress}%` }"
          ></div>
        </div>
      </div>

      <div v-if="updater.status === 'error' && updater.errorMessage" class="upd-error">
        {{ updater.errorMessage }}
      </div>
    </div>

    <template #footer>
      <button
        class="btn ghost"
        :disabled="!canClose"
        @click="updater.closeModal()"
      >
        {{ secondaryButtonText }}
      </button>
      <button
        class="btn primary"
        :disabled="updater.isBusy"
        @click="updater.installAndRestart()"
      >
        <RefreshCw v-if="updater.isBusy" :size="14" class="upd-spin" />
        <RotateCw v-else-if="updater.status === 'ready'" :size="14" />
        <Download v-else :size="14" />
        <span>{{ primaryButtonText }}</span>
      </button>
    </template>
  </UiDialog>
</template>

<style scoped>
.upd-head {
  display: flex;
  align-items: center;
  gap: 12px;
}
.upd-icon {
  width: 34px;
  height: 34px;
  border-radius: 10px;
  background: var(--cyan-dim);
  color: var(--cyan);
  border: 1px solid var(--border-accent);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
}
.upd-icon.ready {
  background: var(--green-dim);
  color: var(--green);
  border-color: rgba(16, 185, 129, 0.34);
}
.upd-title {
  font-size: 15px;
  font-weight: 700;
  color: var(--text);
}
.upd-ver {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--muted);
  margin-top: 2px;
}
.upd-ver-new {
  color: var(--cyan);
  font-weight: 600;
}
.upd-date {
  color: var(--faint);
}
.upd-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.upd-notes-label {
  font-size: 12px;
  font-weight: 600;
  color: var(--muted);
}
.upd-notes {
  max-height: 320px;
  overflow-y: auto;
  padding: 14px 16px;
  border-radius: 10px;
  background: var(--elev);
  border: 1px solid var(--border);
}
.upd-ready-banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 9px 12px;
  border-radius: 8px;
  background: var(--green-dim);
  border: 1px solid rgba(16, 185, 129, 0.26);
  color: var(--green);
  font-size: 12px;
  line-height: 1.5;
}
.upd-warn-banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 9px 12px;
  border-radius: 8px;
  background: var(--yellow-dim);
  border: 1px solid rgba(245, 158, 11, 0.28);
  color: var(--yellow);
  font-size: 12px;
  line-height: 1.5;
}
.upd-progress-box {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.upd-progress-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12px;
  color: var(--muted);
}
.upd-bar {
  height: 6px;
  border-radius: 999px;
  background: var(--elev);
  overflow: hidden;
}
.upd-bar-fill {
  height: 100%;
  border-radius: 999px;
  background: linear-gradient(90deg, var(--blue-deep), var(--cyan));
  transition: width 0.2s ease;
}
.upd-bar-fill.indeterminate {
  width: 40% !important;
  animation: updSlide 1.2s ease-in-out infinite;
}
.upd-error {
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--red-dim);
  border: 1px solid rgba(244, 63, 94, 0.28);
  color: var(--red);
  font-size: 12px;
  line-height: 1.5;
  word-break: break-word;
}
.upd-spin {
  animation: updSpin 1s linear infinite;
}
@keyframes updSpin {
  from { transform: rotate(0deg); }
  to { transform: rotate(360deg); }
}
@keyframes updSlide {
  0% { transform: translateX(-100%); }
  100% { transform: translateX(350%); }
}
</style>
