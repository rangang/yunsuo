# 下载云梭（YunSuo）

云梭基于 **MIT 协议免费开源**，提供 **Windows** 与 **macOS** 桌面客户端，以及独立的命令行与 AI Agent MCP Server 二进制 `yunsuo-cli`。

<DownloadLinks showCli />

---

## 安装提示

- **Windows 10 / 11 (x64)**：
  - 使用 NSIS 简体中文安装向导，一般系统已自带 WebView2 运行时；若缺失安装器会自动引导安装。
- **macOS 10.15+ (Intel / Apple Silicon 通用)**：
  - 双击 `.dmg` 并将「云梭」拖入「应用程序」。
  - 首次打开若被系统拦截，请在「应用程序」中**右键云梭 → 打开**，或在终端执行：
    ```bash
    xattr -cr /Applications/云梭.app
    ```
- **下载通道说明**：
  - **国内加速下载**：通过自建 Cloudflare Workers 通道（`dl.ggbbx.cn`）代理分发 GitHub Releases 原始构建产物，与官方发布文件完全一致。
  - **GitHub 直连**：直接从 `https://github.com/rangang/yunsuo/releases` 下载。

---

## 下一步

- 第一次使用？阅读 [10 分钟快速上手教程](/guide/getting-started)
- 想让 Cursor / Claude Code 帮你发版？阅读 [CLI & MCP Server 接入指南](/features/cli-and-mcp)
- 想了解近期新特性？查看 [更新日志](/changelog)
