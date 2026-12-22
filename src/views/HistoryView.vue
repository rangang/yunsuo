<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { Clock, RefreshCw } from "lucide-vue-next";
import { useAppStore } from "@/stores/app";
import { normalizeHistoryLogLines, useDeployStore } from "@/stores/deploy";
import { useDialogs } from "@/stores/dialogs";
import { api, exportTextFile } from "@/ipc";
import type { HistoryRecord } from "@/ipc/types";
import UiSelect, { type SelectOption } from "@/components/ui/UiSelect.vue";
import UiDialog from "@/components/ui/UiDialog.vue";
import UiPagination from "@/components/ui/UiPagination.vue";

const store = useAppStore();
const deployStore = useDeployStore();
const dialogs = useDialogs();
const records = ref<HistoryRecord[]>([]);
const filterProject = ref<number | null>(null);
const page = ref(1);
const pageSize = ref(20);
const total = ref(0);
const successCount = ref(0);
const avgDurationMs = ref(0);
const loading = ref(false);
const logModal = ref<{ id: number; content: string } | null>(null);
let requestSeq = 0;

const projectName = (id: number) => store.projects.find((p) => p.id === id)?.name ?? `#${id}`;
const serverName = (id: number) => (id === 0 ? "本地" : store.servers.find((s) => s.id === id)?.name ?? `#${id}`);
const projectFilterOptions = computed<SelectOption[]>(() => [
  { label: "全部项目", value: null },
  ...store.projects.map((p) => ({ label: p.name, value: p.id })),
]);

const stats = computed(() => {
  const count = total.value;
  return {
    total: count,
    rate: count ? Math.round((successCount.value / count) * 100) : 0,
    avg: avgDurationMs.value,
  };
});

function fmtDuration(ms: number): string {
  const s = Math.round(ms / 1000);
  return s >= 60 ? `${Math.floor(s / 60)}m ${s % 60}s` : `${s}s`;
}

const stepNames: Record<string, string> = {
  prepare: "准备", build: "本地构建", package: "产物打包", connect: "连接服务器",
  upload: "上传", deploy: "远程部署", verify: "健康检查", rollback: "回滚",
};

async function load() {
  const seq = ++requestSeq;
  loading.value = true;
  try {
    const res = await api.listHistoryPage(filterProject.value, page.value, pageSize.value);
    // 防止快速切换页码或筛选时旧请求结果覆盖新状态
    if (seq !== requestSeq) return;
    records.value = res.items;
    total.value = res.total;
    page.value = res.page;
    pageSize.value = res.page_size;
    successCount.value = res.success_count;
    avgDurationMs.value = res.avg_duration_ms;
  } finally {
    if (seq === requestSeq) {
      loading.value = false;
    }
  }
}

function onProjectFilterChange(v: string | number | null) {
  filterProject.value = typeof v === "number" ? v : null;
  page.value = 1;
  load();
}

function onPageChange(payload: { page: number; pageSize: number }) {
  page.value = payload.page;
  pageSize.value = payload.pageSize;
  load();
}

async function viewLog(r: HistoryRecord) {
  try {
    const rawContent = await api.getHistoryLog(r.id);
    const content = normalizeHistoryLogLines(rawContent.split(/\r?\n/), r.started_at).join("\n");
    logModal.value = { id: r.id, content };
  } catch (e) {
    await dialogs.alert(String(e), "无法查看日志");
  }
}

async function rollbackTo(r: HistoryRecord) {
  const ok = await dialogs.confirm(
    `确定回滚「${projectName(r.project_id)}」到备份 ${r.backup_ref}？\n将恢复该备份并重启服务，当前线上版本会被替换。`,
    { title: "回滚确认", danger: true }
  );
  if (!ok) return;
  const prevState = deployStore.snapshotState(r.project_id);
  store.setProjectTarget(r.project_id, r.server_id, r.env_name);
  deployStore.startRun(r.project_id, "rollback", { serverId: r.server_id, envName: r.env_name });
  store.openProject(r.project_id);
  try {
    await api.rollback(r.project_id, r.server_id, r.env_name, r.backup_ref);
  } catch (e) {
    deployStore.restoreState(r.project_id, prevState);
    await dialogs.alert(String(e), "回滚失败");
  }
}

async function exportLog() {
  if (!logModal.value) return;
  await exportTextFile(`deploy_${logModal.value.id}.log`, logModal.value.content);
}

async function openExportedPath(path: string) {
  try {
    await api.revealPath(path);
  } catch (e) {
    await dialogs.alert(String(e), "无法打开文件位置");
  }
}

onMounted(load);
</script>

<template>
  <div class="main">
    <div class="page-head">
      <div style="display: flex; align-items: center; gap: 10px">
        <span class="page-title">部署历史</span>
        <span v-if="total > 0" class="tag gray mono">{{ stats.total }}</span>
      </div>
      <div class="head-right">
        <UiSelect
          :model-value="filterProject"
          :options="projectFilterOptions"
          placeholder="全部项目"
          width="176px"
          @update:model-value="onProjectFilterChange"
        />
        <button class="btn ghost sm" :disabled="loading" @click="load">
          <RefreshCw :size="15" :stroke-width="2" :class="{ 'animate-spin': loading }" />
          {{ loading ? "刷新中…" : "刷新" }}
        </button>
      </div>
    </div>

    <div class="stat-cards" v-if="total > 0">
      <div class="stat-card"><div class="s-label">总次数</div><div class="s-num mono blue">{{ stats.total }}</div></div>
      <div class="stat-card"><div class="s-label">成功率</div><div class="s-num mono green">{{ stats.rate }}%</div></div>
      <div class="stat-card"><div class="s-label">平均耗时</div><div class="s-num mono">{{ fmtDuration(stats.avg) }}</div></div>
    </div>

    <div v-if="total > 0" class="card history-card">
      <div class="table-wrap">
        <table class="table">
        <thead>
          <tr>
            <th style="width: 44px">#</th><th>时间</th><th>项目</th><th>环境</th><th>类型</th>
            <th>服务器</th><th>状态</th><th>耗时</th><th>失败步骤</th><th style="text-align: right">操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="r in records" :key="r.id">
            <td class="mono" style="color: var(--faint)">{{ r.id }}</td>
            <td>{{ r.started_at }}</td>
            <td><b>{{ projectName(r.project_id) }}</b><div class="sub mono">{{ r.remote_dir }}</div></td>
            <td><span class="tag" :class="r.env_name === 'default' || r.env_name === 'local' ? 'gray' : 'red'">{{ r.env_name === "default" ? "默认" : r.env_name === "local" ? "本地" : r.env_name }}</span></td>
            <td>
              <span class="tag" :class="r.kind === 'rollback' ? 'yellow' : r.kind === 'package' ? 'purple' : 'blue'">
                {{ r.kind === "rollback" ? "回滚" : r.kind === "package" ? "仅打包" : "部署" }}
              </span>
            </td>
            <td>{{ serverName(r.server_id) }}</td>
            <td>
              <span class="tag" :class="r.status === 'success' ? 'green' : r.status === 'failed' ? 'red' : 'gray'">
                {{ r.status === "success" ? "✓ 成功" : r.status === "failed" ? "✕ 失败" : "○ 已取消" }}
              </span>
            </td>
            <td class="mono">{{ fmtDuration(r.duration_ms) }}</td>
            <td>
              <span v-if="r.failed_step" style="color: var(--red)">{{ stepNames[r.failed_step] ?? r.failed_step }}</span>
              <span v-else style="color: var(--faint)">—</span>
              <div v-if="r.message && r.status === 'failed'" class="sub">{{ r.message }}</div>
            </td>
            <td style="text-align: right; white-space: nowrap">
              <span v-if="r.log_file" class="link" @click="viewLog(r)">查看日志</span>
              <template v-if="r.kind === 'package' && r.status === 'success' && r.remote_dir">&nbsp;&nbsp;<span class="link" @click="openExportedPath(r.remote_dir)">打开位置</span></template>
              <template v-if="r.backup_ref && r.kind === 'deploy'">&nbsp;&nbsp;<span class="link" @click="rollbackTo(r)">回滚到此</span></template>
            </td>
          </tr>
        </tbody>
      </table>
      </div>
      <UiPagination
        :page="page"
        :page-size="pageSize"
        :total="total"
        :disabled="loading"
        @change="onPageChange"
      />
    </div>

    <div v-else-if="!loading" class="empty-state">
      <div class="e-icon">
        <Clock :size="44" :stroke-width="1.5" />
      </div>
      <div class="e-title">暂无部署记录</div>
      <div class="e-desc">执行部署后将自动记录耗时、日志与可回滚版本</div>
    </div>

    <UiDialog
      v-if="logModal"
      :title="`部署日志 #${logModal.id}`"
      width="760px"
      @close="logModal = null"
    >
      <div class="terminal" style="max-height: 60vh">
        <div class="term-body" style="max-height: 56vh">{{ logModal.content }}</div>
      </div>
      <template #footer>
        <button class="btn ghost sm" @click="exportLog">导出日志</button>
        <button class="btn ghost sm" @click="logModal = null">关闭</button>
      </template>
    </UiDialog>
  </div>
</template>

<style scoped>
.stat-cards { display: flex; gap: 14px; margin-bottom: 18px; }
.stat-card { flex: 1; background: var(--panel); border: 1px solid var(--border); border-radius: 12px; padding: 15px 18px; }
.stat-card .s-num { font-size: 24px; font-weight: 700; margin-top: 4px; }
.stat-card .s-label { font-size: 12px; color: var(--faint); }
.stat-card .s-num.green { color: var(--green); }
.stat-card .s-num.blue { color: var(--blue); }
.history-card { padding: 6px 10px; flex: 1; display: flex; flex-direction: column; min-height: 0; }
.table-wrap { flex: 1; overflow-x: auto; }
.table { width: 100%; border-collapse: collapse; font-size: 13px; }
.table th { text-align: left; padding: 10px 14px; color: var(--faint); font-weight: 600; font-size: 12px; border-bottom: 1px solid var(--border); letter-spacing: 0.5px; }
.table td { padding: 12px 14px; border-bottom: 1px solid var(--border); color: var(--text); }
.table tr:last-child td { border-bottom: none; }
.table .sub { color: var(--faint); font-size: 11.5px; margin-top: 2px; max-width: 260px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>