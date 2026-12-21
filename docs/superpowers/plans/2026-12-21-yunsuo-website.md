# 云梭（YunSuo）官网与在线使用文档 实现计划

> **面向 AI 代理的工作者：** 必需子技能：使用 subagent-driven-development（推荐）或 executing-plans 逐任务实现此计划。步骤使用复选框（`- [ ]`）语法来跟踪进度。

**目标：** 在 `deploypilot/website/` 下基于 VitePress 构建云梭（YunSuo）产品官网与完整在线使用文档（覆盖 v0.3.3 全功能），并通过 GitHub Actions 自动部署到 GitHub Pages。

**架构：** 采用独立子目录 `deploypilot/website/` 隔离官网依赖与构建，与桌面端 Tauri 工程互不干扰。首页使用定制化 Vue 3 组件实现现代开发者科技风产品展示与交互式部署流水线演示；文档区使用 VitePress 标准 Markdown + 本地中文全文搜索承载基础指南、进阶功能、下载页与更新日志；通过 `.github/workflows/deploy-pages.yml` 实现推送即自动发布。

**技术栈：** VitePress 1.x、Vue 3、TypeScript、lucide-vue-next、GitHub Actions（GitHub Pages）。

**规格：** [2026-12-21-yunsuo-website-design.md](file:///D:/RG_Projects/dabao-bushu/deploypilot/docs/superpowers/specs/2026-12-21-yunsuo-website-design.md)

## 全局约束

- 所有回复、文档、界面文案均使用简体中文；代码标识符使用英文。
- 官网工程必须完全独立在 `deploypilot/website/`，不得修改 `deploypilot/package.json`。
- VitePress `base` 必须设置为 `'/yunsuo/'`，以适配 `https://rangang.github.io/yunsuo/`。
- 所有下载入口必须同时提供国内加速通道（`https://dl.ggbbx.cn`）与 GitHub Releases（`https://github.com/rangang/yunsuo/releases`），并支持自动获取最新版失败时静默降级至 `0.3.3`。
- 禁止使用 `v0.3.0` 之前已过时的旧截图作为首页主视觉；Logo 使用 `docs/logo/云梭Logo-矢量源稿.svg`。
- 禁止在前端代码中使用 `dangerouslySetInnerHTML` 或 `v-html` 渲染不可信内容。

## 审查重点（Review Focus）

1. **国内加速接口异常或跨域（CORS）失败**：当 `https://dl.ggbbx.cn/latest.json` 超时、返回非 200 或 JSON 结构异常时，页面不得报错崩溃，必须静默降级到内置 `0.3.3` 版本与有效下载链接（已在任务 2 的单元测试覆盖）。
2. **VitePress SSR 构建兼容性**：VitePress 生产构建会在 Node.js 环境中进行 SSR 预渲染，首页与下载组件中访问 `window`/`navigator`（如检测操作系统或 `fetch`）必须放在 `onMounted` 中，不能在顶层 setup 中直接调用（已在任务 2 的 `docs:build` 验证覆盖）。
3. **GitHub Pages 子路径资源加载失败**：`base: '/yunsuo/'` 下，Logo、内部路由链接若写成硬编码根路径且未经过 `withBase()` 或 VitePress 路由处理，会导致线上 404（已在任务 1、2、3 的构建与死链检查覆盖）。
4. **文档内部死链**：侧边栏配置、导航栏或 Markdown 交叉引用路径拼写错误会导致用户点击 404（VitePress `docs:build` 默认开启死链检测，在任务 3 覆盖）。
5. **桌面端工程被意外污染**：新增 `website/` 与修改 `.gitignore` 不得影响 `deploypilot` 根目录的 TypeScript 编译与前端构建（在任务 4 覆盖）。

---

## 文件结构概览

```text
deploypilot/
├── .gitignore                                             # 修改：忽略 VitePress 构建产物与缓存
├── .github/workflows/deploy-pages.yml                     # 创建：GitHub Pages 自动部署工作流
└── website/                                               # 创建：独立官网工程
    ├── package.json                                       # 独立依赖与 scripts
    └── docs/
        ├── public/
        │   └── logo.svg                                   # 复制自 docs/logo/云梭Logo-矢量源稿.svg
        ├── .vitepress/
        │   ├── config.mts                                 # 站点元信息、base、导航、侧边栏、本地搜索
        │   └── theme/
        │       ├── index.ts                               # 主题入口，注册全局组件
        │       ├── custom.css                             # 冰蓝主题配色与明暗适配
        │       ├── utils/
        │       │   ├── releases.ts                        # 版本解析、双通道链接构造与降级逻辑
        │       │   └── releases.test.mjs                  # 版本与链接逻辑单元测试
        │       └── components/
        │           ├── PipelineDemo.vue                   # 交互式一键部署流水线演示组件
        │           ├── DownloadLinks.vue                  # 双平台 + 双通道下载卡片组件
        │           └── HomePage.vue                       # 定制化产品官网首页
        ├── index.md                                       # 首页入口（layout: page）
        ├── download.md                                    # 独立下载页
        ├── changelog.md                                   # 更新日志页
        ├── guide/
        │   ├── getting-started.md                         # 简介与安装
        │   ├── server-setup.md                            # 添加服务器（SSH / 宝塔 API）
        │   ├── project-and-deploy.md                      # 新建项目、部署配置与一键部署
        │   ├── rollback-and-history.md                    # 一键回滚、部署历史与设置
        │   └── faq.md                                     # 常见问题排查
        └── features/
            ├── local-runner.md                            # 本地运行视图
            ├── cli-and-mcp.md                             # CLI & MCP Server
            ├── package-and-export.md                      # 成品包直传与离线打包导出
            ├── monitor-and-logs.md                        # 服务器运行监控与远程日志
            └── config-sharing.md                          # 配置分享、脱敏导入与自动更新
```

---

### 任务 1：搭建 VitePress 工程骨架与主题配置

**文件：**
- 创建：`deploypilot/website/package.json`
- 创建：`deploypilot/website/docs/public/logo.svg`（复制自 `D:\RG_Projects\dabao-bushu\docs\logo\云梭Logo-矢量源稿.svg`）
- 创建：`deploypilot/website/docs/.vitepress/config.mts`
- 创建：`deploypilot/website/docs/.vitepress/theme/index.ts`
- 创建：`deploypilot/website/docs/.vitepress/theme/custom.css`
- 修改：`deploypilot/.gitignore`

- [ ] **步骤 1：创建 `website/package.json` 并复制矢量 Logo**
  - `package.json` 设置 `"type": "module"`，脚本包含 `docs:dev`、`docs:build`、`docs:preview`、`test`（运行 `node --test`），依赖 `vitepress`、`vue`、`lucide-vue-next`。
  - 复制新版矢量 Logo 到 `deploypilot/website/docs/public/logo.svg`。

- [ ] **步骤 2：配置 `.vitepress/config.mts` 与冰蓝主题样式**
  - 设置 `base: '/yunsuo/'`、`lang: 'zh-CN'`、`title: '云梭 YunSuo'`、`description: '一键打包部署桌面工具 —— 让发版像穿梭一样快'`。
  - 配置 `head` favicon 指向 `/yunsuo/logo.svg`。
  - 配置顶部导航（首页、使用指南、进阶功能、下载、更新日志、GitHub 社交链接）、完整侧边栏（`/guide/` 与 `/features/` 两组）、中文界面的 `search: { provider: 'local' }`、`docFooter`、`outline`、`lastUpdated` 等。
  - 在 `custom.css` 中定义冰蓝主色系（`--vp-c-brand-1` 等）以及亮/暗模式适配样式。
  - 在 `deploypilot/.gitignore` 末尾追加忽略 `website/docs/.vitepress/dist/` 与 `website/docs/.vitepress/cache/`。

- [ ] **步骤 3：安装依赖并验证骨架**
  - 运行：`npm --prefix D:\RG_Projects\dabao-bushu\deploypilot\website install`
  - 预期：依赖安装成功并生成 `website/package-lock.json`。

---

### 任务 2：实现版本下载解析工具与定制官网首页组件

**文件：**
- 创建：`deploypilot/website/docs/.vitepress/theme/utils/releases.ts`
- 创建：`deploypilot/website/docs/.vitepress/theme/utils/releases.test.mjs`
- 创建：`deploypilot/website/docs/.vitepress/theme/components/PipelineDemo.vue`
- 创建：`deploypilot/website/docs/.vitepress/theme/components/DownloadLinks.vue`
- 创建：`deploypilot/website/docs/.vitepress/theme/components/HomePage.vue`
- 修改：`deploypilot/website/docs/.vitepress/theme/index.ts`
- 创建：`deploypilot/website/docs/index.md`

- [ ] **步骤 1：编写 `releases.test.mjs` 单元测试**
  - 断言 `buildDownloadAssets('0.3.3')` 生成的 Windows / macOS 桌面端和 CLI 下载链接同时包含 `https://dl.ggbbx.cn/releases/download/v0.3.3/...` 和 `https://github.com/rangang/yunsuo/releases/download/v0.3.3/...`，且文件名严格匹配 `YunSuo_0.3.3_x64-setup.exe`、`YunSuo_0.3.3_universal.dmg`、`yunsuo-cli_0.3.3_x64.exe`、`yunsuo-cli_0.3.3_macos-universal.tar.gz`。
  - 断言 `parseVersionFromManifest({ version: 'v0.3.4' })` 返回 `'0.3.4'`，非法输入返回 `null`。
  - 断言 `fetchLatestVersion(mockFailingFetch)` 在网络异常或超时时静默返回 `DEFAULT_VERSION`（`'0.3.3'`）且 `isFallback: true`。

- [ ] **步骤 2：运行测试验证失败**
  - 运行：`npm --prefix D:\RG_Projects\dabao-bushu\deploypilot\website test`
  - 预期：FAIL（模块尚未实现）。

- [ ] **步骤 3：实现 `releases.ts` 并通过单元测试**
  - 导出常量 `DEFAULT_VERSION = '0.3.3'`、`GITHUB_RELEASES_URL`、`ACCELERATED_MANIFEST_URL = 'https://dl.ggbbx.cn/latest.json'`。
  - 导出函数 `parseVersionFromManifest`、`buildDownloadAssets`、`fetchLatestVersion`。
  - 运行：`npm --prefix D:\RG_Projects\dabao-bushu\deploypilot\website test`
  - 预期：全部 PASS。

- [ ] **步骤 4：实现 `PipelineDemo.vue`、`DownloadLinks.vue`、`HomePage.vue` 与 `index.md`**
  - `PipelineDemo.vue`：交互式部署流水线演示组件（支持切换「前端项目 / Java 后端」场景与「重新演示」按钮，依次流转 7 个阶段并滚动输出真实风格的构建/上传/健康检查日志）。
  - `DownloadLinks.vue`：在 `onMounted` 中调用 `fetchLatestVersion()` 动态更新版本号，展示 Windows & macOS 桌面端和 `yunsuo-cli` 双通道（国内加速 + GitHub Releases）下载卡片，自动高亮访客当前操作系统。
  - `HomePage.vue`：完整产品官网首页（Hero 主视觉 + `PipelineDemo`、六大核心能力 Bento Grid、AI Agent MCP 一键复制配置区块、三步上手指引、`DownloadLinks` 下载区、页脚）；所有内部链接均使用 VitePress `withBase()`。
  - 在 `theme/index.ts` 中全局注册 `HomePage` 和 `DownloadLinks`，在 `docs/index.md` 使用 `layout: page` 渲染 `<HomePage />`。

---

### 任务 3：编写完整在线使用说明、下载页与更新日志

**文件：**
- 创建：`deploypilot/website/docs/download.md`
- 创建：`deploypilot/website/docs/changelog.md`
- 创建：`deploypilot/website/docs/guide/getting-started.md`
- 创建：`deploypilot/website/docs/guide/server-setup.md`
- 创建：`deploypilot/website/docs/guide/project-and-deploy.md`
- 创建：`deploypilot/website/docs/guide/rollback-and-history.md`
- 创建：`deploypilot/website/docs/guide/faq.md`
- 创建：`deploypilot/website/docs/features/local-runner.md`
- 创建：`deploypilot/website/docs/features/cli-and-mcp.md`
- 创建：`deploypilot/website/docs/features/package-and-export.md`
- 创建：`deploypilot/website/docs/features/monitor-and-logs.md`
- 创建：`deploypilot/website/docs/features/config-sharing.md`

- [ ] **步骤 1：编写基础使用指南（5 篇）**
  - 基于 `deploypilot/docs/usage.md`、`README.md` 与 `CHANGELOG.md` 整理并更新至 v0.3.3：
    - `getting-started.md`：产品定位、双平台安装（含 macOS 未签名放行方法）、目标服务器前置要求。
    - `server-setup.md`：SSH（密码/私钥）与宝塔面板 API 模式（开启 API、IP 白名单、安全入口地址、自签名证书）与系统凭据保险箱说明。
    - `project-and-deploy.md`：新建项目（自动深度探测 `package.json` / `pom.xml` / `build.gradle`）、项目克隆、多环境部署配置、一键部署流水线与生产环境二次确认。
    - `rollback-and-history.md`：一键回滚（项目页与历史页双入口）、保留份数、部署历史统计、日志落盘与导出、全局设置（主题、托盘、通知、免打扰、脱敏）。
    - `faq.md`：汇总宝塔连接/证书/白名单/计划任务超时、SSH 依赖、macOS 拦截、凭据安全、Maven 探测与旧产物冲突等高频排查问题。

- [ ] **步骤 2：编写进阶功能指南（5 篇）**
  - `local-runner.md`：本地运行视图（轻量替代 IDEA Services）、Maven 多模块扫描、分组并发启停、双栈端口冲突一键释放、Git 指纹检测与旧 `target` 自动清理、「复制报错给 AI」智能堆栈提取。
  - `cli-and-mcp.md`：`yunsuo-cli` 下载与命令行用法、Cursor / Claude Code / Antigravity 的 stdio MCP JSON 配置、全部 MCP 工具清单与生产环境 `confirm_prod` 安全护栏。
  - `package-and-export.md`：成品包直传（`.zip`/`.tar.gz`/`.tgz`/`.jar` 拖放换包、跳过构建直发、单层目录剥离与原子回滚）与离线仅打包导出闭环。
  - `monitor-and-logs.md`：服务器运行监控（CPU/内存/磁盘/负载实时遥测、进程智能分类与受控运维、防失联边界）与统一远程日志抽屉（`tail -f` 独立 SSH 流式日志、自动嗅探、大文件保护）。
  - `config-sharing.md`：`.yunsuo.json` 分享包与剪贴板一键分享/导入、自动脱敏机制（剔除 `server_id`、凭据、本机路径与敏感环境变量），以及应用内自动更新与国内加速通道说明。

- [ ] **步骤 3：编写 `download.md` 与 `changelog.md`**
  - `download.md`：内嵌 `<DownloadLinks showCli />`，附 Windows/macOS 安装说明与 CLI 配置说明。
  - `changelog.md`：完整同步根目录 `CHANGELOG.md` 的版本演进记录。

- [ ] **步骤 4：运行 VitePress 生产构建验证全站与死链检查**
  - 运行：`npm --prefix D:\RG_Projects\dabao-bushu\deploypilot\website run docs:build`
  - 预期：构建成功，0 报错、0 死链，生成 `website/docs/.vitepress/dist/`。

---

### 任务 4：配置 GitHub Pages 自动部署工作流与端到端验证

**文件：**
- 创建：`deploypilot/.github/workflows/deploy-pages.yml`

- [ ] **步骤 1：创建 GitHub Pages 自动部署工作流**
  - 触发条件：`push` 到 `main` 分支（路径 `website/**`、`.github/workflows/deploy-pages.yml`）+ `workflow_dispatch`。
  - 权限：`contents: read`、`pages: write`、`id-token: write`；并发组 `pages`。
  - 使用 `actions/checkout@v4`、`actions/setup-node@v4`（Node 20，缓存 `website/package-lock.json`）、在 `website/` 目录执行 `npm ci && npm run docs:build`、通过 `actions/configure-pages@v5`、`actions/upload-pages-artifact@v3`、`actions/deploy-pages@v4` 发布 `website/docs/.vitepress/dist`。

- [ ] **步骤 2：端到端完整验证**
  - 运行官网单元测试：`npm --prefix D:\RG_Projects\dabao-bushu\deploypilot\website test`
  - 运行官网生产构建：`npm --prefix D:\RG_Projects\dabao-bushu\deploypilot\website run docs:build`
  - 运行桌面端原有构建校验（确认零污染）：`npm --prefix D:\RG_Projects\dabao-bushu\deploypilot run build`
  - 检查 `git -C D:\RG_Projects\dabao-bushu\deploypilot status -sb`，确认所有变更清晰、无临时垃圾文件。
