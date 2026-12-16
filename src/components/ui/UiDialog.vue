<script setup lang="ts">
import {
  DialogClose,
  DialogContent,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
} from "reka-ui";
import { X } from "lucide-vue-next";

withDefaults(
  defineProps<{
    open?: boolean;
    title?: string;
    width?: string;
    closable?: boolean;
  }>(),
  {
    open: true,
    title: "",
    width: "560px",
    closable: true,
  }
);

const emit = defineEmits<{
  (e: "close"): void;
}>();

function onOpenChange(val: boolean) {
  if (!val) emit("close");
}
</script>

<template>
  <DialogRoot :open="open" @update:open="onOpenChange">
    <DialogPortal>
      <DialogOverlay class="ui-dialog-overlay" />
      <DialogContent
        class="ui-dialog-content"
        :style="{ width: width, maxWidth: 'calc(100vw - 32px)' }"
        :aria-describedby="undefined"
        @pointer-down-outside.prevent
        @interact-outside.prevent
        @escape-key-down="(e) => { if (!closable) e.preventDefault(); }"
      >
        <div v-if="title || $slots.header" class="ui-dialog-head">
          <DialogTitle v-if="title" class="ui-dialog-title">{{ title }}</DialogTitle>
          <slot v-else name="header" />
          <DialogClose v-if="closable" class="ui-dialog-close" aria-label="关闭">
            <X :size="17" :stroke-width="2" />
          </DialogClose>
        </div>

        <div class="ui-dialog-body">
          <slot />
        </div>

        <div v-if="$slots.footer" class="ui-dialog-foot">
          <slot name="footer" />
        </div>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>

<style>
.ui-dialog-overlay {
  position: fixed;
  top: 36px;
  left: 0;
  right: 0;
  bottom: 0;
  z-index: 120;
  background: rgba(4, 6, 10, 0.72);
  backdrop-filter: blur(4px);
  animation: uiFadeIn 0.16s ease;
}

.ui-dialog-content {
  position: fixed;
  top: calc(50% + 18px);
  left: 50%;
  transform: translate(-50%, -50%);
  z-index: 121;
  max-height: calc(100vh - 76px);
  display: flex;
  flex-direction: column;
  background: var(--panel);
  border: 1px solid var(--border-light);
  border-radius: 12px;
  box-shadow: 0 24px 72px rgba(0, 0, 0, 0.56);
  outline: none;
  animation: uiDialogIn 0.18s cubic-bezier(0.22, 1, 0.36, 1);
}

.ui-dialog-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 16px 20px 14px;
  border-bottom: 1px solid var(--border);
  flex: none;
}

.ui-dialog-title {
  font-size: 15px;
  font-weight: 700;
  color: var(--text);
}

.ui-dialog-close {
  width: 26px;
  height: 26px;
  border-radius: 6px;
  border: none;
  background: transparent;
  color: var(--muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.14s, color 0.14s;
}
.ui-dialog-close:hover {
  background: var(--hover);
  color: var(--text);
}

.ui-dialog-body {
  padding: 18px 20px;
  overflow-y: auto;
  flex: 1;
  min-height: 0;
}

.ui-dialog-foot {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  padding: 12px 20px 16px;
  border-top: 1px solid var(--border);
  flex: none;
}

@keyframes uiFadeIn {
  from { opacity: 0; }
  to { opacity: 1; }
}
@keyframes uiDialogIn {
  from {
    opacity: 0;
    transform: translate(-50%, -48%) scale(0.97);
  }
  to {
    opacity: 1;
    transform: translate(-50%, -50%) scale(1);
  }
}
</style>
