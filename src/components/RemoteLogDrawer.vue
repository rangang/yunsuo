<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { api, exportTextFile, onRemoteLogEvent } from "@/ipc";
import {
  formatLogSpec,
  parseLogSpec,
  type DiscoveredLogSource,
  type LogDiscoverRequest,
  type LogSource,
  type RemoteLogEvent,
  type RemoteLogLine,
} from "@/ipc/types";
import UiSelect, { type SelectOption } from "@/components/ui/UiSelect.vue";
import UiCheckbox from "@/components/ui/UiCheckbox.vue";

const tailLineOptions: SelectOption[] = [
  { label: "100 行", value: 100 },
  { label: "300 行", value: 300 },
  { label: "1000 行", value: 1000 },
  { label: "3000 行", value: 3000 },
];
const btRefreshOptions: SelectOption[] = [
  { label: "自动: 关", value: 0 },
  { label: "每 5 秒", value: 5 },
  { label: "每 10 秒", value: 10 },
];

const MAX_LOG_LINES = 5000;
const MAX_PENDING_EVENTS = 128;

const props = defineProps<{
  serverId: number;
  serverName: string;
  serverType: "ssh" | "bt";
  title: string;
  discoverReq: LogDiscoverRequest;
  initialSource?: LogSource | null;
  savedDefaultSpec?: string;
  canSaveDefault?: boolean;
  saveDefault?: (logSpec: string) => Promise<boolean>;
}>();

const emit = defineEmits<{
  (e: "close"): void;
}>();

const isBt = computed(() => props.serverType === "bt");

/* ---------- 嗅探候选源与当前源 ---------- */
const discovering = ref(false);
const candidates = ref<DiscoveredLogSource[]>([]);
const currentSource = ref<LogSource | null>(null);
const selectedSpec = ref("");
const manualSpec = ref("");
const savingDefault = ref(false);
const defaultSavedNotice = ref(false);

/* ---------- 日志内容与过滤 ---------- */
const lines = ref<RemoteLogLine[]>([]);
const fileSizeBytes = ref<number | null>(null);
const modifiedAt = ref<string | null>(null);
const loading = ref(false);
const error = ref("");

const tailLines = ref(300);
const remoteGrep = ref("");
const levelFilter = ref<"all" | "error" | "warn" | "info">("all");
const localSearch = ref("");
const autoScroll = ref(true);
const copyNotice = ref("");

/* ---------- 实时跟随（SSH）与低频快照轮询（宝塔） ---------- */
const streaming = ref(false);
const streamState = ref<"idle" | "connecting" | "connected" | "ended" | "error">("idle");
const activeStreamId = ref<string | null>(null);
const btRefreshSec = ref(0);

const termRef = ref<HTMLElement | null>(null);

let discoverSeq = 0;
let openSeq = 0;
let fetchSeq = 0;
let streamSeq = 0;
let fetchInFlight = false;
let streamStartPending = false;
const pendingStreamEvents = new Map<string, RemoteLogEvent[]>();
let btTimer: ReturnType<typeof setInterval> | null = null;
let defaultNoticeTimer: ReturnType<typeof setTimeout> | null = null;
let copyNoticeTimer: ReturnType<typeof setTimeout> | null = null;
let unlistenEvent: (() => void) | null = null;
let disposed = false;
let programmaticScroll = false;

const currentSpec = computed(() => (currentSource.value ? formatLogSpec(currentSource.value) : ""));
const candidateOptions = computed<SelectOption[]>(() =>
  candidates.value.map((c) => ({
    label: `[${originLabel(c.origin)}] ${c.label}`,
    value: formatLogSpec(c.source),
    sub: c.size_bytes !== null ? fmtSize(c.size_bytes) : undefined,
  }))
);
const canShowSaveDefault = computed(
  () =>
    !!props.canSaveDefault &&
    !!currentSpec.value &&
    currentSpec.value !== (props.savedDefaultSpec ?? "").trim()
);

const errorCount = computed(() => lines.value.filter((l) => l.level === "error").length);
const warnCount = computed(() => lines.value.filter((l) => l.level === "warn").length);

const filteredLines = computed(() => {
  const kw = localSearch.value.trim().toLowerCase();
  return lines.value.filter((l) => {
    if (levelFilter.value !== "all" && l.level !== levelFilter.value) return false;
    if (!kw) return true;
    return l.text.toLowerCase().includes(kw);
  });
});

function splitHighlight(text: string, kw: string): Array<{ text: string; hit: boolean }> {
  const q = kw.trim();
  if (!q) return [{ text, hit: false }];
  const lowerText = text.toLowerCase();
  const lowerQ = q.toLowerCase();
  const out: Array<{ text: string; hit: boolean }> = [];
  let start = 0;
  let idx = lowerText.indexOf(lowerQ, start);
  while (idx !== -1) {
    if (idx > start) out.push({ text: text.slice(start, idx), hit: false });
    out.push({ text: text.slice(idx, idx + q.length), hit: true });
    start = idx + q.length;
    idx = lowerText.indexOf(lowerQ, start);
  }
  if (start < text.length) out.push({ text: text.slice(start), hit: false });
  return out;
}

function fmtSize(bytes: number | null): string {
  if (bytes === null) return "";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1048576) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1048576).toFixed(1)} MB`;
}

function originLabel(origin: string): string {
  switch (origin) {
    case "configured":
      return "默认";
    case "proc_fd":
      return "写入中";
    case "systemd":
      return "Systemd";
    case "docker":
      return "Docker";
    default:
      return "目录";
  }
}

function scrollToBottom() {
  if (!autoScroll.value) return;
  nextTick(() => {
    const el = termRef.value;
    if (!el) return;
    programmaticScroll = true;
    el.scrollTop = el.scrollHeight;
    requestAnimationFrame(() => {
      if (termRef.value && autoScroll.value) {
        termRef.value.scrollTop = termRef.value.scrollHeight;
      }
      programmaticScroll = false;
    });
  });
}

function onTermScroll() {
  if (programmaticScroll) return;
  const el = termRef.value;
  if (!el) return;
  const distToBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
  autoScroll.value = distToBottom <= 36;
}

function jumpToBottom() {
  autoScroll.value = true;
  scrollToBottom();
}

function clearBtTimer() {
  if (btTimer) {
    clearInterval(btTimer);
    btTimer = null;
  }
}

function resetBtTimer() {
  clearBtTimer();
  if (disposed || !isBt.value || btRefreshSec.value <= 0 || !currentSource.value) return;
  btTimer = setInterval(() => {
    if (!fetchInFlight && currentSource.value) {
      loadSnapshot(true);
    }
  }, btRefreshSec.value * 1000);
}

function applyStreamEvent(ev: RemoteLogEvent) {
  if (disposed || !activeStreamId.value || ev.stream_id !== activeStreamId.value) return;
  if (ev.type === "batch") {
    lines.value.push(...ev.lines);
    if (lines.value.length > MAX_LOG_LINES) {
      lines.value.splice(0, lines.value.length - MAX_LOG_LINES);
    }
    scrollToBottom();
  } else if (ev.type === "state") {
    if (ev.status === "connected") {
      streamState.value = "connected";
    } else if (ev.status === "error") {
      streamState.value = "error";
      streaming.value = false;
      activeStreamId.value = null;
      if (ev.message) error.value = ev.message;
    } else {
      streamState.value = "ended";
      streaming.value = false;
      activeStreamId.value = null;
    }
  }
}

async function stopStream() {
  streamSeq += 1;
  streamStartPending = false;
  pendingStreamEvents.clear();
  streaming.value = false;
  streamState.value = "idle";
  const sid = activeStreamId.value;
  activeStreamId.value = null;
  if (sid) {
    try {
      await api.stopRemoteLogStream(sid);
    } catch {
      /* 忽略已结束流的清理异常 */
    }
  }
}

async function startStream() {
  if (isBt.value || !currentSource.value) return;
  await stopStream();
  const seq = ++streamSeq;
  error.value = "";
  streaming.value = true;
  streamState.value = "connecting";
  streamStartPending = true;
  pendingStreamEvents.clear();
  try {
    const id = await api.startRemoteLogStream(props.serverId, currentSource.value, tailLines.value);
    streamStartPending = false;
    if (disposed || seq !== streamSeq) {
      pendingStreamEvents.clear();
      await api.stopRemoteLogStream(id).catch(() => {});
      return;
    }
    // 建连成功后再清屏并回放握手窗口期内已到达的首批事件（含快速失败退出事件）
    lines.value = [];
    activeStreamId.value = id;
    streamState.value = "connected";
    const buffered = pendingStreamEvents.get(id) ?? [];
    pendingStreamEvents.clear();
    for (const ev of buffered) {
      applyStreamEvent(ev);
    }
  } catch (e) {
    streamStartPending = false;
    pendingStreamEvents.clear();
    if (disposed || seq !== streamSeq) return;
    streaming.value = false;
    streamState.value = "error";
    error.value = String(e);
  }
}

async function toggleStream() {
  if (streaming.value) {
    await stopStream();
  } else {
    remoteGrep.value = "";
    await startStream();
  }
}

async function loadSnapshot(silent = false) {
  if (!currentSource.value) return;
  if (!silent) {
    await stopStream();
  }
  const seq = ++fetchSeq;
  fetchInFlight = true;
  if (!silent) {
    loading.value = true;
    error.value = "";
  }
  try {
    const snap = await api.fetchRemoteLog(
      props.serverId,
      currentSource.value,
      tailLines.value,
      remoteGrep.value.trim() || null
    );
    if (disposed || seq !== fetchSeq) return;
    lines.value = snap.lines.slice(-MAX_LOG_LINES);
    fileSizeBytes.value = snap.file_size_bytes;
    modifiedAt.value = snap.modified_at;
    error.value = "";
    scrollToBottom();
  } catch (e) {
    if (disposed || seq !== fetchSeq) return;
    error.value = String(e);
  } finally {
    if (!disposed && seq === fetchSeq) {
      fetchInFlight = false;
      loading.value = false;
    }
  }
}

async function openSource(source: LogSource) {
  const oSeq = ++openSeq;
  await stopStream();
  if (disposed || oSeq !== openSeq) return;
  clearBtTimer();
  currentSource.value = source;
  const spec = formatLogSpec(source);
  selectedSpec.value = candidates.value.some((c) => formatLogSpec(c.source) === spec) ? spec : "";
  manualSpec.value = spec;
  lines.value = [];
  error.value = "";
  fileSizeBytes.value = null;
  modifiedAt.value = null;
  defaultSavedNotice.value = false;
  if (defaultNoticeTimer) {
    clearTimeout(defaultNoticeTimer);
    defaultNoticeTimer = null;
  }
  await loadSnapshot(false);
  if (disposed || oSeq !== openSeq) return;
  resetBtTimer();
}

async function discover(openFirstIfEmpty = false) {
  const seq = ++discoverSeq;
  discovering.value = true;
  try {
    const list = await api.discoverRemoteLogs(props.serverId, props.discoverReq);
    if (disposed || seq !== discoverSeq) return;
    candidates.value = list;
    // 拿到候选列表即解除下拉框锁定，不等首屏快照完成
    discovering.value = false;

    if (openFirstIfEmpty && !currentSource.value) {
      if (props.initialSource) {
        await openSource(props.initialSource);
      } else if (list.length > 0) {
        await openSource(list[0].source);
      }
    } else if (currentSource.value) {
      const spec = formatLogSpec(currentSource.value);
      selectedSpec.value = list.some((c) => formatLogSpec(c.source) === spec) ? spec : "";
    }
  } catch (e) {
    if (disposed || seq !== discoverSeq) return;
    discovering.value = false;
    if (!currentSource.value && props.initialSource) {
      await openSource(props.initialSource);
    } else if (!currentSource.value) {
      error.value = `嗅探日志源失败: ${String(e)}`;
    }
  } finally {
    if (!disposed && seq === discoverSeq) {
      discovering.value = false;
    }
  }
}

function onSelectCandidate() {
  const hit = candidates.value.find((c) => formatLogSpec(c.source) === selectedSpec.value);
  if (hit) {
    openSource(hit.source);
  }
}

function onManualOpen() {
  const parsed = parseLogSpec(manualSpec.value);
  if (!parsed) {
    error.value = "请输入合法的 / 绝对路径（不含 ..），或 journalctl:<服务名> / docker:<容器名>";
    return;
  }
  openSource(parsed);
}

async function onSaveDefault() {
  if (!currentSpec.value || !props.saveDefault || savingDefault.value) return;
  savingDefault.value = true;
  error.value = "";
  try {
    const ok = await props.saveDefault(currentSpec.value);
    if (disposed) return;
    if (ok) {
      defaultSavedNotice.value = true;
      if (defaultNoticeTimer) clearTimeout(defaultNoticeTimer);
      defaultNoticeTimer = setTimeout(() => {
        defaultSavedNotice.value = false;
        defaultNoticeTimer = null;
      }, 2200);
    }
  } catch (e) {
    if (!disposed) {
      error.value = `保存默认日志路径失败: ${String(e)}`;
    }
  } finally {
    if (!disposed) {
      savingDefault.value = false;
    }
  }
}

async function copyErrorForAi() {
  if (lines.value.length === 0) return;
  let errIdx = -1;
  for (let i = lines.value.length - 1; i >= 0; i--) {
    if (lines.value[i].level === "error") {
      errIdx = i;
      break;
    }
  }
  let snippetLines: RemoteLogLine[];
  let label: string;
  if (errIdx >= 0) {
    const start = Math.max(0, errIdx - 5);
    let end = errIdx + 1;
    while (end < lines.value.length && end - errIdx < 80) {
      const t = lines.value[end].text;
      const trimmed = t.trimStart();
      const isStack =
        lines.value[end].level === "error" ||
        t.startsWith("\t") ||
        t.startsWith("  ") ||
        trimmed.startsWith("at ") ||
        trimmed.startsWith("Caused by:") ||
        trimmed.startsWith("... ") ||
        trimmed.startsWith('File "');
      if (!isStack) break;
      end += 1;
    }
    snippetLines = lines.value.slice(start, end);
    label = "已复制报错堆栈 ✓";
  } else {
    snippetLines = lines.value.slice(-60);
    label = "未发现 ERROR，已复制最新 60 行 ✓";
  }
  const header = `目标：${props.title} | 服务器：${props.serverName} | 日志源：${currentSpec.value || "未知"}\n---\n`;
  const text = header + snippetLines.map((l) => l.text).join("\n");
  try {
    await navigator.clipboard.writeText(text);
    copyNotice.value = label;
    if (copyNoticeTimer) clearTimeout(copyNoticeTimer);
    copyNoticeTimer = setTimeout(() => {
      copyNotice.value = "";
      copyNoticeTimer = null;
    }, 2200);
  } catch (e) {
    error.value = `复制失败: ${String(e)}`;
  }
}

async function exportLogs() {
  if (lines.value.length === 0) return;
  const safeName = props.title.replace(/[^a-zA-Z0-9._-]+/g, "_") || "remote";
  const content = lines.value.map((l) => l.text).join("\n");
  await exportTextFile(`${safeName}_${Date.now()}.log`, content);
}

function clearView() {
  lines.value = [];
}

async function closeDrawer() {
  clearBtTimer();
  await stopStream();
  emit("close");
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === "Escape") {
    closeDrawer();
  }
}

watch(btRefreshSec, () => {
  resetBtTimer();
});

watch(autoScroll, (val) => {
  if (val) scrollToBottom();
});

watch(tailLines, () => {
  if (!currentSource.value) return;
  if (streaming.value) {
    startStream();
  } else {
    loadSnapshot(false);
  }
});

onMounted(async () => {
  window.addEventListener("keydown", onKeydown);
  const unlisten = await onRemoteLogEvent((ev) => {
    if (disposed) return;
    if (activeStreamId.value && ev.stream_id === activeStreamId.value) {
      applyStreamEvent(ev);
      return;
    }
    // 实时流握手返回 stream_id 前，先按 stream_id 暂存事件，防止首屏日志或快退报错丢失
    if (streamStartPending && !activeStreamId.value) {
      const arr = pendingStreamEvents.get(ev.stream_id) ?? [];
      if (arr.length < MAX_PENDING_EVENTS) {
        arr.push(ev);
        pendingStreamEvents.set(ev.stream_id, arr);
      }
    }
  });
  if (disposed) {
    unlisten();
    return;
  }
  unlistenEvent = unlisten;

  // 若已知初始日志源，并行直接拉取快照同时后台嗅探其余候选日志，首屏更快
  if (props.initialSource) {
    openSource(props.initialSource);
    discover(false);
  } else {
    await discover(true);
  }
});

onUnmounted(() => {
  disposed = true;
  discoverSeq += 1;
  openSeq += 1;
  fetchSeq += 1;
  streamStartPending = false;
  pendingStreamEvents.clear();
  clearBtTimer();
  if (defaultNoticeTimer) clearTimeout(defaultNoticeTimer);
  if (copyNoticeTimer) clearTimeout(copyNoticeTimer);
  window.removeEventListener("keydown", onKeydown);
  if (unlistenEvent) {
    unlistenEvent();
    unlistenEvent = null;
  }
  const sid = activeStreamId.value;
  activeStreamId.value = null;
  streamSeq += 1;
  if (sid) {
    api.stopRemoteLogStream(sid).catch(() => {});
  }
});
</script>

<template>
  <div class="drawer-mask">
    <div class="drawer">
      <!-- 顶部标题栏 -->
      <div class="dr-head">
        <div class="dr-title-wrap">
          <div class="dr-title-row">
            <span
              class="live-dot"
              :class="{
                live: streaming && streamState === 'connected',
                connecting: streaming && streamState === 'connecting',
                err: !!error,
              }"
            ></span>
            <span class="dr-title">{{ title }} — 运行日志</span>
            <span class="tag blue">{{ serverName }}</span>
            <span class="tag gray">{{ isBt ? "宝塔快照" : streaming ? "实时跟随中" : "SSH 快照" }}</span>
          </div>
          <div class="dr-sub mono">
            <span>{{ currentSpec || "尚未选定日志源" }}</span>
            <template v-if="fileSizeBytes !== null"> · {{ fmtSize(fileSizeBytes) }}</template>
            <template v-if="modifiedAt"> · 更新于 {{ modifiedAt }}</template>
          </div>
        </div>
        <button class="btn ghost sm" @click="closeDrawer">关闭 (Esc)</button>
      </div>

      <!-- 日志源与嗅探栏 -->
      <div class="dr-source-bar">
        <UiSelect
          :model-value="selectedSpec || null"
          :options="candidateOptions"
          :placeholder="discovering ? '正在嗅探候选日志…' : candidates.length ? '选择嗅探到的日志源…' : '未自动嗅探到日志文件'"
          :disabled="discovering || candidates.length === 0"
          width="260px"
          @update:model-value="(v) => { if (typeof v === 'string') { selectedSpec = v; onSelectCandidate(); } }"
        />

        <input
          v-model="manualSpec"
          class="input mono sm-in"
          style="flex: 1"
          placeholder="手动输入路径如 /opt/app/logs/app.log 或 journalctl:nginx，回车加载"
          @keydown.enter="onManualOpen"
        />
        <button class="btn ghost sm" :disabled="!manualSpec.trim()" @click="onManualOpen">打开</button>
        <button class="btn ghost sm" :disabled="discovering" @click="discover(false)">
          {{ discovering ? "嗅探中…" : "重新嗅探" }}
        </button>
        <button
          v-if="canShowSaveDefault || defaultSavedNotice || savingDefault"
          class="btn sm"
          :class="defaultSavedNotice ? 'success' : 'primary'"
          :disabled="savingDefault || defaultSavedNotice"
          @click="onSaveDefault"
        >
          {{ savingDefault ? "保存中…" : defaultSavedNotice ? "已设为默认 ✓" : "设为默认" }}
        </button>
      </div>

      <!-- 排查与实时控制栏 -->
      <div class="dr-ctrl-bar">
        <UiSelect
          :model-value="tailLines"
          :options="tailLineOptions"
          width="98px"
          @update:model-value="(v) => { if (typeof v === 'number') tailLines = v; }"
        />

        <template v-if="!isBt">
          <button
            class="btn sm"
            :class="streaming ? 'success' : 'primary'"
            :disabled="!currentSource || loading"
            @click="toggleStream"
          >
            {{ streaming ? "暂停实时跟随" : "开启实时跟随" }}
          </button>
          <button class="btn ghost sm" :disabled="!currentSource || loading" @click="loadSnapshot(false)">
            {{ loading ? "拉取中…" : "刷新快照" }}
          </button>
        </template>
        <template v-else>
          <button class="btn primary sm" :disabled="!currentSource || loading" @click="loadSnapshot(false)">
            {{ loading ? "拉取中…" : "刷新日志" }}
          </button>
          <UiSelect
            :model-value="btRefreshSec"
            :options="btRefreshOptions"
            width="102px"
            @update:model-value="(v) => { if (typeof v === 'number') btRefreshSec = v; }"
          />
        </template>

        <input
          v-model="remoteGrep"
          class="input sm-in"
          style="width: 165px"
          :disabled="streaming"
          :title="streaming ? '暂停实时跟随即可使用远端关键词初筛' : '在服务器端用 grep -iF 过滤最近 20000 行，回车生效'"
          placeholder="远端过滤(回车)…"
          @keydown.enter="loadSnapshot(false)"
        />

        <div class="lv-pills">
          <button class="lv-pill" :class="{ active: levelFilter === 'all' }" @click="levelFilter = 'all'">全部</button>
          <button class="lv-pill err" :class="{ active: levelFilter === 'error' }" @click="levelFilter = 'error'">
            ERROR <span v-if="errorCount">{{ errorCount }}</span>
          </button>
          <button class="lv-pill warn" :class="{ active: levelFilter === 'warn' }" @click="levelFilter = 'warn'">
            WARN <span v-if="warnCount">{{ warnCount }}</span>
          </button>
          <button class="lv-pill info" :class="{ active: levelFilter === 'info' }" @click="levelFilter = 'info'">INFO</button>
        </div>

        <input
          v-model="localSearch"
          class="input sm-in"
          style="width: 165px; margin-left: auto"
          placeholder="当前日志内搜索高亮…"
        />
      </div>

      <!-- 错误提示 -->
      <div v-if="error" class="dr-err">
        <span>✕ {{ error }}</span>
        <button class="link-btn" @click="error = ''">关闭</button>
      </div>

      <!-- 终端日志区域 -->
      <div ref="termRef" class="dr-term" @scroll="onTermScroll">
        <div v-if="loading && lines.length === 0" class="dr-empty">正在读取远程日志…</div>
        <div v-else-if="!currentSource && !discovering" class="dr-empty">
          未自动发现日志文件，请在上方手动输入远程日志绝对路径（如 /opt/app/logs/app.log）或 journalctl:&lt;服务名&gt; 回车打开。
        </div>
        <div v-else-if="filteredLines.length === 0" class="dr-empty">
          {{ lines.length === 0 ? "当前日志为空或未匹配到远端过滤词。" : "没有匹配当前本地级别/关键词筛选的日志行。" }}
        </div>
        <div
          v-for="(l, idx) in filteredLines"
          :key="idx"
          class="log-line"
          :class="'lv-' + l.level"
        >
          <span class="ln-no">{{ idx + 1 }}</span>
          <span v-if="!localSearch.trim()" class="ln-txt">{{ l.text }}</span>
          <span v-else class="ln-txt">
            <template v-for="(seg, si) in splitHighlight(l.text, localSearch)" :key="si">
              <mark v-if="seg.hit" class="hl">{{ seg.text }}</mark>
              <template v-else>{{ seg.text }}</template>
            </template>
          </span>
        </div>
      </div>

      <!-- 底部操作栏 -->
      <div class="dr-foot">
        <span class="foot-meta mono">
          显示 {{ filteredLines.length }} / {{ lines.length }} 行
          <template v-if="errorCount > 0"> · <b style="color: var(--red)">{{ errorCount }} 条报错</b></template>
          <template v-if="copyNotice"> · <b style="color: var(--green)">{{ copyNotice }}</b></template>
        </span>
        <div class="foot-actions">
          <button v-if="!autoScroll" class="btn ghost sm" @click="jumpToBottom">↓ 回到底部</button>
          <UiCheckbox v-model="autoScroll" label="自动滚底" />
          <button class="btn ghost sm" :disabled="lines.length === 0" @click="copyErrorForAi">
            复制报错给 AI
          </button>
          <button class="btn ghost sm" :disabled="lines.length === 0" @click="exportLogs">导出</button>
          <button class="btn ghost sm" :disabled="lines.length === 0" @click="clearView">清屏</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.drawer-mask {
  position: fixed; top: 36px; left: 0; right: 0; bottom: 24px; z-index: 60;
  background: rgba(4, 6, 10, 0.58); backdrop-filter: blur(2px);
  display: flex; justify-content: flex-end;
}
.drawer {
  width: min(1020px, 88vw); height: 100%;
  background: var(--bg); border-left: 1px solid var(--border-light);
  display: flex; flex-direction: column; box-shadow: -12px 0 36px rgba(0, 0, 0, 0.4);
}
.dr-head {
  display: flex; align-items: center; gap: 12px; padding: 14px 18px;
  background: var(--panel); border-bottom: 1px solid var(--border);
}
.dr-title-wrap { flex: 1; min-width: 0; }
.dr-title-row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.dr-title { font-size: 15.5px; font-weight: 700; color: var(--text); }
.dr-sub {
  font-size: 11.5px; color: var(--faint); margin-top: 4px;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
}
.live-dot {
  width: 9px; height: 9px; border-radius: 50%; background: var(--faint); flex: none;
}
.live-dot.live { background: var(--green); box-shadow: 0 0 0 4px var(--green-dim); }
.live-dot.connecting { background: var(--yellow); }
.live-dot.err { background: var(--red); }

.dr-source-bar,
.dr-ctrl-bar {
  display: flex; align-items: center; gap: 8px; flex-wrap: wrap;
  padding: 10px 18px; background: var(--panel); border-bottom: 1px solid var(--border);
}
.sm-in { padding: 5px 9px; font-size: 12.5px; }

.lv-pills { display: flex; align-items: center; gap: 4px; }
.lv-pill {
  padding: 4px 9px; border-radius: 6px; border: 1px solid var(--border);
  background: var(--elev); color: var(--muted); font-size: 11.5px; font-weight: 600;
  cursor: pointer; font-family: inherit;
}
.lv-pill.active { background: var(--cyan-dim); border-color: var(--border-accent); color: var(--cyan); }
.lv-pill.err.active { background: var(--red-dim); border-color: var(--red); color: var(--red); }
.lv-pill.warn.active { background: var(--yellow-dim); border-color: var(--yellow); color: var(--yellow); }

.dr-err {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  padding: 9px 18px; background: var(--red-dim); border-bottom: 1px solid var(--red);
  color: var(--red); font-size: 12.5px;
}
.link-btn {
  background: none; border: none; color: inherit; text-decoration: underline;
  cursor: pointer; font-size: 12px; font-family: inherit;
}

.dr-term {
  flex: 1; min-height: 0; overflow-y: auto; padding: 12px 14px;
  background: var(--term); font-family: var(--mono); font-size: 12.4px; line-height: 1.65;
  user-select: text;
}
.dr-empty { color: var(--faint); padding: 28px 12px; text-align: center; font-family: "Segoe UI", "Microsoft YaHei", sans-serif; font-size: 13px; }
.log-line { display: flex; gap: 10px; white-space: pre-wrap; word-break: break-all; padding: 0 2px; }
.log-line:hover { background: rgba(255, 255, 255, 0.04); }
.ln-no { width: 42px; flex: none; text-align: right; color: #48525e; user-select: none; }
.ln-txt { flex: 1; min-width: 0; color: #c9d1d9; }
.log-line.lv-error .ln-txt { color: var(--red); }
.log-line.lv-warn .ln-txt { color: var(--yellow); }
.log-line.lv-info .ln-txt { color: var(--cyan); }
.hl { background: rgba(210, 153, 34, 0.45); color: #fff; border-radius: 2px; padding: 0 1px; }

.dr-foot {
  display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap;
  padding: 10px 18px; background: var(--panel); border-top: 1px solid var(--border);
}
.foot-meta { font-size: 12px; color: var(--muted); }
.foot-actions { display: flex; align-items: center; gap: 8px; }
.chk-foot { display: inline-flex; align-items: center; gap: 5px; font-size: 12px; color: var(--muted); cursor: pointer; }
.chk-foot input { width: 14px; height: 14px; accent-color: var(--blue); }
</style>
