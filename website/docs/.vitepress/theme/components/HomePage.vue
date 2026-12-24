<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { withBase } from 'vitepress'
import {
  Activity,
  ArrowRight,
  BookOpen,
  Bot,
  Check,
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  FileText,
  Package,
  RefreshCw,
  Rocket,
  Server,
  Share2,
  ShieldCheck,
  Terminal
} from 'lucide-vue-next'
import PipelineDemo from './PipelineDemo.vue'
import DownloadLinks from './DownloadLinks.vue'
import { DEFAULT_VERSION, GITHUB_REPO_URL, fetchLatestVersion } from '../utils/releases'

const latestVersion = ref(DEFAULT_VERSION)
const copied = ref(false)
const carouselRef = ref<HTMLElement | null>(null)

onMounted(async () => {
  const res = await fetchLatestVersion()
  latestVersion.value = res.version
})

const MCP_SNIPPET = `{
  "mcpServers": {
    "yunsuo": {
      "command": "/path/to/yunsuo-cli",
      "args": ["mcp"]
    }
  }
}`

const DEPLOY_MODES = [
  {
    tag: 'SSH / SFTP',
    title: '原生 Rust 加密直连',
    desc: '密码 / 私钥认证存入系统凭据保险箱，SFTP 分块上传实时显示速率，自动备份与原子替换。',
    link: '/guide/server-setup'
  },
  {
    tag: '宝塔 API 模式',
    title: '无需开放 SSH 端口',
    desc: '面板开启 API 接口 + IP 白名单即可全自动上传、解压与重启，兼容自签名 HTTPS 证书。',
    link: '/guide/server-setup'
  },
  {
    tag: '成品包直传',
    title: '拖放免构建秒发',
    desc: '直接拖放 .zip / .tar.gz / .jar 成品包即可发布，支持单层目录剥离、隔离备份与一键回滚。',
    link: '/features/package-and-export'
  }
]

const CAPABILITY_CARDS = [
  {
    icon: Terminal,
    badge: '本地开发',
    title: '本地运行视图（轻量替代 IDEA Services）',
    desc: 'Maven 多模块一键扫描导入、多微服务并发分组启停、双栈端口冲突一键释放、Git 指纹自动清理旧 target，支持「复制报错给 AI」。',
    tone: 'tone-sky',
    link: '/features/local-runner'
  },
  {
    icon: Activity,
    badge: '服务器监控',
    title: '复合探针遥测与进程可视化运维',
    desc: '单次探针采集 CPU、内存、磁盘与系统负载，智能归类 Java / Node / Nginx 进程，支持固定常用服务与受控启停。',
    tone: 'tone-cyan',
    link: '/features/monitor-and-logs'
  },
  {
    icon: FileText,
    badge: '远程日志',
    title: '统一远程日志抽屉（实时 tail -f）',
    desc: '打通项目部署页与服务器监控页入口，独立 SSH 通道拉取流式实时日志，支持路径自动嗅探与大文件安全快照。',
    tone: 'tone-indigo',
    link: '/features/monitor-and-logs'
  },
  {
    icon: Package,
    badge: '离线交付',
    title: '成品包直传与离线仅打包导出',
    desc: '内网隔离环境也能闭环交付：支持一键打包导出并高亮定位产物文件，有包即发、跳过构建直传。',
    tone: 'tone-slate',
    link: '/features/package-and-export'
  },
  {
    icon: Share2,
    badge: '团队协作',
    title: '脱敏配置包一键分享与导入',
    desc: '导出 .yunsuo.json 或复制剪贴板即可同步给团队成员，自动剔除服务器凭据、本机路径与疑似敏感环境变量。',
    tone: 'tone-sky',
    link: '/features/config-sharing'
  },
  {
    icon: RefreshCw,
    badge: '持续进化',
    title: '应用内签名校验自动更新',
    desc: '集成 Tauri 官方更新插件，优先通过国内 Cloudflare Workers 通道加速拉取，异常时静默降级直连 GitHub Releases。',
    tone: 'tone-cyan',
    link: '/features/config-sharing'
  }
]

const QUICK_GUIDES = [
  {
    icon: BookOpen,
    title: '10 分钟快速上手',
    desc: '从下载安装、添加服务器到完成第一次一键部署与回滚。',
    link: '/guide/getting-started'
  },
  {
    icon: Server,
    title: '宝塔面板免 SSH 接入',
    desc: '开启 API、配置白名单与安全入口，解决常见证书与超时问题。',
    link: '/guide/server-setup'
  },
  {
    icon: Bot,
    title: 'AI Agent MCP 配置',
    desc: '接入 Cursor / Claude Code / Antigravity，了解生产环境护栏。',
    link: '/features/cli-and-mcp'
  }
]

async function copyMcpConfig() {
  if (typeof navigator === 'undefined' || !navigator.clipboard) return
  try {
    await navigator.clipboard.writeText(MCP_SNIPPET)
    copied.value = true
    setTimeout(() => {
      copied.value = false
    }, 1800)
  } catch {
    copied.value = false
  }
}

function scrollCarousel(direction: -1 | 1) {
  if (!carouselRef.value) return
  carouselRef.value.scrollBy({
    left: direction * 380,
    behavior: 'smooth'
  })
}
</script>

<template>
  <div class="ys-home">
    <!-- ==================== 1. 居中 Hero + 居中桌面产品窗口 ==================== -->
    <section class="ys-hero">
      <div class="ys-container ys-hero-center">
        <div class="ys-hero-pill">
          <span class="ys-pill-dot"></span>
          <span>v{{ latestVersion }} 最新版 · MIT 免费开源 · Windows &amp; macOS</span>
        </div>

        <h1 class="ys-hero-title">
          让发版像<span class="ys-kw-pill">穿梭</span>一样快
          <br />
          面向开发者与 AI 的桌面部署工作台
        </h1>

        <p class="ys-hero-sub">
          配置一次，从此点一个按钮（或让 AI Agent 通过 MCP 调用），自动完成
          <strong>构建 → 打包 → 上传 → 备份 → 原子替换 → 重启 → 健康检查</strong>，失败一键回滚。
        </p>

        <div class="ys-hero-cta">
          <a href="#download-section" class="ys-cta-dark">
            <Download :size="17" />
            <span>立即免费下载</span>
          </a>
          <a :href="withBase('/guide/getting-started')" class="ys-cta-outline">
            <span>10 分钟使用教程</span>
            <ArrowRight :size="16" />
          </a>
          <a
            :href="GITHUB_REPO_URL"
            target="_blank"
            rel="noopener noreferrer"
            class="ys-cta-text"
          >
            GitHub 仓库
          </a>
        </div>

        <!-- 居中产品交互窗口 + 零遮挡悬浮特性浮标 -->
        <div class="ys-hero-stage">
          <div class="ys-stage-window">
            <PipelineDemo />
          </div>

          <div class="ys-stage-chips">
            <div class="ys-float-chip">
              <Server :size="14" />
              <span>宝塔 API · 免 SSH</span>
            </div>
            <div class="ys-float-chip">
              <ShieldCheck :size="14" />
              <span>系统凭据保险箱</span>
            </div>
            <div class="ys-float-chip">
              <Rocket :size="14" />
              <span>原子替换 · 一键回滚</span>
            </div>
            <div class="ys-float-chip">
              <Bot :size="14" />
              <span>MCP · AI 顺手发版</span>
            </div>
          </div>
        </div>
      </div>
    </section>

    <!-- ==================== 2. 核心板块一：一站式部署（中轴大留白） ==================== -->
    <section class="ys-pillar">
      <div class="ys-container">
        <div class="ys-pillar-head">
          <div class="ys-pillar-badge">
            <span class="ys-circle-icon"><Rocket :size="16" /></span>
            <span>部署</span>
          </div>
          <h2>
            为真实开发而生的<span class="ys-kw-pill">一站式</span>部署流水线
          </h2>
          <p>
            无需折腾笨重的 Jenkins 或远程 Runner。无论是直连 Linux SSH、仅开宝塔面板的轻量服务器，还是手头已编译好的成品包，云梭都能用同一套清晰流程安全上线。
          </p>
        </div>

        <div class="ys-stage-canvas canvas-sky">
          <div class="ys-mode-grid">
            <a
              v-for="mode in DEPLOY_MODES"
              :key="mode.title"
              :href="withBase(mode.link)"
              class="ys-mode-card"
            >
              <span class="ys-mode-tag">{{ mode.tag }}</span>
              <h3>{{ mode.title }}</h3>
              <p>{{ mode.desc }}</p>
              <span class="ys-card-link">查看配置说明 <ArrowRight :size="14" /></span>
            </a>
          </div>
        </div>
      </div>
    </section>

    <!-- ==================== 3. 核心板块二：AI Agent 协同（中轴大留白） ==================== -->
    <section class="ys-pillar">
      <div class="ys-container">
        <div class="ys-pillar-head">
          <div class="ys-pillar-badge">
            <span class="ys-circle-icon"><Bot :size="16" /></span>
            <span>AI 协同</span>
          </div>
          <h2>
            写完代码，顺手让<span class="ys-kw-pill">AI Agent</span>帮你上线
          </h2>
          <p>
            独立控制台 <code>yunsuo-cli</code> 与桌面端共享配置库和系统凭据保险箱，不向大模型暴露任何密码。Cursor、Claude Code、Antigravity 接入即用。
          </p>
        </div>

        <div class="ys-stage-canvas canvas-mist">
          <div class="ys-mcp-panel">
            <div class="ys-mcp-info">
              <h3>内置 6 个标准 MCP 工具与双层护栏</h3>
              <ul>
                <li><strong>全链路覆盖</strong>：支持 <code>list_projects</code>、<code>list_servers</code>、<code>list_environments</code>、<code>deploy</code>、<code>rollback</code>、<code>list_history</code>。</li>
                <li><strong>生产环境默认拦截</strong>：命中 <code>is_prod=true</code> 的目标必须经你二次确认并显式传入 <code>confirm_prod: true</code>。</li>
                <li><strong>同名歧义保护</strong>：存在同名项目或服务器时自动拒绝模糊匹配，杜绝发错环境。</li>
              </ul>
              <a :href="withBase('/features/cli-and-mcp')" class="ys-card-link">
                阅读完整 CLI &amp; MCP 指南 <ArrowRight :size="15" />
              </a>
            </div>

            <div class="ys-code-box">
              <div class="ys-code-head">
                <span>mcp.json · Cursor / Claude Code / Antigravity</span>
                <button type="button" class="ys-copy-btn" @click="copyMcpConfig">
                  <Check v-if="copied" :size="14" />
                  <Copy v-else :size="14" />
                  <span>{{ copied ? '已复制' : '复制配置' }}</span>
                </button>
              </div>
              <pre><code>{{ MCP_SNIPPET }}</code></pre>
            </div>
          </div>
        </div>
      </div>
    </section>

    <!-- ==================== 4. 横向大圆角卡片流：真本事，还有的是 ==================== -->
    <section class="ys-pillar ys-carousel-section">
      <div class="ys-container">
        <div class="ys-pillar-head">
          <h2>
            真本事，<span class="ys-kw-pill">还有的是</span>
          </h2>
          <p>
            从本地多微服务启停到线上监控与远程日志排查，把高频开发运维动作装进一个轻量桌面客户端。
          </p>
        </div>

        <div ref="carouselRef" class="ys-carousel-track">
          <a
            v-for="card in CAPABILITY_CARDS"
            :key="card.title"
            :href="withBase(card.link)"
            class="ys-cap-card"
            :class="card.tone"
          >
            <div class="ys-cap-top">
              <span class="ys-cap-icon"><component :is="card.icon" :size="20" /></span>
              <span class="ys-cap-badge">{{ card.badge }}</span>
            </div>
            <h3>{{ card.title }}</h3>
            <p>{{ card.desc }}</p>
            <span class="ys-card-link">查看使用说明 <ArrowRight :size="14" /></span>
          </a>
        </div>

        <div class="ys-carousel-controls">
          <button type="button" class="ys-round-btn" aria-label="向左滚动" @click="scrollCarousel(-1)">
            <ChevronLeft :size="18" />
          </button>
          <button type="button" class="ys-round-btn" aria-label="向右滚动" @click="scrollCarousel(1)">
            <ChevronRight :size="18" />
          </button>
        </div>
      </div>
    </section>

    <!-- ==================== 5. 深炭黑哑光转化收尾区：下载客户端 + 上手有指南 ==================== -->
    <section id="download-section" class="ys-dark-band">
      <div class="ys-container">
        <div class="ys-dark-head">
          <h2>下载<span class="ys-kw-pill">云梭客户端</span></h2>
          <p>支持 Windows 与 macOS 双平台，提供国内自建 Cloudflare Workers 加速与 GitHub Releases 双通道。</p>
        </div>

        <DownloadLinks surface="dark" showCli />

        <!-- 上手有指南 -->
        <div class="ys-guide-block">
          <div class="ys-guide-head">
            <h3>上手有指南</h3>
            <a :href="withBase('/guide/getting-started')" class="ys-guide-all">
              浏览全部文档 <ArrowRight :size="14" />
            </a>
          </div>
          <div class="ys-guide-grid">
            <a
              v-for="item in QUICK_GUIDES"
              :key="item.title"
              :href="withBase(item.link)"
              class="ys-guide-card"
            >
              <div class="ys-guide-icon">
                <component :is="item.icon" :size="18" />
              </div>
              <h4>{{ item.title }}</h4>
              <p>{{ item.desc }}</p>
            </a>
          </div>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.ys-home {
  width: 100%;
  overflow-x: hidden;
  background: var(--ys-surface);
}

.ys-container {
  max-width: 1180px;
  margin: 0 auto;
  padding: 0 24px;
}

/* 品牌冰蓝胶囊关键词高亮（借鉴 qwenwork 扫读锚点） */
.ys-kw-pill {
  display: inline-block;
  margin: 0 6px;
  padding: 2px 16px 4px;
  border-radius: 14px;
  background: linear-gradient(135deg, #0ea5e9 0%, #0284c7 100%);
  color: #ffffff;
  font-weight: 800;
  line-height: 1.18;
  box-shadow: 0 8px 22px rgba(14, 165, 233, 0.26);
  vertical-align: baseline;
}

/* ==================== 1. Hero ==================== */
.ys-hero {
  padding: 84px 0 96px;
  background: var(--ys-hero-glow);
}

.ys-hero-center {
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
}

.ys-hero-pill {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 6px 14px;
  border-radius: 999px;
  font-size: 13px;
  font-weight: 500;
  color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
  border: 1px solid var(--ys-border-strong);
  margin-bottom: 24px;
}

.ys-pill-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #0ea5e9;
}

.ys-hero-title {
  margin: 0;
  font-size: clamp(34px, 5vw, 56px);
  font-weight: 800;
  line-height: 1.24;
  letter-spacing: -0.025em;
  color: var(--ys-text-1);
}

.ys-hero-sub {
  margin: 22px auto 32px;
  max-width: 680px;
  font-size: 16px;
  line-height: 1.75;
  color: var(--ys-text-2);
}

.ys-hero-sub strong {
  color: var(--ys-text-1);
  font-weight: 600;
}

.ys-hero-cta {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  align-items: center;
  gap: 14px;
  margin-bottom: 52px;
}

.ys-cta-dark,
.ys-cta-outline,
.ys-cta-text {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 13px 26px;
  border-radius: 999px;
  font-size: 15px;
  font-weight: 600;
  text-decoration: none;
  transition: all 0.22s ease;
}

.ys-cta-dark {
  background: #18181b;
  color: #ffffff;
  box-shadow: 0 10px 24px rgba(15, 23, 42, 0.2);
}

.dark .ys-cta-dark {
  background: #0ea5e9;
  color: #ffffff;
}

.ys-cta-dark:hover {
  transform: translateY(-2px);
  box-shadow: 0 14px 28px rgba(14, 165, 233, 0.28);
}

.ys-cta-outline {
  background: var(--ys-surface-elevated);
  color: var(--ys-text-1);
  border: 1.5px solid var(--ys-border-strong);
}

.ys-cta-outline:hover {
  border-color: var(--vp-c-brand-1);
  color: var(--vp-c-brand-1);
  transform: translateY(-2px);
}

.ys-cta-text {
  padding: 12px 14px;
  color: var(--ys-text-2);
}

.ys-cta-text:hover {
  color: var(--vp-c-brand-1);
}

/* 居中产品窗口 + 下方特性浮标行（绝不遮挡窗口内容与操作按钮） */
.ys-hero-stage {
  position: relative;
  width: 100%;
  max-width: 880px;
  margin: 0 auto;
}

.ys-stage-window {
  position: relative;
  z-index: 2;
}

.ys-stage-chips {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 12px;
  margin-top: 22px;
}

.ys-float-chip {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  padding: 8px 14px;
  border-radius: 999px;
  font-size: 12.5px;
  font-weight: 600;
  color: var(--ys-text-1);
  background: var(--ys-surface-elevated);
  border: 1px solid var(--ys-border);
  box-shadow: var(--ys-shadow-sm);
  white-space: nowrap;
}

.ys-float-chip svg {
  color: #0ea5e9;
}

/* ==================== 2 & 3. 中轴核心板块 ==================== */
.ys-pillar {
  padding: 96px 0;
}

.ys-pillar-head {
  text-align: center;
  max-width: 720px;
  margin: 0 auto 48px;
}

.ys-pillar-badge {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 18px;
  font-size: 16px;
  font-weight: 700;
  color: var(--ys-text-1);
}

.ys-circle-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 34px;
  height: 34px;
  border-radius: 50%;
  background: #18181b;
  color: #ffffff;
}

.dark .ys-circle-icon {
  background: #0ea5e9;
}

.ys-pillar-head h2 {
  margin: 0;
  font-size: clamp(26px, 3.6vw, 40px);
  font-weight: 800;
  line-height: 1.26;
  letter-spacing: -0.02em;
  color: var(--ys-text-1);
}

.ys-pillar-head p {
  margin: 16px auto 0;
  font-size: 15px;
  line-height: 1.75;
  color: var(--ys-text-2);
}

.ys-pillar-head code {
  font-size: 13px;
  padding: 2px 6px;
  border-radius: 6px;
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

/* 柔和渐变展示底板 */
.ys-stage-canvas {
  border-radius: 28px;
  padding: 36px;
  border: 1px solid var(--ys-border);
}

.canvas-sky {
  background: linear-gradient(145deg, rgba(224, 242, 254, 0.72) 0%, rgba(240, 249, 255, 0.9) 100%);
}

.canvas-mist {
  background: linear-gradient(145deg, rgba(238, 242, 255, 0.75) 0%, rgba(224, 242, 254, 0.65) 100%);
}

.dark .canvas-sky {
  background: linear-gradient(145deg, rgba(14, 165, 233, 0.12) 0%, rgba(15, 23, 42, 0.85) 100%);
}

.dark .canvas-mist {
  background: linear-gradient(145deg, rgba(99, 102, 241, 0.12) 0%, rgba(15, 23, 42, 0.85) 100%);
}

@media (max-width: 640px) {
  .ys-pillar {
    padding: 64px 0;
  }
  .ys-stage-canvas {
    padding: 20px;
    border-radius: 20px;
  }
}

.ys-mode-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 20px;
}

@media (max-width: 860px) {
  .ys-mode-grid {
    grid-template-columns: 1fr;
  }
}

.ys-mode-card {
  display: flex;
  flex-direction: column;
  padding: 26px;
  border-radius: 20px;
  background: var(--ys-surface-elevated);
  border: 1px solid var(--ys-border);
  box-shadow: var(--ys-shadow-sm);
  text-decoration: none;
  transition: transform 0.25s ease, box-shadow 0.25s ease, border-color 0.25s ease;
}

.ys-mode-card:hover {
  transform: translateY(-4px);
  border-color: var(--ys-border-strong);
  box-shadow: var(--ys-shadow-md);
}

.ys-mode-tag {
  align-self: flex-start;
  font-size: 12px;
  font-weight: 700;
  color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
  padding: 4px 10px;
  border-radius: 8px;
  margin-bottom: 14px;
}

.ys-mode-card h3 {
  margin: 0;
  font-size: 18px;
  font-weight: 700;
  color: var(--ys-text-1);
}

.ys-mode-card p {
  margin: 10px 0 18px;
  font-size: 14px;
  line-height: 1.7;
  color: var(--ys-text-2);
  flex: 1;
}

.ys-card-link {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 13px;
  font-weight: 600;
  color: var(--vp-c-brand-1);
  text-decoration: none;
}

/* AI MCP 面板 */
.ys-mcp-panel {
  display: grid;
  grid-template-columns: minmax(0, 1.05fr) minmax(0, 0.95fr);
  gap: 32px;
  align-items: center;
}

@media (max-width: 860px) {
  .ys-mcp-panel {
    grid-template-columns: 1fr;
  }
}

.ys-mcp-info h3 {
  margin: 0 0 16px;
  font-size: 20px;
  font-weight: 700;
  color: var(--ys-text-1);
}

.ys-mcp-info ul {
  margin: 0 0 20px;
  padding-left: 18px;
  display: flex;
  flex-direction: column;
  gap: 12px;
  font-size: 14px;
  line-height: 1.7;
  color: var(--ys-text-2);
}

.ys-mcp-info strong {
  color: var(--ys-text-1);
}

.ys-mcp-info code {
  font-size: 12.5px;
  padding: 2px 6px;
  border-radius: 5px;
  background: var(--ys-surface-elevated);
  color: var(--vp-c-brand-1);
  border: 1px solid var(--ys-border);
}

.ys-code-box {
  border-radius: 18px;
  background: #0f172a;
  border: 1px solid rgba(148, 163, 184, 0.18);
  box-shadow: 0 18px 36px rgba(15, 23, 42, 0.18);
  overflow: hidden;
}

.ys-code-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 12px 16px;
  background: rgba(255, 255, 255, 0.04);
  border-bottom: 1px solid rgba(148, 163, 184, 0.14);
  font-size: 12px;
  color: #94a3b8;
}

.ys-copy-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  border: 1px solid rgba(148, 163, 184, 0.25);
  background: rgba(255, 255, 255, 0.06);
  color: #e2e8f0;
  font-size: 12px;
  padding: 4px 10px;
  border-radius: 8px;
  cursor: pointer;
}

.ys-copy-btn:hover {
  border-color: #38bdf8;
  color: #38bdf8;
}

.ys-code-box pre {
  margin: 0;
  padding: 20px;
  overflow-x: auto;
  font-family: var(--vp-font-family-mono);
  font-size: 13px;
  line-height: 1.7;
  color: #e2e8f0;
}

/* ==================== 4. 横向大圆角卡片流 ==================== */
.ys-carousel-track {
  display: flex;
  gap: 20px;
  overflow-x: auto;
  scroll-snap-type: x mandatory;
  padding: 8px 4px 20px;
  scrollbar-width: none;
}

.ys-carousel-track::-webkit-scrollbar {
  display: none;
}

.ys-cap-card {
  flex: 0 0 340px;
  scroll-snap-align: start;
  display: flex;
  flex-direction: column;
  padding: 28px;
  border-radius: 24px;
  border: 1px solid var(--ys-border);
  text-decoration: none;
  transition: transform 0.25s ease, box-shadow 0.25s ease;
}

@media (max-width: 520px) {
  .ys-cap-card {
    flex: 0 0 86%;
  }
}

.ys-cap-card:hover {
  transform: translateY(-4px);
  box-shadow: var(--ys-shadow-md);
}

.tone-sky { background: linear-gradient(150deg, #f0f9ff 0%, #e0f2fe 100%); }
.tone-cyan { background: linear-gradient(150deg, #ecfeff 0%, #cffafe 100%); }
.tone-indigo { background: linear-gradient(150deg, #eef2ff 0%, #e0e7ff 100%); }
.tone-slate { background: linear-gradient(150deg, #f8fafc 0%, #e2e8f0 100%); }

.dark .tone-sky { background: linear-gradient(150deg, #132238 0%, #0f172a 100%); }
.dark .tone-cyan { background: linear-gradient(150deg, #102a36 0%, #0f172a 100%); }
.dark .tone-indigo { background: linear-gradient(150deg, #1b2040 0%, #0f172a 100%); }
.dark .tone-slate { background: linear-gradient(150deg, #1e293b 0%, #0f172a 100%); }

.ys-cap-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 18px;
}

.ys-cap-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 42px;
  height: 42px;
  border-radius: 12px;
  background: var(--ys-surface-elevated);
  color: var(--vp-c-brand-1);
  box-shadow: var(--ys-shadow-sm);
}

.ys-cap-badge {
  font-size: 12px;
  font-weight: 600;
  color: var(--ys-text-2);
  background: rgba(255, 255, 255, 0.72);
  padding: 4px 10px;
  border-radius: 999px;
}

.dark .ys-cap-badge {
  background: rgba(255, 255, 255, 0.08);
  color: #cbd5e1;
}

.ys-cap-card h3 {
  margin: 0;
  font-size: 18px;
  font-weight: 700;
  line-height: 1.35;
  color: var(--ys-text-1);
}

.ys-cap-card p {
  margin: 12px 0 20px;
  font-size: 14px;
  line-height: 1.7;
  color: var(--ys-text-2);
  flex: 1;
}

.ys-carousel-controls {
  display: flex;
  justify-content: center;
  gap: 12px;
  margin-top: 8px;
}

.ys-round-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 40px;
  height: 40px;
  border-radius: 50%;
  border: 1px solid var(--ys-border);
  background: var(--ys-surface-elevated);
  color: var(--ys-text-1);
  cursor: pointer;
  transition: all 0.2s ease;
}

.ys-round-btn:hover {
  border-color: var(--vp-c-brand-1);
  color: var(--vp-c-brand-1);
}

/* ==================== 5. 深炭黑哑光转化收尾区 ==================== */
.ys-dark-band {
  margin-top: 40px;
  padding: 96px 0 88px;
  background: #18181b;
  color: #fafafa;
}

.ys-dark-head {
  text-align: center;
  max-width: 660px;
  margin: 0 auto 44px;
}

.ys-dark-head h2 {
  margin: 0;
  font-size: clamp(28px, 3.8vw, 42px);
  font-weight: 800;
  color: #ffffff;
}

.ys-dark-head p {
  margin: 14px 0 0;
  font-size: 15px;
  line-height: 1.7;
  color: #a1a1aa;
}

.ys-guide-block {
  margin-top: 56px;
  padding-top: 40px;
  border-top: 1px solid rgba(255, 255, 255, 0.1);
}

.ys-guide-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 20px;
}

.ys-guide-head h3 {
  margin: 0;
  font-size: 20px;
  font-weight: 700;
  color: #ffffff;
}

.ys-guide-all {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 13px;
  font-weight: 600;
  color: #38bdf8;
  text-decoration: none;
}

.ys-guide-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 18px;
}

@media (max-width: 760px) {
  .ys-guide-grid {
    grid-template-columns: 1fr;
  }
}

.ys-guide-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 22px;
  border-radius: 18px;
  background: #242429;
  border: 1px solid rgba(255, 255, 255, 0.08);
  text-decoration: none;
  transition: border-color 0.2s, transform 0.2s;
}

.ys-guide-card:hover {
  border-color: rgba(56, 189, 248, 0.45);
  transform: translateY(-2px);
}

.ys-guide-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 36px;
  height: 36px;
  border-radius: 10px;
  background: rgba(56, 189, 248, 0.14);
  color: #38bdf8;
}

.ys-guide-card h4 {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
  color: #fafafa;
}

.ys-guide-card p {
  margin: 0;
  font-size: 13px;
  line-height: 1.65;
  color: #a1a1aa;
}
</style>
