<script setup lang="ts">
import { useAppStore } from "@/stores/app";
import { useLocalRunStore } from "@/stores/localRun";
import { useUpdaterStore } from "@/stores/updater";

const store = useAppStore();
const localRun = useLocalRunStore();
const updater = useUpdaterStore();
</script>

<template>
  <footer class="statusbar">
    <div class="sb-left">
      <template v-if="store.telemetrySummary">
        <span class="sb-item">
          <span class="dot" :class="store.telemetrySummary.live ? 'green pulse' : 'blue'" style="width: 6px; height: 6px"></span>
          <span class="mono">
            {{ store.telemetrySummary.protocol }} · {{ store.telemetrySummary.host }}
            <template v-if="store.telemetrySummary.latencyMs !== null">
              · {{ store.telemetrySummary.latencyMs }}ms
            </template>
          </span>
        </span>
        <span class="sb-sep" aria-hidden="true"></span>
        <span class="sb-item mono">SYNC {{ store.telemetrySummary.sampledAt }}</span>
      </template>
      <template v-else>
        <span class="sb-item">
          <span class="dot gray" style="width: 6px; height: 6px"></span>
          <span class="mono">{{ store.servers.length }} 节点 · {{ store.projects.length }} 项目</span>
        </span>
      </template>
    </div>

    <div class="sb-right">
      <span v-if="localRun.activeCount > 0" class="sb-item ok mono">
        ● {{ localRun.activeCount }} 本地运行
      </span>
      <button
        v-if="updater.hasUpdate"
        class="sb-update mono"
        title="点击查看新版本并更新"
        @click="updater.openModal()"
      >
        ↑ v{{ updater.updateInfo?.version }}
      </button>
      <span class="sb-item mono">v{{ updater.currentVersion }}</span>
    </div>
  </footer>
</template>

<style scoped>
.statusbar {
  height: 24px;
  flex: none;
  background: var(--chrome);
  border-top: 1px solid var(--border);
  padding: 0 12px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 11px;
  color: var(--faint);
}
.sb-left,
.sb-right {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}
.sb-item {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  white-space: nowrap;
}
.sb-item.ok {
  color: var(--green);
}
.sb-sep {
  width: 1px;
  height: 10px;
  background: var(--border-light);
}
.sb-update {
  border: 1px solid var(--border-accent);
  background: var(--cyan-dim);
  color: var(--cyan);
  border-radius: 999px;
  padding: 0 7px;
  height: 17px;
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  transition: background 0.14s ease, color 0.14s ease;
}
.sb-update:hover {
  background: var(--cyan);
  color: var(--chrome);
}
</style>
