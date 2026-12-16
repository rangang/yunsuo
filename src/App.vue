<script setup lang="ts">
import { onMounted, ref } from "vue";
import { useAppStore } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";
import { useLocalRunStore } from "@/stores/localRun";
import TitleBar from "@/components/TitleBar.vue";
import ActivityRail from "@/components/ActivityRail.vue";
import ContextSidebar from "@/components/ContextSidebar.vue";
import StatusBar from "@/components/StatusBar.vue";
import LocalRunView from "@/views/LocalRunView.vue";
import ServerMonitorView from "@/views/ServerMonitorView.vue";
import ServersView from "@/views/ServersView.vue";
import ProjectView from "@/views/ProjectView.vue";
import HistoryView from "@/views/HistoryView.vue";
import SettingsView from "@/views/SettingsView.vue";
import ProjectModal from "@/components/ProjectModal.vue";
import AppDialogs from "@/components/AppDialogs.vue";

import type { Project } from "@/ipc/types";

const store = useAppStore();
const deployStore = useDeployStore();
const localRun = useLocalRunStore();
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
  <AppDialogs />
</template>
