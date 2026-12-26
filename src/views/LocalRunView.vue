<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import Sortable from "sortablejs";
import {
  AlertTriangle,
  ArrowDownToLine,
  Box,
  Check,
  Eraser,
  ExternalLink,
  FileArchive,
  Folder,
  FolderOpen,
  FolderSearch,
  Hammer,
  ListChecks,
  Loader2,
  Minus,
  MoreVertical,
  Pencil,
  Pin,
  PinOff,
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
  XCircle,
} from "lucide-vue-next";
import {
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuPortal,
  DropdownMenuRoot,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "reka-ui";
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
const defaultGroupName = ref<string>("");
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

function openShareGroup(rawGroupName: string) {
  shareInitialServiceId.value = null;
  shareInitialGroupName.value = rawGroupName;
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
  document.body.style.cursor = "";
  for (const key of Array.from(svcSortableMap.keys())) {
    destroySvcSortable(key);
  }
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
  rawGroupName: string;
  items: LocalService[];
  runningCount: number;
  activeCount: number;
}

interface ServiceSection {
  key: string;
  kind: "pinned" | "group";
  name: string;
  rawGroupName: string;
  items: LocalService[];
  runningCount: number;
  activeCount: number;
}

function matchesSvcFilter(s: LocalService, kw: string): boolean {
  if (!kw) return true;
  const st = store.getState(s.id);
  const portStr = String(st.detected_port || s.port || "");
  return (
    s.name.toLowerCase().includes(kw) ||
    s.group_name.toLowerCase().includes(kw) ||
    s.module_path.toLowerCase().includes(kw) ||
    portStr.includes(kw)
  );
}

const pinnedServices = computed<LocalService[]>(() => {
  const kw = svcFilter.value.trim().toLowerCase();
  return store.services.filter((s) => s.pinned && matchesSvcFilter(s, kw));
});

const groupedServices = computed<ServiceGroup[]>(() => {
  const kw = svcFilter.value.trim().toLowerCase();
  const map = new Map<string, { rawGroupName: string; items: LocalService[] }>();
  for (const s of store.services) {
    if (s.pinned) continue;
    if (!matchesSvcFilter(s, kw)) continue;
    const raw = s.group_name.trim();
    const g = raw || "未分组服务";
    const entry = map.get(g) ?? { rawGroupName: raw, items: [] };
    entry.items.push(s);
    map.set(g, entry);
  }
  return Array.from(map.entries()).map(([name, { rawGroupName, items }]) => ({
    name,
    rawGroupName,
    items,
    runningCount: items.filter((i) => store.getState(i.id).status === "running").length,
    activeCount: items.filter((i) => isRunningLike(i.id)).length,
  }));
});

const serviceSections = computed<ServiceSection[]>(() => {
  const sections: ServiceSection[] = [];
  if (pinnedServices.value.length > 0) {
    sections.push({
      key: "__pinned__",
      kind: "pinned",
      name: "已置顶",
      rawGroupName: "",
      items: pinnedServices.value,
      runningCount: pinnedServices.value.filter((i) => store.getState(i.id).status === "running").length,
      activeCount: pinnedServices.value.filter((i) => isRunningLike(i.id)).length,
    });
  }
  for (const g of groupedServices.value) {
    sections.push({
      key: `group:${g.name}`,
      kind: "group",
      name: g.name,
      rawGroupName: g.rawGroupName,
      items: g.items,
      runningCount: g.runningCount,
      activeCount: g.activeCount,
    });
  }
  return sections;
});

/* ==================== 列表悬浮菜单、多选批量启停与 SortableJS 拖拽排序 ==================== */
const openMenuServiceId = ref<number | null>(null);
const openMenuGroupKey = ref<string | null>(null);
const isReordering = ref(false);
let suppressNextClick = false;

/** 多选模式：用于批量勾选并按序启动/停止选中的服务 */
const selectMode = ref(false);
const checkedIds = ref<number[]>([]);
const batchStarting = ref(false);

const visibleServiceIds = computed(() =>
  serviceSections.value.flatMap((sec) => sec.items.map((s) => s.id)),
);

const checkedIdSet = computed(() => new Set(checkedIds.value));

const isAllVisibleChecked = computed(
  () =>
    visibleServiceIds.value.length > 0 &&
    visibleServiceIds.value.every((id) => checkedIdSet.value.has(id)),
);

const checkedActiveIds = computed(() =>
  checkedIds.value.filter((id) => isRunningLike(id)),
);

function toggleSelectMode() {
  selectMode.value = !selectMode.value;
  if (!selectMode.value) {
    checkedIds.value = [];
  } else {
    openMenuServiceId.value = null;
    openMenuGroupKey.value = null;
  }
}

function exitSelectMode() {
  selectMode.value = false;
  checkedIds.value = [];
}

function toggleCheckService(id: number) {
  if (checkedIdSet.value.has(id)) {
    checkedIds.value = checkedIds.value.filter((x) => x !== id);
  } else {
    checkedIds.value = [...checkedIds.value, id];
  }
}

function groupCheckState(items: LocalService[]): "all" | "some" | "none" {
  if (items.length === 0) return "none";
  let count = 0;
  for (const item of items) {
    if (checkedIdSet.value.has(item.id)) count++;
  }
  if (count === 0) return "none";
  if (count === items.length) return "all";
  return "some";
}

function toggleCheckGroup(items: LocalService[]) {
  const ids = items.map((i) => i.id);
  const state = groupCheckState(items);
  if (state === "all") {
    const removeSet = new Set(ids);
    checkedIds.value = checkedIds.value.filter((id) => !removeSet.has(id));
  } else {
    const next = new Set(checkedIds.value);
    for (const id of ids) next.add(id);
    checkedIds.value = Array.from(next);
  }
}

function toggleCheckAllVisible() {
  if (isAllVisibleChecked.value) {
    const removeSet = new Set(visibleServiceIds.value);
    checkedIds.value = checkedIds.value.filter((id) => !removeSet.has(id));
  } else {
    const next = new Set(checkedIds.value);
    for (const id of visibleServiceIds.value) next.add(id);
    checkedIds.value = Array.from(next);
  }
}

async function handleStartSelected() {
  const ids = [...checkedIds.value];
  if (ids.length === 0 || batchStarting.value) return;
  batchStarting.value = true;
  try {
    if (store.selectedId === null || !ids.includes(store.selectedId)) {
      void store.selectService(ids[0]);
    }
    await store.startBatch(ids, false);
    exitSelectMode();
  } catch (e) {
    await dialogs.alert(String(e), "启动选中服务失败");
  } finally {
    batchStarting.value = false;
  }
}

async function handleStopSelected() {
  const ids = [...checkedActiveIds.value];
  if (ids.length === 0) return;
  await store.stopBatch(ids);
}

watch(
  () => store.services,
  (list) => {
    if (checkedIds.value.length === 0) return;
    const valid = new Set(list.map((s) => s.id));
    const filtered = checkedIds.value.filter((id) => valid.has(id));
    if (filtered.length !== checkedIds.value.length) {
      checkedIds.value = filtered;
    }
  },
);

const isDragDisabled = computed(
  () =>
    selectMode.value ||
    openMenuServiceId.value !== null ||
    openMenuGroupKey.value !== null ||
    svcFilter.value.trim().length > 0,
);

function onGroupMenuOpenChange(groupKey: string, open: boolean) {
  if (open) {
    openMenuGroupKey.value = groupKey;
  } else if (openMenuGroupKey.value === groupKey) {
    openMenuGroupKey.value = null;
  }
}

const svcSortableMap = new Map<string, { el: HTMLElement; instance: Sortable }>();

function destroySvcSortable(key: string) {
  const entry = svcSortableMap.get(key);
  if (entry) {
    entry.instance.destroy();
    svcSortableMap.delete(key);
  }
}

function onSvcMenuOpenChange(serviceId: number, open: boolean) {
  if (open) {
    openMenuServiceId.value = serviceId;
  } else if (openMenuServiceId.value === serviceId) {
    openMenuServiceId.value = null;
  }
}

function setSectionContainerEl(sectionKey: string, el: unknown) {
  if (!(el instanceof HTMLElement)) {
    destroySvcSortable(sectionKey);
    return;
  }
  const existing = svcSortableMap.get(sectionKey);
  if (existing && existing.el === el) return;
  destroySvcSortable(sectionKey);

  const instance = Sortable.create(el, {
    group: `local-services-${sectionKey}`,
    animation: 180,
    easing: "cubic-bezier(0.22, 1, 0.36, 1)",
    forceFallback: true,
    fallbackOnBody: true,
    fallbackTolerance: 4,
    draggable: ".svc-item",
    filter: ".svc-more-btn",
    preventOnFilter: false,
    disabled: isDragDisabled.value,
    ghostClass: "svc-drag-ghost",
    chosenClass: "svc-drag-chosen",
    fallbackClass: "svc-drag-fallback",
    onStart() {
      isReordering.value = true;
      document.body.style.cursor = "grabbing";
    },
    onEnd(evt) {
      isReordering.value = false;
      document.body.style.cursor = "";
      suppressNextClick = true;
      setTimeout(() => {
        suppressNextClick = false;
      }, 60);

      const { oldIndex, newIndex, item, from } = evt;
      if (oldIndex == null || newIndex == null || oldIndex === newIndex) return;

      // 还原 SortableJS 对 DOM 的直接移动，交由 Vue 响应式列表统一重排，避免 VDOM 错位
      from.removeChild(item);
      const refNode = from.children[oldIndex] ?? null;
      from.insertBefore(item, refNode);

      const section = serviceSections.value.find((sec) => sec.key === sectionKey);
      if (!section) return;
      const movedIds = section.items.map((s) => s.id);
      const [moved] = movedIds.splice(oldIndex, 1);
      if (moved === undefined) return;
      movedIds.splice(newIndex, 0, moved);

      // 合并全量排序 ID：仅替换当前分组内顺序，其余分组保持不变
      const orderedIds: number[] = [];
      for (const sec of serviceSections.value) {
        if (sec.key === sectionKey) {
          orderedIds.push(...movedIds);
        } else {
          orderedIds.push(...sec.items.map((s) => s.id));
        }
      }
      void store.reorderServices(orderedIds);
    },
  });

  svcSortableMap.set(sectionKey, { el, instance });
}

watch(isDragDisabled, (disabled) => {
  for (const entry of svcSortableMap.values()) {
    entry.instance.option("disabled", disabled);
  }
});

function onSelectService(id: number) {
  if (suppressNextClick) return;
  if (selectMode.value) {
    toggleCheckService(id);
    return;
  }
  void store.selectService(id);
}

async function onToggleServicePin(id: number) {
  await store.toggleServicePin(id);
}

async function onRemoveService(svc: LocalService) {
  const ok = await dialogs.confirm(
    `确定删除本地服务「${svc.name}」？\n如服务正在运行将先停止进程（不会删除本地代码文件）。`,
    {
      title: "删除本地服务",
      danger: true,
    },
  );
  if (!ok) return;
  await api.deleteLocalService(svc.id);
  await store.refresh();
}

function svcActivityKind(id: number): "loading" | "error" | null {
  const st = store.getState(id).status;
  if (st === "building" || st === "starting" || st === "stopping") return "loading";
  if (st === "error") return "error";
  return null;
}

/** 列表项悬浮提示：补全侧边栏精简掉的 Profile、运行时长、内存等细节 */
function svcItemTooltip(svc: LocalService): string {
  const st = store.getState(svc.id);
  const port = st.detected_port || svc.port;
  const lines = [svc.name];
  const meta: string[] = [statusLabel(st.status)];
  if (port) meta.push(`:${port}${st.port_conflict ? " (占用)" : ""}`);
  if (svc.spring_profile) meta.push(svc.spring_profile);
  lines.push(meta.join(" · "));
  if (st.status === "running") {
    const runtime: string[] = [];
    const dur = formatDuration(st.started_at);
    if (dur) runtime.push(`运行 ${dur}`);
    const mem = formatMemMb(store.memoryMap[svc.id]);
    if (mem) runtime.push(`内存 ${mem}`);
    if (runtime.length > 0) lines.push(runtime.join(" · "));
  } else if (st.message && (st.status === "error" || st.status === "building" || st.status === "starting")) {
    lines.push(st.message);
  }
  return lines.join("\n");
}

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

function openAddModal(groupName = "") {
  editingService.value = null;
  defaultGroupName.value = groupName;
  showServiceModal.value = true;
}

function openEditModal(svc: LocalService) {
  editingService.value = svc;
  defaultGroupName.value = "";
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
    <!-- 主体左右分栏：与「一键部署」ContextSidebar + ProjectView 保持统一结构 -->
    <div class="local-body">
      <!-- 左侧分组服务树 -->
      <aside class="svc-pane" aria-label="本地服务列表">
        <div class="svc-head">
          <span
            class="svc-head-title"
            :title="
              store.services.length > 0
                ? `运行中 ${store.runningCount} / 共 ${store.services.length} 个服务${store.totalMemoryMb > 0 ? ` · 总内存 ${formatMemMb(store.totalMemoryMb)}` : ''}`
                : '本地运行'
            "
          >
            <span>本地运行</span>
            <span
              v-if="store.services.length > 0"
              class="svc-head-count mono"
              :class="{ 'has-running': store.runningCount > 0 }"
            >
              <i v-if="store.runningCount > 0" class="svc-head-dot"></i>
              {{ store.runningCount > 0 ? `${store.runningCount}/${store.services.length}` : store.services.length }}
            </span>
          </span>
          <div class="svc-head-actions">
            <DropdownMenuRoot>
              <DropdownMenuTrigger as-child>
                <button
                  type="button"
                  class="svc-head-btn"
                  title="全局操作（批量启停、扫描与导入导出）"
                  aria-label="全局操作"
                >
                  <MoreVertical :size="15" :stroke-width="2" />
                </button>
              </DropdownMenuTrigger>
              <DropdownMenuPortal>
                <DropdownMenuContent class="deploy-more-menu" :side-offset="6" align="end">
                  <DropdownMenuItem
                    class="deploy-more-item"
                    :disabled="store.services.length === 0"
                    @select="handleStartAll"
                  >
                    <Play :size="15" :stroke-width="1.9" />
                    <span>全部启动</span>
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    class="deploy-more-item"
                    :disabled="store.activeCount === 0"
                    @select="store.stopAll()"
                  >
                    <Square :size="14" :stroke-width="1.9" />
                    <span>全部停止</span>
                  </DropdownMenuItem>
                  <DropdownMenuSeparator class="deploy-more-sep" />
                  <DropdownMenuItem
                    class="deploy-more-item"
                    @select="showScanModal = true"
                  >
                    <FolderSearch :size="15" :stroke-width="1.9" />
                    <span>扫描 Maven 多模块</span>
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    class="deploy-more-item"
                    @select="showImportModal = true"
                  >
                    <Upload :size="15" :stroke-width="1.9" />
                    <span>导入配置</span>
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    class="deploy-more-item"
                    :disabled="store.services.length === 0"
                    @select="openShareAll"
                  >
                    <Share2 :size="15" :stroke-width="1.9" />
                    <span>分享全部配置</span>
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenuPortal>
            </DropdownMenuRoot>

            <button
              type="button"
              class="svc-head-btn"
              title="添加服务"
              aria-label="添加服务"
              @click="openAddModal()"
            >
              <Plus :size="16" :stroke-width="2.2" />
            </button>
          </div>
        </div>

        <div class="svc-search">
          <div class="svc-search-box">
            <Search :size="15" :stroke-width="2" class="svc-search-icon" />
            <input v-model="svcFilter" class="svc-search-input" placeholder="筛选服务名、分组或端口..." />
          </div>
          <button
            type="button"
            class="svc-multi-btn"
            :class="{ active: selectMode }"
            :disabled="store.services.length === 0"
            :title="selectMode ? '退出多选模式' : '多选批量启停'"
            aria-label="多选批量启停"
            @click="toggleSelectMode"
          >
            <ListChecks :size="15" :stroke-width="2" />
          </button>
        </div>

        <div class="svc-list" :class="{ 'is-reordering': isReordering, 'is-select-mode': selectMode }">
          <div v-if="store.services.length === 0" class="svc-empty">
            暂无本地服务，可点击上方按钮导入或添加
          </div>
          <div v-else-if="serviceSections.length === 0" class="svc-empty">
            无匹配服务
          </div>

          <template v-for="section in serviceSections" :key="section.key">
            <div v-if="section.kind === 'pinned'" class="svc-group svc-pinned-group">
              <div class="svc-pinned-label">
                <Pin :size="11" :stroke-width="2.2" />
                <span>已置顶</span>
              </div>
              <div
                :ref="(el) => setSectionContainerEl(section.key, el)"
                class="svc-group-items"
              >
                <div
                  v-for="svc in section.items"
                  :key="svc.id"
                  class="svc-item"
                  :class="{
                    'is-pinned': svc.pinned,
                    active: !selectMode && store.selectedId === svc.id,
                    'is-checked': selectMode && checkedIdSet.has(svc.id),
                    stopped: store.getState(svc.id).status === 'stopped',
                    'is-menu-open': openMenuServiceId === svc.id,
                    'has-activity': svcActivityKind(svc.id) !== null,
                  }"
                  :title="svcItemTooltip(svc)"
                  @click="onSelectService(svc.id)"
                >
                  <button
                    v-if="selectMode"
                    type="button"
                    class="svc-check"
                    :class="{ checked: checkedIdSet.has(svc.id) }"
                    :aria-checked="checkedIdSet.has(svc.id)"
                    role="checkbox"
                    @click.stop="toggleCheckService(svc.id)"
                  >
                    <Check v-if="checkedIdSet.has(svc.id)" :size="11" :stroke-width="3" />
                  </button>
                  <span
                    class="svc-type-icon"
                    :class="svc.run_mode === 'maven' ? 'is-maven' : svc.run_mode === 'jar' ? 'is-jar' : 'is-cmd'"
                    aria-hidden="true"
                  >
                    <Box v-if="svc.run_mode === 'maven'" :size="15" :stroke-width="1.9" />
                    <FileArchive v-else-if="svc.run_mode === 'jar'" :size="15" :stroke-width="1.9" />
                    <Terminal v-else :size="15" :stroke-width="1.9" />
                    <span class="st-dot svc-badge-dot" :class="store.getState(svc.id).status"></span>
                  </span>
                  <div class="svc-info">
                    <div class="svc-name">{{ svc.name }}</div>
                    <div class="svc-sub">
                      <span class="svc-sub-left">
                        <template v-if="store.getState(svc.id).status === 'building' || store.getState(svc.id).status === 'starting'">
                          <span class="svc-sub-status is-starting">{{ store.getState(svc.id).message || "启动中..." }}</span>
                        </template>
                        <template v-else-if="store.getState(svc.id).status === 'error'">
                          <span class="svc-sub-status is-error">{{ store.getState(svc.id).message || "异常退出" }}</span>
                        </template>
                        <template v-else-if="store.getState(svc.id).detected_port || svc.port">
                          <span
                            class="svc-port-text mono"
                            :class="{
                              err: store.getState(svc.id).port_conflict,
                              running: store.getState(svc.id).status === 'running' && !store.getState(svc.id).port_conflict,
                            }"
                          >
                            :{{ store.getState(svc.id).detected_port || svc.port }}{{ store.getState(svc.id).port_conflict ? " 占用" : "" }}
                          </span>
                        </template>
                        <template v-else-if="store.getState(svc.id).status === 'running'">
                          <span>运行 {{ formatDuration(store.getState(svc.id).started_at) }}</span>
                        </template>
                        <template v-else>
                          <span>已停止</span>
                        </template>
                      </span>
                      <span
                        v-if="store.getState(svc.id).status === 'running' && store.memoryMap[svc.id]"
                        class="svc-mem mono"
                      >
                        {{ formatMemMb(store.memoryMap[svc.id]) }}
                      </span>
                    </div>
                  </div>

                  <!-- 右侧槽位：编译/启动/异常时展示状态图标，悬浮或菜单展开时切换为更多操作 -->
                  <div class="svc-tail">
                    <span
                      v-if="svcActivityKind(svc.id) === 'loading'"
                      class="svc-status-icon is-loading"
                      :title="statusLabel(store.getState(svc.id).status)"
                    >
                      <Loader2 :size="14" :stroke-width="2.2" class="svc-spin" />
                    </span>
                    <span
                      v-else-if="svcActivityKind(svc.id) === 'error'"
                      class="svc-status-icon is-error"
                      title="服务异常退出"
                    >
                      <XCircle :size="14" :stroke-width="2.2" />
                    </span>

                    <DropdownMenuRoot
                      :open="openMenuServiceId === svc.id"
                      @update:open="(open) => onSvcMenuOpenChange(svc.id, open)"
                    >
                      <DropdownMenuTrigger as-child>
                        <button
                          type="button"
                          class="svc-more-btn"
                          title="更多操作"
                          aria-label="更多操作"
                          @pointerdown.stop
                          @click.stop
                        >
                          <MoreVertical :size="15" :stroke-width="2.1" />
                        </button>
                      </DropdownMenuTrigger>
                      <DropdownMenuPortal>
                        <DropdownMenuContent class="deploy-more-menu" :side-offset="6" align="end">
                          <DropdownMenuItem class="deploy-more-item" @select="onToggleServicePin(svc.id)">
                            <PinOff :size="15" :stroke-width="1.9" />
                            <span>取消置顶</span>
                          </DropdownMenuItem>
                          <DropdownMenuSeparator class="deploy-more-sep" />
                          <DropdownMenuItem
                            v-if="!isRunningLike(svc.id)"
                            class="deploy-more-item"
                            @select="handleStart(svc.id, false)"
                          >
                            <Play :size="15" :stroke-width="1.9" />
                            <span>启动服务</span>
                          </DropdownMenuItem>
                          <template v-else>
                            <DropdownMenuItem
                              class="deploy-more-item"
                              @select="handleStart(svc.id, false)"
                            >
                              <RotateCw :size="15" :stroke-width="1.9" />
                              <span>仅重启</span>
                            </DropdownMenuItem>
                            <DropdownMenuItem
                              class="deploy-more-item"
                              @select="handleStop(svc.id)"
                            >
                              <Square :size="14" :stroke-width="1.9" />
                              <span>停止服务</span>
                            </DropdownMenuItem>
                          </template>
                          <DropdownMenuItem
                            v-if="svc.build_command"
                            class="deploy-more-item"
                            @select="handleStart(svc.id, true)"
                          >
                            <Hammer :size="15" :stroke-width="1.9" />
                            <span>{{ isRunningLike(svc.id) ? "编译并重启" : "编译并启动" }}</span>
                          </DropdownMenuItem>
                          <DropdownMenuSeparator class="deploy-more-sep" />
                          <DropdownMenuItem class="deploy-more-item" @select="openEditModal(svc)">
                            <Pencil :size="15" :stroke-width="1.9" />
                            <span>编辑配置</span>
                          </DropdownMenuItem>
                          <DropdownMenuItem class="deploy-more-item" @select="openShareService(svc)">
                            <Share2 :size="15" :stroke-width="1.9" />
                            <span>分享配置</span>
                          </DropdownMenuItem>
                          <DropdownMenuItem class="deploy-more-item" @select="store.clearLogs(svc.id)">
                            <Eraser :size="15" :stroke-width="1.9" />
                            <span>清空日志</span>
                          </DropdownMenuItem>
                          <DropdownMenuSeparator class="deploy-more-sep" />
                          <DropdownMenuItem class="deploy-more-item danger" @select="onRemoveService(svc)">
                            <Trash2 :size="15" :stroke-width="1.9" />
                            <span>删除服务</span>
                          </DropdownMenuItem>
                        </DropdownMenuContent>
                      </DropdownMenuPortal>
                    </DropdownMenuRoot>
                  </div>
                </div>
              </div>
              <div v-if="groupedServices.length > 0" class="svc-divider"></div>
            </div>

            <div v-else class="svc-group" :class="{ 'is-collapsed': !!collapsedGroups[section.name] }">
              <div
                class="svc-group-head"
                :class="{
                  'is-expanded': !collapsedGroups[section.name],
                  'is-menu-open': openMenuGroupKey === section.key,
                }"
                @click="toggleGroup(section.name)"
              >
                <button
                  v-if="selectMode"
                  type="button"
                  class="svc-check"
                  :class="{
                    checked: groupCheckState(section.items) === 'all',
                    indeterminate: groupCheckState(section.items) === 'some',
                  }"
                  :title="groupCheckState(section.items) === 'all' ? '取消全选本组' : '全选本组'"
                  @click.stop="toggleCheckGroup(section.items)"
                >
                  <Check v-if="groupCheckState(section.items) === 'all'" :size="11" :stroke-width="3" />
                  <Minus v-else-if="groupCheckState(section.items) === 'some'" :size="11" :stroke-width="3" />
                </button>
                <span class="g-folder" aria-hidden="true">
                  <Folder v-if="collapsedGroups[section.name]" :size="15" :stroke-width="1.85" />
                  <FolderOpen v-else :size="15" :stroke-width="1.85" />
                </span>
                <span class="g-name" :title="section.name">{{ section.name }}</span>

                <!-- 右侧槽位：常态展示运行计数，悬浮或菜单展开时展示 ⋮ 与 + 操作图标 -->
                <div class="g-tail" @click.stop>
                  <span
                    class="g-count mono"
                    :class="{ 'has-running': section.runningCount > 0 }"
                  >
                    {{ section.runningCount }}/{{ section.items.length }}
                  </span>
                  <div class="g-ops">
                    <DropdownMenuRoot
                      :open="openMenuGroupKey === section.key"
                      @update:open="(open) => onGroupMenuOpenChange(section.key, open)"
                    >
                      <DropdownMenuTrigger as-child>
                        <button
                          type="button"
                          class="g-action-btn"
                          title="分组操作"
                          aria-label="分组操作"
                          @pointerdown.stop
                          @click.stop
                        >
                          <MoreVertical :size="14" :stroke-width="2" />
                        </button>
                      </DropdownMenuTrigger>
                      <DropdownMenuPortal>
                        <DropdownMenuContent class="deploy-more-menu" :side-offset="6" align="end">
                          <DropdownMenuItem
                            class="deploy-more-item"
                            @select="handleStartGroup(section)"
                          >
                            <Play :size="15" :stroke-width="1.9" />
                            <span>启动整组</span>
                          </DropdownMenuItem>
                          <DropdownMenuItem
                            class="deploy-more-item"
                            :disabled="section.activeCount === 0"
                            @select="handleStopGroup(section)"
                          >
                            <Square :size="14" :stroke-width="1.9" />
                            <span>停止整组</span>
                          </DropdownMenuItem>
                          <DropdownMenuSeparator class="deploy-more-sep" />
                          <DropdownMenuItem
                            class="deploy-more-item"
                            @select="openAddModal(section.rawGroupName)"
                          >
                            <Plus :size="15" :stroke-width="2" />
                            <span>添加服务到此分组</span>
                          </DropdownMenuItem>
                          <DropdownMenuItem
                            class="deploy-more-item"
                            @select="openShareGroup(section.rawGroupName)"
                          >
                            <Share2 :size="15" :stroke-width="1.9" />
                            <span>分享整组配置</span>
                          </DropdownMenuItem>
                        </DropdownMenuContent>
                      </DropdownMenuPortal>
                    </DropdownMenuRoot>

                    <button
                      type="button"
                      class="g-action-btn"
                      title="在此分组添加服务"
                      aria-label="在此分组添加服务"
                      @click.stop="openAddModal(section.rawGroupName)"
                    >
                      <Plus :size="14" :stroke-width="2.1" />
                    </button>
                  </div>
                </div>
              </div>

              <div
                v-if="!collapsedGroups[section.name]"
                :ref="(el) => setSectionContainerEl(section.key, el)"
                class="svc-group-items svc-group-children"
              >
                <div
                  v-for="svc in section.items"
                  :key="svc.id"
                  class="svc-item"
                  :class="{
                    active: !selectMode && store.selectedId === svc.id,
                    'is-checked': selectMode && checkedIdSet.has(svc.id),
                    stopped: store.getState(svc.id).status === 'stopped',
                    'is-menu-open': openMenuServiceId === svc.id,
                    'has-activity': svcActivityKind(svc.id) !== null,
                  }"
                  :title="svcItemTooltip(svc)"
                  @click="onSelectService(svc.id)"
                >
                  <button
                    v-if="selectMode"
                    type="button"
                    class="svc-check"
                    :class="{ checked: checkedIdSet.has(svc.id) }"
                    :aria-checked="checkedIdSet.has(svc.id)"
                    role="checkbox"
                    @click.stop="toggleCheckService(svc.id)"
                  >
                    <Check v-if="checkedIdSet.has(svc.id)" :size="11" :stroke-width="3" />
                  </button>
                  <span
                    class="svc-type-icon"
                    :class="svc.run_mode === 'maven' ? 'is-maven' : svc.run_mode === 'jar' ? 'is-jar' : 'is-cmd'"
                    aria-hidden="true"
                  >
                    <Box v-if="svc.run_mode === 'maven'" :size="15" :stroke-width="1.9" />
                    <FileArchive v-else-if="svc.run_mode === 'jar'" :size="15" :stroke-width="1.9" />
                    <Terminal v-else :size="15" :stroke-width="1.9" />
                    <span class="st-dot svc-badge-dot" :class="store.getState(svc.id).status"></span>
                  </span>
                  <div class="svc-info">
                    <div class="svc-name">{{ svc.name }}</div>
                    <div class="svc-sub">
                      <span class="svc-sub-left">
                        <template v-if="store.getState(svc.id).status === 'building' || store.getState(svc.id).status === 'starting'">
                          <span class="svc-sub-status is-starting">{{ store.getState(svc.id).message || "启动中..." }}</span>
                        </template>
                        <template v-else-if="store.getState(svc.id).status === 'error'">
                          <span class="svc-sub-status is-error">{{ store.getState(svc.id).message || "异常退出" }}</span>
                        </template>
                        <template v-else-if="store.getState(svc.id).detected_port || svc.port">
                          <span
                            class="svc-port-text mono"
                            :class="{
                              err: store.getState(svc.id).port_conflict,
                              running: store.getState(svc.id).status === 'running' && !store.getState(svc.id).port_conflict,
                            }"
                          >
                            :{{ store.getState(svc.id).detected_port || svc.port }}{{ store.getState(svc.id).port_conflict ? " 占用" : "" }}
                          </span>
                        </template>
                        <template v-else-if="store.getState(svc.id).status === 'running'">
                          <span>运行 {{ formatDuration(store.getState(svc.id).started_at) }}</span>
                        </template>
                        <template v-else>
                          <span>已停止</span>
                        </template>
                      </span>
                      <span
                        v-if="store.getState(svc.id).status === 'running' && store.memoryMap[svc.id]"
                        class="svc-mem mono"
                      >
                        {{ formatMemMb(store.memoryMap[svc.id]) }}
                      </span>
                    </div>
                  </div>

                  <!-- 右侧槽位：编译/启动/异常时展示状态图标，悬浮或菜单展开时切换为更多操作 -->
                  <div class="svc-tail">
                    <span
                      v-if="svcActivityKind(svc.id) === 'loading'"
                      class="svc-status-icon is-loading"
                      :title="statusLabel(store.getState(svc.id).status)"
                    >
                      <Loader2 :size="14" :stroke-width="2.2" class="svc-spin" />
                    </span>
                    <span
                      v-else-if="svcActivityKind(svc.id) === 'error'"
                      class="svc-status-icon is-error"
                      title="服务异常退出"
                    >
                      <XCircle :size="14" :stroke-width="2.2" />
                    </span>

                    <DropdownMenuRoot
                      :open="openMenuServiceId === svc.id"
                      @update:open="(open) => onSvcMenuOpenChange(svc.id, open)"
                    >
                      <DropdownMenuTrigger as-child>
                        <button
                          type="button"
                          class="svc-more-btn"
                          title="更多操作"
                          aria-label="更多操作"
                          @pointerdown.stop
                          @click.stop
                        >
                          <MoreVertical :size="15" :stroke-width="2.1" />
                        </button>
                      </DropdownMenuTrigger>
                      <DropdownMenuPortal>
                        <DropdownMenuContent class="deploy-more-menu" :side-offset="6" align="end">
                          <DropdownMenuItem class="deploy-more-item" @select="onToggleServicePin(svc.id)">
                            <Pin :size="15" :stroke-width="1.9" />
                            <span>置顶服务</span>
                          </DropdownMenuItem>
                          <DropdownMenuSeparator class="deploy-more-sep" />
                          <DropdownMenuItem
                            v-if="!isRunningLike(svc.id)"
                            class="deploy-more-item"
                            @select="handleStart(svc.id, false)"
                          >
                            <Play :size="15" :stroke-width="1.9" />
                            <span>启动服务</span>
                          </DropdownMenuItem>
                          <template v-else>
                            <DropdownMenuItem
                              class="deploy-more-item"
                              @select="handleStart(svc.id, false)"
                            >
                              <RotateCw :size="15" :stroke-width="1.9" />
                              <span>仅重启</span>
                            </DropdownMenuItem>
                            <DropdownMenuItem
                              class="deploy-more-item"
                              @select="handleStop(svc.id)"
                            >
                              <Square :size="14" :stroke-width="1.9" />
                              <span>停止服务</span>
                            </DropdownMenuItem>
                          </template>
                          <DropdownMenuItem
                            v-if="svc.build_command"
                            class="deploy-more-item"
                            @select="handleStart(svc.id, true)"
                          >
                            <Hammer :size="15" :stroke-width="1.9" />
                            <span>{{ isRunningLike(svc.id) ? "编译并重启" : "编译并启动" }}</span>
                          </DropdownMenuItem>
                          <DropdownMenuSeparator class="deploy-more-sep" />
                          <DropdownMenuItem class="deploy-more-item" @select="openEditModal(svc)">
                            <Pencil :size="15" :stroke-width="1.9" />
                            <span>编辑配置</span>
                          </DropdownMenuItem>
                          <DropdownMenuItem class="deploy-more-item" @select="openShareService(svc)">
                            <Share2 :size="15" :stroke-width="1.9" />
                            <span>分享配置</span>
                          </DropdownMenuItem>
                          <DropdownMenuItem class="deploy-more-item" @select="store.clearLogs(svc.id)">
                            <Eraser :size="15" :stroke-width="1.9" />
                            <span>清空日志</span>
                          </DropdownMenuItem>
                          <DropdownMenuSeparator class="deploy-more-sep" />
                          <DropdownMenuItem class="deploy-more-item danger" @select="onRemoveService(svc)">
                            <Trash2 :size="15" :stroke-width="1.9" />
                            <span>删除服务</span>
                          </DropdownMenuItem>
                        </DropdownMenuContent>
                      </DropdownMenuPortal>
                    </DropdownMenuRoot>
                  </div>
                </div>
              </div>
            </div>
          </template>
        </div>

        <!-- 多选模式底部批量操作栏 -->
        <div v-if="selectMode" class="svc-batch-bar">
          <div class="svc-batch-top">
            <button type="button" class="svc-batch-link" @click="toggleCheckAllVisible">
              {{ isAllVisibleChecked ? "取消全选" : "全选" }}
            </button>
            <span class="svc-batch-count">已选 <b>{{ checkedIds.length }}</b> 项</span>
            <button type="button" class="svc-batch-close" title="退出多选" @click="exitSelectMode">
              取消
            </button>
          </div>
          <div class="svc-batch-actions">
            <button
              type="button"
              class="btn success sm svc-batch-start"
              :disabled="checkedIds.length === 0 || batchStarting"
              @click="handleStartSelected"
            >
              <Loader2 v-if="batchStarting" :size="13" :stroke-width="2.2" class="svc-spin" />
              <Play v-else :size="13" fill="currentColor" :stroke-width="2" />
              <span>{{ batchStarting ? "启动中…" : `启动选中 (${checkedIds.length})` }}</span>
            </button>
            <button
              type="button"
              class="btn danger-ghost sm svc-batch-stop"
              :disabled="checkedActiveIds.length === 0"
              title="停止选中项中正在运行的服务"
              @click="handleStopSelected"
            >
              <Square :size="12" fill="currentColor" :stroke-width="2" />
            </button>
          </div>
        </div>
      </aside>

      <!-- 右侧日志控制台：与一键部署页保持统一 page-head + 信息条 + 终端布局 -->
      <div class="main console-pane">
        <template v-if="selectedService && selectedState">
          <div class="page-head" style="margin-bottom: 10px">
            <div style="min-width: 0">
              <div style="display: flex; align-items: center; gap: 8px; flex-wrap: wrap">
                <span class="st-dot" :class="selectedState.status" style="width: 9px; height: 9px"></span>
                <span class="page-title">{{ selectedService.name }}</span>
                <span class="tag" :class="statusTagClass(selectedState.status)">{{ statusLabel(selectedState.status) }}</span>
                <span class="tag blue">{{ modeLabel(selectedService.run_mode) }}</span>
                <span v-if="selectedService.jdwp_port > 0" class="tag purple">JDWP :{{ selectedService.jdwp_port }}</span>
              </div>
              <div
                class="page-sub mono"
                :title="selectedService.work_dir"
                style="white-space: nowrap; overflow: hidden; text-overflow: ellipsis"
              >
                {{ selectedService.work_dir }}
              </div>
            </div>

            <div class="head-right">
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
                class="btn ghost sm"
                @click="handleStart(selectedService.id, true)"
              >
                <Hammer :size="14" :stroke-width="2" />
                {{ isRunningLike(selectedService.id) ? "编译并重启" : "编译并启动" }}
              </button>
              <button
                v-if="!isRunningLike(selectedService.id)"
                class="btn primary sm"
                @click="handleStart(selectedService.id, false)"
              >
                <Play :size="14" fill="currentColor" :stroke-width="2" />
                启动服务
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
              <button
                class="btn ghost sm svc-icon-only-btn"
                title="编辑服务配置"
                aria-label="编辑服务配置"
                @click="openEditModal(selectedService)"
              >
                <Settings2 :size="15" :stroke-width="2" />
              </button>
            </div>
          </div>

          <!-- 服务运行元信息条：与一键部署页 target-bar 视觉一致 -->
          <div class="svc-meta-bar">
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
              <span v-if="activePort > 0 || selectedState.pid || store.memoryMap[selectedService.id]" class="m-sep"></span>
              <span class="mi">Profile <b class="mono">{{ selectedService.spring_profile }}</b></span>
            </template>
            <template v-if="selectedService.module_path">
              <span class="m-sep"></span>
              <span class="mi">模块 <b class="mono">{{ selectedService.module_path }}</b></span>
            </template>
            <template v-if="selectedService.jvm_args">
              <span class="m-sep"></span>
              <span class="mi jvm-mi" :title="selectedService.jvm_args">JVM <b class="mono">{{ selectedService.jvm_args }}</b></span>
            </template>
            <span v-if="store.totalMemoryMb > 0" class="mi global-mem">
              全局总内存 <b class="mono" style="color: var(--cyan)">{{ formatMemMb(store.totalMemoryMb) }}</b>
            </span>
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

        <div v-else class="empty-state">
          <div class="e-title">本地微服务运行台</div>
          <div class="e-desc">扫描 Maven 多模块、导入配置或添加服务，即可统一启停与实时追踪日志</div>
          <div style="display: flex; gap: 10px">
            <button class="btn ghost" @click="showScanModal = true">
              <FolderSearch :size="15" :stroke-width="2" />
              扫描 Maven 多模块
            </button>
            <button class="btn ghost" @click="showImportModal = true">
              <Upload :size="15" :stroke-width="2" />
              导入配置
            </button>
            <button class="btn primary" @click="openAddModal()">
              <Plus :size="16" :stroke-width="2.2" />
              添加服务
            </button>
          </div>
        </div>
      </div>
    </div>

    <LocalServiceModal
      v-if="showServiceModal"
      :service="editingService"
      :default-group-name="defaultGroupName"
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
.local-body { flex: 1; min-height: 0; display: flex; }

/* 左侧服务树：与 ContextSidebar 保持统一的 chrome 表面层级与 40px 顶部栏 */
.svc-pane {
  width: 244px; flex: none; background: var(--chrome);
  border-right: 1px solid var(--border); display: flex; flex-direction: column; overflow: hidden;
}
.svc-head {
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
.svc-head-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
.svc-head-count {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-width: 18px;
  height: 16px;
  padding: 0 5px;
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1;
  color: var(--faint);
  background: var(--elev);
  border: 1px solid var(--border);
  border-radius: 999px;
}
.svc-head-count.has-running {
  color: var(--green);
  border-color: rgba(16, 185, 129, 0.28);
  background: var(--green-dim);
}
.svc-head-dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--green);
}
.svc-head-actions {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}
.svc-head-btn {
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
.svc-head-btn:hover {
  background: var(--hover);
  border-color: var(--border-accent);
  color: var(--cyan);
}
.svc-head-btn:active {
  transform: scale(0.95);
}
.svc-search {
  padding: 10px 10px 10px 12px;
  border-bottom: 1px solid var(--border);
  display: flex;
  align-items: center;
  gap: 6px;
}
.svc-search-box { position: relative; flex: 1; min-width: 0; display: flex; align-items: center; }
.svc-search-icon {
  position: absolute; left: 9px; color: var(--faint); pointer-events: none;
}
.svc-search-input {
  width: 100%; padding: 6px 10px 6px 30px; border-radius: 7px; font-size: 12.5px;
  background: var(--elev); border: 1px solid var(--border-light); color: var(--text);
  outline: none; font-family: inherit;
}
.svc-search-input:focus { border-color: var(--blue-deep); }
.svc-multi-btn {
  width: 30px;
  height: 30px;
  flex: none;
  border-radius: 7px;
  border: 1px solid var(--border-light);
  background: var(--elev);
  color: var(--muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.14s, border-color 0.14s, color 0.14s;
}
.svc-multi-btn:hover:not(:disabled) {
  background: var(--hover);
  color: var(--text);
  border-color: var(--border-accent);
}
.svc-multi-btn.active {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
  color: var(--cyan);
}
.svc-multi-btn:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}
.svc-list { flex: 1; overflow-y: auto; padding: 8px 8px 14px; }
.svc-list.is-reordering { user-select: none; }
.svc-list.is-select-mode .g-ops,
.svc-list.is-select-mode .svc-more-btn {
  display: none;
}
.svc-list.is-select-mode .svc-group-head:hover .g-count,
.svc-list.is-select-mode .svc-item:hover .svc-status-icon {
  opacity: 1;
}
.svc-check {
  width: 15px;
  height: 15px;
  flex: none;
  border-radius: 4px;
  border: 1.5px solid var(--border-light);
  background: var(--elev);
  color: #fff;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  padding: 0;
  transition: background 0.12s ease, border-color 0.12s ease;
}
.svc-check:hover {
  border-color: var(--cyan);
}
.svc-check.checked,
.svc-check.indeterminate {
  background: var(--cyan);
  border-color: var(--cyan);
  color: #0b1220;
}
.svc-item.is-checked {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
}
.svc-batch-bar {
  flex: none;
  padding: 8px 10px 10px;
  border-top: 1px solid var(--border);
  background: var(--panel);
  display: flex;
  flex-direction: column;
  gap: 7px;
}
.svc-batch-top {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 11.5px;
  color: var(--muted);
}
.svc-batch-count b {
  color: var(--cyan);
  font-weight: 700;
}
.svc-batch-link,
.svc-batch-close {
  border: none;
  background: transparent;
  padding: 2px 4px;
  border-radius: 4px;
  font-size: 11.5px;
  cursor: pointer;
  font-family: inherit;
  transition: color 0.12s, background 0.12s;
}
.svc-batch-link {
  color: var(--cyan);
}
.svc-batch-link:hover {
  background: var(--cyan-dim);
}
.svc-batch-close {
  margin-left: auto;
  color: var(--faint);
}
.svc-batch-close:hover {
  color: var(--text);
  background: var(--hover);
}
.svc-batch-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}
.svc-batch-start {
  flex: 1;
  justify-content: center;
}
.svc-batch-stop {
  flex: none;
  padding: 0 9px;
}
.svc-empty { text-align: center; padding: 36px 12px; color: var(--faint); font-size: 12.8px; }

.svc-pinned-group { margin-bottom: 6px; }
.svc-pinned-label {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 2px 6px 4px;
  font-size: 10.5px;
  font-weight: 600;
  color: var(--faint);
  letter-spacing: 0.3px;
}
.svc-divider {
  height: 1px;
  margin: 8px 6px 2px;
  background: var(--border-light);
}
.svc-group-items {
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.svc-group { margin-bottom: 4px; }
.svc-group-head {
  position: relative;
  display: flex;
  align-items: center;
  gap: 8px;
  height: 32px;
  padding: 0 6px 0 8px;
  font-size: 12.5px;
  font-weight: 500;
  color: var(--muted);
  cursor: pointer;
  border-radius: 8px;
  border: 1px solid transparent;
  transition: background 0.14s var(--ease), color 0.14s var(--ease), border-color 0.14s var(--ease);
}
.svc-group-head:hover,
.svc-group-head.is-menu-open {
  background: var(--hover);
  color: var(--text);
}
.svc-group-head.is-expanded {
  color: var(--text);
}
.g-folder {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  color: var(--faint);
  flex: none;
  transition: color 0.14s ease;
}
.svc-group-head:hover .g-folder,
.svc-group-head.is-menu-open .g-folder,
.svc-group-head.is-expanded .g-folder {
  color: var(--muted);
}
.g-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.g-tail {
  position: relative;
  flex: none;
  height: 24px;
  min-width: 50px;
  display: inline-flex;
  align-items: center;
  justify-content: flex-end;
}
.g-count {
  font-weight: 500;
  color: var(--faint);
  font-size: 11px;
  padding-right: 4px;
  transition: opacity 0.12s ease;
}
.g-count.has-running {
  color: var(--green);
}
.g-ops {
  position: absolute;
  right: 0;
  top: 50%;
  transform: translateY(-50%);
  display: inline-flex;
  align-items: center;
  gap: 2px;
  opacity: 0;
  pointer-events: none;
  transition: opacity 0.12s ease;
}
.svc-list:not(.is-reordering) .svc-group-head:hover .g-count,
.svc-group-head.is-menu-open .g-count {
  opacity: 0;
  pointer-events: none;
}
.svc-list:not(.is-reordering) .svc-group-head:hover .g-ops,
.svc-group-head.is-menu-open .g-ops {
  opacity: 1;
  pointer-events: auto;
}
.g-action-btn {
  width: 24px;
  height: 24px;
  border-radius: 6px;
  border: none;
  background: transparent;
  color: var(--muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.12s ease, color 0.12s ease;
}
.g-action-btn:hover {
  background: rgba(255, 255, 255, 0.08);
  color: var(--text);
}
[data-theme="light"] .g-action-btn:hover {
  background: rgba(15, 23, 42, 0.08);
}
.svc-group-head.is-menu-open .g-action-btn:first-child {
  background: rgba(255, 255, 255, 0.09);
  color: var(--text);
}
[data-theme="light"] .svc-group-head.is-menu-open .g-action-btn:first-child {
  background: rgba(15, 23, 42, 0.09);
}
.svc-group-children {
  padding-left: 8px;
  margin-top: 3px;
  margin-bottom: 4px;
}

.svc-item {
  position: relative;
  display: flex; align-items: center; gap: 8px; padding: 7px 10px 7px 8px;
  border-radius: 8px; border: 1px solid transparent; cursor: pointer;
  transition: background 0.14s var(--ease), border-color 0.14s var(--ease), opacity 0.14s;
}
.svc-item:hover,
.svc-item.is-menu-open { background: var(--hover); }
.svc-item.active {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
}
.svc-item.active:hover,
.svc-item.active.is-menu-open {
  background: var(--cyan-dim);
  border-color: var(--cyan);
}
.svc-item.active::before {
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
.svc-item.svc-drag-ghost {
  opacity: 0.32;
  background: var(--cyan-dim) !important;
  border: 1px dashed var(--cyan-border) !important;
}
.svc-item.svc-drag-ghost::before {
  display: none;
}

/* 右侧槽位：空闲不占位，运行过渡/异常态或悬浮时平滑呈现 */
.svc-tail {
  position: absolute;
  right: 6px;
  top: 50%;
  transform: translateY(-50%);
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  pointer-events: none;
}
.svc-status-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  border-radius: 6px;
  transition: opacity 0.12s ease;
}
.svc-status-icon.is-loading {
  color: var(--cyan);
  filter: drop-shadow(0 0 6px var(--cyan-glow));
}
.svc-status-icon.is-error {
  color: var(--red);
  filter: drop-shadow(0 0 6px var(--red-glow));
}
.svc-spin {
  animation: svcSpin 0.9s linear infinite;
}
@keyframes svcSpin {
  from { transform: rotate(0deg); }
  to { transform: rotate(360deg); }
}
.svc-more-btn {
  position: absolute;
  inset: 0;
  width: 24px;
  height: 24px;
  border-radius: 6px;
  border: none;
  background: transparent;
  color: var(--muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  opacity: 0;
  pointer-events: none;
  transition: opacity 0.12s ease, background 0.12s ease, color 0.12s ease;
}
.svc-more-btn:hover {
  background: rgba(255, 255, 255, 0.08);
  color: var(--text);
}
[data-theme="light"] .svc-more-btn:hover {
  background: rgba(15, 23, 42, 0.08);
}
.svc-list:not(.is-reordering) .svc-item:hover .svc-status-icon,
.svc-item.is-menu-open .svc-status-icon {
  opacity: 0;
  pointer-events: none;
}
.svc-list:not(.is-reordering) .svc-item:hover .svc-more-btn,
.svc-item.is-menu-open .svc-more-btn {
  opacity: 1;
  pointer-events: auto;
}
.svc-item.is-menu-open .svc-more-btn {
  background: rgba(255, 255, 255, 0.09);
  color: var(--text);
}
[data-theme="light"] .svc-item.is-menu-open .svc-more-btn {
  background: rgba(15, 23, 42, 0.09);
}

.svc-type-icon {
  position: relative;
  width: 26px;
  height: 26px;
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
/* 仅在右侧状态图标或悬浮操作按钮可见时淡出右边缘，常态下文字占满全部可用宽度 */
.svc-item.has-activity .svc-info,
.svc-list:not(.is-reordering):not(.is-select-mode) .svc-item:hover .svc-info,
.svc-item.is-menu-open .svc-info {
  -webkit-mask-image: linear-gradient(90deg, #000 calc(100% - 34px), transparent calc(100% - 6px));
  mask-image: linear-gradient(90deg, #000 calc(100% - 34px), transparent calc(100% - 6px));
}
.svc-name {
  font-size: 13px; font-weight: 600; color: var(--text); line-height: 1.3;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.svc-item.stopped .svc-name { color: var(--muted); font-weight: 500; }
.svc-item.active .svc-name { color: var(--text); font-weight: 600; }
.svc-sub {
  font-size: 11px; color: var(--faint); margin-top: 2px; line-height: 1.3;
  display: flex; align-items: center; justify-content: space-between; gap: 6px;
}
.svc-item.active .svc-sub { color: var(--muted); }
.svc-sub-left {
  min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis;
}
.svc-sub-status.is-starting { color: var(--blue); }
.svc-sub-status.is-error { color: var(--red); }
.svc-port-text { color: var(--faint); }
.svc-port-text.running { color: var(--muted); }
.svc-item.active .svc-port-text.running { color: var(--blue); }
.svc-port-text.err { color: var(--red); font-weight: 600; }
.svc-mem {
  flex: none;
  color: var(--cyan);
  font-weight: 500;
}

/* 右侧控制台：与一键部署页 deploy-main 统一内边距与顶部层级 */
.console-pane {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  padding: 18px 22px 16px;
  gap: 10px;
  overflow: hidden;
}
.svc-icon-only-btn {
  padding: 0 8px;
}
.svc-meta-bar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 12px;
  border-radius: 9px;
  background: var(--panel);
  border: 1px solid var(--border);
  font-size: 12px;
  color: var(--muted);
  white-space: nowrap;
  overflow: hidden;
  flex: none;
}
.mi { display: inline-flex; align-items: center; gap: 5px; flex: none; }
.mi b { color: var(--text); font-weight: 600; }
.mi.jvm-mi { min-width: 0; overflow: hidden; }
.mi.jvm-mi b { overflow: hidden; text-overflow: ellipsis; }
.mi.global-mem { margin-left: auto; }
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
</style>

<style>
/* SortableJS forceFallback 悬浮拖拽卡片（挂载于 body） */
.svc-drag-fallback {
  opacity: 0.96 !important;
  background: var(--panel) !important;
  border: 1px solid var(--border-accent) !important;
  border-radius: 8px !important;
  box-shadow: 0 14px 32px rgba(0, 0, 0, 0.44), 0 0 0 1px rgba(56, 189, 248, 0.16) !important;
  cursor: grabbing !important;
  pointer-events: none !important;
  z-index: 300 !important;
}
.svc-drag-fallback .svc-more-btn {
  opacity: 0 !important;
}
</style>
