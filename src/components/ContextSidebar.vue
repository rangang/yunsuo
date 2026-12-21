<script setup lang="ts">
import { computed } from "vue";
import { Box, FolderCode, Package, Plus } from "lucide-vue-next";
import { useAppStore } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";

const store = useAppStore();
const deployStore = useDeployStore();
const emit = defineEmits<{ (e: "add-project"): void }>();

const mode = computed<"monitor" | "project" | null>(() => {
  if (store.view.kind === "monitor") return "monitor";
  if (store.view.kind === "project") return "project";
  return null;
});

function projectServerName(projectId: number): string {
  const target = store.getProjectTarget(projectId);
  if (target) {
    const srv = store.servers.find((s) => s.id === target.serverId);
    if (srv) return srv.name;
  }
  return store.servers[0]?.name ?? "未选服务器";
}

function projectDotClass(id: number): string {
  if (deployStore.getState(id).running) return "blue pulse";
  const st = store.projectStatus[id];
  if (st === "success") return "green";
  if (st === "failed") return "red";
  if (st === "cancelled") return "yellow";
  return "gray";
}

function serverCpu(id: number): number | null {
  return store.serverCpuCache[id] ?? null;
}

function serverDotClass(id: number): string {
  const cpu = serverCpu(id);
  if (cpu !== null) {
    if (cpu >= 85) return "red pulse";
    if (cpu >= 70) return "yellow pulse";
    return "green pulse";
  }
  const t = store.serverTests[id]?.result;
  if (t?.ok) return "green";
  if (t && !t.ok) return "red";
  return store.monitorServerId === id ? "blue" : "gray";
}
</script>

<template>
  <aside
    v-if="mode"
    class="context-pane"
    :class="{ collapsed: store.sidebarCollapsed }"
    aria-label="上下文列表"
  >
    <!-- 实时监控模式：服务器节点列表 -->
    <template v-if="mode === 'monitor'">
      <div class="ctx-head">
        <span>服务器节点</span>
        <button
          type="button"
          class="ctx-add"
          title="管理服务器"
          aria-label="管理服务器"
          @click="store.view = { kind: 'servers' }"
        >
          <Plus :size="16" :stroke-width="2.2" />
        </button>
      </div>
      <div class="ctx-list">
        <div
          v-for="s in store.servers"
          :key="s.id"
          class="ctx-item"
          :class="{ active: store.monitorServerId === s.id }"
          @click="store.openServerMonitor(s.id)"
        >
          <span class="dot" :class="serverDotClass(s.id)"></span>
          <div class="ctx-info">
            <div class="ctx-name">{{ s.name }}</div>
            <div class="ctx-sub mono">
              {{ s.server_type === "bt" ? "BT API" : `${s.host}:${s.port}` }}
            </div>
          </div>
          <span
            v-if="serverCpu(s.id) !== null"
            class="ctx-metric mono"
            :class="{
              warn: (serverCpu(s.id) ?? 0) >= 70 && (serverCpu(s.id) ?? 0) < 85,
              danger: (serverCpu(s.id) ?? 0) >= 85,
            }"
          >
            {{ Math.round(serverCpu(s.id) ?? 0) }}%
          </span>
        </div>
        <div v-if="store.loaded && store.servers.length === 0" class="ctx-empty">
          暂无节点
        </div>
      </div>
    </template>

    <!-- 一键部署模式：项目列表 -->
    <template v-else-if="mode === 'project'">
      <div class="ctx-head">
        <span>项目部署</span>
        <button
          type="button"
          class="ctx-add"
          title="添加项目"
          aria-label="添加项目"
          @click="emit('add-project')"
        >
          <Plus :size="16" :stroke-width="2.2" />
        </button>
      </div>
      <div class="ctx-list">
        <div
          v-for="p in store.projects"
          :key="p.id"
          class="ctx-item"
          :class="{ active: store.view.kind === 'project' && store.view.id === p.id }"
          @click="store.openProject(p.id)"
        >
          <span
            class="ctx-type-icon"
            :class="
              p.source_type === 'package' || p.type === 'package'
                ? 'is-pkg'
                : p.type === 'java'
                  ? 'is-java'
                  : 'is-web'
            "
            aria-hidden="true"
          >
            <Package v-if="p.source_type === 'package' || p.type === 'package'" :size="16" :stroke-width="1.9" />
            <Box v-else-if="p.type === 'java'" :size="16" :stroke-width="1.9" />
            <FolderCode v-else :size="16" :stroke-width="1.9" />
          </span>
          <div class="ctx-info">
            <div class="ctx-name">{{ p.name }}</div>
            <div class="ctx-sub" :title="projectServerName(p.id)">
              {{ p.source_type === "package" || p.type === "package" ? "成品包" : p.type === "java" ? "Java" : "前端" }}
              · {{ projectServerName(p.id) }}
            </div>
          </div>
          <span class="dot" :class="projectDotClass(p.id)"></span>
        </div>
        <div v-if="store.loaded && store.projects.length === 0" class="ctx-empty">
          暂无项目
        </div>
      </div>
    </template>
  </aside>
</template>

<style scoped>
.context-pane {
  width: 218px;
  flex: none;
  background: var(--chrome);
  border-right: 1px solid var(--border);
  display: flex;
  flex-direction: column;
  overflow: hidden;
  transition: width 0.2s var(--ease), opacity 0.16s var(--ease);
}
.context-pane.collapsed {
  width: 0;
  border-right: none;
  opacity: 0;
  pointer-events: none;
}

.ctx-head {
  height: 40px;
  padding: 0 10px 0 12px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  border-bottom: 1px solid var(--border);
  font-size: 12px;
  font-weight: 700;
  letter-spacing: 0.4px;
  color: var(--muted);
  flex: none;
  white-space: nowrap;
}

.ctx-add {
  width: 26px;
  height: 26px;
  border-radius: 7px;
  border: 1px solid var(--border-light);
  background: var(--elev);
  color: var(--text);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.14s, border-color 0.14s, color 0.14s, transform 0.12s;
}
.ctx-add:hover {
  background: var(--hover);
  border-color: var(--border-accent);
  color: var(--cyan);
}
.ctx-add:active {
  transform: scale(0.95);
}

.ctx-type-icon {
  width: 28px;
  height: 28px;
  border-radius: 7px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  background: var(--elev);
  color: var(--muted);
  transition: background 0.14s, color 0.14s;
}
.ctx-type-icon.is-java {
  background: var(--indigo-dim);
  color: var(--indigo);
}
.ctx-type-icon.is-web {
  background: var(--cyan-dim);
  color: var(--cyan);
}
.ctx-type-icon.is-pkg {
  background: var(--yellow-dim);
  color: var(--yellow);
}

.ctx-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 8px;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.ctx-item {
  position: relative;
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 7px 10px;
  border-radius: 7px;
  border: 1px solid transparent;
  color: var(--muted);
  cursor: pointer;
  transition: background 0.14s var(--ease), border-color 0.14s var(--ease), color 0.14s var(--ease);
}
.ctx-item:hover {
  background: var(--hover);
  color: var(--text);
}
.ctx-item.active {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
  color: var(--text);
}
.ctx-item.active:hover {
  background: var(--cyan-dim);
  border-color: var(--cyan);
}
.ctx-item.active::before {
  content: "";
  position: absolute;
  left: -1px;
  top: 7px;
  bottom: 7px;
  width: 3px;
  border-radius: 0 3px 3px 0;
  background: var(--cyan);
  box-shadow: 0 0 8px var(--cyan-glow);
}
.ctx-item.active .ctx-sub {
  color: var(--muted);
}

.ctx-info {
  flex: 1;
  min-width: 0;
}
.ctx-name {
  font-size: 12.5px;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.ctx-sub {
  font-size: 10.5px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  margin-top: 1px;
}
.ctx-metric {
  font-size: 11px;
  font-weight: 600;
  color: var(--cyan);
  flex: none;
}
.ctx-metric.warn {
  color: var(--yellow);
}
.ctx-metric.danger {
  color: var(--red);
}

.ctx-empty {
  font-size: 12px;
  color: var(--faint);
  padding: 16px 10px;
  text-align: center;
}
</style>
