<script setup lang="ts">
import { computed } from "vue";
import { ChevronLeft, ChevronRight } from "lucide-vue-next";
import UiSelect, { type SelectOption } from "./UiSelect.vue";

const props = withDefaults(
  defineProps<{
    page: number;
    pageSize: number;
    total: number;
    pageSizeOptions?: number[];
    disabled?: boolean;
  }>(),
  {
    pageSizeOptions: () => [10, 20, 50, 100],
    disabled: false,
  }
);

const emit = defineEmits<{
  (e: "update:page", page: number): void;
  (e: "update:pageSize", pageSize: number): void;
  (e: "change", payload: { page: number; pageSize: number }): void;
}>();

const totalPages = computed(() => Math.max(1, Math.ceil(props.total / Math.max(1, props.pageSize))));
const currentPage = computed(() => Math.min(Math.max(1, props.page), totalPages.value));

const rangeStart = computed(() => (props.total === 0 ? 0 : (currentPage.value - 1) * props.pageSize + 1));
const rangeEnd = computed(() => Math.min(props.total, currentPage.value * props.pageSize));

const sizeOptions = computed<SelectOption[]>(() =>
  props.pageSizeOptions.map((n) => ({ label: `${n} 条 / 页`, value: n }))
);

type PageToken = { kind: "page"; value: number } | { kind: "ellipsis"; key: string };

/**
 * 生成带省略号的页码序列，保证总按钮数稳定在 7 个以内
 */
const pageTokens = computed<PageToken[]>(() => {
  const total = totalPages.value;
  const cur = currentPage.value;

  if (total <= 7) {
    return Array.from({ length: total }, (_, idx) => ({ kind: "page", value: idx + 1 }));
  }

  const tokens: PageToken[] = [{ kind: "page", value: 1 }];
  const windowStart = cur <= 3 ? 2 : cur >= total - 2 ? total - 3 : cur - 1;
  const windowEnd = cur <= 3 ? 4 : cur >= total - 2 ? total - 1 : cur + 1;

  if (windowStart > 2) {
    tokens.push({ kind: "ellipsis", key: "left" });
  }

  for (let p = windowStart; p <= windowEnd; p++) {
    tokens.push({ kind: "page", value: p });
  }

  if (windowEnd < total - 1) {
    tokens.push({ kind: "ellipsis", key: "right" });
  }

  tokens.push({ kind: "page", value: total });
  return tokens;
});

function goTo(target: number) {
  if (props.disabled) return;
  const next = Math.min(Math.max(1, target), totalPages.value);
  if (next === currentPage.value) return;
  emit("update:page", next);
  emit("change", { page: next, pageSize: props.pageSize });
}

function onPageSizeChange(val: string | number | null) {
  const nextSize = typeof val === "number" ? val : Number(val);
  if (!Number.isFinite(nextSize) || nextSize <= 0 || nextSize === props.pageSize) return;
  emit("update:pageSize", nextSize);
  emit("update:page", 1);
  emit("change", { page: 1, pageSize: nextSize });
}
</script>

<template>
  <div class="ui-pagination" v-if="total > 0">
    <div class="ui-page-summary">
      显示第 <span class="mono ui-page-strong">{{ rangeStart }}–{{ rangeEnd }}</span> 条，共
      <span class="mono ui-page-strong">{{ total }}</span> 条
    </div>

    <div class="ui-page-controls">
      <UiSelect
        :model-value="pageSize"
        :options="sizeOptions"
        :disabled="disabled"
        width="108px"
        @update:model-value="onPageSizeChange"
      />

      <div class="ui-page-nav" role="navigation" aria-label="分页导航">
        <button
          type="button"
          class="ui-page-btn"
          :disabled="disabled || currentPage <= 1"
          aria-label="上一页"
          @click="goTo(currentPage - 1)"
        >
          <ChevronLeft :size="15" :stroke-width="2" />
        </button>

        <template v-for="token in pageTokens" :key="token.kind === 'page' ? token.value : token.key">
          <span v-if="token.kind === 'ellipsis'" class="ui-page-ellipsis" aria-hidden="true">…</span>
          <button
            v-else
            type="button"
            class="ui-page-btn mono"
            :class="{ active: token.value === currentPage }"
            :disabled="disabled"
            :aria-current="token.value === currentPage ? 'page' : undefined"
            @click="goTo(token.value)"
          >
            {{ token.value }}
          </button>
        </template>

        <button
          type="button"
          class="ui-page-btn"
          :disabled="disabled || currentPage >= totalPages"
          aria-label="下一页"
          @click="goTo(currentPage + 1)"
        >
          <ChevronRight :size="15" :stroke-width="2" />
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.ui-pagination {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  padding: 12px 14px 8px;
  border-top: 1px solid var(--border);
  margin-top: 4px;
}

.ui-page-summary {
  font-size: 12px;
  color: var(--faint);
}

.ui-page-strong {
  color: var(--muted);
  font-weight: 600;
}

.ui-page-controls {
  display: flex;
  align-items: center;
  gap: 10px;
}

.ui-page-nav {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.ui-page-btn {
  min-width: 30px;
  height: 30px;
  padding: 0 7px;
  border-radius: 7px;
  border: 1px solid var(--border-light);
  background: var(--elev);
  color: var(--muted);
  font-size: 12px;
  font-weight: 600;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: background 0.14s var(--ease), border-color 0.14s var(--ease), color 0.14s var(--ease);
}

.ui-page-btn:hover:not(:disabled):not(.active) {
  background: var(--hover);
  border-color: var(--border-accent);
  color: var(--text);
}

.ui-page-btn.active {
  background: var(--cyan-dim);
  border-color: var(--cyan-border);
  color: var(--cyan);
}

.ui-page-btn:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}

.ui-page-ellipsis {
  min-width: 24px;
  height: 30px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  color: var(--faint);
  font-size: 12px;
  user-select: none;
}
</style>
