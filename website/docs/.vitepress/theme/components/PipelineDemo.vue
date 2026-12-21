<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted } from 'vue'
import { CheckCircle2, Loader2, Play, RotateCcw, ShieldCheck, Terminal } from 'lucide-vue-next'

type ScenarioKey = 'frontend' | 'java'

interface PipelineStep {
  key: string
  label: string
  duration: string
  logs: string[]
}

const SCENARIOS: Record<ScenarioKey, { title: string; target: string; steps: PipelineStep[] }> = {
  frontend: {
    title: 'admin-web (Vue 3)',
    target: 'prod-nginx-01 · 宝塔 API 模式',
    steps: [
      {
        key: 'build',
        label: '本地构建',
        duration: '4.2s',
        logs: ['> npm run build', '✓ built in 4.18s — dist/ (1.84 MB)']
      },
      {
        key: 'pack',
        label: '产物打包',
        duration: '0.3s',
        logs: ['[pack] 压缩 dist/ -> release-20261221.zip (612 KB)']
      },
      {
        key: 'upload',
        label: '加密上传',
        duration: '0.8s',
        logs: ['[bt-api] 上传 release-20261221.zip 100% (780 KB/s)']
      },
      {
        key: 'backup',
        label: '远程备份',
        duration: '0.2s',
        logs: ['[backup] 已归档旧版本至 backups/20261221-155012 (保留 5 份)']
      },
      {
        key: 'swap',
        label: '原子替换',
        duration: '0.1s',
        logs: ['[swap] 解压并原子切换 /www/wwwroot/admin-web/current']
      },
      {
        key: 'health',
        label: '健康检查',
        duration: '0.3s',
        logs: ['[health] GET https://admin.example.com -> HTTP 200 OK', '✓ 部署成功，总耗时 5.9s']
      }
    ]
  },
  java: {
    title: 'order-service (Spring Boot)',
    target: 'prod-ecs-02 · SSH / SFTP',
    steps: [
      {
        key: 'build',
        label: 'Maven 打包',
        duration: '9.4s',
        logs: ['> mvn clean package -DskipTests', '✓ BUILD SUCCESS — target/order-service.jar (42.6 MB)']
      },
      {
        key: 'pack',
        label: '产物校验',
        duration: '0.2s',
        logs: ['[pack] 校验 SHA-256 与单文件产物 target/order-service.jar']
      },
      {
        key: 'upload',
        label: 'SFTP 上传',
        duration: '2.6s',
        logs: ['[sftp] 分块上传 order-service.jar 100% (16.4 MB/s)']
      },
      {
        key: 'backup',
        label: '远程备份',
        duration: '0.2s',
        logs: ['[backup] 备份 /opt/order-service/app.jar -> backups/app-20261221.jar']
      },
      {
        key: 'swap',
        label: '原子重启',
        duration: '1.8s',
        logs: ['[exec] mv app.jar.new app.jar && systemctl restart order-service']
      },
      {
        key: 'health',
        label: '健康检查',
        duration: '0.6s',
        logs: ['[health] GET http://127.0.0.1:8080/actuator/health -> UP', '✓ 部署成功，总耗时 14.8s']
      }
    ]
  }
}

const activeScenario = ref<ScenarioKey>('frontend')
const activeIndex = ref<number>(5)
const isRunning = ref<boolean>(false)
let timer: ReturnType<typeof setInterval> | null = null

const currentConfig = computed(() => SCENARIOS[activeScenario.value])

const visibleLogs = computed(() => {
  const lines: string[] = []
  const steps = currentConfig.value.steps
  for (let i = 0; i <= activeIndex.value && i < steps.length; i++) {
    lines.push(...steps[i].logs)
  }
  return lines
})

function clearTimer() {
  if (timer) {
    clearInterval(timer)
    timer = null
  }
}

function replay() {
  clearTimer()
  activeIndex.value = 0
  isRunning.value = true
  timer = setInterval(() => {
    if (activeIndex.value < currentConfig.value.steps.length - 1) {
      activeIndex.value += 1
    } else {
      isRunning.value = false
      clearTimer()
    }
  }, 650)
}

function switchScenario(key: ScenarioKey) {
  if (activeScenario.value === key && isRunning.value) return
  activeScenario.value = key
  replay()
}

onMounted(() => {
  // 首次加载自动演示一次流水线，增强首屏直观体验
  replay()
})

onUnmounted(() => {
  clearTimer()
})
</script>

<template>
  <div class="ys-demo-card">
    <div class="ys-demo-header">
      <div class="ys-demo-dots" aria-hidden="true">
        <span class="dot red"></span>
        <span class="dot yellow"></span>
        <span class="dot green"></span>
      </div>
      <div class="ys-demo-tabs" role="tablist" aria-label="演示场景">
        <button
          type="button"
          class="ys-tab"
          :class="{ active: activeScenario === 'frontend' }"
          @click="switchScenario('frontend')"
        >
          前端站点
        </button>
        <button
          type="button"
          class="ys-tab"
          :class="{ active: activeScenario === 'java' }"
          @click="switchScenario('java')"
        >
          Java 后端
        </button>
      </div>
      <button type="button" class="ys-replay-btn" @click="replay" title="重新演示流水线">
        <Play v-if="!isRunning" :size="13" />
        <RotateCcw v-else :size="13" />
        <span>{{ isRunning ? '重放' : '演示' }}</span>
      </button>
    </div>

    <div class="ys-demo-meta">
      <div class="ys-demo-project">
        <strong>{{ currentConfig.title }}</strong>
        <span class="ys-demo-target">{{ currentConfig.target }}</span>
      </div>
      <span class="ys-prod-badge">
        <ShieldCheck :size="13" />
        生产护栏已开启
      </span>
    </div>

    <div class="ys-steps-grid">
      <div
        v-for="(step, idx) in currentConfig.steps"
        :key="step.key"
        class="ys-step-pill"
        :class="{
          done: idx < activeIndex || (!isRunning && idx === activeIndex),
          running: isRunning && idx === activeIndex,
          pending: idx > activeIndex
        }"
      >
        <CheckCircle2 v-if="idx < activeIndex || (!isRunning && idx === activeIndex)" :size="14" />
        <Loader2 v-else-if="isRunning && idx === activeIndex" :size="14" class="spin" />
        <span v-else class="ys-step-dot"></span>
        <span class="ys-step-label">{{ step.label }}</span>
        <span class="ys-step-time">{{ step.duration }}</span>
      </div>
    </div>

    <div class="ys-terminal">
      <div class="ys-terminal-bar">
        <Terminal :size="13" />
        <span>实时流式日志（UTF-8 / GBK 自适应 · 敏感信息自动脱敏）</span>
      </div>
      <div class="ys-terminal-body">
        <div
          v-for="(line, index) in visibleLogs"
          :key="index"
          class="ys-log-line"
          :class="{ success: line.startsWith('✓') }"
        >
          {{ line }}
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.ys-demo-card {
  background: var(--ys-surface-elevated);
  border: 1px solid var(--ys-border);
  border-radius: 16px;
  box-shadow: var(--ys-shadow-md);
  overflow: hidden;
  text-align: left;
}

.ys-demo-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 16px;
  border-bottom: 1px solid var(--ys-border);
  background: var(--ys-surface-soft);
}

.ys-demo-dots {
  display: flex;
  gap: 6px;
}

.dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
}
.dot.red { background: #f87171; }
.dot.yellow { background: #fbbf24; }
.dot.green { background: #34d399; }

.ys-demo-tabs {
  display: inline-flex;
  background: var(--ys-border);
  padding: 2px;
  border-radius: 8px;
}

.ys-tab {
  border: none;
  background: transparent;
  color: var(--ys-text-2);
  font-size: 12px;
  font-weight: 500;
  padding: 4px 10px;
  border-radius: 6px;
  cursor: pointer;
  transition: all 0.2s ease;
}

.ys-tab.active {
  background: var(--ys-surface-elevated);
  color: var(--vp-c-brand-1);
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.08);
}

.ys-replay-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  border: 1px solid var(--ys-border);
  background: var(--ys-surface-elevated);
  color: var(--ys-text-2);
  font-size: 12px;
  padding: 4px 10px;
  border-radius: 7px;
  cursor: pointer;
  transition: border-color 0.2s, color 0.2s;
}

.ys-replay-btn:hover {
  border-color: var(--vp-c-brand-1);
  color: var(--vp-c-brand-1);
}

.ys-demo-meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px;
  padding: 14px 16px 10px;
}

.ys-demo-project {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.ys-demo-project strong {
  font-size: 14px;
  color: var(--ys-text-1);
}

.ys-demo-target {
  font-size: 12px;
  color: var(--ys-text-3);
}

.ys-prod-badge {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 11px;
  font-weight: 500;
  color: #0284c7;
  background: var(--vp-c-brand-soft);
  padding: 3px 9px;
  border-radius: 999px;
}

.dark .ys-prod-badge {
  color: #38bdf8;
}

.ys-steps-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 8px;
  padding: 4px 16px 14px;
}

@media (max-width: 560px) {
  .ys-steps-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

.ys-step-pill {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 7px 10px;
  border-radius: 9px;
  font-size: 12px;
  border: 1px solid var(--ys-border);
  background: var(--ys-surface-soft);
  color: var(--ys-text-3);
  transition: all 0.25s ease;
}

.ys-step-pill.done {
  border-color: rgba(16, 185, 129, 0.28);
  background: rgba(16, 185, 129, 0.08);
  color: #059669;
}

.dark .ys-step-pill.done {
  color: #34d399;
}

.ys-step-pill.running {
  border-color: var(--ys-border-strong);
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

.ys-step-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--ys-text-3);
  opacity: 0.4;
  flex-shrink: 0;
}

.ys-step-label {
  font-weight: 500;
  white-space: nowrap;
}

.ys-step-time {
  margin-left: auto;
  font-size: 11px;
  opacity: 0.75;
  font-variant-numeric: tabular-nums;
}

.ys-terminal {
  margin: 0 16px 16px;
  border-radius: 10px;
  background: #0f172a;
  color: #e2e8f0;
  overflow: hidden;
  border: 1px solid rgba(148, 163, 184, 0.16);
}

.ys-terminal-bar {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 7px 12px;
  font-size: 11px;
  color: #94a3b8;
  background: rgba(255, 255, 255, 0.04);
  border-bottom: 1px solid rgba(148, 163, 184, 0.12);
}

.ys-terminal-body {
  padding: 12px 14px;
  font-family: var(--vp-font-family-mono, ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace);
  font-size: 12.5px;
  line-height: 1.72;
  min-height: 196px;
  overflow-x: auto;
  scrollbar-width: thin;
  scrollbar-color: rgba(148, 163, 184, 0.28) transparent;
}

.ys-terminal-body::-webkit-scrollbar {
  width: 6px;
  height: 6px;
}

.ys-terminal-body::-webkit-scrollbar-track {
  background: transparent;
}

.ys-terminal-body::-webkit-scrollbar-thumb {
  background: rgba(148, 163, 184, 0.28);
  border-radius: 999px;
}

.ys-terminal-body::-webkit-scrollbar-thumb:hover {
  background: rgba(148, 163, 184, 0.48);
}

.ys-log-line {
  white-space: pre-wrap;
  word-break: break-all;
}

.ys-log-line.success {
  color: #34d399;
  font-weight: 600;
}

.spin {
  animation: ys-spin 1s linear infinite;
}

@keyframes ys-spin {
  from { transform: rotate(0deg); }
  to { transform: rotate(360deg); }
}
</style>
