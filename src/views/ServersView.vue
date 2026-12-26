<script setup lang="ts">
import { computed, defineAsyncComponent, onMounted, ref, watch } from "vue";
import {
  Check,
  CheckCircle2,
  Copy,
  KeyRound,
  Loader2,
  Pencil,
  Pin,
  PinOff,
  PlugZap,
  Plus,
  Server as ServerIcon,
  Terminal,
  Trash2,
  XCircle,
} from "lucide-vue-next";
import { api } from "@/ipc";
import type { Server } from "@/ipc/types";
import { useAppStore } from "@/stores/app";
import { useDialogs } from "@/stores/dialogs";

const ServerModal = defineAsyncComponent(() => import("@/components/ServerModal.vue"));
const RemoteTerminalDrawer = defineAsyncComponent(
  () => import("@/components/RemoteTerminalDrawer.vue")
);

const store = useAppStore();
const dialogs = useDialogs();

const modalState = ref<{ mode: "add" } | { mode: "edit"; server: Server } | null>(null);
const terminalState = ref<{
  server: Server;
  initialDir: string | null;
} | null>(null);
const copiedId = ref<number | null>(null);
const testingAll = ref(false);

const servers = computed(() => store.servers);

function serverAddress(s: Server): string {
  if (s.server_type === "bt") {
    const raw = (s.panel_url || "").trim();
    if (!raw) return "未配置面板地址";
    try {
      const u = new URL(raw);
      return u.host || raw;
    } catch {
      return raw.replace(/^https?:\/\//i, "");
    }
  }
  return `${s.host}:${s.port}`;
}

function authLabel(s: Server): string {
  if (s.server_type === "bt") return "API 密钥";
  return s.auth_type === "key" ? "SSH 密钥" : "密码认证";
}

function testState(id: number) {
  return store.serverTests[id] ?? null;
}

async function copyAddress(s: Server) {
  const text = s.server_type === "bt" ? s.panel_url || serverAddress(s) : `${s.host}:${s.port}`;
  try {
    await navigator.clipboard.writeText(text);
    copiedId.value = s.id;
    window.setTimeout(() => {
      if (copiedId.value === s.id) copiedId.value = null;
    }, 1500);
  } catch {
    // 忽略剪贴板权限异常
  }
}

async function testOne(s: Server) {
  if (store.serverTests[s.id]?.status === "testing") return;
  store.serverTests[s.id] = { status: "testing" };
  try {
    const result = await api.testServer(s.id);
    store.serverTests[s.id] = { status: "done", result };
  } catch (e) {
    store.serverTests[s.id] = {
      status: "done",
      result: { ok: false, latency_ms: 0, os_info: null, message: String(e) },
    };
  }
}

async function testAll() {
  if (testingAll.value || servers.value.length === 0) return;
  testingAll.value = true;
  try {
    await Promise.allSettled(servers.value.map((s) => testOne(s)));
  } finally {
    testingAll.value = false;
  }
}

function openTerminal(s: Server, initialDir: string | null = null) {
  terminalState.value = { server: s, initialDir };
}

async function togglePin(s: Server) {
  try {
    await store.toggleServerPin(s.id);
  } catch (e) {
    await dialogs.alert(String(e), "操作失败");
  }
}

async function removeServer(s: Server) {
  const ok = await dialogs.confirm(
    `确定删除服务器「${s.name}」吗？\n删除后将移除其凭据与关联的部署配置，且无法撤销。`,
    { title: "删除服务器", danger: true }
  );
  if (!ok) return;
  try {
    await api.deleteServer(s.id);
    delete store.serverTests[s.id];
    if (terminalState.value?.server.id === s.id) {
      terminalState.value = null;
    }
    await store.refresh();
  } catch (e) {
    await dialogs.alert(String(e), "删除失败");
  }
}

async function onModalSaved() {
  const editedId = modalState.value?.mode === "edit" ? modalState.value.server.id : null;
  modalState.value = null;
  if (editedId !== null) {
    delete store.serverTests[editedId];
  }
  await store.refresh();
}

function consumePendingTerminal() {
  const req = store.pendingTerminalRequest;
  if (!req) return;
  const target = store.servers.find((s) => s.id === req.serverId);
  if (!target) return;
  const consumed = store.consumeServerTerminal(target.id);
  if (consumed) {
    openTerminal(target, consumed.initialDir);
  }
}

onMounted(consumePendingTerminal);
watch(
  () => store.pendingTerminalRequest?.nonce,
  () => consumePendingTerminal()
);
</script>

<template>
  <div class="main">
    <div class="page-head">
      <div class="head-left">
        <span class="page-title">服务器</span>
        <span v-if="servers.length > 0" class="tag gray mono">{{ servers.length }}</span>
      </div>
      <div class="head-right">
        <button
          v-if="servers.length > 0"
          type="button"
          class="btn ghost sm"
          :disabled="testingAll"
          @click="testAll"
        >
          <Loader2 v-if="testingAll" :size="14" :stroke-width="2" class="animate-spin" />
          <PlugZap v-else :size="14" :stroke-width="2" />
          {{ testingAll ? "测试中…" : "测试全部连接" }}
        </button>
        <button
          type="button"
          class="btn primary sm"
          @click="modalState = { mode: 'add' }"
        >
          <Plus :size="15" :stroke-width="2.2" />
          新增服务器
        </button>
      </div>
    </div>

    <div v-if="servers.length > 0" class="server-grid">
      <article
        v-for="s in servers"
        :key="s.id"
        class="server-card"
        :class="{ pinned: s.pinned }"
      >
        <div class="card-top">
          <div class="card-identity">
            <div class="srv-avatar" :class="s.server_type === 'bt' ? 'bt' : 'ssh'">
              <ServerIcon :size="17" :stroke-width="1.9" />
            </div>
            <div class="srv-title-wrap">
              <div class="srv-name-row">
                <h3 class="srv-name" :title="s.name">{{ s.name }}</h3>
                <span class="tag" :class="s.server_type === 'bt' ? 'yellow' : 'blue'">
                  {{ s.server_type === "bt" ? "宝塔" : "SSH" }}
                </span>
                <span v-if="s.pinned" class="pin-badge" title="已置顶">
                  <Pin :size="11" :stroke-width="2.1" />
                  置顶
                </span>
              </div>
              <div class="srv-addr-row">
                <span class="srv-addr mono" :title="serverAddress(s)">{{ serverAddress(s) }}</span>
                <button
                  type="button"
                  class="icon-mini"
                  :title="copiedId === s.id ? '已复制' : '复制地址'"
                  @click="copyAddress(s)"
                >
                  <Check v-if="copiedId === s.id" :size="12" :stroke-width="2.4" class="ok-color" />
                  <Copy v-else :size="12" :stroke-width="1.9" />
                </button>
              </div>
            </div>
          </div>

          <div class="card-corner">
            <button
              type="button"
              class="icon-btn"
              :class="{ active: s.pinned }"
              :title="s.pinned ? '取消置顶' : '置顶服务器'"
              @click="togglePin(s)"
            >
              <PinOff v-if="s.pinned" :size="14" :stroke-width="1.9" />
              <Pin v-else :size="14" :stroke-width="1.9" />
            </button>
            <button
              type="button"
              class="icon-btn"
              title="编辑配置"
              @click="modalState = { mode: 'edit', server: s }"
            >
              <Pencil :size="14" :stroke-width="1.9" />
            </button>
            <button
              type="button"
              class="icon-btn danger"
              title="删除服务器"
              @click="removeServer(s)"
            >
              <Trash2 :size="14" :stroke-width="1.9" />
            </button>
          </div>
        </div>

        <div class="card-meta">
          <span v-if="s.server_type === 'ssh'" class="meta-chip">
            用户 <b class="mono">{{ s.username }}</b>
          </span>
          <span class="meta-chip">
            <KeyRound :size="12" :stroke-width="2" />
            {{ authLabel(s) }}
            <span v-if="!s.has_credential" class="warn-text">（未保存凭据）</span>
          </span>
          <span v-if="s.server_type === 'bt' && s.tls_insecure" class="meta-chip">
            忽略 HTTPS 证书
          </span>
        </div>

        <div
          class="test-bar"
          :class="
            !testState(s.id)
              ? 'idle'
              : testState(s.id)?.status === 'testing'
                ? 'testing'
                : testState(s.id)?.result?.ok
                  ? 'ok'
                  : 'fail'
          "
        >
          <template v-if="!testState(s.id)">
            <PlugZap :size="13" :stroke-width="2" />
            <span class="test-msg">尚未测试连通性</span>
          </template>
          <template v-else-if="testState(s.id)?.status === 'testing'">
            <Loader2 :size="13" :stroke-width="2" class="animate-spin" />
            <span>正在测试连通性…</span>
          </template>
          <template v-else-if="testState(s.id)?.result?.ok">
            <CheckCircle2 :size="13" :stroke-width="2.1" />
            <span class="test-msg">
              连接正常
              <span class="mono">· {{ testState(s.id)?.result?.latency_ms }}ms</span>
              <span v-if="testState(s.id)?.result?.os_info" class="test-os">
                · {{ testState(s.id)?.result?.os_info }}
              </span>
            </span>
          </template>
          <template v-else>
            <XCircle :size="13" :stroke-width="2.1" />
            <span class="test-msg" :title="testState(s.id)?.result?.message">
              {{ testState(s.id)?.result?.message || "连接失败" }}
            </span>
          </template>
        </div>

        <div class="card-actions">
          <button
            type="button"
            class="btn primary sm"
            @click="openTerminal(s)"
          >
            <Terminal :size="14" :stroke-width="2" />
            {{ s.server_type === "bt" ? "宝塔终端" : "SSH 终端" }}
          </button>
          <button
            type="button"
            class="btn ghost sm"
            :disabled="testState(s.id)?.status === 'testing'"
            @click="testOne(s)"
          >
            <Loader2
              v-if="testState(s.id)?.status === 'testing'"
              :size="13"
              :stroke-width="2"
              class="animate-spin"
            />
            <PlugZap v-else :size="13" :stroke-width="2" />
            测试连接
          </button>
          <button
            type="button"
            class="btn ghost sm"
            @click="modalState = { mode: 'edit', server: s }"
          >
            <Pencil :size="13" :stroke-width="2" />
            配置
          </button>
        </div>
      </article>
    </div>

    <div v-else class="empty-state">
      <div class="e-icon">
        <ServerIcon :size="44" :stroke-width="1.5" />
      </div>
      <div class="e-title">还没有配置服务器</div>
      <div class="e-desc">添加 SSH 或宝塔服务器后，即可在一键部署中选择目标并随时打开终端</div>
      <button
        type="button"
        class="btn primary"
        style="margin-top: 14px"
        @click="modalState = { mode: 'add' }"
      >
        <Plus :size="15" :stroke-width="2.2" />
        添加第一台服务器
      </button>
    </div>

    <ServerModal
      v-if="modalState"
      :server="modalState.mode === 'edit' ? modalState.server : null"
      @close="modalState = null"
      @saved="onModalSaved"
    />

    <RemoteTerminalDrawer
      v-if="terminalState"
      :server-id="terminalState.server.id"
      :server-name="terminalState.server.name"
      :server-type="terminalState.server.server_type"
      :host-label="serverAddress(terminalState.server)"
      :initial-dir="terminalState.initialDir"
      @close="terminalState = null"
    />
  </div>
</template>

<style scoped>
.head-left {
  display: flex;
  align-items: center;
  gap: 10px;
}

.server-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(360px, 1fr));
  gap: 14px;
  align-items: stretch;
}

.server-card {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 12px;
  padding: 16px 18px;
  height: 100%;
  display: flex;
  flex-direction: column;
  gap: 12px;
  transition: border-color 0.16s var(--ease), background 0.16s var(--ease);
}
.server-card:hover {
  border-color: var(--border-light);
}
.server-card.pinned {
  border-color: var(--border-accent);
}

.card-top {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 10px;
}

.card-identity {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  min-width: 0;
  flex: 1;
}

.srv-avatar {
  width: 36px;
  height: 36px;
  border-radius: 9px;
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
}
.srv-avatar.ssh {
  background: var(--cyan-dim);
  color: var(--cyan);
}
.srv-avatar.bt {
  background: var(--yellow-dim);
  color: var(--yellow);
}

.srv-title-wrap {
  min-width: 0;
  flex: 1;
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.srv-name-row {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.srv-name {
  font-size: 14.5px;
  font-weight: 600;
  color: var(--text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 190px;
}

.pin-badge {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 1px 6px;
  border-radius: 5px;
  font-size: 11px;
  color: var(--cyan);
  background: var(--cyan-dim);
}

.srv-addr-row {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
}

.srv-addr {
  font-size: 12px;
  color: var(--muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.icon-mini {
  width: 20px;
  height: 20px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--faint);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  flex: none;
  transition: background 0.14s, color 0.14s;
}
.icon-mini:hover {
  background: var(--hover);
  color: var(--text);
}
.ok-color {
  color: var(--green);
}

.card-corner {
  display: flex;
  align-items: center;
  gap: 2px;
  flex: none;
}

.icon-btn {
  width: 28px;
  height: 28px;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.14s, color 0.14s;
}
.icon-btn:hover {
  background: var(--hover);
  color: var(--text);
}
.icon-btn.active {
  color: var(--cyan);
}
.icon-btn.danger:hover {
  background: var(--red-dim);
  color: var(--red);
}

.card-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  font-size: 12px;
  color: var(--muted);
}

.meta-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 9px;
  border-radius: 6px;
  background: var(--elev);
  border: 1px solid var(--border);
}
.meta-chip b {
  font-weight: 500;
  color: var(--text);
}
.warn-text {
  color: var(--yellow);
}

.test-bar {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 7px 10px;
  border-radius: 8px;
  font-size: 12px;
  line-height: 1.4;
  min-height: 32px;
}
.test-bar.idle {
  background: var(--elev);
  color: var(--faint);
}
.test-bar.testing {
  background: var(--cyan-dim);
  color: var(--cyan);
}
.test-bar.ok {
  background: var(--green-dim);
  color: var(--green);
}
.test-bar.fail {
  background: var(--red-dim);
  color: var(--red);
}
.test-msg {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.test-os {
  opacity: 0.85;
}

.card-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: auto;
  padding-top: 8px;
  border-top: 1px solid var(--border);
}
</style>
