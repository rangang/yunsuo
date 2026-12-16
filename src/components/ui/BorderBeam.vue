<script setup lang="ts">
/**
 * Inspira UI 风格高级科技感流光微边框（极克制低存在感，不抢数据视觉焦点）
 */
withDefaults(
  defineProps<{
    active?: boolean;
    duration?: number;
  }>(),
  {
    active: true,
    duration: 7,
  }
);
</script>

<template>
  <div v-if="active" class="beam-wrap" aria-hidden="true">
    <div class="beam-ring" :style="{ animationDuration: `${duration}s` }"></div>
  </div>
</template>

<style scoped>
.beam-wrap {
  position: absolute;
  inset: 0;
  border-radius: inherit;
  padding: 1px;
  pointer-events: none;
  overflow: hidden;
  -webkit-mask:
    linear-gradient(#fff 0 0) content-box,
    linear-gradient(#fff 0 0);
  -webkit-mask-composite: xor;
  mask-composite: exclude;
}
.beam-ring {
  position: absolute;
  inset: -120%;
  background: conic-gradient(
    from 0deg,
    transparent 0deg,
    transparent 290deg,
    var(--cyan) 332deg,
    var(--indigo) 352deg,
    transparent 360deg
  );
  opacity: 0.55;
  animation: beamSpin linear infinite;
}
@keyframes beamSpin {
  from {
    transform: rotate(0deg);
  }
  to {
    transform: rotate(360deg);
  }
}
@media (prefers-reduced-motion: reduce) {
  .beam-ring {
    animation: none;
    opacity: 0;
  }
}
</style>
