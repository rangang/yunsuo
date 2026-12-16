<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from "vue";

interface Props {
  label: string;
  value: number | null;
  badge?: string;
  subtitle?: string;
  segments?: number;
}

const props = withDefaults(defineProps<Props>(), {
  badge: "",
  subtitle: "",
  segments: 20,
});

const displayValue = ref<number>(props.value ?? 0);
let rafId = 0;

watch(
  () => props.value,
  (next) => {
    if (next === null || Number.isNaN(next)) return;
    if (rafId) cancelAnimationFrame(rafId);
    const start = displayValue.value;
    const delta = next - start;
    if (Math.abs(delta) < 0.05) {
      displayValue.value = next;
      return;
    }
    const t0 = performance.now();
    const dur = 420;
    const tick = (now: number) => {
      const t = Math.min(1, (now - t0) / dur);
      const eased = 1 - Math.pow(1 - t, 3);
      displayValue.value = start + delta * eased;
      if (t < 1) {
        rafId = requestAnimationFrame(tick);
      } else {
        displayValue.value = next;
        rafId = 0;
      }
    };
    rafId = requestAnimationFrame(tick);
  },
  { immediate: true }
);

onUnmounted(() => {
  if (rafId) cancelAnimationFrame(rafId);
});

const clamped = computed(() => Math.max(0, Math.min(100, props.value ?? 0)));
const litCount = computed(() => Math.round((clamped.value / 100) * props.segments));
const levelClass = computed(() => {
  if (clamped.value >= 85) return "danger";
  if (clamped.value >= 70) return "warn";
  return "on";
});
</script>

<template>
  <div class="kpi-tile">
    <div class="kpi-head">
      <span class="kpi-label">{{ label }}</span>
      <span v-if="badge" class="kpi-badge mono">{{ badge }}</span>
    </div>

    <div class="kpi-val-row">
      <span class="kpi-num mono">{{ value !== null ? displayValue.toFixed(1) : "--" }}</span>
      <span class="kpi-unit mono">%</span>
    </div>

    <div class="seg-meter" aria-hidden="true">
      <span
        v-for="i in segments"
        :key="i"
        class="seg-cell"
        :class="i <= litCount ? levelClass : ''"
      ></span>
    </div>

    <div class="kpi-sub mono" :title="subtitle">{{ subtitle }}</div>
  </div>
</template>

<style scoped>
.kpi-tile {
  background: var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 12px 14px;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  gap: 7px;
  transition: border-color 0.16s var(--ease);
}
.kpi-tile:hover {
  border-color: var(--border-light);
}

.kpi-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.kpi-label {
  font-size: 11px;
  font-weight: 600;
  color: var(--muted);
}
.kpi-badge {
  font-size: 10.5px;
  color: var(--faint);
}

.kpi-val-row {
  display: flex;
  align-items: baseline;
  gap: 3px;
}
.kpi-num {
  font-size: 21px;
  font-weight: 700;
  letter-spacing: -0.5px;
  line-height: 1;
  color: var(--text);
}
.kpi-unit {
  font-size: 11.5px;
  color: var(--faint);
}

.seg-meter {
  display: flex;
  gap: 3px;
  height: 6px;
}
.seg-cell {
  flex: 1;
  border-radius: 2px;
  background: var(--elev);
  transition: background 0.24s ease, box-shadow 0.24s ease;
}
.seg-cell.on {
  background: var(--cyan);
  box-shadow: 0 0 6px var(--cyan-glow);
}
.seg-cell.warn {
  background: var(--yellow);
  box-shadow: 0 0 6px rgba(245, 158, 11, 0.35);
}
.seg-cell.danger {
  background: var(--red);
  box-shadow: 0 0 6px var(--red-glow);
}

.kpi-sub {
  font-size: 10.8px;
  color: var(--faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
</style>
