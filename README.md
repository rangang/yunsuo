# 云梭（YunSuo）

[简体中文](./README.md) · [English](./README_EN.md)

一键打包部署桌面工具 —— 让发版像穿梭一样快。

面向「AI Agent 开发完顺手部署」场景的轻量级桌面 CI/CD：配置一次，之后每次发版点一个按钮，自动完成 **构建 → 打包 → SFTP 上传 → 备份 → 原子替换 → 重启 → 健康检查**，失败可一键回滚。

📖 **[使用教程](./docs/usage.md)**（安装 → 配服务器 → 一键部署，10 分钟上手） · [更新日志](./CHANGELOG.md) · [下载](https://github.com/rangang/yunsuo/releases)

## 功能特性

- **项目管理**：自动识别前端（package.json）/ Java（pom.xml / build.gradle）项目，Maven 自动探测（PATH / MAVEN_HOME / IDEA 内置）
- **服务器管理**：SSH 密码 / 私钥认证，连接测试；**宝塔面板 API 模式（无需 SSH）**：面板设置开启 API 接口 + IP 白名单即可部署；凭据存 Windows 凭据管理器，数据库不落明文
- **一键部署流水线**：构建日志实时流式输出（UTF-8/GBK 自适应）、产物打包、SFTP 分块上传（进度/速度）、远程备份 + 原子替换 + 重启、健康检查
- **多环境**：项目 × 服务器 × 环境三维配置，生产环境部署二次确认
- **一键回滚**：保留最近 N 份备份，面板/历史页均可回滚
- **部署历史**：完整记录 + 日志落盘 + 导出，成功率/耗时统计
- **本地运行视图（轻量替代 IDEA Services）**：Maven 多模块一键扫描导入、多微服务并发分组启停、双栈端口占用检测与一键释放、60ms 流式日志检索，支持「复制报错给 AI」智能提取真实异常堆栈
- **CLI & MCP Server**：内置 `yunsuo-cli`，与桌面端共享本地数据库与系统凭据库，支持 Cursor / Claude Code / Antigravity 等 AI Agent 通过 MCP 直接触发构建、部署与回滚（生产环境默认二次确认护栏）
- **桌面通知 / 托盘 / 开机自启 / 深浅主题 / 日志脱敏**

## 技术栈

| 层 | 技术 |
|---|---|
| 桌面框架 | Tauri 2 |
| 后端 | Rust（russh / russh-sftp / tokio / rusqlite / keyring） |
| 前端 | Vue 3 + TypeScript + Pinia + Vite |
| 安装包 | NSIS（简体中文） |

## 开发

环境要求：Node.js 18+、Rust（MSVC 工具链）、VS Build Tools（C++ 工作负载）。

```bash
npm install
npm run tauri dev    # 开发运行
npm run build        # 前端类型检查 + 构建
npm run tauri build  # 打 NSIS 安装包
```

浏览器调试模式：`npm run dev`（不依赖 Rust，内置 mock 数据）。

## 目录结构

```
src/            Vue 前端（视图/组件/IPC/状态）
src-tauri/      Rust 后端
  src/
    builder.rs    本地构建执行器（流式日志、进程树取消）
    pipeline.rs   部署流水线状态机
    scripts.rs    远程部署/回滚脚本生成
    ssh.rs        SSH/SFTP（russh）
    store.rs      SQLite 存储与迁移
    vault.rs      凭据保险箱（keyring）
    commands.rs   Tauri IPC 命令
```

## AI Agent 接入（CLI & MCP Server）

云梭提供独立控制台二进制 `yunsuo-cli`（与桌面端共享同一份 SQLite 配置库与系统凭据保险箱，无需重复填密码/密钥）：

```bash
# 编译 CLI / MCP Server
cargo build --manifest-path yunsuo-cli/Cargo.toml --target-dir src-tauri/target --release

# 命令行直接部署
yunsuo-cli list-projects
yunsuo-cli deploy --project "我的项目" --env test
```

在 Cursor / Claude Code / Windsurf 的 MCP 配置中添加：

```json
{
  "mcpServers": {
    "yunsuo": {
      "command": "/path/to/yunsuo-cli",
      "args": ["mcp"]
    }
  }
}
```

可用 MCP 工具：`list_projects`、`list_servers`、`list_environments`、`deploy`、`rollback`、`list_history`。标记为生产环境（`is_prod=true`）的目标默认会被安全拦截，需先向用户确认后传入 `confirm_prod: true` 才会执行。

## 下载安装

前往 [Releases](https://github.com/rangang/yunsuo/releases) 下载最新安装包：

- **Windows 10/11 x64**：`YunSuo_*_x64-setup.exe`（NSIS 简体中文）
- **macOS 10.15+**：`YunSuo_*_universal.dmg`（Intel / Apple Silicon 通用；未签名应用首次打开请右键 → 打开）

推送 `v*` tag 后 GitHub Actions 自动构建双平台安装包并发布 Release。

## License

[MIT](./LICENSE)