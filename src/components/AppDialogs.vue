<script setup lang="ts">
import { nextTick, ref, watch } from "vue";
import { AlertTriangle, XCircle } from "lucide-vue-next";
import { useDialogs } from "@/stores/dialogs";
import UiDialog from "@/components/ui/UiDialog.vue";

const dialogs = useDialogs();
const inputRef = ref<HTMLInputElement | null>(null);

watch(
  () => dialogs.state.visible,
  async (v) => {
    if (v && dialogs.state.kind === "prompt") {
      await nextTick();
      inputRef.value?.focus();
      inputRef.value?.select();
    }
  }
);
</script>

<template>
  <UiDialog
    v-if="dialogs.state.visible"
    :open="dialogs.state.visible"
    width="440px"
    @close="dialogs.cancel()"
  >
    <template #header>
      <div style="display: flex; align-items: center; gap: 10px">
        <span
          v-if="dialogs.state.kind === 'confirm'"
          class="dlg-icon"
          :class="dialogs.state.danger ? 'danger' : 'warn'"
        >
          <XCircle v-if="dialogs.state.danger" :size="16" />
          <AlertTriangle v-else :size="16" />
        </span>
        <span class="ui-dialog-title">{{ dialogs.state.title }}</span>
      </div>
    </template>

    <div style="color: var(--muted); font-size: 13px; line-height: 1.7; white-space: pre-line">
      {{ dialogs.state.message }}
    </div>
    <input
      v-if="dialogs.state.kind === 'prompt'"
      ref="inputRef"
      v-model="dialogs.state.input"
      class="input"
      style="margin-top: 14px"
      @keyup.enter="dialogs.accept()"
    />

    <template #footer>
      <button v-if="dialogs.state.kind !== 'alert'" class="btn ghost sm" @click="dialogs.cancel()">取消</button>
      <button class="btn sm" :class="dialogs.state.danger ? 'danger-ghost' : 'primary'" @click="dialogs.accept()">
        {{ dialogs.state.kind === "alert" ? "知道了" : "确定" }}
      </button>
    </template>
  </UiDialog>
</template>

<style scoped>
.dlg-icon {
  width: 28px;
  height: 28px;
  border-radius: 50%;
  flex: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}
.dlg-icon.danger {
  background: var(--red-dim);
  color: var(--red);
}
.dlg-icon.warn {
  background: var(--yellow-dim);
  color: var(--yellow);
}
</style>
