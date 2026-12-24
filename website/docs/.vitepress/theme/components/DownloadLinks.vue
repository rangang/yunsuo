<script setup lang="ts">
import { ref, computed, onMounted } from 'vue'
import { Download, ExternalLink, Laptop, Terminal, Zap } from 'lucide-vue-next'
import {
  DEFAULT_VERSION,
  buildDownloadAssets,
  fetchLatestVersion
} from '../utils/releases'

interface Props {
  showCli?: boolean
  surface?: 'auto' | 'dark'
}

const props = withDefaults(defineProps<Props>(), {
  showCli: false,
  surface: 'auto'
})

const currentVersion = ref<string>(DEFAULT_VERSION)
const detectedOs = ref<'windows' | 'macos' | 'other'>('other')

const assets = computed(() => buildDownloadAssets(currentVersion.value))

onMounted(async () => {
  // 仅在浏览器端检测访客系统与拉取最新版本，避免影响 VitePress SSR
  const ua = typeof navigator !== 'undefined' ? navigator.userAgent.toLowerCase() : ''
  const isIos = /iphone|ipad|ipod/.test(ua)
  if (ua.includes('win')) {
    detectedOs.value = 'windows'
  } else if (ua.includes('mac') && !isIos) {
    detectedOs.value = 'macos'
  }

  const latest = await fetchLatestVersion()
  currentVersion.value = latest.version
})
</script>

<template>
  <div class="ys-dl-wrapper" :class="{ 'ys-dl-dark-surface': props.surface === 'dark' }">
    <div class="ys-dl-status">
      <span class="ys-version-pill">当前版本：v{{ assets.version }}</span>
      <a :href="assets.releasesPageUrl" target="_blank" rel="noopener noreferrer" class="ys-releases-link">
        查看全部历史版本（GitHub Releases）
        <ExternalLink :size="13" />
      </a>
    </div>

    <div class="ys-dl-grid">
      <!-- Windows 桌面端 -->
      <div class="ys-dl-card" :class="{ recommended: detectedOs === 'windows' }">
        <div class="ys-dl-card-head">
          <div class="ys-dl-icon">
            <Laptop :size="20" />
          </div>
          <div class="ys-dl-title-box">
            <div class="ys-dl-title-row">
              <h3>Windows 10/11</h3>
              <span class="ys-arch-tag">x64</span>
              <span v-if="detectedOs === 'windows'" class="ys-rec-tag">当前设备</span>
            </div>
            <p>NSIS 简体中文安装向导 · 自动检测 WebView2</p>
          </div>
        </div>

        <code class="ys-file-name">{{ assets.desktop.windows.fileName }}</code>

        <div class="ys-dl-actions">
          <a
            :href="assets.desktop.windows.acceleratedUrl"
            class="ys-btn-primary"
            rel="noopener noreferrer"
          >
            <Zap :size="15" />
            <span>国内加速</span>
          </a>
          <a
            :href="assets.desktop.windows.githubUrl"
            class="ys-btn-secondary"
            rel="noopener noreferrer"
          >
            <Download :size="15" />
            <span>GitHub 直连</span>
          </a>
        </div>

        <p class="ys-card-footnote">
          内置签名校验自动更新，后续新版本可在应用内一键升级，无需手动覆盖安装。
        </p>
      </div>

      <!-- macOS 桌面端 -->
      <div class="ys-dl-card" :class="{ recommended: detectedOs === 'macos' }">
        <div class="ys-dl-card-head">
          <div class="ys-dl-icon">
            <Laptop :size="20" />
          </div>
          <div class="ys-dl-title-box">
            <div class="ys-dl-title-row">
              <h3>macOS 10.15+</h3>
              <span class="ys-arch-tag">Universal</span>
              <span v-if="detectedOs === 'macos'" class="ys-rec-tag">当前设备</span>
            </div>
            <p>Intel / Apple Silicon 通用安装包（.dmg）</p>
          </div>
        </div>

        <code class="ys-file-name">{{ assets.desktop.macos.fileName }}</code>

        <div class="ys-dl-actions">
          <a
            :href="assets.desktop.macos.acceleratedUrl"
            class="ys-btn-primary"
            rel="noopener noreferrer"
          >
            <Zap :size="15" />
            <span>国内加速</span>
          </a>
          <a
            :href="assets.desktop.macos.githubUrl"
            class="ys-btn-secondary"
            rel="noopener noreferrer"
          >
            <Download :size="15" />
            <span>GitHub 直连</span>
          </a>
        </div>

        <p class="ys-card-footnote">
          未签名应用首次打开请在「应用程序」右键 → 打开，或执行 <code>xattr -cr /Applications/云梭.app</code>
        </p>
      </div>
    </div>

    <!-- 可选：CLI & MCP Server 下载区 -->
    <div v-if="props.showCli" class="ys-cli-section">
      <div class="ys-cli-header">
        <Terminal :size="18" />
        <div>
          <h3>yunsuo-cli（命令行工具 &amp; AI Agent MCP Server）</h3>
          <p>与桌面端共享本地 SQLite 配置库与系统凭据保险箱，供 Cursor / Claude Code / Antigravity 直接调用。</p>
        </div>
      </div>

      <div class="ys-dl-grid">
        <div class="ys-dl-card compact">
          <div class="ys-dl-title-row">
            <h4>Windows CLI</h4>
            <span class="ys-arch-tag">x64</span>
          </div>
          <code class="ys-file-name">{{ assets.cli.windows.fileName }}</code>
          <div class="ys-dl-actions">
            <a :href="assets.cli.windows.acceleratedUrl" class="ys-btn-primary" rel="noopener noreferrer">
              <Zap :size="14" />
              <span>国内加速</span>
            </a>
            <a :href="assets.cli.windows.githubUrl" class="ys-btn-secondary" rel="noopener noreferrer">
              <Download :size="14" />
              <span>GitHub 直连</span>
            </a>
          </div>
        </div>

        <div class="ys-dl-card compact">
          <div class="ys-dl-title-row">
            <h4>macOS CLI</h4>
            <span class="ys-arch-tag">Universal</span>
          </div>
          <code class="ys-file-name">{{ assets.cli.macos.fileName }}</code>
          <div class="ys-dl-actions">
            <a :href="assets.cli.macos.acceleratedUrl" class="ys-btn-primary" rel="noopener noreferrer">
              <Zap :size="14" />
              <span>国内加速</span>
            </a>
            <a :href="assets.cli.macos.githubUrl" class="ys-btn-secondary" rel="noopener noreferrer">
              <Download :size="14" />
              <span>GitHub 直连</span>
            </a>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.ys-dl-wrapper {
  display: flex;
  flex-direction: column;
  gap: 18px;
}

.ys-dl-status {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 10px;
}

.ys-version-pill {
  display: inline-flex;
  align-items: center;
  font-size: 13px;
  font-weight: 600;
  color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
  padding: 5px 13px;
  border-radius: 999px;
}

.ys-releases-link {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 13px;
  color: var(--ys-text-2);
  text-decoration: none;
}

.ys-releases-link:hover {
  color: var(--vp-c-brand-1);
}

.ys-dl-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 18px;
}

@media (max-width: 720px) {
  .ys-dl-grid {
    grid-template-columns: 1fr;
  }
}

.ys-dl-card {
  container-type: inline-size;
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 22px;
  border-radius: 20px;
  background: var(--ys-surface-elevated);
  border: 1px solid var(--ys-border);
  box-shadow: var(--ys-shadow-sm);
  transition: border-color 0.25s, transform 0.25s;
}

.ys-dl-card.recommended {
  border-color: var(--ys-border-strong);
  box-shadow: var(--ys-shadow-md);
}

.ys-dl-card.compact {
  padding: 20px;
  gap: 12px;
}

.ys-dl-card-head {
  display: flex;
  align-items: flex-start;
  gap: 12px;
}

.ys-dl-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 40px;
  height: 40px;
  border-radius: 11px;
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
  flex-shrink: 0;
}

.ys-dl-title-box {
  flex: 1;
  min-width: 0;
}

.ys-dl-title-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
}

.ys-dl-card h3,
.ys-dl-card h4 {
  margin: 0 !important;
  font-size: 16px;
  font-weight: 700;
  line-height: 1.3;
  color: var(--ys-text-1);
  white-space: nowrap;
}

.ys-arch-tag {
  font-size: 11px;
  font-weight: 600;
  color: var(--ys-text-2);
  background: var(--ys-surface-soft);
  border: 1px solid var(--ys-border);
  padding: 1px 7px;
  border-radius: 6px;
  line-height: 1.5;
}

.ys-rec-tag {
  margin-left: auto;
  font-size: 11px;
  font-weight: 600;
  color: #ffffff;
  background: #0ea5e9;
  padding: 2px 9px;
  border-radius: 999px;
  white-space: nowrap;
}

.ys-dl-card-head p {
  margin: 6px 0 0 !important;
  font-size: 13px;
  line-height: 1.45;
  color: var(--ys-text-2);
}

.ys-file-name {
  display: block;
  width: 100%;
  box-sizing: border-box;
  font-size: 12px;
  padding: 7px 11px;
  border-radius: 9px;
  background: var(--ys-surface-soft);
  color: var(--ys-text-2);
  border: 1px solid var(--ys-border);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.ys-dl-actions {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

@container (max-width: 260px) {
  .ys-dl-actions {
    grid-template-columns: 1fr;
  }
}

.ys-btn-primary,
.ys-btn-secondary {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 10px 12px;
  border-radius: 999px;
  font-size: 13.5px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
  text-decoration: none !important;
  transition: all 0.2s ease;
}

.ys-btn-primary {
  background: #0ea5e9;
  color: #ffffff !important;
}

.ys-btn-primary:hover {
  background: #0284c7;
  transform: translateY(-1px);
}

.ys-btn-secondary {
  background: var(--ys-surface-soft);
  color: var(--ys-text-1) !important;
  border: 1px solid var(--ys-border);
}

.ys-btn-secondary:hover {
  border-color: var(--vp-c-brand-1);
  color: var(--vp-c-brand-1) !important;
}

.ys-card-footnote {
  margin: 2px 0 0 !important;
  font-size: 12px !important;
  line-height: 1.55;
  color: var(--ys-text-3) !important;
}

.ys-cli-section {
  margin-top: 8px;
  padding-top: 22px;
  border-top: 1px dashed var(--ys-border);
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.ys-cli-header {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  color: var(--vp-c-brand-1);
}

.ys-cli-header h3 {
  margin: 0 !important;
  font-size: 16px;
  color: var(--ys-text-1);
}

.ys-cli-header p {
  margin: 4px 0 0 !important;
  font-size: 13px;
  color: var(--ys-text-2);
}

/* 深炭黑收尾区专属适配 */
.ys-dl-dark-surface .ys-version-pill {
  background: rgba(56, 189, 248, 0.16);
  color: #38bdf8;
}

.ys-dl-dark-surface .ys-releases-link {
  color: #a1a1aa;
}

.ys-dl-dark-surface .ys-releases-link:hover {
  color: #38bdf8;
}

.ys-dl-dark-surface .ys-dl-card {
  background: #242429;
  border-color: rgba(255, 255, 255, 0.08);
  box-shadow: none;
}

.ys-dl-dark-surface .ys-dl-card.recommended {
  border-color: rgba(56, 189, 248, 0.45);
  box-shadow: 0 12px 32px rgba(14, 165, 233, 0.14);
}

.ys-dl-dark-surface .ys-dl-icon {
  background: rgba(56, 189, 248, 0.14);
  color: #38bdf8;
}

.ys-dl-dark-surface .ys-dl-card h3,
.ys-dl-dark-surface .ys-dl-card h4,
.ys-dl-dark-surface .ys-cli-header h3 {
  color: #fafafa;
}

.ys-dl-dark-surface .ys-arch-tag {
  background: rgba(255, 255, 255, 0.06);
  border-color: rgba(255, 255, 255, 0.1);
  color: #a1a1aa;
}

.ys-dl-dark-surface .ys-dl-card-head p,
.ys-dl-dark-surface .ys-cli-header p {
  color: #a1a1aa;
}

.ys-dl-dark-surface .ys-file-name {
  background: rgba(255, 255, 255, 0.05);
  border-color: rgba(255, 255, 255, 0.08);
  color: #d4d4d8;
}

.ys-dl-dark-surface .ys-btn-secondary {
  background: rgba(255, 255, 255, 0.06);
  border-color: rgba(255, 255, 255, 0.12);
  color: #f4f4f5 !important;
}

.ys-dl-dark-surface .ys-btn-secondary:hover {
  border-color: #38bdf8;
  color: #38bdf8 !important;
}

.ys-dl-dark-surface .ys-card-footnote {
  color: #71717a !important;
}

.ys-dl-dark-surface .ys-card-footnote code {
  color: #a1a1aa;
  background: rgba(255, 255, 255, 0.06);
  padding: 1px 5px;
  border-radius: 4px;
}

.ys-dl-dark-surface .ys-cli-section {
  border-top-color: rgba(255, 255, 255, 0.1);
}
</style>
