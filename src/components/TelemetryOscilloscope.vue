<script setup lang="ts">
import { onMounted, onUnmounted, ref, watch } from "vue";
import * as echarts from "echarts/core";
import { LineChart } from "echarts/charts";
import { GridComponent, TooltipComponent } from "echarts/components";
import { CanvasRenderer } from "echarts/renderers";
import BorderBeam from "@/components/ui/BorderBeam.vue";

echarts.use([LineChart, GridComponent, TooltipComponent, CanvasRenderer]);

export interface TelemetrySample {
  ts: string;
  cpu: number | null;
  mem: number;
}

interface Props {
  samples: TelemetrySample[];
  cpuCurrent: number | null;
  memCurrent: number;
  live: boolean;
  intervalSec: number;
}

const props = defineProps<Props>();

const chartEl = ref<HTMLElement | null>(null);
let chart: echarts.ECharts | null = null;
let resizeObserver: ResizeObserver | null = null;
let themeObserver: MutationObserver | null = null;

function buildOption(): echarts.EChartsCoreOption {
  const isLight = document.documentElement.dataset.theme === "light";
  const list =
    props.samples.length === 0
      ? [
          { ts: "--", cpu: props.cpuCurrent, mem: props.memCurrent },
          { ts: "--", cpu: props.cpuCurrent, mem: props.memCurrent },
        ]
      : props.samples.length === 1
        ? [props.samples[0], props.samples[0]]
        : props.samples;

  const cpuVal = props.cpuCurrent ?? 0;
  const cpuColor =
    cpuVal >= 85
      ? "#f43f5e"
      : cpuVal >= 70
        ? "#f59e0b"
        : isLight
          ? "#0284c7"
          : "#38bdf8";
  const memColor = isLight ? "#4f46e5" : "#818cf8";
  const gridLine = isLight ? "rgba(15, 23, 42, 0.07)" : "rgba(255, 255, 255, 0.055)";
  const axisLabel = isLight ? "#64748b" : "#555d6e";
  const tipBg = isLight ? "rgba(255, 255, 255, 0.96)" : "rgba(15, 17, 23, 0.94)";
  const tipBorder = isLight ? "rgba(15, 23, 42, 0.12)" : "rgba(255, 255, 255, 0.12)";
  const tipText = isLight ? "#0f172a" : "#f3f5f8";

  return {
    animationDuration: 360,
    animationDurationUpdate: 420,
    animationEasingUpdate: "cubicOut",
    grid: {
      top: 12,
      right: 10,
      bottom: 20,
      left: 34,
      containLabel: false,
    },
    tooltip: {
      trigger: "axis",
      backgroundColor: tipBg,
      borderColor: tipBorder,
      borderWidth: 1,
      padding: [7, 11],
      textStyle: {
        color: tipText,
        fontSize: 11.5,
        fontFamily: "JetBrains Mono, Consolas, monospace",
      },
      axisPointer: {
        type: "line",
        lineStyle: {
          color: isLight ? "rgba(2, 132, 199, 0.35)" : "rgba(56, 189, 248, 0.35)",
          width: 1,
          type: "dashed",
        },
      },
      formatter: (params: unknown) => {
        const items = Array.isArray(params) ? params : [];
        if (!items.length) return "";
        const time = items[0].axisValue ?? "";
        const rows = items
          .map(
            (it: { marker: string; seriesName: string; value: number | null }) =>
              `<div style="display:flex;align-items:center;justify-content:space-between;gap:14px;margin-top:3px;">
                <span style="opacity:0.78;">${it.marker}${it.seriesName}</span>
                <b>${it.value !== null && Number.isFinite(Number(it.value)) ? `${Number(it.value).toFixed(1)}%` : "--"}</b>
              </div>`
          )
          .join("");
        return `<div style="font-size:10.5px;opacity:0.55;margin-bottom:2px;">${time}</div>${rows}`;
      },
    },
    xAxis: {
      type: "category",
      boundaryGap: false,
      data: list.map((s) => s.ts),
      axisLine: { show: false },
      axisTick: { show: false },
      axisLabel: {
        color: axisLabel,
        fontSize: 10,
        fontFamily: "JetBrains Mono, Consolas, monospace",
        interval: "auto",
        hideOverlap: true,
      },
    },
    yAxis: {
      type: "value",
      min: 0,
      max: 100,
      interval: 25,
      axisLine: { show: false },
      axisTick: { show: false },
      splitLine: {
        lineStyle: {
          color: gridLine,
          type: "dashed",
        },
      },
      axisLabel: {
        color: axisLabel,
        fontSize: 10,
        fontFamily: "JetBrains Mono, Consolas, monospace",
        formatter: "{value}%",
      },
    },
    series: [
      {
        name: "MEM",
        type: "line",
        smooth: 0.38,
        showSymbol: false,
        symbol: "circle",
        symbolSize: 5,
        data: list.map((s) => Number(s.mem.toFixed(1))),
        lineStyle: {
          width: 1.6,
          color: memColor,
        },
        itemStyle: {
          color: memColor,
        },
        areaStyle: {
          color: new echarts.graphic.LinearGradient(0, 0, 0, 1, [
            { offset: 0, color: `${memColor}22` },
            { offset: 1, color: `${memColor}00` },
          ]),
        },
      },
      {
        name: "CPU",
        type: "line",
        smooth: 0.38,
        showSymbol: false,
        symbol: "circle",
        symbolSize: 6,
        data: list.map((s) => (s.cpu !== null ? Number(s.cpu.toFixed(1)) : null)),
        lineStyle: {
          width: 2.2,
          color: cpuColor,
          shadowColor: isLight ? "transparent" : `${cpuColor}80`,
          shadowBlur: isLight ? 0 : 10,
        },
        itemStyle: {
          color: cpuColor,
        },
        areaStyle: {
          color: new echarts.graphic.LinearGradient(0, 0, 0, 1, [
            { offset: 0, color: `${cpuColor}38` },
            { offset: 1, color: `${cpuColor}00` },
          ]),
        },
      },
    ],
  };
}

function updateChart() {
  if (!chart) return;
  chart.setOption(buildOption(), { notMerge: false, lazyUpdate: true });
}

watch(
  () => [props.samples.length, props.cpuCurrent, props.memCurrent, props.live],
  () => updateChart()
);

onMounted(() => {
  if (!chartEl.value) return;
  chart = echarts.init(chartEl.value, undefined, { renderer: "canvas" });
  updateChart();

  resizeObserver = new ResizeObserver(() => {
    chart?.resize();
  });
  resizeObserver.observe(chartEl.value);

  // 监听深浅主题切换即时重绘图表色板
  themeObserver = new MutationObserver(() => updateChart());
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme"],
  });
});

onUnmounted(() => {
  resizeObserver?.disconnect();
  themeObserver?.disconnect();
  chart?.dispose();
  chart = null;
});
</script>

<template>
  <div class="scope-card">
    <BorderBeam :active="live" :duration="8" />

    <div class="scope-head">
      <div class="scope-legend">
        <span class="scope-title">实时监控曲线</span>
        <span class="leg-item">
          <i class="leg-line cpu"></i>
          CPU
          <b class="mono leg-val cpu">
            {{ cpuCurrent !== null ? `${cpuCurrent.toFixed(1)}%` : "--" }}
          </b>
        </span>
        <span class="leg-item">
          <i class="leg-line mem"></i>
          内存
          <b class="mono leg-val">{{ memCurrent.toFixed(1) }}%</b>
        </span>
      </div>

      <div class="scope-meta mono">
        {{ live ? `实时 · ${intervalSec}秒` : "手动" }} · {{ samples.length }} 个采样点
      </div>
    </div>

    <div ref="chartEl" class="scope-canvas"></div>
  </div>
</template>

<style scoped>
.scope-card {
  position: relative;
  background: radial-gradient(ellipse at 50% -25%, var(--specular), transparent 72%), var(--panel);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 13px 16px 8px;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.scope-head {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  flex-wrap: wrap;
}
.scope-legend {
  display: flex;
  align-items: center;
  gap: 14px;
  font-size: 11.5px;
}
.scope-title {
  font-weight: 700;
  letter-spacing: 0.7px;
  color: var(--muted);
  font-size: 11px;
}
.leg-item {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--muted);
}
.leg-line {
  width: 9px;
  height: 2px;
  border-radius: 2px;
  display: inline-block;
}
.leg-line.cpu {
  background: var(--cyan);
}
.leg-line.mem {
  background: var(--indigo);
}
.leg-val {
  color: var(--text);
  font-weight: 700;
}
.leg-val.cpu {
  color: var(--cyan);
}
.scope-meta {
  font-size: 10.5px;
  color: var(--faint);
}

.scope-canvas {
  position: relative;
  width: 100%;
  height: 158px;
  margin-top: 6px;
}
</style>
