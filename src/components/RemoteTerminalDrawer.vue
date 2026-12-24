<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { Eraser, FolderInput, Play, RotateCw, Terminal as TerminalIcon, X } from "lucide-vue-next";
import { api, onRemoteTermEvent } from "@/ipc";
import type { RemoteTermEvent } from "@/ipc/types";

const props = defineProps<{
  serverId: number;
  serverName: string;
  serverType: "ssh" | "bt";
  hostLabel: string;
  initialDir?: string | null;
}>();

const emit = defineEmits<{
  (e: "close"): void;
}>();

const isBt = computed(() => props.serverType === "bt");

interface QuickCommand {
  label: string;
  cmd: string;
}

const quickCommands = computed<QuickCommand[]>(() => {
  const list: QuickCommand[] = [];
  if (props.initialDir?.trim()) {
    const escaped = `'${props.initialDir.trim().replace(/'/g, "'\\''")}'`;
    list.push({ label: "进入目标目录", cmd: `cd ${escaped} && ls -la` });
  }
  list.push(
    { label: "磁盘空间", cmd: "df -hT" },
    { label: "当前目录占用", cmd: "du -sh * 2>/dev/null | sort -hr | head -n 15" },
    { label: "内存与 Swap", cmd: "free -h" },
    { label: "监听端口", cmd: "ss -tlnp 2>/dev/null || netstat -tlnp" },
    { label: "高内存进程", cmd: "ps aux --sort=-%mem | head -n 15" },
    { label: "最近系统报错", cmd: "journalctl -p err -n 40 --no-pager" }
  );
  return list;
});

/* ==================== SSH 交互式 PTY 模式 ==================== */
const termHostEl = ref<HTMLElement | null>(null);
const connStatus = ref<"connecting" | "connected" | "ended" | "error">("connecting");
const statusMsg = ref<string>("");
const activeSessionId = ref<string | null>(null);

let term: Terminal | null = null;
let fitAddon: FitAddon | null = null;
let resizeObserver: ResizeObserver | null = null;
let unlistenTerm: (() => void) | null = null;
let startPending = false;
let connectSeq = 0;
let disposed = false;
const pendingEvents = new Map<string, RemoteTermEvent[]>();

function applyTermEvent(ev: RemoteTermEvent) {
  if (ev.type === "output") {
    term?.write(ev.data);
  } else if (ev.type === "state") {
    if (ev.status === "connected") {
      connStatus.value = "connected";
      statusMsg.value = "";
    } else if (ev.status === "ended") {
      connStatus.value = "ended";
      statusMsg.value = ev.message || "远程会话已结束";
      term?.writeln(`\r\n\x1b[33m[云梭] ${statusMsg.value}\x1b[0m`);
    } else if (ev.status === "error") {
      connStatus.value = "error";
      statusMsg.value = ev.message || "终端连接异常断开";
      term?.writeln(`\r\n\x1b[31m[云梭] ${statusMsg.value}\x1b[0m`);
    }
  }
}

async function disconnectSshSession() {
  const sid = activeSessionId.value;
  activeSessionId.value = null;
  if (sid) {
    try {
      await api.stopRemoteTerm(sid);
    } catch {
      /* 忽略断开清理异常 */
    }
  }
}

async function connectSshSession() {
  if (isBt.value || !term || !fitAddon) return;
  const seq = ++connectSeq;
  await disconnectSshSession();
  if (disposed || seq !== connectSeq) return;

  connStatus.value = "connecting";
  statusMsg.value = "";
  pendingEvents.clear();
  startPending = true;

  fitAddon.fit();
  const cols = Math.max(40, term.cols || 100);
  const rows = Math.max(12, term.rows || 28);

  term.writeln(`\x1b[36m[云梭] 正在建立 SSH 加密终端 (${props.hostLabel})…\x1b[0m`);

  try {
    const sid = await api.startRemoteTerm(
      props.serverId,
      cols,
      rows,
      props.initialDir?.trim() || null
    );
    if (disposed || seq !== connectSeq) {
      await api.stopRemoteTerm(sid);
      return;
    }
    activeSessionId.value = sid;
    startPending = false;
    connStatus.value = "connected";

    const buffered = pendingEvents.get(sid);
    pendingEvents.delete(sid);
    if (buffered) {
      for (const ev of buffered) {
        applyTermEvent(ev);
      }
    }
    nextTick(() => {
      fitAddon?.fit();
      term?.focus();
    });
  } catch (e) {
    if (disposed || seq !== connectSeq) return;
    startPending = false;
    connStatus.value = "error";
    statusMsg.value = String(e);
    term.writeln(`\x1b[31m[云梭] 连接失败：${statusMsg.value}\x1b[0m`);
  }
}

function initXterm() {
  if (!termHostEl.value || term) return;
  term = new Terminal({
    cursorBlink: true,
    fontSize: 13,
    lineHeight: 1.28,
    scrollback: 5000,
    fontFamily: "'SF Mono', Menlo, Monaco, 'JetBrains Mono', Consolas, 'Courier New', monospace",
    theme: {
      background: "#0b0e14",
      foreground: "#e2e8f0",
      cursor: "#38bdf8",
      selectionBackground: "rgba(56, 189, 248, 0.28)",
      black: "#1e293b",
      red: "#f43f5e",
      green: "#10b981",
      yellow: "#f59e0b",
      blue: "#38bdf8",
      magenta: "#a78bfa",
      cyan: "#22d3ee",
      white: "#f1f5f9",
    },
  });
  fitAddon = new FitAddon();
  term.loadAddon(fitAddon);
  term.open(termHostEl.value);
  fitAddon.fit();

  // NOTE: 适配 macOS 终端常用快捷键（Cmd+C 有选区复制 / Cmd+V 粘贴 / Cmd+K 清屏）
  term.attachCustomKeyEventHandler((ev) => {
    if (ev.type !== "keydown") return true;
    if (ev.metaKey && !ev.ctrlKey && !ev.altKey) {
      const k = ev.key.toLowerCase();
      if (k === "c" && term?.hasSelection()) {
        void navigator.clipboard?.writeText(term.getSelection()).catch(() => {});
        return false;
      }
      if (k === "v") {
        void navigator.clipboard
          ?.readText()
          .then((text) => {
            if (text && activeSessionId.value && connStatus.value === "connected") {
              void api.writeRemoteTerm(activeSessionId.value, text).catch(() => {});
            }
          })
          .catch(() => {});
        return false;
      }
      if (k === "k") {
        term?.clear();
        return false;
      }
    }
    return true;
  });

  term.onData((data) => {
    if (activeSessionId.value && connStatus.value === "connected") {
      void api.writeRemoteTerm(activeSessionId.value, data).catch((err) => {
        connStatus.value = "error";
        statusMsg.value = String(err);
      });
    }
  });

  resizeObserver = new ResizeObserver(() => {
    if (!fitAddon || !term) return;
    fitAddon.fit();
    if (activeSessionId.value && connStatus.value === "connected") {
      void api.resizeRemoteTerm(activeSessionId.value, term.cols, term.rows).catch(() => {});
    }
  });
  resizeObserver.observe(termHostEl.value);
}

/* ==================== 宝塔远程命令控制台模式 ==================== */
interface BtHistoryEntry {
  id: number;
  cwd: string;
  cmd: string;
  output: string;
  exitCode: number | null;
  running: boolean;
}

const btCwd = ref(props.initialDir?.trim() || "/www/wwwroot");
const btInput = ref("");
const btRunning = ref(false);
const btEntries = ref<BtHistoryEntry[]>([]);
const btCmdHistory = ref<string[]>([]);
let btHistoryCursor = -1;
let btSeq = 0;
const btScrollEl = ref<HTMLElement | null>(null);

function scrollBtBottom() {
  nextTick(() => {
    if (btScrollEl.value) {
      btScrollEl.value.scrollTop = btScrollEl.value.scrollHeight;
    }
  });
}

async function runBtCommand(rawCmd?: string) {
  const cmd = (rawCmd ?? btInput.value).trim();
  if (!cmd || btRunning.value) return;
  if (rawCmd === undefined) btInput.value = "";
  btCmdHistory.value.push(cmd);
  btHistoryCursor = btCmdHistory.value.length;

  const entry: BtHistoryEntry = {
    id: ++btSeq,
    cwd: btCwd.value,
    cmd,
    output: "",
    exitCode: null,
    running: true,
  };
  btEntries.value.push(entry);
  btRunning.value = true;
  scrollBtBottom();

  try {
    const res = await api.execBtTermCommand(props.serverId, btCwd.value, cmd);
    if (disposed) return;
    entry.output = res.output;
    entry.exitCode = res.exit_code;
    btCwd.value = res.cwd || btCwd.value;
  } catch (e) {
    if (disposed) return;
    entry.output = String(e);
    entry.exitCode = -1;
  } finally {
    entry.running = false;
    btRunning.value = false;
    scrollBtBottom();
  }
}

function onBtInputKeydown(e: KeyboardEvent) {
  if (e.key === "Enter") {
    e.preventDefault();
    void runBtCommand();
  } else if (e.key === "ArrowUp") {
    if (btCmdHistory.value.length === 0) return;
    e.preventDefault();
    btHistoryCursor = Math.max(0, btHistoryCursor - 1);
    btInput.value = btCmdHistory.value[btHistoryCursor] ?? "";
  } else if (e.key === "ArrowDown") {
    if (btCmdHistory.value.length === 0) return;
    e.preventDefault();
    btHistoryCursor = Math.min(btCmdHistory.value.length, btHistoryCursor + 1);
    btInput.value = btCmdHistory.value[btHistoryCursor] ?? "";
  }
}

/* ==================== 公共快捷动作 ==================== */
function sendQuickCommand(cmd: string) {
  if (isBt.value) {
    void runBtCommand(cmd);
    return;
  }
  if (activeSessionId.value && connStatus.value === "connected") {
    void api.writeRemoteTerm(activeSessionId.value, `${cmd}\n`);
    term?.focus();
  }
}

function clearTerminal() {
  if (isBt.value) {
    btEntries.value = [];
  } else {
    term?.clear();
    term?.focus();
  }
}

async function closeDrawer() {
  connectSeq += 1;
  await disconnectSshSession();
  emit("close");
}

watch(
  () => [props.serverId, props.initialDir],
  async ([nextId, nextDir], [prevId]) => {
    if (isBt.value) {
      if (nextDir) btCwd.value = String(nextDir);
      return;
    }
    if (nextId !== prevId) {
      term?.reset();
      await connectSshSession();
    } else if (nextDir && activeSessionId.value && connStatus.value === "connected") {
      const escaped = `'${String(nextDir).trim().replace(/'/g, "'\\''")}'`;
      void api.writeRemoteTerm(activeSessionId.value, `cd ${escaped}\n`);
      term?.focus();
    }
  }
);

onMounted(async () => {
  if (!isBt.value) {
    const unlisten = await onRemoteTermEvent((ev) => {
      if (disposed) return;
      if (activeSessionId.value && ev.session_id === activeSessionId.value) {
        applyTermEvent(ev);
        return;
      }
      if (startPending && !activeSessionId.value) {
        const list = pendingEvents.get(ev.session_id) ?? [];
        if (list.length < 128) {
          list.push(ev);
          pendingEvents.set(ev.session_id, list);
        }
      }
    });
    if (disposed) {
      unlisten();
      return;
    }
    unlistenTerm = unlisten;
    initXterm();
    await connectSshSession();
  }
});

onUnmounted(() => {
  disposed = true;
  connectSeq += 1;
  resizeObserver?.disconnect();
  resizeObserver = null;
  if (unlistenTerm) {
    unlistenTerm();
    unlistenTerm = null;
  }
  void disconnectSshSession();
  term?.dispose();
  term = null;
  fitAddon = null;
});
</script>

<template>
  <div class="term-drawer-mask" @click.self="closeDrawer">
    <div class="term-drawer" role="dialog" :aria-label="`${serverName} 远程终端`">
      <!-- 顶部栏 -->
      <div class="td-head">
        <div class="td-title-wrap">
          <div class="td-title-row">
            <span
              class="td-dot"
              :class="
                isBt
                  ? btRunning
                    ? 'connecting'
                    : 'live'
                  : connStatus === 'connected'
                    ? 'live'
                    : connStatus === 'connecting'
                      ? 'connecting'
                      : 'err'
              "
            ></span>
            <TerminalIcon :size="16" :stroke-width="2.1" style="color: var(--cyan)" />
            <span class="td-title">{{ serverName }}</span>
            <span class="tag cyan mono">{{ isBt ? "宝塔命令控制台" : "SSH PTY 终端" }}</span>
            <span class="td-host mono">{{ hostLabel }}</span>
          </div>
          <div v-if="initialDir" class="td-sub mono">
            <FolderInput :size="12" :stroke-width="2" />
            <span>初始目录：{{ initialDir }}</span>
          </div>
        </div>

        <div class="td-head-ops">
          <button
            v-if="!isBt"
            type="button"
            class="btn ghost sm"
            :disabled="connStatus === 'connecting'"
            @click="connectSshSession"
          >
            <RotateCw :size="14" :stroke-width="2" />
            {{ connStatus === "connected" ? "重连" : "重新连接" }}
          </button>
          <button type="button" class="btn ghost sm" @click="clearTerminal">
            <Eraser :size="14" :stroke-width="2" />
            清屏
          </button>
          <button type="button" class="btn ghost sm" @click="closeDrawer">
            <X :size="15" :stroke-width="2.1" />
            关闭
          </button>
        </div>
      </div>

      <!-- 一键排障快捷指令条 -->
      <div class="td-quick-bar">
        <span class="td-quick-label">快捷排障</span>
        <button
          v-for="q in quickCommands"
          :key="q.label"
          type="button"
          class="td-quick-pill mono"
          :disabled="isBt ? btRunning : connStatus !== 'connected'"
          :title="q.cmd"
          @click="sendQuickCommand(q.cmd)"
        >
          {{ q.label }}
        </button>
      </div>

      <!-- 错误横幅 -->
      <div v-if="!isBt && statusMsg && connStatus !== 'connected'" class="td-err">
        <span>{{ statusMsg }}</span>
        <button type="button" class="btn ghost sm" @click="connectSshSession">立即重连</button>
      </div>

      <!-- SSH 真 PTY 交互画布 -->
      <div v-if="!isBt" class="td-xterm-wrap">
        <div ref="termHostEl" class="td-xterm-host"></div>
      </div>

      <!-- 宝塔 API 模式控制台 -->
      <div v-else class="td-bt-wrap">
        <div ref="btScrollEl" class="td-bt-output mono">
          <div v-if="btEntries.length === 0" class="td-bt-hint">
            宝塔 API 服务器未配置 SSH 凭据，当前通过宝塔受控通道执行单次排障命令（支持 cd 切换目录与 ↑/↓ 历史命令）。
          </div>
          <div v-for="item in btEntries" :key="item.id" class="td-bt-block">
            <div class="td-bt-cmd-line">
              <span class="td-bt-cwd">[{{ item.cwd }}]#</span>
              <span class="td-bt-cmd">{{ item.cmd }}</span>
              <span v-if="item.running" class="tag blue">执行中…</span>
              <span
                v-else-if="item.exitCode !== null && item.exitCode !== 0"
                class="tag red"
              >
                退出码 {{ item.exitCode }}
              </span>
            </div>
            <pre v-if="item.output" class="td-bt-pre">{{ item.output }}</pre>
          </div>
        </div>
        <div class="td-bt-input-bar mono">
          <span class="td-bt-prompt">{{ btCwd }} #</span>
          <input
            v-model="btInput"
            class="td-bt-input mono"
            :disabled="btRunning"
            placeholder="输入 Linux 排障命令回车执行（如 ls -la、df -h、tail -n 100 xxx.log）…"
            @keydown="onBtInputKeydown"
          />
          <button
            type="button"
            class="btn primary sm"
            :disabled="btRunning || !btInput.trim()"
            @click="runBtCommand()"
          >
            <Play :size="13" :stroke-width="2.2" />
            执行
          </button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.term-drawer-mask {
  position: fixed;
  top: 36px;
  left: 0;
  right: 0;
  bottom: 0;
  z-index: 65;
  background: rgba(4, 6, 10, 0.56);
  backdrop-filter: blur(2px);
  display: flex;
  justify-content: flex-end;
}

.term-drawer {
  width: min(1040px, 88vw);
  height: 100%;
  background: var(--bg);
  border-left: 1px solid var(--border-light);
  display: flex;
  flex-direction: column;
  box-shadow: -14px 0 40px rgba(0, 0, 0, 0.45);
}

.td-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 16px;
  background: var(--panel);
  border-bottom: 1px solid var(--border);
  flex: none;
}

.td-title-wrap {
  min-width: 0;
  flex: 1;
}

.td-title-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.td-title {
  font-size: 14.5px;
  font-weight: 700;
  color: var(--text);
}

.td-host {
  font-size: 11.5px;
  color: var(--faint);
}

.td-sub {
  margin-top: 4px;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 11px;
  color: var(--cyan);
}

.td-head-ops {
  display: flex;
  align-items: center;
  gap: 7px;
  flex: none;
}

.td-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--faint);
  flex: none;
}
.td-dot.live {
  background: var(--green);
  box-shadow: 0 0 0 3px var(--green-dim);
}
.td-dot.connecting {
  background: var(--yellow);
}
.td-dot.err {
  background: var(--red);
}

.td-quick-bar {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  padding: 8px 16px;
  background: var(--panel);
  border-bottom: 1px solid var(--border);
  flex: none;
}

.td-quick-label {
  font-size: 11px;
  font-weight: 600;
  color: var(--muted);
  margin-right: 2px;
}

.td-quick-pill {
  padding: 3px 9px;
  border-radius: 6px;
  border: 1px solid var(--border-light);
  background: var(--elev);
  color: var(--text);
  font-size: 11px;
  cursor: pointer;
  transition: background 0.14s, border-color 0.14s, color 0.14s;
}
.td-quick-pill:hover:not(:disabled) {
  background: var(--cyan-dim);
  border-color: var(--border-accent);
  color: var(--cyan);
}
.td-quick-pill:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.td-err {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 16px;
  background: var(--red-dim);
  border-bottom: 1px solid rgba(244, 63, 94, 0.35);
  color: var(--red);
  font-size: 12px;
  flex: none;
}

.td-xterm-wrap {
  flex: 1;
  min-height: 0;
  padding: 10px 12px;
  background: #0b0e14;
  overflow: hidden;
}

.td-xterm-host {
  width: 100%;
  height: 100%;
}

/* 宝塔命令控制台 */
.td-bt-wrap {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: #0b0e14;
}

.td-bt-output {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 14px 16px;
  color: #e2e8f0;
  font-size: 12.2px;
  user-select: text;
}

.td-bt-hint {
  color: #94a3b8;
  font-size: 12px;
  padding: 8px 10px;
  border-radius: 6px;
  background: rgba(56, 189, 248, 0.08);
  border: 1px solid rgba(56, 189, 248, 0.2);
  margin-bottom: 12px;
}

.td-bt-block {
  margin-bottom: 12px;
}

.td-bt-cmd-line {
  display: flex;
  align-items: center;
  gap: 8px;
  color: #38bdf8;
  font-weight: 600;
}

.td-bt-cwd {
  color: #10b981;
}

.td-bt-pre {
  margin: 5px 0 0;
  white-space: pre-wrap;
  word-break: break-all;
  color: #cbd5e1;
  line-height: 1.45;
}

.td-bt-input-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 14px;
  background: #111622;
  border-top: 1px solid rgba(255, 255, 255, 0.1);
  flex: none;
}

.td-bt-prompt {
  color: #10b981;
  font-size: 12px;
  font-weight: 600;
  flex: none;
}

.td-bt-input {
  flex: 1;
  background: transparent;
  border: none;
  outline: none;
  color: #f1f5f9;
  font-size: 12.5px;
}
</style>
