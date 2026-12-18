<script setup lang="ts">
import { defineAsyncComponent, onMounted, ref } from "vue";
import { useAppStore } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";
import { useLocalRunStore } from "@/stores/localRun";
import { useUpdaterStore } from "@/stores/updater";
import TitleBar from "@/components/TitleBar.vue";
import ActivityRail from "@/components/ActivityRail.vue";
import ContextSidebar from "@/components/ContextSidebar.vue";
import StatusBar from "@/components/StatusBar.vue";
import ProjectView from "@/views/ProjectView.vue";
import ProjectModal from "@/components/ProjectModal.vue";
import AppDialogs from "@/components/AppDialogs.vue";
import UpdateModal from "@/components/UpdateModal.vue";

// NOTE: 懒加载次级页面（特别是含 ECharts 的 ServerMonitorView），避免首屏加载巨型图表库占用 WebView 内存
const LocalRunView = defineAsyncComponent(() => import("@/views/LocalRunView.vue"));
const ServerMonitorView = defineAsyncComponent(() => import("@/views/ServerMonitorView.vue"));
const ServersView = defineAsyncComponent(() => import("@/views/ServersView.vue"));
const HistoryView = defineAsyncComponent(() => import("@/views/HistoryView.vue"));
const SettingsView = defineAsyncComponent(() => import("@/views/SettingsView.vue"));

import type { Project } from "@/ipc/types";

const store = useAppStore();
const deployStore = useDeployStore();
const localRun = useLocalRunStore();
const updater = useUpdaterStore();
const showProjectModal = ref(false);

async function onProjectCreated(created?: Project) {
  await store.refresh();
  if (created) {
    store.openProject(created.id);
  }
}

onMounted(() => {
  store.refresh();
  deployStore.ensureInit();
  localRun.ensureInit();
  updater.init();
});
</script>

<template>
  <div class="app-shell">
    <TitleBar />
    <div class="layout">
      <ActivityRail />
      <ContextSidebar @add-project="showProjectModal = true" />
      <ProjectView
        v-if="store.view.kind === 'project'"
        :key="store.view.id ?? 'empty'"
        @add-project="showProjectModal = true"
      />
      <LocalRunView v-else-if="store.view.kind === 'local-run'" />
      <ServerMonitorView v-else-if="store.view.kind === 'monitor'" />
      <ServersView v-else-if="store.view.kind === 'servers'" />
      <HistoryView v-else-if="store.view.kind === 'history'" />
      <SettingsView v-else />
    </div>
    <StatusBar />
  </div>
  <ProjectModal v-if="showProjectModal" :project="null" @close="showProjectModal = false" @saved="onProjectCreated" />
  <UpdateModal />
  <AppDialogs />
</template>
