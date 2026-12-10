# 更新日志

本文件记录云梭每个版本的变更。发布新版本时，GitHub Actions 会自动提取对应版本一节作为 Release 说明。

格式参考 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本号遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

## [0.2.2] - 2026-12-10

### 新增

- **本地运行 Maven 旧产物自动预防与一键修复**：
  - 启动前自动读取 `.git/HEAD` 指纹，检测到分支切换或提交变化时自动清理对应模块的 `target` 目录
  - 同分支增量启动时毫秒级自动清理 `target/classes` 中已从源码删除的孤儿资源文件（如旧 `Mapper.xml` / `yml` / `properties`），避免 MyBatis 解析残留文件报 `ClassNotFoundException`
  - 异常退出智能识别旧编译产物残留，日志区顶部自动弹出警告条并提供 **「清理 target 并重启」** 一键修复；Maven 服务操作栏常驻 **「清理并启动 / 清理并重启」** 按钮
- **项目克隆**：支持基于已有项目一键克隆新项目，并按需复制原项目的全部环境部署配置（`deploy_profile`）

### 优化

- **部署进度全局持久化**：将部署流水线状态与实时日志提升至全局 Store（`deploy.ts`），在部署过程中切换侧边栏视图不中断、不丢失日志与进度
- 删除项目时自动级联清理关联的部署配置记录

## [0.2.1] - 2026-12-08

### 新增

- **独立命令行工具与标准 MCP Server（`yunsuo-cli`）**：与桌面端共享本地 SQLite 配置库与系统凭据保险箱（Windows 凭据管理器 / macOS 钥匙串），支持 Cursor、Claude Code、Antigravity 等 AI Agent 通过标准 stdio MCP 协议直接调用 `list_projects`、`list_servers`、`list_environments`、`deploy`、`rollback`、`list_history`
- **AI 生产环境安全护栏**：`deploy` 与 `rollback` 在命中生产环境（`is_prod=true`）时默认拦截，需经人工确认并显式传入 `confirm_prod=true` 方可执行；同名项目或同名服务器自动拦截并提示改用数字 ID，防止误发
- **GitHub Actions 双平台自动发布 CLI**：推送 `v*` tag 自动构建并上传 Windows x64（`yunsuo-cli_*_x64.exe`）与 macOS Universal（`yunsuo-cli_*_macos-universal.tar.gz`）

### 文档

- 新增英文主页 [README_EN.md](./README_EN.md)，补充 CLI / MCP Server 接入与本地运行视图说明

## [0.2.0] - 2026-12-08

### 新增

- **本地运行视图（轻量替代 IDEA Services 面板）**：无需打开高内存占用的 IDEA，直接在云梭内启动、停止、重启与查看本地后端微服务及前端开发服务
- **Maven 多模块一键扫描导入**：选择父项目根目录，自动递归识别可启动的 Spring Boot 微服务子模块与默认端口，支持去重防重复导入、批量配置分组 / Spring Profile / JVM 参数及 `-am` 前置编译命令
- **多微服务并发运行与分组管理**：按仓库分组展示服务状态灯与端口，支持单服务「编译并启动 / 编译并重启」、多分组整组启停与全部启停
- **实时日志控制台**：支持 60ms 批量流式日志推送、关键词搜索、WARN+/ERROR 级别筛选、自动滚底 / 一键回到底部、**「✦ 复制报错给 AI」** 智能提取真实异常堆栈
- **开发防坑与诊断**：支持启动前双栈端口占用检测与一键释放（Windows `netstat` / macOS `lsof` 精准监听过滤）、自动注入 `-Dfile.encoding=UTF-8` 避免 Windows 下 Nacos/YAML 中文配置解析异常、常见失败自动输出中文诊断提示、可选 JDWP 远程调试端口
- **跨平台安全退出回收**：Windows 关闭与 macOS `Cmd+Q` / Dock 退出时自动清理全部子进程树，不留残留 Java 进程

### 优化

- 禁用 WebView 默认浏览器右键菜单，弹窗点击遮罩空白区不误关闭
- 修复部署历史页表格结构警告

## [0.1.13] - 2026-11-25

### 修复

- macOS 本地构建：修复桌面端找不到 npm 环境导致前端项目构建失败的问题
- macOS 凭据持久化：宝塔 API 密钥与 SSH 凭据正确存入 macOS 钥匙串，重启应用后不再丢失

## [0.1.12] - 2026-11-25

### 新增

- **宝塔面板 API 部署模式（无需 SSH）**：面板开启 API 接口 + IP 白名单即可部署；支持自签证书、面板地址含安全入口
- 服务器管理支持 SSH / 宝塔两种连接类型，宝塔卡片展示面板地址与连接状态
- 宝塔模式部署配置提供默认重启命令，无需 sudo 相关配置

### 修复

- 宝塔远程执行改用 StartTask 触发（set_execute_script 在宝塔 11.x 不触发执行），超时错误附原始日志诊断
- 宝塔任务日志未生成时（「当前日志为空」）继续轮询而非报错中断
- 浏览器调试模式部署/回滚事件参数名对齐，修复日志流不显示

### 优化

- 服务器卡片内容区吸底对齐，多卡片视觉一致

## [0.1.11] - 2026-11-23

### 新增

- macOS 适配：钥匙串凭据存储、平台路径与命令适配
- GitHub Actions 双平台自动构建：推送 `v*` tag 自动发布 Windows x64 安装包与 macOS universal（Intel / Apple Silicon 通用）dmg

## [0.1.10] - 2026-11-23

### 新增

- 首个公开版本：一键打包部署桌面工具（Tauri 2 + Rust + Vue 3）
- 项目管理：前端 / Java 自动识别，Maven 自动探测
- 服务器管理：SSH 密码 / 私钥认证，连接测试，凭据存系统凭据管理器
- 部署流水线：构建日志实时流式输出（UTF-8/GBK 自适应）、SFTP 分块上传、远程备份 + 原子替换 + 重启、健康检查
- 多环境配置、生产环境二次确认、一键回滚、部署历史与日志导出
- 桌面通知 / 托盘 / 开机自启 / 深浅主题 / 日志脱敏
- MIT 开源许可证