<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import {
  AlertTriangle,
  ArrowDownToLine,
  Box,
  Check,
  ChevronDown,
  ChevronRight,
  ExternalLink,
  FileArchive,
  FolderSearch,
  Play,
  Plus,
  RotateCw,
  Search,
  Settings2,
  Share2,
  Sparkles,
  Square,
  Terminal,
  Trash2,
  Unplug,
  Upload,
  X,
} from "lucide-vue-next";
import { api } from "@/ipc";
import type { LocalLogLine, LocalService } from "@/ipc/types";
import { useLocalRunStore } from "@/stores/localRun";
import { useDialogs } from "@/stores/dialogs";
import LocalServiceModal from "@/components/LocalServiceModal.vue";
import ScanMavenModal from "@/components/ScanMavenModal.vue";
import ConfigShareModal from "@/components/ConfigShareModal.vue";
import ConfigImportModal from "@/components/ConfigImportModal.vue";

const store = useLocalRunStore();
const dialogs = useDialogs();

const svcFilter = ref("");
const logSearch = ref("");
const levelFilter = ref<"all" | "warn" | "error">("all");
const autoScroll = ref(true);
const showAllLogs = ref(false);
const DEFAULT_RENDER_LINES = 400;
const collapsedGroups = ref<Record<string, boolean>>({});
const termRef = ref<HTMLElement | null>(null);
const copyHint = ref("");
const nowMs = ref(Date.now());
let timer: ReturnType<typeof setInterval> | null = null;
let memTimer: ReturnType<typeof setInterval> | null = null;
let scrollRaf = 0;
let lastScrollTop = 0;
let programmaticScroll = false;

const showServiceModal = ref(false);
const editingService = ref<LocalService | null>(null);
const showScanModal = ref(false);
const showShareModal = ref(false);
const shareInitialServiceId = ref<number | null>(null);
const shareInitialGroupName = ref<string | undefined>(undefined);
const showImportModal = ref(false);

function openShareAll() {
  shareInitialServiceId.value = null;
  shareInitialGroupName.value = undefined;
  showShareModal.value = true;
}

function openShareService(svc: LocalService) {
  shareInitialServiceId.value = svc.id;
  shareInitialGroupName.value = svc.group_name;
  showShareModal.value = true;
}

async function onLocalImported(saved: LocalService[]) {
  await store.refresh();
  if (saved.length > 0) {
    store.selectService(saved[0].id);
  }
}

onMounted(async () => {
  await store.ensureInit();
  await store.refreshMemoryUsage();
  scheduleScrollToBottom();
  timer = setInterval(() => {
    // 仅在有运行中服务时刷新耗时显示，空闲状态零重渲染开销
    if (store.runningCount > 0) {
      nowMs.value = Date.now();
    }
  }, 1000);
  // 每 5 秒采样一次活跃服务物理内存（空闲时零系统调用）
  memTimer = setInterval(() => {
    if (store.activeCount > 0) {
      store.refreshMemoryUsage();
    }
  }, 5000);
});

onUnmounted(() => {
  if (timer) clearInterval(timer);
  if (memTimer) clearInterval(memTimer);
  if (scrollRaf) cancelAnimationFrame(scrollRaf);
});

const selectedService = computed(
  () => store.services.find((s) => s.id === store.selectedId) ?? null,
);

const selectedState = computed(() =>
  selectedService.value ? store.getState(selectedService.value.id) : null,
);

const activePort = computed(() => {
  if (!selectedService.value || !selectedState.value) return 0;
  return selectedState.value.detected_port || selectedService.value.port || 0;
});

const rawLogs = computed<LocalLogLine[]>(() =>
  selectedService.value ? (store.logs[selectedService.value.id] ?? []) : [],
);

const filteredLogs = computed(() => {
  const kw = logSearch.value.trim().toLowerCase();
  return rawLogs.value.filter((line) => {
    if (levelFilter.value === "error" && line.level !== "error") return false;
    if (levelFilter.value === "warn" && line.level !== "warn" && line.level !== "error") return false;
    if (kw && !line.text.toLowerCase().includes(kw)) return false;
    return true;
  });
});

/** 默认仅渲染最新 400 行 DOM 节点，显著降低 WebView2 渲染内存（搜索/过滤/手动展开时全量展示） */
const hiddenLogCount = computed(() => {
  if (showAllLogs.value || logSearch.value.trim() || levelFilter.value !== "all") return 0;
  return Math.max(0, filteredLogs.value.length - DEFAULT_RENDER_LINES);
});

const visibleLogs = computed(() => {
  const hidden = hiddenLogCount.value;
  return hidden > 0 ? filteredLogs.value.slice(hidden) : filteredLogs.value;
});

interface ServiceGroup {
  name: string;
  items: LocalService[];
  runningCount: number;
}

const groupedServices = computed<ServiceGroup[]>(() => {
  const kw = svcFilter.value.trim().toLowerCase();
  const map = new Map<string, LocalService[]>();
  for (const s of store.services) {
    if (kw) {
      const st = store.getState(s.id);
      const portStr = String(st.detected_port || s.port || "");
      const matched =
        s.name.toLowerCase().includes(kw) ||
        s.group_name.toLowerCase().includes(kw) ||
        s.module_path.toLowerCase().includes(kw) ||
        portStr.includes(kw);
      if (!matched) continue;
    }
    const g = s.group_name.trim() || "未分组服务";
    const list = map.get(g) ?? [];
    list.push(s);
    map.set(g, list);
  }
  return Array.from(map.entries()).map(([name, items]) => ({
    name,
    items,
    runningCount: items.filter((i) => store.getState(i.id).status === "running").length,
  }));
});

const currentLogVersion = computed(() =>
  selectedService.value ? (store.logVersions[selectedService.value.id] ?? 0) : 0,
);

function scrollToBottomNow() {
  const el = termRef.value;
  if (!el) return;
  programmaticScroll = true;
  el.scrollTop = el.scrollHeight;
  lastScrollTop = el.scrollTop;
  // 下一帧做二次校准，避免刚渲染的行换行后尚未完全触底，并释放程序滚动标记
  requestAnimationFrame(() => {
    if (termRef.value && autoScroll.value) {
      termRef.value.scrollTop = termRef.value.scrollHeight;
      lastScrollTop = termRef.value.scrollTop;
    }
    programmaticScroll = false;
  });
}

function scheduleScrollToBottom() {
  if (!autoScroll.value) return;
  if (scrollRaf) cancelAnimationFrame(scrollRaf);
  scrollRaf = requestAnimationFrame(() => {
    scrollRaf = 0;
    if (autoScroll.value) {
      scrollToBottomNow();
    }
  });
}

// 切换服务时恢复自动滚底、折叠旧日志并滚动到该服务最新日志位置
watch(
  () => store.selectedId,
  () => {
    autoScroll.value = true;
    showAllLogs.value = false;
    lastScrollTop = 0;
    nextTick(() => scheduleScrollToBottom());
  },
);

// 监听日志版本号与筛选结果长度变化（flush: 'post' 确保 DOM 已更新完成再滚底）
watch(
  () => [currentLogVersion.value, filteredLogs.value.length],
  () => {
    if (autoScroll.value) {
      scheduleScrollToBottom();
    }
  },
  { flush: "post" },
);

function onTermScroll() {
  const el = termRef.value;
  if (!el) return;
  const currentTop = el.scrollTop;
  if (programmaticScroll) {
    lastScrollTop = currentTop;
    return;
  }
  const distFromBottom = el.scrollHeight - currentTop - el.clientHeight;
  if (distFromBottom < 36) {
    autoScroll.value = true;
  } else if (currentTop < lastScrollTop - 2) {
    // 仅在用户主动向上滚动离开底部时才暂停自动滚底，避免新日志撑高容器误关闭自动滚底
    autoScroll.value = false;
  }
  lastScrollTop = currentTop;
}

function toggleGroup(name: string) {
  collapsedGroups.value[name] = !collapsedGroups.value[name];
}

function formatMemMb(mb: number | undefined): string {
  if (!mb || mb <= 0) return "";
  if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
  return `${mb} MB`;
}

function formatDuration(startedAt: number | null): string {
  if (!startedAt) return "";
  const sec = Math.max(0, Math.floor((nowMs.value - startedAt) / 1000));
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${s}s`;
  return `${s}s`;
}

function statusLabel(status: string): string {
  const map: Record<string, string> = {
    running: "运行中",
    building: "编译中",
    starting: "启动中",
    stopping: "停止中",
    error: "异常退出",
    stopped: "已停止",
  };
  return map[status] ?? status;
}

function statusTagClass(status: string): string {
  if (status === "running") return "green";
  if (status === "building" || status === "starting" || status === "stopping") return "blue";
  if (status === "error") return "red";
  return "gray";
}

function modeLabel(mode: string): string {
  if (mode === "maven") return "Maven 快启";
  if (mode === "jar") return "JAR 运行";
  return "自定义命令";
}

function isRunningLike(id: number): boolean {
  const st = store.getState(id).status;
  return st === "running" || st === "starting" || st === "building";
}

function openAddModal() {
  editingService.value = null;
  showServiceModal.value = true;
}

function openEditModal(svc: LocalService) {
  editingService.value = svc;
  showServiceModal.value = true;
}

async function handleStart(id: number, withBuild = false, cleanTarget = false) {
  try {
    await store.startService(id, withBuild, cleanTarget);
  } catch (e) {
    await dialogs.alert(String(e), "启动失败");
  }
}

async function handleStop(id: number) {
  await store.stopService(id);
}

async function handleStartAll() {
  const ids = store.services.map((s) => s.id);
  if (ids.length === 0) return;
  try {
    await store.startBatch(ids, false);
  } catch (e) {
    await dialogs.alert(String(e), "批量启动失败");
  }
}

async function handleStartGroup(group: ServiceGroup) {
  try {
    await store.startBatch(
      group.items.map((i) => i.id),
      false,
    );
  } catch (e) {
    await dialogs.alert(String(e), "分组启动失败");
  }
}

async function handleStopGroup(group: ServiceGroup) {
  await store.stopBatch(group.items.map((i) => i.id));
}

async function handleKillPort() {
  const port = activePort.value;
  if (!port) return;
  const ok = await dialogs.confirm(
    `确定结束占用本机端口 ${port} 的进程？`,
    { title: "释放端口", danger: true },
  );
  if (!ok) return;
  try {
    const n = await api.killLocalPort(port, selectedService.value?.id ?? null);
    await dialogs.alert(
      n > 0 ? `已结束 ${n} 个占用端口 ${port} 的进程，现在可以重新启动服务。` : `未发现监听端口 ${port} 的进程。`,
      "端口释放",
    );
  } catch (e) {
    await dialogs.alert(String(e), "释放端口失败");
  }
}

function scrollToBottom() {
  autoScroll.value = true;
  scrollToBottomNow();
}

async function openPortInBrowser() {
  if (!activePort.value) return;
  try {
    await api.openLocalUrl(`http://localhost:${activePort.value}`);
  } catch (e) {
    await dialogs.alert(String(e), "打开浏览器失败");
  }
}

/** 一键提取最近报错上下文，跳过 Maven 收尾提示，优先定位 Spring Boot 真实根因堆栈 */
async function copyErrorForAi() {
  const svc = selectedService.value;
  if (!svc) return;
  const lines = rawLogs.value;
  if (lines.length === 0) {
    copyHint.value = "暂无日志";
    setTimeout(() => (copyHint.value = ""), 1800);
    return;
  }
  const isMavenNoise = (text: string) =>
    text.startsWith("✖ 服务异常退出") ||
    text.includes("To see the full stack trace") ||
    text.includes("Re-run Maven using") ||
    text.includes("For more information about the errors") ||
    text.includes("[Help 1]") ||
    text.includes("MojoExecutionException") ||
    text.includes("Failed to execute goal org.springframework.boot:spring-boot-maven-plugin") ||
    text.trim() === "[ERROR]";

  // 优先找 Spring Boot 启动失败核心标识或真正的业务 ERROR 行（从后往前找）
  let anchorIdx = -1;
  for (let i = lines.length - 1; i >= 0; i--) {
    const t = lines[i].text;
    if (
      t.includes("APPLICATION FAILED TO START") ||
      t.includes("Caused by:") ||
      t.includes("Exception:")
    ) {
      anchorIdx = i;
      break;
    }
  }
  if (anchorIdx < 0) {
    for (let i = lines.length - 1; i >= 0; i--) {
      if (lines[i].level === "error" && !isMavenNoise(lines[i].text)) {
        anchorIdx = i;
        break;
      }
    }
  }
  const slice =
    anchorIdx >= 0
      ? lines.slice(Math.max(0, anchorIdx - 20), Math.min(lines.length, anchorIdx + 80))
      : lines.slice(-100);
  const header = [
    `服务: ${svc.name}`,
    `工作目录: ${svc.work_dir}`,
    svc.module_path ? `模块: ${svc.module_path}` : "",
    svc.spring_profile ? `Profile: ${svc.spring_profile}` : "",
    "--- 日志片段 ---",
  ]
    .filter(Boolean)
    .join("\n");
  const body = slice.map((l) => `[${l.ts}] ${l.text}`).join("\n");
  try {
    await navigator.clipboard.writeText(`${header}\n${body}`);
    copyHint.value = anchorIdx >= 0 ? "已复制报错堆栈 ✓" : "已复制最近日志 ✓";
  } catch {
    copyHint.value = "复制失败";
  }
  setTimeout(() => (copyHint.value = ""), 2200);
}
</script>

<template>
  <div class="local-main">
    <!-- 顶部全局工具栏 -->
    <div class="local-topbar">
      <span class="title">本地运行</span>
      <div class="summary">
        <span><i class="st-dot running"></i>运行中 <b>{{ store.runningCount }}</b></span>
        <span v-if="store.startingCount > 0"><i class="st-dot starting"></i>启动中 <b style="color: var(--blue)">{{ store.startingCount }}</b></span>
        <span v-if="store.errorCount > 0"><i class="st-dot error"></i>异常 <b style="color: var(--red)">{{ store.errorCount }}</b></span>
        <span v-if="store.totalMemoryMb > 0">总内存 <b class="mono" style="color: var(--cyan)">{{ formatMemMb(store.totalMemoryMb) }}</b></span>
        <span>共 {{ store.services.length }} 个服务</span>
      </div>
      <div class="top-actions">
        <button class="btn ghost sm" @click="showImportModal = true">
          <Upload :size="15" :stroke-width="2" />
          导入
        </button>
        <button class="btn ghost sm" :disabled="store.services.length === 0" @click="openShareAll">
          <Share2 :size="15" :stroke-width="2" />
          分享
        </button>
        <button class="btn ghost sm" @click="showScanModal = true">
          <FolderSearch :size="15" :stroke-width="2" />
          扫描 Maven 多模块
        </button>
        <button class="btn ghost sm" @click="openAddModal">
          <Plus :size="15" :stroke-width="2.2" />
          添加服务
        </button>
        <button class="btn success sm" :disabled="store.services.length === 0" @click="handleStartAll">
          <Play :size="14" fill="currentColor" :stroke-width="2" />
          全部启动
        </button>
        <button class="btn danger-ghost sm" :disabled="store.activeCount === 0" @click="store.stopAll()">
          <Square :size="13" fill="currentColor" :stroke-width="2" />
          全部停止
        </button>
      </div>
    </div>

    <!-- 主体左右分栏 -->
    <div class="local-body">
      <!-- 左侧分组服务树 -->
      <div class="svc-pane">
        <div class="svc-search">
          <div class="svc-search-box">
            <Search :size="15" :stroke-width="2" class="svc-search-icon" />
            <input v-model="svcFilter" class="svc-search-input" placeholder="筛选服务名、分组或端口..." />
          </div>
        </div>

        <div class="svc-list">
          <div v-if="store.services.length === 0" class="svc-empty">
            暂无本地服务，可点击上方按钮导入或添加
          </div>

          <div v-for="group in groupedServices" :key="group.name" class="svc-group">
            <div class="svc-group-head" @click="toggleGroup(group.name)">
              <span class="g-arrow" aria-hidden="true">
                <ChevronRight v-if="collapsedGroups[group.name]" :size="15" :stroke-width="2.2" />
                <ChevronDown v-else :size="15" :stroke-width="2.2" />
              </span>
              <span class="g-name">{{ group.name }}</span>
              <span class="g-count">{{ group.runningCount }}/{{ group.items.length }}</span>
              <div v-if="groupedServices.length > 1" class="g-ops" @click.stop>
                <button class="icon-btn green" title="启动整组" @click="handleStartGroup(group)">
                  <Play :size="13" fill="currentColor" :stroke-width="2" />
                </button>
                <button class="icon-btn red" title="停止整组" @click="handleStopGroup(group)">
                  <Square :size="12" fill="currentColor" :stroke-width="2" />
                </button>
              </div>
            </div>

            <template v-if="!collapsedGroups[group.name]">
              <div
                v-for="svc in group.items"
                :key="svc.id"
                class="svc-item"
                :class="{
                  active: store.selectedId === svc.id,
                  stopped: store.getState(svc.id).status === 'stopped',
                }"
                @click="store.selectService(svc.id)"
              >
                <span
                  class="svc-type-icon"
                  :class="svc.run_mode === 'maven' ? 'is-maven' : svc.run_mode === 'jar' ? 'is-jar' : 'is-cmd'"
                  aria-hidden="true"
                >
                  <Box v-if="svc.run_mode === 'maven'" :size="16" :stroke-width="1.9" />
                  <FileArchive v-else-if="svc.run_mode === 'jar'" :size="16" :stroke-width="1.9" />
                  <Terminal v-else :size="16" :stroke-width="1.9" />
                  <span class="st-dot svc-badge-dot" :class="store.getState(svc.id).status"></span>
                </span>
                <div class="svc-info">
                  <div class="svc-name-row">
                    <span class="svc-name">{{ svc.name }}</span>
                    <span
                      v-if="store.getState(svc.id).detected_port || svc.port"
                      class="svc-port"
                      :class="{
                        err: store.getState(svc.id).port_conflict,
                        muted: store.getState(svc.id).status === 'stopped' && !store.getState(svc.id).port_conflict,
                      }"
                    >
                      :{{ store.getState(svc.id).detected_port || svc.port }}{{ store.getState(svc.id).port_conflict ? " 占用" : "" }}
                    </span>
                  </div>
                  <div class="svc-sub">
                    <template v-if="store.getState(svc.id).status === 'running'">
                      <span v-if="svc.spring_profile">{{ svc.spring_profile }}</span>
                      <span v-if="svc.spring_profile">·</span>
                      <span>运行 {{ formatDuration(store.getState(svc.id).started_at) }}</span>
                      <template v-if="store.memoryMap[svc.id]">
                        <span>·</span>
                        <span class="mono" style="color: var(--cyan)">{{ formatMemMb(store.memoryMap[svc.id]) }}</span>
                      </template>
                    </template>
                    <template v-else-if="store.getState(svc.id).status === 'building' || store.getState(svc.id).status === 'starting'">
                      <span style="color: var(--blue)">{{ store.getState(svc.id).message || "启动中..." }}</span>
                    </template>
                    <template v-else-if="store.getState(svc.id).status === 'error'">
                      <span style="color: var(--red)">{{ store.getState(svc.id).message || "异常退出" }}</span>
                    </template>
                    <template v-else>
                      <span>已停止</span>
                      <span v-if="svc.spring_profile">· {{ svc.spring_profile }}</span>
                    </template>
                  </div>
                </div>
              </div>
            </template>
          </div>
        </div>
      </div>

      <!-- 右侧日志控制台 -->
      <div class="console-pane">
        <template v-if="selectedService && selectedState">
          <div class="svc-header-card">
            <div class="svc-header-top">
              <span class="st-dot" :class="selectedState.status" style="width: 10px; height: 10px"></span>
              <span class="h-name">{{ selectedService.name }}</span>
              <span class="tag" :class="statusTagClass(selectedState.status)">{{ statusLabel(selectedState.status) }}</span>
              <span class="tag blue">{{ modeLabel(selectedService.run_mode) }}</span>
              <span v-if="selectedService.jdwp_port > 0" class="tag purple">JDWP :{{ selectedService.jdwp_port }}</span>

              <div class="h-btns">
                <button
                  v-if="selectedState.port_conflict && activePort > 0"
                  class="btn danger-ghost sm"
                  @click="handleKillPort"
                >
                  <Unplug :size="15" :stroke-width="2" />
                  释放端口 :{{ activePort }}
                </button>
                <button
                  v-if="selectedService.run_mode === 'maven'"
                  class="btn sm"
                  :class="selectedState.stale_target ? 'warn-ghost' : 'ghost'"
                  title="先删除该模块的 target 目录再重新编译启动，解决切分支/删文件导致的旧产物残留"
                  @click="handleStart(selectedService.id, false, true)"
                >
                  <Trash2 :size="14" :stroke-width="2" />
                  {{ isRunningLike(selectedService.id) ? "清理并重启" : "清理并启动" }}
                </button>
                <button
                  v-if="selectedService.build_command"
                  class="btn primary sm"
                  @click="handleStart(selectedService.id, true)"
                >
                  <RotateCw :size="14" :stroke-width="2.1" />
                  {{ isRunningLike(selectedService.id) ? "编译并重启" : "编译并启动" }}
                </button>
                <button
                  v-if="!isRunningLike(selectedService.id)"
                  class="btn success sm"
                  @click="handleStart(selectedService.id, false)"
                >
                  <Play :size="14" fill="currentColor" :stroke-width="2" />
                  启动
                </button>
                <template v-else>
                  <button class="btn ghost sm" @click="handleStart(selectedService.id, false)">
                    <RotateCw :size="14" :stroke-width="2" />
                    仅重启
                  </button>
                  <button class="btn danger-ghost sm" @click="handleStop(selectedService.id)">
                    <Square :size="13" fill="currentColor" :stroke-width="2" />
                    停止
                  </button>
                </template>
                <button class="btn ghost sm" @click="openShareService(selectedService)" title="分享当前服务配置">
                  <Share2 :size="15" :stroke-width="2" />
                  分享
                </button>
                <button class="btn ghost sm" @click="openEditModal(selectedService)">
                  <Settings2 :size="15" :stroke-width="2" />
                  配置
                </button>
              </div>
            </div>

            <div class="svc-header-meta">
              <span v-if="activePort > 0" class="mi">
                端口
                <b class="mono port-link" @click="openPortInBrowser">
                  localhost:{{ activePort }}
                  <ExternalLink :size="13" :stroke-width="2" />
                </b>
              </span>
              <span v-if="activePort > 0 && selectedState.pid" class="m-sep"></span>
              <span v-if="selectedState.pid" class="mi">PID <b class="mono">{{ selectedState.pid }}</b></span>
              <template v-if="store.memoryMap[selectedService.id]">
                <span class="m-sep"></span>
                <span class="mi">内存 <b class="mono" style="color: var(--cyan)">{{ formatMemMb(store.memoryMap[selectedService.id]) }}</b></span>
              </template>
              <template v-if="selectedService.spring_profile">
                <span class="m-sep"></span>
                <span class="mi">Profile <b class="mono">{{ selectedService.spring_profile }}</b></span>
              </template>
              <template v-if="selectedService.module_path">
                <span class="m-sep"></span>
                <span class="mi">模块 <b class="mono">{{ selectedService.module_path }}</b></span>
              </template>
              <template v-if="selectedService.jvm_args">
                <span class="m-sep"></span>
                <span class="mi">JVM <b class="mono">{{ selectedService.jvm_args }}</b></span>
              </template>
              <span class="mi dir" :title="selectedService.work_dir">
                目录 <span class="mono" style="color: var(--faint)">{{ selectedService.work_dir }}</span>
              </span>
            </div>
          </div>

          <div v-if="selectedState.stale_target && selectedService.run_mode === 'maven'" class="stale-banner">
            <span class="stale-text">
              <AlertTriangle :size="15" :stroke-width="2" style="flex: none" />
              <span>检测到 <code>target</code> 目录可能存在旧编译产物或已删除的 Mapper/类残留，建议清理后重新启动。</span>
            </span>
            <button
              class="btn warn-ghost sm"
              @click="handleStart(selectedService.id, false, true)"
            >
              <Trash2 :size="14" :stroke-width="2" />
              清理 target 并重启
            </button>
          </div>

          <div class="terminal-wrap">
            <div class="log-toolbar">
              <div class="log-search-wrap">
                <Search :size="14" :stroke-width="2" class="log-search-icon" />
                <input v-model="logSearch" class="log-search" placeholder="搜索日志关键词..." />
                <button v-if="logSearch" class="log-search-clear" title="清空搜索" @click="logSearch = ''">
                  <X :size="14" :stroke-width="2" />
                </button>
              </div>
              <div class="seg-group">
                <button class="seg-item" :class="{ active: levelFilter === 'all' }" @click="levelFilter = 'all'">全部</button>
                <button class="seg-item" :class="{ active: levelFilter === 'warn' }" @click="levelFilter = 'warn'">WARN+</button>
                <button class="seg-item" :class="{ active: levelFilter === 'error' }" @click="levelFilter = 'error'">ERROR</button>
              </div>
              <div class="right-tools">
                <button class="tool-pill ai" @click="copyErrorForAi">
                  <Sparkles :size="14" :stroke-width="2" />
                  <span>{{ copyHint || "复制报错给 AI" }}</span>
                </button>
                <button
                  class="tool-pill"
                  :class="{ active: autoScroll }"
                  @click="autoScroll ? (autoScroll = false) : scrollToBottom()"
                >
                  <Check v-if="autoScroll" :size="14" :stroke-width="2.2" />
                  <ArrowDownToLine v-else :size="14" :stroke-width="2" />
                  <span>{{ autoScroll ? "自动滚底" : "回到底部" }}</span>
                </button>
                <button class="tool-pill" @click="store.clearLogs(selectedService.id)">
                  <Trash2 :size="14" :stroke-width="2" />
                  <span>清空</span>
                </button>
              </div>
            </div>

            <div ref="termRef" class="term-body" @scroll="onTermScroll">
              <div v-if="filteredLogs.length === 0" class="term-empty">
                {{ rawLogs.length === 0 ? "就绪 · 启动服务后实时输出日志" : "无匹配日志" }}
              </div>
              <div v-if="hiddenLogCount > 0" class="ln-more-wrap">
                <button type="button" class="ln-more-btn" @click="showAllLogs = true">
                  已折叠更早的 {{ hiddenLogCount }} 行以节省内存 · 点击展开全部 {{ filteredLogs.length }} 行
                </button>
              </div>
              <div
                v-for="(line, idx) in visibleLogs"
                :key="idx"
                class="ln"
                :class="`lv-${line.level}`"
              >
                <span class="ln-ts">[{{ line.ts }}]</span>
                <span class="ln-text">{{ line.text }}</span>
              </div>
            </div>

            <div class="term-foot">
              <span>已缓冲 {{ rawLogs.length }} / 2,000 行</span>
              <span v-if="logSearch || levelFilter !== 'all'">当前显示 {{ filteredLogs.length }} 行</span>
              <span style="margin-left: auto" :style="{ color: isRunningLike(selectedService.id) ? 'var(--green)' : 'var(--faint)' }">
                {{ isRunningLike(selectedService.id) ? "● 进程存活 · 退出云梭时将自动回收" : "○ 服务未运行" }}
              </span>
            </div>
          </div>
        </template>

        <div v-else class="console-empty">
          <div class="ce-title">本地微服务运行台</div>
          <div class="ce-desc">扫描 Maven 多模块或添加服务即可统一启停与实时追踪日志</div>
        </div>
      </div>
    </div>

    <LocalServiceModal
      v-if="showServiceModal"
      :service="editingService"
      @close="showServiceModal = false"
      @saved="store.refresh()"
      @deleted="store.refresh()"
    />
    <ScanMavenModal
      v-if="showScanModal"
      @close="showScanModal = false"
      @imported="store.refresh()"
    />
    <ConfigShareModal
      v-if="showShareModal"
      mode="local"
      :local-services="store.services"
      :initial-service-id="shareInitialServiceId"
      :initial-group-name="shareInitialGroupName"
      @close="showShareModal = false"
    />
    <ConfigImportModal
      v-if="showImportModal"
      mode="local"
      :existing-local-services="store.services"
      @close="showImportModal = false"
      @imported-local="onLocalImported"
    />
  </div>
</template>

<style scoped>
.local-main { flex: 1; min-width: 0; display: flex; flex-direction: column; overflow: hidden; }
.local-topbar {
  height: 48px; flex: none; display: flex; align-items: center; gap: 10px;
  padding: 0 18px; border-bottom: 1px solid var(--border); background: var(--bg);
}
.local-topbar .title { font-size: 16px; font-weight: 700; }
.local-topbar .summary {
  display: flex; align-items: center; gap: 12px; margin-left: 8px;
  font-size: 12.5px; color: var(--muted);
}
.local-topbar .summary span { display: inline-flex; align-items: center; gap: 5px; }
.local-topbar .summary b { color: var(--text); }
.top-actions { margin-left: auto; display: flex; align-items: center; gap: 8px; }

.local-body { flex: 1; min-height: 0; display: flex; }

/* 左侧服务树：与 ContextSidebar 保持统一的 chrome 表面层级 */
.svc-pane {
  width: 244px; flex: none; background: var(--chrome);
  border-right: 1px solid var(--border); display: flex; flex-direction: column; overflow: hidden;
}
.svc-search { padding: 10px 12px; border-bottom: 1px solid var(--border); }
.svc-search-box { position: relative; display: flex; align-items: center; }
.svc-search-icon {
  position: absolute; left: 9px; color: var(--faint); pointer-events: none;
}
.svc-search-input {
  width: 100%; padding: 6px 10px 6px 30px; border-radius: 7px; font-size: 12.5px;
  background: var(--elev); border: 1px solid var(--border-light); color: var(--text);
  outline: none; font-family: inherit;
}
.svc-search-input:focus { border-color: var(--blue-deep); }
.svc-list { flex: 1; overflow-y: auto; padding: 8px 8px 14px; }
.svc-empty { text-align: center; padding: 36px 12px; color: var(--faint); font-size: 12.8px; }

.svc-group { margin-bottom: 10px; }
.svc-group-head {
  display: flex; align-items: center; gap: 6px; padding: 6px 8px;
  font-size: 12px; font-weight: 700; color: var(--muted); cursor: pointer; border-radius: 7px;
}
.svc-group-head:hover { background: var(--hover); }
.g-arrow {
  display: inline-flex; align-items: center; justify-content: center;
  width: 16px; height: 16px; color: var(--faint); flex: none;
}
.g-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.g-count { font-weight: 500; color: var(--faint); font-size: 11px; }
.g-ops { margin-left: auto; display: flex; gap: 5px; }

.icon-btn {
  width: 26px; height: 26px; border-radius: 6px; border: 1px solid transparent;
  display: inline-flex; align-items: center; justify-content: center;
  background: transparent; color: var(--muted); cursor: pointer;
  transition: filter 0.14s, transform 0.12s;
}
.icon-btn:hover { filter: brightness(1.18); }
.icon-btn:active { transform: scale(0.94); }
.icon-btn.green { color: var(--green); background: var(--green-dim); border-color: rgba(16, 185, 129, 0.22); }
.icon-btn.red { color: var(--red); background: var(--red-dim); border-color: rgba(244, 63, 94, 0.22); }

.svc-item {
  position: relative;
  display: flex; align-items: center; gap: 10px; padding: 8px 10px;
  border-radius: 8px; margin-bottom: 3px; border: 1px solid transparent; cursor: pointer;
  transition: background 0.14s var(--ease), border-color 0.14s var(--ease);
}
.svc-item:hover { background: var(--hover); }
.svc-item.active {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
}
.svc-item.active:hover {
  background: var(--cyan-dim);
  border-color: var(--cyan);
}
.svc-item.active::before {
  content: "";
  position: absolute;
  left: -1px;
  top: 8px;
  bottom: 8px;
  width: 3px;
  border-radius: 0 3px 3px 0;
  background: var(--cyan);
  box-shadow: 0 0 8px var(--cyan-glow);
}

.svc-type-icon {
  position: relative;
  width: 28px;
  height: 28px;
  border-radius: 7px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  background: var(--elev);
  color: var(--muted);
}
.svc-type-icon.is-maven {
  background: var(--indigo-dim);
  color: var(--indigo);
}
.svc-type-icon.is-jar {
  background: var(--yellow-dim);
  color: var(--yellow);
}
.svc-type-icon.is-cmd {
  background: var(--cyan-dim);
  color: var(--cyan);
}
.svc-badge-dot {
  position: absolute;
  right: -2px;
  bottom: -2px;
  width: 8px;
  height: 8px;
  border: 1.5px solid var(--chrome);
}
.svc-item.active .svc-badge-dot {
  border-color: var(--elev);
}

.st-dot { display: inline-block; width: 7px; height: 7px; border-radius: 50%; flex: none; }
.st-dot.running { background: var(--green); box-shadow: 0 0 7px var(--green-glow); }
.st-dot.building, .st-dot.starting, .st-dot.stopping {
  background: var(--cyan); box-shadow: 0 0 7px var(--cyan-glow);
}
.st-dot.error { background: var(--red); box-shadow: 0 0 7px var(--red-glow); }
.st-dot.stopped { background: var(--faint); }

.svc-info { flex: 1; min-width: 0; }
.svc-name-row { display: flex; align-items: center; gap: 6px; }
.svc-name {
  font-size: 13px; font-weight: 600; color: var(--text);
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.svc-item.stopped .svc-name { color: var(--muted); font-weight: 500; }
.svc-item.active .svc-name { color: var(--text); font-weight: 600; }
.svc-sub { font-size: 11px; color: var(--faint); margin-top: 2px; display: flex; align-items: center; gap: 6px; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.svc-item.active .svc-sub { color: var(--muted); }
.svc-port {
  font-family: var(--mono); font-size: 11px; padding: 1px 5px; border-radius: 4px;
  background: var(--elev); color: var(--blue); border: 1px solid var(--border); flex: none;
}
.svc-port.muted { color: var(--faint); }
.svc-port.err { color: var(--red); border-color: rgba(244, 63, 94, 0.36); background: var(--red-dim); }

/* 右侧控制台 */
.console-pane {
  flex: 1; min-width: 0; display: flex; flex-direction: column;
  padding: 16px 20px 18px; gap: 12px; overflow: hidden;
}
.svc-header-card {
  background: var(--panel); border: 1px solid var(--border); border-radius: 10px;
  padding: 13px 16px; display: flex; flex-direction: column; gap: 10px; flex: none;
}
.svc-header-top { display: flex; align-items: center; gap: 9px; flex-wrap: wrap; }
.h-name { font-size: 16.5px; font-weight: 700; }
.h-btns { margin-left: auto; display: flex; align-items: center; gap: 8px; }
.svc-header-meta {
  display: flex; align-items: center; gap: 12px; font-size: 12px; color: var(--muted);
  padding-top: 8px; border-top: 1px solid var(--border); white-space: nowrap; overflow: hidden;
}
.mi { display: inline-flex; align-items: center; gap: 5px; flex: none; }
.mi b { color: var(--text); font-weight: 600; }
.mi.dir { flex: 1; min-width: 0; justify-content: flex-end; overflow: hidden; }
.mi.dir .mono { overflow: hidden; text-overflow: ellipsis; }
.m-sep { width: 1px; height: 12px; background: var(--border-light); flex: none; }
.port-link {
  display: inline-flex; align-items: center; gap: 4px;
  color: var(--blue) !important; cursor: pointer;
}
.port-link:hover { text-decoration: underline; }

.stale-banner {
  display: flex; align-items: center; justify-content: space-between; gap: 12px;
  padding: 8px 14px; border-radius: 8px; flex: none;
  background: rgba(210, 153, 34, 0.12); border: 1px solid rgba(210, 153, 34, 0.35);
  color: #e3b341; font-size: 12.5px;
}
.stale-text { display: inline-flex; align-items: center; gap: 7px; }
.stale-text code {
  font-family: var(--mono); background: rgba(210, 153, 34, 0.16);
  padding: 1px 5px; border-radius: 4px; font-size: 12px;
}
.btn.warn-ghost {
  background: rgba(210, 153, 34, 0.14); border: 1px solid rgba(210, 153, 34, 0.45);
  color: #e3b341;
}
.btn.warn-ghost:hover { background: rgba(210, 153, 34, 0.24); }

.terminal-wrap {
  flex: 1; min-height: 0; background: var(--term); border: 1px solid var(--border);
  border-radius: 10px; display: flex; flex-direction: column; overflow: hidden;
}
.log-toolbar {
  display: flex; align-items: center; gap: 8px; padding: 8px 12px;
  border-bottom: 1px solid var(--border); background: var(--panel); flex: none;
}
.log-search-wrap { position: relative; display: flex; align-items: center; }
.log-search-icon {
  position: absolute; left: 8px; color: var(--faint); pointer-events: none;
}
.log-search {
  width: 220px; padding: 5px 26px 5px 28px; border-radius: 6px; font-size: 12px;
  background: var(--elev); border: 1px solid var(--border-light); color: var(--text);
  outline: none; font-family: inherit;
}
.log-search:focus { border-color: var(--blue-deep); }
.log-search-clear {
  position: absolute; right: 5px; display: inline-flex; align-items: center; justify-content: center;
  background: transparent; border: none; color: var(--faint); cursor: pointer; padding: 2px;
}
.log-search-clear:hover { color: var(--text); }
.seg-group {
  display: inline-flex; background: var(--elev); border: 1px solid var(--border);
  border-radius: 6px; padding: 2px;
}
.seg-item {
  padding: 2px 9px; border-radius: 4px; color: var(--muted); font-size: 11.5px;
  background: transparent; border: none; cursor: pointer; font-family: inherit;
}
.seg-item.active { background: var(--hover); color: var(--text); font-weight: 600; }
.right-tools { margin-left: auto; display: flex; align-items: center; gap: 8px; }
.tool-pill {
  display: inline-flex; align-items: center; gap: 5px; padding: 4px 9px; border-radius: 6px;
  background: var(--elev); border: 1px solid var(--border); color: var(--muted);
  font-size: 11.5px; cursor: pointer; font-family: inherit;
}
.tool-pill:hover { filter: brightness(1.15); }
.tool-pill.active { color: var(--cyan); border-color: var(--border-accent); background: var(--cyan-dim); }
.tool-pill.ai { color: var(--indigo); border-color: rgba(129, 140, 248, 0.35); background: var(--indigo-dim); }

.term-body {
  flex: 1; overflow-y: auto; padding: 10px 14px;
  font-family: var(--mono); font-size: 12px; line-height: 1.72; color: #c9d1d9;
  user-select: text;
}
.term-empty { color: var(--faint); font-family: "Segoe UI", "Microsoft YaHei", sans-serif; padding: 20px 4px; }
.ln {
  white-space: pre-wrap; word-break: break-all; padding: 0 4px; border-radius: 3px;
}
.ln-ts { color: #6e7681; margin-right: 8px; user-select: none; }
.ln-more-wrap { display: flex; justify-content: center; padding: 6px 0 10px; }
.ln-more-btn {
  padding: 4px 12px; border-radius: 6px; font-size: 11.5px; cursor: pointer;
  background: var(--elev); border: 1px solid var(--border-light); color: var(--muted);
  font-family: inherit;
}
.ln-more-btn:hover { border-color: var(--blue); color: var(--blue); }
.ln.lv-info .ln-text { color: var(--cyan); }
.ln.lv-ok .ln-text { color: var(--green); font-weight: 600; }
.ln.lv-warn { background: var(--yellow-dim); }
.ln.lv-warn .ln-text { color: var(--yellow); }
.ln.lv-error { background: var(--red-dim); }
.ln.lv-error .ln-text { color: var(--red); }
.ln.lv-stderr .ln-text { color: #ffa657; }

.term-foot {
  height: 28px; flex: none; display: flex; align-items: center; gap: 14px;
  padding: 0 14px; border-top: 1px solid var(--border); background: var(--panel);
  font-size: 11.5px; color: var(--faint);
}

.console-empty {
  flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center;
  text-align: center; color: var(--muted);
}
.ce-title { font-size: 18px; font-weight: 700; color: var(--text); margin-bottom: 8px; }
.ce-desc { font-size: 13px; max-width: 440px; line-height: 1.6; }
</style>
