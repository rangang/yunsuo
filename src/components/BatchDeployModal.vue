<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { AlertTriangle, CheckCircle2, Loader2, Rocket, XCircle } from "lucide-vue-next";
import { api } from "@/ipc";
import {
  isPackageProject,
  type DeployProfile,
  type Project,
  type Server,
} from "@/ipc/types";
import { useAppStore } from "@/stores/app";
import { useDeployStore } from "@/stores/deploy";
import UiDialog from "@/components/ui/UiDialog.vue";
import UiCheckbox from "@/components/ui/UiCheckbox.vue";

interface BatchDeployItem {
  project: Project;
  server: Server | null;
  envName: string;
  profile: DeployProfile | null;
  checked: boolean;
  /** 不可部署原因（非空时禁止勾选） */
  error: string | null;
}

const props = defineProps<{
  projects: Project[];
}>();

const emit = defineEmits<{
  (e: "close"): void;
  (e: "started", startedIds: number[]): void;
}>();

const store = useAppStore();
const deployStore = useDeployStore();

const loading = ref(true);
const launching = ref(false);
const skipBuild = ref(false);
const prodConfirmed = ref(false);
const items = ref<BatchDeployItem[]>([]);

function projectTypeLabel(p: Project): string {
  if (isPackageProject(p)) return "成品包";
  if (p.type === "java") return "Java";
  return "前端";
}

async function loadProfiles() {
  loading.value = true;
  const loaded = await Promise.all(
    props.projects.map(async (project): Promise<BatchDeployItem> => {
      const running = !!deployStore.states[project.id]?.running;
      const savedTarget = store.getProjectTarget(project.id);
      const server =
        (savedTarget ? store.servers.find((s) => s.id === savedTarget.serverId) : null) ??
        store.servers[0] ??
        null;
      const envName = savedTarget?.env || "default";

      if (running) {
        return {
          project,
          server,
          envName,
          profile: null,
          checked: false,
          error: "该项目正在部署或回滚中",
        };
      }
      if (!server) {
        return {
          project,
          server: null,
          envName,
          profile: null,
          checked: false,
          error: "请先添加并关联目标服务器",
        };
      }
      if (isPackageProject(project) && !project.artifact_path.trim()) {
        return {
          project,
          server,
          envName,
          profile: null,
          checked: false,
          error: "成品包项目尚未选择待上传文件/目录",
        };
      }
      try {
        const profile = await api.getProfile(project.id, server.id, envName);
        if (!profile || !profile.remote_dir.trim()) {
          return {
            project,
            server,
            envName,
            profile: profile ?? null,
            checked: false,
            error: `尚未配置「${server.name} / ${envName === "default" ? "默认环境" : envName}」的远程目录`,
          };
        }
        return {
          project,
          server,
          envName,
          profile,
          checked: true,
          error: null,
        };
      } catch (e) {
        return {
          project,
          server,
          envName,
          profile: null,
          checked: false,
          error: `读取部署配置失败: ${String(e)}`,
        };
      }
    })
  );
  items.value = loaded;
  loading.value = false;
}

onMounted(() => {
  void loadProfiles();
});

const readyCheckedItems = computed(() =>
  items.value.filter((item) => item.checked && !item.error && item.server && item.profile)
);

const hasSourceProject = computed(() =>
  readyCheckedItems.value.some((item) => !isPackageProject(item.project))
);

const prodItems = computed(() =>
  readyCheckedItems.value.filter((item) => item.profile?.is_prod)
);

const sameLocalPathWarning = computed(() => {
  const seen = new Map<string, string[]>();
  for (const item of readyCheckedItems.value) {
    if (isPackageProject(item.project) || skipBuild.value) continue;
    const key = item.project.local_path.trim().toLowerCase();
    if (!key) continue;
    const list = seen.get(key) ?? [];
    list.push(item.project.name);
    seen.set(key, list);
  }
  const dup = Array.from(seen.values()).filter((names) => names.length > 1);
  if (dup.length === 0) return null;
  return `以下项目共用同一本地源码目录，并发构建可能产生目录锁竞争：${dup.map((g) => g.join(" / ")).join("；")}`;
});

const canSubmit = computed(() => {
  if (loading.value || launching.value) return false;
  if (readyCheckedItems.value.length === 0) return false;
  if (prodItems.value.length > 0 && !prodConfirmed.value) return false;
  return true;
});

async function onConfirm() {
  if (!canSubmit.value) return;
  launching.value = true;
  const targets = readyCheckedItems.value;
  const startedIds: number[] = [];

  await Promise.allSettled(
    targets.map(async (item) => {
      const server = item.server!;
      const profile = item.profile!;
      store.setProjectTarget(item.project.id, server.id, item.envName);
      deployStore.startRun(item.project.id, "deploy", {
        serverId: server.id,
        envName: item.envName,
      });
      try {
        await api.startDeploy(
          item.project.id,
          server.id,
          item.envName,
          profile.remote_dir.trim(),
          {
            skip_build: !isPackageProject(item.project) && skipBuild.value,
            package_override: null,
          }
        );
        startedIds.push(item.project.id);
      } catch (e) {
        deployStore.failLocal(item.project.id, e);
      }
    })
  );

  launching.value = false;
  emit("started", startedIds);
}
</script>

<template>
  <UiDialog width="620px" @close="emit('close')">
    <template #header>
      <div class="batch-head">
        <span class="batch-icon" :class="{ warn: prodItems.length > 0 }">
          <AlertTriangle v-if="prodItems.length > 0" :size="16" />
          <Rocket v-else :size="16" />
        </span>
        <span class="ui-dialog-title">批量同时部署（{{ readyCheckedItems.length }}/{{ items.length }}）</span>
      </div>
    </template>

    <div class="batch-desc">
      以下项目将按各自记忆的服务器与环境<strong>同时并发执行</strong>，侧边栏会实时展示每个项目的部署状态，可随时切换查看各自日志。
    </div>

    <div v-if="loading" class="batch-loading">
      <Loader2 :size="16" class="spin" />
      <span>正在加载所选项目的部署配置…</span>
    </div>

    <div v-else class="batch-list">
      <div
        v-for="item in items"
        :key="item.project.id"
        class="batch-row"
        :class="{ invalid: !!item.error, unchecked: !item.checked && !item.error }"
      >
        <UiCheckbox
          v-model="item.checked"
          :disabled="!!item.error || launching"
        />
        <div class="batch-row-main">
          <div class="batch-row-top">
            <span class="batch-name">{{ item.project.name }}</span>
            <span class="batch-pill">{{ projectTypeLabel(item.project) }}</span>
            <span v-if="item.profile?.is_prod" class="tag red batch-env-tag">
              生产 · {{ item.envName === "default" ? "默认环境" : item.envName }}
            </span>
            <span v-else-if="item.profile" class="batch-env-pill">
              {{ item.envName === "default" ? "默认环境" : item.envName }}
            </span>
          </div>
          <div v-if="item.error" class="batch-row-err">
            <XCircle :size="13" />
            <span>{{ item.error }}</span>
          </div>
          <div v-else class="batch-row-meta mono">
            <span>{{ item.server?.name }}</span>
            <span class="sep">·</span>
            <span class="path" :title="item.profile?.remote_dir">{{ item.profile?.remote_dir }}</span>
          </div>
        </div>
        <CheckCircle2 v-if="!item.error && item.checked" :size="15" class="batch-ok-icon" />
      </div>
    </div>

    <div v-if="sameLocalPathWarning" class="batch-warn-box">
      <AlertTriangle :size="14" />
      <span>{{ sameLocalPathWarning }}</span>
    </div>

    <div v-if="!loading && hasSourceProject" class="batch-opt">
      <UiCheckbox
        v-model="skipBuild"
        :disabled="launching"
        label="跳过本地构建（直接上传本地现有产物）"
      />
    </div>

    <div v-if="!loading && prodItems.length > 0" class="batch-prod-confirm">
      <UiCheckbox
        v-model="prodConfirmed"
        :disabled="launching"
        :label="`包含 ${prodItems.length} 个生产环境项目，我已确认变更并知晓将同时影响线上服务`"
      />
    </div>

    <template #footer>
      <button class="btn ghost sm" :disabled="launching" @click="emit('close')">取消</button>
      <button class="btn primary sm" :disabled="!canSubmit" @click="onConfirm">
        <Loader2 v-if="launching" :size="14" class="spin" />
        <Rocket v-else :size="14" />
        <span>{{ launching ? "正在发起…" : `同时部署 ${readyCheckedItems.length} 个项目` }}</span>
      </button>
    </template>
  </UiDialog>
</template>

<style scoped>
.batch-head {
  display: flex;
  align-items: center;
  gap: 10px;
}

.batch-icon {
  width: 28px;
  height: 28px;
  border-radius: 50%;
  background: var(--cyan-dim);
  color: var(--cyan);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
}

.batch-icon.warn {
  background: var(--yellow-dim);
  color: var(--yellow);
}

.batch-desc {
  color: var(--muted);
  font-size: 12.5px;
  line-height: 1.55;
  margin-bottom: 12px;
}

.batch-loading {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 28px 0;
  color: var(--muted);
  font-size: 12.5px;
}

.batch-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  max-height: 320px;
  overflow-y: auto;
  padding-right: 2px;
}

.batch-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 9px 11px;
  border-radius: var(--r-md);
  border: 1px solid var(--border);
  background: var(--panel);
  transition: border-color 0.12s ease, opacity 0.12s ease;
}

.batch-row.unchecked {
  opacity: 0.62;
}

.batch-row.invalid {
  border-color: color-mix(in srgb, var(--red) 35%, var(--border));
  background: color-mix(in srgb, var(--red) 5%, var(--panel));
}

.batch-row-main {
  flex: 1;
  min-width: 0;
}

.batch-row-top {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.batch-name {
  font-size: 13px;
  font-weight: 600;
  color: var(--text);
}

.batch-pill,
.batch-env-pill {
  font-size: 10.5px;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--elev);
  color: var(--muted);
  border: 1px solid var(--border);
}

.batch-env-tag {
  font-size: 10.5px;
}

.batch-row-meta {
  margin-top: 3px;
  font-size: 11.5px;
  color: var(--muted);
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
}

.batch-row-meta .sep {
  opacity: 0.5;
}

.batch-row-meta .path {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.batch-row-err {
  margin-top: 3px;
  font-size: 11.5px;
  color: var(--red);
  display: flex;
  align-items: center;
  gap: 4px;
}

.batch-ok-icon {
  color: var(--green);
  flex: none;
}

.batch-warn-box {
  margin-top: 10px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: var(--yellow-dim);
  color: var(--yellow);
  font-size: 11.5px;
  line-height: 1.45;
  display: flex;
  align-items: flex-start;
  gap: 7px;
}

.batch-opt {
  margin-top: 12px;
}

.batch-prod-confirm {
  margin-top: 10px;
  padding: 9px 11px;
  border-radius: var(--r-md);
  background: color-mix(in srgb, var(--red) 7%, var(--panel));
  border: 1px solid color-mix(in srgb, var(--red) 30%, var(--border));
}

.spin {
  animation: batch-spin 0.9s linear infinite;
}

@keyframes batch-spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
