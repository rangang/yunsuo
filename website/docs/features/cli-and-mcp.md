# CLI & MCP Server（AI Agent 接入）

云梭提供独立的控制台二进制 **`yunsuo-cli`**，与桌面客户端**共享同一份本地 SQLite 配置库与系统凭据保险箱**。

这意味着你只需在桌面端配好一次服务器和项目，就能直接在终端里或让 **Cursor、Claude Code、Antigravity、Windsurf** 等 AI Agent 通过标准 MCP 协议帮你完成构建、部署和回滚——全程无需把密码或私钥暴露给大模型。

---

## 1. 获取 `yunsuo-cli`

- **直接下载预编译版**：前往 [下载页](/download) 下载对应平台的 `yunsuo-cli`（Windows 为 `yunsuo-cli_*_x64.exe`，macOS 为 `yunsuo-cli_*_macos-universal.tar.gz`），解压后放到固定目录即可。
- **或从源码编译**：
  ```bash
  cargo build --manifest-path yunsuo-cli/Cargo.toml --target-dir src-tauri/target --release
  ```

---

## 2. 命令行直接使用

```bash
# 查看已配置的项目列表
yunsuo-cli list-projects

# 一键部署指定项目的测试环境
yunsuo-cli deploy --project "我的项目" --env test
```

---

## 3. 配置为 AI Agent 的 MCP Server

在 Cursor、Claude Code、Antigravity 或 Windsurf 的 MCP 配置文件（如 `mcp.json`）中添加：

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

> Windows 用户请填写 `yunsuo-cli.exe` 的完整路径，例如 `C:\\Tools\\yunsuo-cli.exe`。

---

## 4. 可用 MCP 工具清单

接入后，AI Agent 可自动发现并调用以下 6 个标准工具：

| 工具名 | 作用 |
|---|---|
| `list_projects` | 列出桌面端已配置的全部项目 |
| `list_servers` | 列出已配置的全部服务器（仅返回脱敏元信息，不含密码/密钥） |
| `list_environments` | 查询指定项目下已配置的环境与部署目标 |
| `deploy` | 触发指定项目与环境的完整构建/打包/部署流水线（支持成品包与跳过构建） |
| `rollback` | 将目标环境一键原子回滚至上一备份版本 |
| `list_history` | 查询最近部署与回滚记录及状态 |

---

## 5. AI 生产环境安全护栏

为防止 AI Agent 在对话中误操作线上生产服务，云梭在服务端内置了两道硬性护栏：

1. **生产环境默认拦截**：当 `deploy` 或 `rollback` 命中标记为生产环境（`is_prod = true`）的目标时，MCP 会自动拦截并要求 AI 先向你确认；只有显式传入 `confirm_prod: true` 时才会真正执行。
2. **同名歧义拦截**：若本地存在同名项目或同名服务器，工具会自动拒绝模糊匹配并提示改用明确的数字 ID，彻底杜绝发错目标。
