# 云梭（YunSuo）官网与在线使用文档设计方案

- **日期**：2026-12-21
- **适用版本**：v0.3.3 及后续版本
- **仓库地址**：`https://github.com/rangang/yunsuo`
- **默认部署地址**：`https://rangang.github.io/yunsuo/`（GitHub Pages 免费托管）

---

## 1. 意图与背景

云梭（YunSuo）是一款基于 Tauri 2 + Rust + Vue 3 打造的轻量级一键打包部署桌面工具，面向开发者与「AI Agent 开发完顺手部署」场景。

目前产品已经迭代到 `v0.3.3`，拥有一键部署流水线、宝塔面板 API 模式、本地运行视图（轻量替代 IDEA Services）、CLI & MCP Server、成品包直传与离线打包、服务器监控与远程日志工作台、配置分享与自动更新等完整能力，但对外展示仅依赖 GitHub `README.md` 和早期的 `docs/usage.md`（未覆盖 v0.2.1–v0.3.3 的核心新功能）。

本次需要建设一个**集产品功能介绍与完整使用说明于一体的官方网站**，并实现**零成本自动化部署到 GitHub Pages**，让从社区文章、GitHub 或朋友分享进入的用户，能够快速理解云梭的价值、下载对应平台安装包，并按文档完成从零上手到进阶使用的全流程。

---

## 2. 目标、非目标与反目标

### 目标
1. **清晰传达产品价值**：首页用直观的视觉结构讲清楚云梭“是什么、解决什么痛点、有哪些核心能力”，并突出与 AI Agent（MCP）结合的差异化亮点。
2. **顺畅的下载体验**：首页与下载页提供 Windows / macOS 双平台安装包与 `yunsuo-cli` 下载入口，同时支持**国内加速通道（`dl.ggbbx.cn`）**与 **GitHub Releases**，自动探测最新版本并在接口不可用时优雅降级。
3. **完整、好查的在线使用说明**：将现有 `docs/usage.md` 升级并拆分为结构清晰的章节文档，全面覆盖截至 `v0.3.3` 的全部核心与进阶功能，提供侧边栏导航、页面大纲、中文全文搜索和代码块一键复制。
4. **低维护成本与全自动发布**：官网代码独立放在仓库 `website/` 子目录中，不污染桌面端依赖与构建；配置 GitHub Actions 工作流，在 `main` 分支更新 `website/` 时自动构建并部署到 GitHub Pages。

### 非目标
- 本期不做英文多语言站点（仅简体中文，后续可基于 VitePress i18n 扩展）。
- 不搭建独立后端服务、用户账号系统、评论系统或埋点统计后台。
- 不替换或改动现有的 Tauri 桌面端源码与自动发版工作流（`.github/workflows/release.yml`）。

### 反目标
- **避免过度堆砌旧截图**：`docs/效果图/` 中的截图产出于 `v0.3.0` UI 全面重构之前，直接大面积使用会误导用户认为界面老旧；首页核心展示应优先采用定制交互式/矢量示意图与清晰的组件化演示，避免视觉割裂。
- **避免写死单一下载渠道**：仅放 GitHub 链接会导致国内用户下载失败；仅放单一加速链接在域名异常时会断链，必须提供双通道与降级兜底。
- **避免维护割裂**：官网依赖必须与桌面端根目录 `package.json` 隔离，确保桌面端 `npm ci` 和 Tauri 打包不受影响。

---

## 3. 实现方案选型

前期对比了两种方案：

| 方案 | 架构说明 | 优点 | 取舍 |
|---|---|---|---|
| **方案 A：VitePress 官网 + 文档一体站（已选定）** | 在 `deploypilot/website/` 下使用 VitePress，首页采用自定义 Vue 组件做产品官网，文档页用 Markdown 编写并享受开箱即用的文档体系 | 与桌面端同属 Vue 3 + Vite + TS 生态；自带侧边栏、大纲、中文全文搜索、深浅主题、代码高亮；后续维护只需改 Markdown | 文档页沿用标准文档阅读框架，视觉自由度略低于纯手写站点（但首页完全可定制） |
| **方案 B：纯定制 React + TypeScript 静态站** | 使用 React + Vite + Tailwind CSS 从零搭建首页与文档页 | 全站视觉与交互 100% 自由定制 | 需自建 Markdown 解析、目录锚点、全文搜索与文档路由，后续每次新增功能文档维护成本高 |

**最终选定方案 A（VitePress）**，兼顾首页产品展示质感与使用说明的可读性、可搜索性和长期维护效率。

---

## 4. 站点信息架构与内容规划

### 4.1 顶部导航栏
- **品牌标识**：新版冰蓝云梭矢量 Logo（复用 `docs/logo/云梭Logo-矢量源稿.svg`）+ 「云梭 YunSuo」
- **导航项**：
  - `首页` (`/`)
  - `使用指南` (`/guide/getting-started`)
  - `进阶功能` (`/features/local-runner`)
  - `下载` (`/download`)
  - `更新日志` (`/changelog`)
  - `GitHub` 外链（`https://github.com/rangang/yunsuo`）
- **工具栏**：内置中文全文搜索框、深浅主题切换开关

### 4.2 定制化首页（Landing Page）
首页采用自定义布局（`layout: page`），整体视觉围绕新版冰蓝矢量 Logo 打造**清爽开发者科技风**（支持亮色/暗色双主题），包含以下核心区块：

1. **Hero 主视觉区**
   - 版本胶囊徽章（如 `v0.3.3 最新版 · 免费开源 · Windows & macOS`）
   - 主标题与副标题：「让发版像穿梭一样快 —— 面向开发者与 AI Agent 的轻量级一键打包部署桌面工具」
   - 主 CTA 按钮：**立即下载**（跳转下载区或直接触发当前系统推荐安装包）、**快速上手**（跳转 `/guide/getting-started`）、**GitHub 仓库**
   - 右侧/下方主视觉展示：**交互式一键部署流水线演示卡片**（可视化展示 `本地构建 → 产物打包 → 上传 → 备份 → 原子替换 → 重启 → 健康检查` 各阶段状态与模拟流式日志，让访客一眼看懂核心工作流）
2. **核心能力全景（Bento Grid 网格）**
   - 一键部署与原子回滚（SSH / SFTP + 宝塔面板 API 免 SSH 模式）
   - 本地运行视图（轻量替代 IDEA Services、Maven 多模块扫描、端口一键释放、复制报错给 AI）
   - CLI & MCP Server（Cursor / Claude Code / Antigravity 直接触发部署，生产环境默认二次确认护栏）
   - 成品包直传与离线导出（支持 `.zip`/`.tar.gz`/`.jar` 免构建直发与离线交付闭环）
   - 服务器监控与远程日志（CPU/内存/磁盘遥测、进程启停、SSH 流式 `tail -f` 日志工作台）
   - 安全与团队协作（系统凭据保险箱不落明文、配置脱敏分享 `.yunsuo.json`、应用内自动更新）
3. **AI Agent 接入演示区块**
   - 左侧说明 `yunsuo-cli` 与桌面端共享 SQLite 配置库和系统凭据库，无需重复配置密码。
   - 右侧展示可直接一键复制的 MCP 配置 JSON（Cursor / Claude Code / Antigravity 通用）及可用 MCP 工具清单。
4. **快速上手三步走**
   - 第 1 步：添加服务器（SSH 或宝塔 API）
   - 第 2 步：导入项目（自动探测前端 / Java 构建命令与产物路径）
   - 第 3 步：点击部署（实时流式日志 + 失败一键回滚）
5. **双平台下载卡片 + 页脚**
   - Windows 10/11 (x64) 与 macOS (Intel / Apple Silicon 通用) 下载卡片，提供「国内加速下载」与「GitHub Releases」双按钮，以及 macOS 首次打开提示。
   - 页脚注明 MIT 开源协议、仓库链接与反馈入口。

### 4.3 在线使用说明文档结构

```text
website/docs/
├── index.md                         # 定制首页（引入自定义 Home 组件）
├── download.md                      # 专门的下载页（桌面端 + yunsuo-cli + 加速/GitHub 双通道 + 安装说明）
├── changelog.md                     # 更新日志（同步自根目录 CHANGELOG.md，结构化展示各版本变更）
├── guide/                           # 基础使用指南（10 分钟上手）
│   ├── getting-started.md           # 简介与安装（Windows / macOS / 服务器前置要求）
│   ├── server-setup.md              # 添加服务器（SSH 密码/私钥 & 宝塔面板 API 模式）
│   ├── project-and-deploy.md        # 新建项目、部署配置与一键部署
│   ├── rollback-and-history.md      # 一键回滚、部署历史与日志导出
│   └── faq.md                       # 常见问题排查（SSH、宝塔白名单、macOS 拦截、Maven 探测等）
└── features/                        # 进阶功能指南（覆盖 v0.2.1 - v0.3.3）
    ├── local-runner.md              # 本地运行视图（多微服务启停、Maven 旧产物清理、复制报错给 AI）
    ├── cli-and-mcp.md               # CLI & MCP Server（AI Agent 接入配置与生产护栏）
    ├── package-and-export.md        # 成品包直传与离线打包导出
    ├── monitor-and-logs.md          # 服务器运行监控与远程日志工作台
    └── config-sharing.md            # 配置分享、脱敏导入与自动更新
```

---

## 5. 技术架构与部署设计

### 5.1 目录与依赖隔离
- 官网工程独立位于 `deploypilot/website/`，拥有独立的 `package.json`、`package-lock.json` 和 `.vitepress/` 配置。
- **不修改** `deploypilot/package.json` 的任何依赖，避免影响 Tauri 构建速度和体积。
- 在 `deploypilot/.gitignore` 中补充忽略 `website/docs/.vitepress/dist` 和 `website/docs/.vitepress/cache`。

### 5.2 VitePress 核心配置
- `base: '/yunsuo/'`：适配 GitHub Pages 项目站路径 `https://rangang.github.io/yunsuo/`（若未来绑定自定义域名，仅需改为 `'/'`）。
- `lang: 'zh-CN'`，启用 VitePress 内置本地搜索（`search: { provider: 'local' }`），支持中文分词检索与快捷键 `Ctrl+K`。
- 静态资源：将 `docs/logo/云梭Logo-矢量源稿.svg` 复制到 `website/docs/public/logo.svg` 作为导航栏图标与浏览器 favicon。
- 主题定制：在 `website/docs/.vitepress/theme/` 中定义自定义 CSS 变量（冰蓝主色系、字体栈、卡片阴影与暗色适配），注册首页定制 Vue 组件及下载版本动态组件。

### 5.3 下载链接动态解析与降级策略
- 编写轻量前端工具/组件 `DownloadLinks.vue`：
  - 默认内置当前最新版本号 `0.3.3` 与标准安装包文件名模板（与 `.github/workflows/release.yml` 一致）：
    - Windows：`YunSuo_${version}_x64-setup.exe`
    - macOS：`YunSuo_${version}_universal.dmg`
    - CLI Windows：`yunsuo-cli_${version}_x64.exe`
    - CLI macOS：`yunsuo-cli_${version}_macos-universal.tar.gz`
  - 页面加载后异步尝试读取 `https://dl.ggbbx.cn/latest.json` 获取实时最新版本号（超时 3 秒）；若获取成功则自动更新所有下载按钮的版本号与直链，若失败（如 CORS 或网络波动）则静默回退到内置版本及 GitHub Releases 最新页链接，保证按钮永远可用。

### 5.4 GitHub Pages 自动部署工作流
新增 `.github/workflows/deploy-pages.yml`：
- **触发条件**：
  - 推送到 `main` 分支且变更涉及 `website/**` 或 `.github/workflows/deploy-pages.yml`
  - 支持 `workflow_dispatch` 手动触发
- **权限配置**：`contents: read`、`pages: write`、`id-token: write`
- **构建与发布步骤**：
  1. `actions/checkout@v4`
  2. `actions/setup-node@v4`（Node 20，缓存 `website/package-lock.json`）
  3. 在 `website/` 目录执行 `npm ci && npm run docs:build`
  4. `actions/configure-pages@v5`
  5. `actions/upload-pages-artifact@v3`（上传 `website/docs/.vitepress/dist`）
  6. `actions/deploy-pages@v4` 发布到 GitHub Pages

> **一次性手动开启说明**：代码推送到 GitHub 后，只需在仓库 `Settings → Pages → Build and deployment → Source` 选择 **GitHub Actions**，之后所有更新均全自动发布。

---

## 6. 留给实现阶段决定的细节

以下细节由实现阶段按最佳实践自行敲定，无需提前锁死：
- 首页各区块的具体响应式断点、间距、微交互动画节奏与 SVG 图标选型（可使用 `lucide-vue-next` 或内联 SVG）。
- 文档各页面中的提示框（`::: tip` / `::: warning`）、表格排版与示例命令细节（需严格与源码及 `CHANGELOG.md` 保持一致）。
- `DownloadLinks.vue` 的内部状态封装与错误静默处理实现。
