<script setup lang="ts">
import { computed } from "vue";
import { ArrowRight, Download, RefreshCw, Sparkles } from "lucide-vue-next";
import UiDialog from "@/components/ui/UiDialog.vue";
import { formatBytes, useUpdaterStore } from "@/stores/updater";

const updater = useUpdaterStore();

const formattedDate = computed(() => {
  const raw = updater.updateInfo?.date;
  if (!raw) return "";
  const d = new Date(raw);
  if (Number.isNaN(d.getTime())) return raw;
  return d.toLocaleDateString("zh-CN", { year: "numeric", month: "2-digit", day: "2-digit" });
});

const canClose = computed(
  () => updater.status !== "downloading" && updater.status !== "installing"
);
</script>

<template>
  <UiDialog
    v-if="updater.modalOpen && updater.updateInfo"
    :open="updater.modalOpen"
    width="500px"
    :closable="canClose"
    @close="updater.closeModal()"
  >
    <template #header>
      <div class="upd-head">
        <span class="upd-icon">
          <Sparkles :size="16" :stroke-width="2" />
        </span>
        <div>
          <div class="upd-title">发现新版本</div>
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
        {{ updater.updateInfo.body?.trim() || "包含功能优化与问题修复，建议升级到最新版本。" }}
      </div>

      <div v-if="updater.status === 'downloading' || updater.status === 'installing'" class="upd-progress-box">
        <div class="upd-progress-head">
          <span>
            {{ updater.status === "installing" ? "正在安装并准备重启…" : "正在下载更新包…" }}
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
        稍后提醒
      </button>
      <button
        class="btn primary"
        :disabled="updater.isBusy"
        @click="updater.downloadAndInstall()"
      >
        <RefreshCw v-if="updater.isBusy" :size="14" class="upd-spin" />
        <Download v-else :size="14" />
        <span>
          {{
            updater.status === "downloading"
              ? "下载中…"
              : updater.status === "installing"
                ? "安装中…"
                : updater.status === "error"
                  ? "重试更新"
                  : "立即更新并重启"
          }}
        </span>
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
  max-height: 220px;
  overflow-y: auto;
  padding: 12px 14px;
  border-radius: 8px;
  background: var(--elev);
  border: 1px solid var(--border);
  font-size: 12.5px;
  line-height: 1.65;
  color: var(--text);
  white-space: pre-wrap;
  word-break: break-word;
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
