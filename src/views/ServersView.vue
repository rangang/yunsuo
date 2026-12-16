<script setup lang="ts">
import { ref } from "vue";
import { Activity, Pencil, Plus, Server as ServerIcon, Trash2 } from "lucide-vue-next";
import { useAppStore } from "@/stores/app";
import { useDialogs } from "@/stores/dialogs";
import { api } from "@/ipc";
import { credStore } from "@/platform";
import type { Server } from "@/ipc/types";
import ServerModal from "@/components/ServerModal.vue";

const store = useAppStore();
const dialogs = useDialogs();
const modal = ref<{ mode: "add" } | { mode: "edit"; server: Server } | null>(null);
const tests = store.serverTests;

async function test(s: Server) {
  tests[s.id] = { status: "testing" };
  try {
    const result = await api.testServer(s.id);
    tests[s.id] = { status: "done", result };
  } catch (e) {
    tests[s.id] = { status: "done", result: { ok: false, latency_ms: 0, os_info: null, message: String(e) } };
  }
}

async function remove(s: Server) {
  const ok = await dialogs.confirm(`确定删除服务器「${s.name}」？\n保存的凭据将一并删除，关联的部署配置也会失效。`, {
    title: "删除服务器",
    danger: true,
  });
  if (!ok) return;
  await api.deleteServer(s.id);
  delete tests[s.id];
  await store.refresh();
}

function testText(s: Server): string {
  const t = tests[s.id];
  if (!t) return "未检测连接";
  if (t.status === "testing") return "检测中…";
  const r = t.result!;
  return r.ok
    ? `✓ ${r.latency_ms}ms${r.os_info ? " · " + r.os_info : ""}`
    : `✕ ${r.message}`;
}
function testClass(s: Server): string {
  const t = tests[s.id];
  if (!t || t.status === "testing") return "none";
  return t.result!.ok ? "ok" : "fail";
}
</script>

<template>
  <div class="main">
    <div class="page-head">
      <div style="display: flex; align-items: center; gap: 10px">
        <span class="page-title">服务器</span>
        <span class="tag gray mono">{{ store.servers.length }}</span>
        <span class="tag cyan" :title="`凭据加密保存在 ${credStore}`">安全凭据</span>
      </div>
      <div class="head-right">
        <button class="btn primary sm" @click="modal = { mode: 'add' }">
          <Plus :size="15" :stroke-width="2.2" />
          添加服务器
        </button>
      </div>
    </div>

    <div v-if="store.servers.length" class="server-grid">
      <div v-for="s in store.servers" :key="s.id" class="s-card">
        <div class="s-head">
          <span class="dot" :class="tests[s.id]?.result?.ok ? 'green' : 'gray'"></span>
          <span class="s-name">{{ s.name }}</span>
          <span class="tag blue">{{ s.server_type === "bt" ? "宝塔" : "SSH" }}</span>
          <span class="tag" :class="tests[s.id]?.result ? (tests[s.id].result!.ok ? 'green' : 'red') : 'gray'">
            {{ tests[s.id]?.result ? (tests[s.id].result!.ok ? "已连接" : "连接失败") : "未测试" }}
          </span>
        </div>
        <div class="s-body">
          <template v-if="s.server_type === 'bt'">
            <div class="s-kv"><span class="k">面板地址</span><span class="v mono">{{ s.panel_url }}</span></div>
            <div class="s-kv">
              <span class="k">API 密钥</span>
              <span class="v mono" style="color: var(--faint)">{{ s.has_credential ? "••••••••" : "未设置" }}</span>
            </div>
          </template>
          <template v-else>
            <div class="s-kv"><span class="k">主机</span><span class="v mono">{{ s.host }}</span></div>
            <div class="s-kv"><span class="k">端口</span><span class="v mono">{{ s.port }}</span></div>
            <div class="s-kv"><span class="k">用户名</span><span class="v mono">{{ s.username }}</span></div>
            <div class="s-kv">
              <span class="k">认证方式</span>
              <span class="v">
                {{ s.auth_type === "key" ? "私钥" : "密码" }}
                <span v-if="s.auth_type === 'key'" class="mono" style="color: var(--faint)">{{ s.key_path }}</span>
                <span v-else class="mono" style="color: var(--faint)">{{ s.has_credential ? "••••••••" : "未设置" }}</span>
              </span>
            </div>
          </template>
        </div>
        <div class="s-test" :class="testClass(s)">{{ testText(s) }}</div>
        <div class="s-actions">
          <button class="btn ghost sm" :disabled="tests[s.id]?.status === 'testing'" @click="test(s)">
            {{ tests[s.id]?.status === "testing" ? "连接中…" : "测试连接" }}
          </button>
          <button class="btn ghost sm" @click="store.openServerMonitor(s.id)">
            <Activity :size="15" :stroke-width="2" />
            监控
          </button>
          <span class="spacer"></span>
          <button class="icon-btn" title="编辑" @click="modal = { mode: 'edit', server: s }">
            <Pencil :size="15" :stroke-width="1.9" />
          </button>
          <button class="icon-btn danger" title="删除" @click="remove(s)">
            <Trash2 :size="15" :stroke-width="1.9" />
          </button>
        </div>
      </div>
    </div>

    <div v-else-if="store.loaded" class="empty-state">
      <div class="e-icon">
        <ServerIcon :size="44" :stroke-width="1.5" />
      </div>
      <div class="e-title">暂无服务器</div>
      <div class="e-desc">支持 SSH（密码/私钥）与宝塔 API 接入</div>
      <button class="btn primary" @click="modal = { mode: 'add' }">
        <Plus :size="16" :stroke-width="2.2" />
        添加服务器
      </button>
    </div>

    <ServerModal
      v-if="modal"
      :server="modal.mode === 'edit' ? modal.server : null"
      @close="modal = null"
      @saved="store.refresh()"
    />
  </div>
</template>