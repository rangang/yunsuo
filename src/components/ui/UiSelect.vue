<script setup lang="ts">
import { computed } from "vue";
import {
  SelectContent,
  SelectItem,
  SelectItemIndicator,
  SelectItemText,
  SelectPortal,
  SelectRoot,
  SelectTrigger,
  SelectValue,
  SelectViewport,
} from "reka-ui";
import { Check, ChevronDown } from "lucide-vue-next";

export interface SelectOption {
  label: string;
  value: string | number | null;
  sub?: string;
}

const props = withDefaults(
  defineProps<{
    modelValue: string | number | null;
    options: SelectOption[];
    placeholder?: string;
    disabled?: boolean;
    width?: string;
  }>(),
  {
    placeholder: "请选择…",
    disabled: false,
    width: "",
  }
);

const emit = defineEmits<{
  (e: "update:modelValue", val: string | number | null): void;
  (e: "change", val: string | number | null): void;
}>();

const NULL_SENTINEL = "__YUNSUO_NULL__";

// Reka UI Select 内部使用 string 值，这里无损桥接 number / null
const stringValue = computed({
  get() {
    if (props.modelValue === null || props.modelValue === undefined) return NULL_SENTINEL;
    return String(props.modelValue);
  },
  set(str: string) {
    const matched = props.options.find(
      (o) => (o.value === null ? NULL_SENTINEL : String(o.value)) === str
    );
    const nextVal = matched ? matched.value : str === NULL_SENTINEL ? null : str;
    emit("update:modelValue", nextVal);
    emit("change", nextVal);
  },
});

const normalizedOptions = computed(() =>
  props.options.map((o) => ({
    ...o,
    strVal: o.value === null ? NULL_SENTINEL : String(o.value),
  }))
);
</script>

<template>
  <SelectRoot v-model="stringValue" :disabled="disabled">
    <SelectTrigger
      class="ui-select-trigger"
      :style="width ? { width } : undefined"
      :aria-label="placeholder"
    >
      <SelectValue :placeholder="placeholder" class="ui-select-val" />
      <ChevronDown class="ui-select-icon" :size="15" :stroke-width="2" />
    </SelectTrigger>

    <SelectPortal>
      <SelectContent class="ui-select-content" position="popper" :side-offset="5" align="start">
        <SelectViewport class="ui-select-viewport">
          <SelectItem
            v-for="opt in normalizedOptions"
            :key="opt.strVal"
            :value="opt.strVal"
            class="ui-select-item"
          >
            <SelectItemIndicator class="ui-select-check">
              <Check :size="15" :stroke-width="2.2" />
            </SelectItemIndicator>
            <SelectItemText>
              <span class="ui-select-label">{{ opt.label }}</span>
            </SelectItemText>
            <span v-if="opt.sub" class="ui-select-sub mono">{{ opt.sub }}</span>
          </SelectItem>
        </SelectViewport>
      </SelectContent>
    </SelectPortal>
  </SelectRoot>
</template>

<style>
.ui-select-trigger {
  display: inline-flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  height: 31px;
  padding: 0 10px;
  border-radius: 7px;
  background: var(--elev);
  border: 1px solid var(--border-light);
  color: var(--text);
  font-size: 12.5px;
  font-family: inherit;
  cursor: pointer;
  outline: none;
  min-width: 0;
  transition: border-color 0.14s, background 0.14s, box-shadow 0.14s;
}
.ui-select-trigger:hover:not([data-disabled]) {
  background: var(--hover);
  border-color: var(--border-accent);
}
.ui-select-trigger:focus-visible,
.ui-select-trigger[data-state="open"] {
  border-color: var(--cyan);
  box-shadow: 0 0 0 2px var(--cyan-dim);
}
.ui-select-trigger[data-disabled] {
  opacity: 0.45;
  cursor: not-allowed;
}
.ui-select-val {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.ui-select-icon {
  color: var(--muted);
  flex: none;
  transition: transform 0.16s ease;
}
.ui-select-trigger[data-state="open"] .ui-select-icon {
  transform: rotate(180deg);
  color: var(--cyan);
}

.ui-select-content {
  z-index: 200;
  min-width: var(--reka-select-trigger-width);
  max-height: 280px;
  background: var(--panel);
  border: 1px solid var(--border-light);
  border-radius: 9px;
  box-shadow: 0 14px 40px rgba(0, 0, 0, 0.48);
  overflow: hidden;
  animation: uiSelectIn 0.14s cubic-bezier(0.22, 1, 0.36, 1);
}
@keyframes uiSelectIn {
  from {
    opacity: 0;
    transform: translateY(-4px) scale(0.98);
  }
  to {
    opacity: 1;
    transform: translateY(0) scale(1);
  }
}

.ui-select-viewport {
  padding: 4px;
}

.ui-select-item {
  position: relative;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 10px 6px 28px;
  border-radius: 6px;
  font-size: 12.5px;
  color: var(--muted);
  cursor: pointer;
  outline: none;
  user-select: none;
  transition: background 0.1s, color 0.1s;
}
.ui-select-item[data-highlighted] {
  background: var(--hover);
  color: var(--text);
}
.ui-select-item[data-state="checked"] {
  background: var(--cyan-dim);
  color: var(--text);
  font-weight: 600;
}
.ui-select-check {
  position: absolute;
  left: 8px;
  display: inline-flex;
  align-items: center;
  color: var(--cyan);
}
.ui-select-label {
  white-space: nowrap;
}
.ui-select-sub {
  margin-left: auto;
  font-size: 11px;
  color: var(--faint);
  padding-left: 12px;
}
</style>
