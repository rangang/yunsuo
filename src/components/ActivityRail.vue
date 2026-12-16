<script setup lang="ts">
import { computed } from "vue";
import { Activity, Clock, Play, Rocket, Server, Settings } from "lucide-vue-next";
import { useAppStore } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";
import { useLocalRunStore } from "@/stores/localRun";

const store = useAppStore();
const deployStore = useDeployStore();
const localRun = useLocalRunStore();

const hasRunningDeploy = computed(() =>
  store.projects.some((p) => deployStore.getState(p.id).running)
);
</script>

<template>
  <nav class="rail" aria-label="主模块导航">
    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'monitor' }"
      title="实时监控"
      aria-label="实时监控"
      @click="store.view = { kind: 'monitor' }"
    >
      <Activity :size="19" :stroke-width="1.9" />
    </button>

    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'project' }"
      title="一键部署"
      aria-label="一键部署"
      @click="store.openDeployView()"
    >
      <Rocket :size="19" :stroke-width="1.9" />
      <span v-if="hasRunningDeploy" class="rail-dot blue pulse"></span>
    </button>

    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'local-run' }"
      title="本地运行"
      aria-label="本地运行"
      @click="store.view = { kind: 'local-run' }"
    >
      <Play :size="18" :stroke-width="1.95" />
      <span v-if="localRun.activeCount > 0" class="rail-dot green"></span>
    </button>

    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'servers' }"
      title="服务器"
      aria-label="服务器"
      @click="store.view = { kind: 'servers' }"
    >
      <Server :size="19" :stroke-width="1.9" />
    </button>

    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'history' }"
      title="部署历史"
      aria-label="部署历史"
      @click="store.view = { kind: 'history' }"
    >
      <Clock :size="19" :stroke-width="1.9" />
    </button>

    <div class="rail-spacer"></div>

    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'settings' }"
      title="设置"
      aria-label="设置"
      @click="store.view = { kind: 'settings' }"
    >
      <Settings :size="19" :stroke-width="1.9" />
    </button>
  </nav>
</template>

<style scoped>
.rail {
  width: 48px;
  flex: none;
  background: var(--chrome);
  border-right: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 8px 0;
  gap: 4px;
}

.rail-btn {
  position: relative;
  width: 36px;
  height: 36px;
  border-radius: 8px;
  border: none;
  background: transparent;
  color: var(--faint);
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.14s var(--ease), color 0.14s var(--ease);
}
.rail-btn:hover {
  background: var(--hover);
  color: var(--text);
}
.rail-btn.active {
  background: var(--elev);
  color: var(--text);
}
.rail-btn.active::before {
  content: "";
  position: absolute;
  left: -7px;
  top: 8px;
  bottom: 8px;
  width: 2.5px;
  border-radius: 0 2px 2px 0;
  background: var(--cyan);
}

.rail-dot {
  position: absolute;
  top: 5px;
  right: 5px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
}
.rail-dot.green {
  background: var(--green);
  box-shadow: 0 0 6px var(--green-glow);
}
.rail-dot.blue {
  background: var(--cyan);
  box-shadow: 0 0 6px var(--cyan-glow);
}

.rail-spacer {
  margin-top: auto;
}
</style>
