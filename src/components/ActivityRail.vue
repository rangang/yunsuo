<script setup lang="ts">
import { computed } from "vue";
import { Clock, Play, Rocket, Server, Settings } from "lucide-vue-next";
import { useAppStore } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";
import { useLocalRunStore } from "@/stores/localRun";

const store = useAppStore();
const deployStore = useDeployStore();
const localRun = useLocalRunStore();

const hasRunningDeploy = computed(() =>
  store.projects.some((p) => deployStore.getState(p.id).running)
);

const isExpanded = computed(() => !store.sidebarCollapsed);
</script>

<template>
  <nav class="rail" :class="{ expanded: isExpanded }" aria-label="主模块导航">
    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'project' }"
      :title="isExpanded ? undefined : '一键部署'"
      aria-label="一键部署"
      @click="store.openDeployView()"
    >
      <Rocket class="rail-icon" :size="19" :stroke-width="1.9" />
      <span v-if="isExpanded" class="rail-label">一键部署</span>
      <span v-if="hasRunningDeploy" class="rail-dot blue pulse"></span>
    </button>

    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'local-run' }"
      :title="isExpanded ? undefined : '本地运行'"
      aria-label="本地运行"
      @click="store.view = { kind: 'local-run' }"
    >
      <Play class="rail-icon" :size="18" :stroke-width="1.95" />
      <span v-if="isExpanded" class="rail-label">本地运行</span>
      <span v-if="localRun.activeCount > 0" class="rail-dot green"></span>
    </button>

    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'monitor' || store.view.kind === 'servers' }"
      :title="isExpanded ? undefined : '服务器与排障'"
      aria-label="服务器与排障"
      @click="store.openServerMonitor()"
    >
      <Server class="rail-icon" :size="19" :stroke-width="1.9" />
      <span v-if="isExpanded" class="rail-label">服务器</span>
    </button>

    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'history' }"
      :title="isExpanded ? undefined : '部署历史'"
      aria-label="部署历史"
      @click="store.view = { kind: 'history' }"
    >
      <Clock class="rail-icon" :size="19" :stroke-width="1.9" />
      <span v-if="isExpanded" class="rail-label">部署历史</span>
    </button>

    <div class="rail-spacer"></div>

    <button
      type="button"
      class="rail-btn"
      :class="{ active: store.view.kind === 'settings' }"
      :title="isExpanded ? undefined : '设置'"
      aria-label="设置"
      @click="store.view = { kind: 'settings' }"
    >
      <Settings class="rail-icon" :size="19" :stroke-width="1.9" />
      <span v-if="isExpanded" class="rail-label">设置</span>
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
  padding: 8px 6px;
  gap: 4px;
  overflow: hidden;
  transition: width 0.18s var(--ease);
}
.rail.expanded {
  width: 152px;
  align-items: stretch;
  padding: 8px 8px;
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
.rail.expanded .rail-btn {
  width: 100%;
  justify-content: flex-start;
  padding: 0 10px;
  gap: 10px;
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
  left: -6px;
  top: 8px;
  bottom: 8px;
  width: 2.5px;
  border-radius: 0 2px 2px 0;
  background: var(--cyan);
}
.rail.expanded .rail-btn.active::before {
  left: -8px;
}

.rail-icon {
  flex: none;
}

.rail-label {
  font-size: 13px;
  font-weight: 500;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.rail-dot {
  position: absolute;
  top: 5px;
  right: 5px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  flex: none;
}
.rail.expanded .rail-dot {
  position: static;
  margin-left: auto;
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
