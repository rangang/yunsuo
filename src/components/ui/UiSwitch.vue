<script setup lang="ts">
import { SwitchRoot, SwitchThumb } from "reka-ui";

const props = withDefaults(
  defineProps<{
    modelValue: boolean;
    disabled?: boolean;
  }>(),
  {
    disabled: false,
  }
);

const emit = defineEmits<{
  (e: "update:modelValue", value: boolean): void;
  (e: "change", value: boolean): void;
}>();

function onUpdate(val: boolean) {
  emit("update:modelValue", val);
  emit("change", val);
}
</script>

<template>
  <SwitchRoot
    :model-value="props.modelValue"
    :disabled="props.disabled"
    class="ui-switch"
    @update:model-value="onUpdate"
  >
    <SwitchThumb class="ui-switch-thumb" />
  </SwitchRoot>
</template>

<style>
.ui-switch {
  width: 36px;
  height: 20px;
  border-radius: 999px;
  background: var(--elev);
  border: 1px solid var(--border-light);
  position: relative;
  display: inline-flex;
  align-items: center;
  padding: 2px;
  cursor: pointer;
  flex: none;
  outline: none;
  transition: background 0.18s var(--ease), border-color 0.18s var(--ease), box-shadow 0.18s var(--ease);
}
.ui-switch:focus-visible {
  box-shadow: 0 0 0 2px var(--cyan-dim);
  border-color: var(--cyan);
}
.ui-switch[data-state="checked"] {
  background: var(--blue-deep);
  border-color: transparent;
}
.ui-switch[data-disabled] {
  opacity: 0.45;
  cursor: not-allowed;
}
.ui-switch-thumb {
  display: block;
  width: 14px;
  height: 14px;
  border-radius: 999px;
  background: var(--muted);
  transition: transform 0.18s var(--ease), background 0.18s var(--ease);
  transform: translateX(0);
}
.ui-switch[data-state="checked"] .ui-switch-thumb {
  background: #ffffff;
  transform: translateX(16px);
}
</style>
