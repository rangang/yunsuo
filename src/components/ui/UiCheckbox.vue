<script setup lang="ts">
import { CheckboxIndicator, CheckboxRoot } from "reka-ui";
import { Check } from "lucide-vue-next";

const props = withDefaults(
  defineProps<{
    modelValue: boolean;
    disabled?: boolean;
    label?: string;
  }>(),
  {
    disabled: false,
    label: "",
  }
);

const emit = defineEmits<{
  (e: "update:modelValue", value: boolean): void;
  (e: "change", value: boolean): void;
}>();

function onUpdate(val: boolean | "indeterminate") {
  const checked = val === true;
  emit("update:modelValue", checked);
  emit("change", checked);
}
</script>

<template>
  <label class="ui-checkbox-wrap" :class="{ disabled: props.disabled }">
    <CheckboxRoot
      :model-value="props.modelValue"
      :disabled="props.disabled"
      class="ui-checkbox"
      @update:model-value="onUpdate"
    >
      <CheckboxIndicator class="ui-checkbox-ind">
        <Check :size="11" :stroke-width="3" />
      </CheckboxIndicator>
    </CheckboxRoot>
    <span v-if="label || $slots.default" class="ui-checkbox-label">
      <slot>{{ label }}</slot>
    </span>
  </label>
</template>

<style>
.ui-checkbox-wrap {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  font-size: 12px;
  color: var(--muted);
  cursor: pointer;
  user-select: none;
  white-space: nowrap;
}
.ui-checkbox-wrap.disabled {
  opacity: 0.48;
  cursor: not-allowed;
}
.ui-checkbox {
  width: 15px;
  height: 15px;
  border-radius: 4px;
  background: var(--elev);
  border: 1px solid var(--border-light);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: none;
  cursor: pointer;
  outline: none;
  transition: background 0.14s, border-color 0.14s, box-shadow 0.14s;
}
.ui-checkbox:hover:not([data-disabled]) {
  border-color: var(--cyan);
}
.ui-checkbox:focus-visible {
  box-shadow: 0 0 0 2px var(--cyan-dim);
  border-color: var(--cyan);
}
.ui-checkbox[data-state="checked"] {
  background: var(--blue-deep);
  border-color: var(--blue-deep);
  color: #ffffff;
}
.ui-checkbox-ind {
  display: inline-flex;
  align-items: center;
  justify-content: center;
}
</style>
