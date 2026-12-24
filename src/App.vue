<script setup lang="ts">
import { defineAsyncComponent, onMounted, onUnmounted, ref } from "vue";
import { onNotificationAction } from "@/ipc";
import { useAppStore } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";
import { useLocalRunStore } from "@/stores/localRun";
import { useUpdaterStore } from "@/stores/updater";
import TitleBar from "@/components/TitleBar.vue";
import ActivityRail from "@/components/ActivityRail.vue";
import ContextSidebar from "@/components/ContextSidebar.vue";
import ProjectView from "@/views/ProjectView.vue";
import AppDialogs from "@/components/AppDialogs.vue";

// NOTE: 懒加载次级页面与重型弹窗，减小首屏主包体积与初始 WebView 内存占用
const ProjectModal = defineAsyncComponent(() => import("@/components/ProjectModal.vue"));
const UpdateModal = defineAsyncComponent(() => import("@/components/UpdateModal.vue"));
const LocalRunView = defineAsyncComponent(() => import("@/views/LocalRunView.vue"));
const ServerMonitorView = defineAsyncComponent(() => import("@/views/ServerMonitorView.vue"));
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

let unlistenNotifyAction: (() => void) | null = null;
let disposed = false;

onMounted(async () => {
  store.refresh();
  deployStore.ensureInit();
  localRun.ensureInit();
  updater.init();
  const unlisten = await onNotificationAction((ev) => {
    if (ev.action === "open_project" && typeof ev.project_id === "number") {
      deployStore.markSeen(ev.project_id);
      store.openProject(ev.project_id);
    }
  });
  if (disposed) {
    unlisten();
  } else {
    unlistenNotifyAction = unlisten;
  }
});

onUnmounted(() => {
  disposed = true;
  if (unlistenNotifyAction) {
    unlistenNotifyAction();
    unlistenNotifyAction = null;
  }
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
      <ServerMonitorView v-else-if="store.view.kind === 'monitor' || store.view.kind === 'servers'" />
      <HistoryView v-else-if="store.view.kind === 'history'" />
      <SettingsView v-else />
    </div>
  </div>
  <ProjectModal v-if="showProjectModal" :project="null" @close="showProjectModal = false" @saved="onProjectCreated" />
  <UpdateModal />
  <AppDialogs />
</template>
