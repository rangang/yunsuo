# 远程项目日志查看 设计规格

日期：2026-12-11
状态：已经用户逐节批准
范围：deploypilot（云梭）子模块 C（远程日志文件 / Systemd / Docker 日志查看、自动嗅探与 SSH 实时跟随）

## 1. 背景与目标

用户在部署项目或排查线上异常时，希望无需登录服务器手动 `cd` / `tail` / `journalctl`，即可在云梭内直接查看项目和服务的运行日志。

已确认的核心需求与约束：

- **全形态日志源 + 自动嗅探**：支持远程日志文件（手动路径或自动扫描项目目录与进程打开的 `.log`/`.out`）、Systemd 服务日志（`journalctl`）与 Docker 容器日志（`docker logs`）。
- **双通道双模引擎**：SSH 与宝塔均支持安全快照拉取（含远端固定字符串初筛与大文件防打爆保护）；SSH 额外支持独立长连接的零延迟流式实时跟随（`tail -F` / `journalctl -f` / `docker logs -f`），不占用 `SshPool` 监控与运维槽位；宝塔模式平滑降级为手动刷新 / 可选低频快照。
- **统一大抽屉工作台**：可复用 `RemoteLogDrawer.vue` 从「项目部署页」及「服务器监控页」的 5 类条目一键展开，不打断当前页面上下文，内置日志分级着色、搜索高亮、自动滚底、一键「复制报错给 AI」与导出本地 `.log`。

明确不做（范围外）：远端历史归档 `.gz` 解压下载、跨多台服务器聚合日志检索（ELK 类能力）、CLI/MCP 远程日志流工具。

## 2. 数据模型扩展与日志源抽象

### 2.1 `deploy_profile` 表新增 `log_path` 列

沿用 `store.rs` 忽略式 `ALTER TABLE` 迁移：

| 列 | 类型 | 默认值 | 说明 |
|---|---|---|---|
| `log_path` | `TEXT NOT NULL` | `''` | 该项目在此环境下的默认远程日志源（绝对路径、或 `journalctl:<unit>`、`docker:<id>`） |

同步更新：
- `model.rs`：`DeployProfile`、`ProfileInput`（`#[serde(default)]`）、`LinkedProjectStatus`（透传 `log_path` 给服务器监控页直接复用）。
- `store.rs`：`init` 建表、忽略式 `ALTER TABLE`、M3 重建表路径、`get_profile`、`save_profile`、`list_profiles_by_project`、`list_profiles_by_server`、`clone_project`。
- `commands.rs`：`start_deploy` 回写 `ProfileInput` 时透传 `log_path`。
- `remote_service` 表已在子模块 B 预留 `log_path` 列，本阶段直接复用。

### 2.2 统一强类型日志源（`LogSource`）与安全校验

前端与后端之间全部使用强类型枚举 `LogSource`（禁止前端传入裸命令）：

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogSource {
    File { path: String },
    Systemd { unit: String },
    Docker { container_id: String },
}
```

安全校验与快捷规格字符串双向转换：

- `validate_log_path(path)`：必须以 `/` 开头、长度 ≥ 2、禁止 `..`、禁止 `\0`/`\r`/`\n` 等控制字符（配合单引号转义嵌入 shell）。
- `validate_systemd_unit(unit)` / `validate_docker_id(id)`：复用严格 ASCII 字符集白名单，禁止以 `-` 开头和 `..`。
- `parse_log_spec(spec: &str) -> Option<LogSource>` 与 `format_log_spec(source: &LogSource) -> String`：
  - `journalctl:<unit>` ↔ `LogSource::Systemd { unit }`
  - `docker:<id>` ↔ `LogSource::Docker { container_id }`
  - `/...` ↔ `LogSource::File { path }`

### 2.3 自动嗅探（`discover_remote_logs`）

输入结构体 `LogDiscoverRequest`：

```rust
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LogDiscoverRequest {
    pub base_dir: Option<String>,
    pub pid: Option<u32>,
    pub systemd_unit: Option<String>,
    pub docker_id: Option<String>,
    pub restart_command: Option<String>,
    pub configured_log_path: Option<String>,
}
```

返回候选列表 `Vec<DiscoveredLogSource>`：

```rust
#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredLogSource {
    pub source: LogSource,
    pub label: String,        // 展示名，如 "app.log（进程写入中）"、"journalctl: nginx.service"
    pub origin: String,       // "configured" | "proc_fd" | "systemd" | "docker" | "dir_scan"
    pub size_bytes: Option<u64>,
    pub modified_at: Option<String>,
}
```

嗅探策略（单条只读复合脚本经 `exec_on_server` 执行，按优先级去重排序）：

1. **`configured`**：若 `configured_log_path` 非空且能解析为合法 `LogSource`，排在第 1 位（方便默认直开）。
2. **`proc_fd`**：若提供 `pid`（`> 1`），扫描 `/proc/$pid/fd/*` 的 `readlink` 目标，过滤掉 `/dev/*`、`/proc/*`、`/sys/*`、`socket:`、`pipe:`、`anon_inode:`、`.jar`/`.so`/`.class`/`.zip`/`.war` 等非日志句柄，优先保留以 `.log`/`.out` 结尾或路径含 `/logs/`/`/log/`/`nohup` 的常规文件（带大小与修改时间）。
3. **`systemd` / `docker`**：若提供 `systemd_unit`（或能从 `restart_command` 提取出 `systemctl ... <unit>`），加入 `LogSource::Systemd`；若提供 `docker_id`，加入 `LogSource::Docker`。
4. **`dir_scan`**：若提供安全绝对路径 `base_dir`，用 `find <dir> -maxdepth 3 -type f \( -name '*.log' -o -name '*.out' -o -name '*nohup*' \)` 扫描并按修改时间倒序取最新 15 个常规文件（带字节大小与格式化修改时间）。

## 3. 快照拉取与 SSH 独立流式实时跟随引擎（`remote_log.rs`）

新增独立模块 `src-tauri/src/remote_log.rs`（导出至 `lib.rs`）。

### 3.1 快照拉取（`fetch_remote_log`）

- 输入：`server_id`、`source: LogSource`、`tail_lines: u32`（夹紧 `50..=5000`，默认 300）、`grep: Option<String>`。
- 生成安全脚本（`build_fetch_script`）：
  - `grep` 过滤使用 `grep -iF -- <q(kw)>`（固定字符串，忽略大小写，防正则 DoS 与选项注入），且在管道无匹配（退出码 1）时用 `|| true` 防止整个命令被当成失败报错。
  - **`File`**：先校验 `[ ! -e "$F" ]`（输出哨兵 `YS_LOG_NOT_FOUND` 并退出 2）、`[ ! -r "$F" ]`（输出哨兵 `YS_LOG_NO_PERM` 并退出 3），再输出元信息段 `===YS_LOG_META===`（优先 `stat -c '%s|%Y'` 兜底 `wc -c`，由 Rust 统一格式化修改时间）与内容段 `===YS_LOG_BODY===`；有 `grep` 时先 `tail -n 20000 -- "$F" | grep -iF -- <kw> | tail -n <N>`，保护超大日志文件不打满远端磁盘 I/O；无 `grep` 时直接 `tail -n <N> -- "$F"`。
  - **`Systemd`**：`$SUDO journalctl -u <unit> -n <N> --no-pager -o short-iso 2>&1`（有 `grep` 时先 `-n 5000` 再 `grep -iF -- <kw> | tail -n <N>`）。
  - **`Docker`**：`$SUDO docker logs --tail <N> <id> 2>&1`（有 `grep` 时先 `--tail 5000` 再 `grep -iF -- <kw> | tail -n <N>`）。
- 返回 `RemoteLogSnapshot`：
  ```rust
  #[derive(Debug, Clone, Serialize)]
  pub struct RemoteLogLine {
      pub text: String,
      pub level: String, // "error" | "warn" | "info" | "stdout"
  }

  #[derive(Debug, Clone, Serialize)]
  pub struct RemoteLogSnapshot {
      pub source: LogSource,
      pub source_label: String,
      pub lines: Vec<RemoteLogLine>,
      pub file_size_bytes: Option<u64>,
      pub modified_at: Option<String>,
      pub truncated: bool,
  }
  ```

### 3.2 SSH 独立流式实时跟随（`RemoteLogManager`）

挂载于 `AppState`（`pub remote_logs: Arc<remote_log::RemoteLogManager>`）：

- **独立连接不占 `SshPool`**：每次 `start_remote_log_stream` 建立独立的 SSH 会话与 channel，确保实时刷日志期间服务器监控刷新与启停操作完全互不阻塞。
- **防僵尸进程**：打开 `channel.request_pty(false, "dumb", 240, 50, 0, 0, &[])` 后执行流命令（`File`：`tail -n <N> -F -- <path>`；`Systemd`：`$SUDO journalctl -u <unit> -n <N> -f --no-pager -o short-iso`；`Docker`：`$SUDO docker logs --tail <N> -f <id>`）。停止或断连时主动关闭 channel 与 disconnect session，Linux 内核自动向远端前台进程组发送 `SIGHUP` 回收 `tail` / `journalctl` / `docker logs`。
- **单活与退出清理**：`RemoteLogManager` 内部维护 `Mutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>`；支持按 `stream_id` 精确停止，应用退出（`RunEvent::Exit`）时调用 `stop_all()` 全部停止。
- **80ms 批推节流**：后台任务按 UTF-8 增量解码（安全处理跨 chunk 多字节字符）、按 `\n` 切行（去尾 `\r`）、剥离 ANSI ESC 颜色码、应用 `log_masking` 脱敏、分级后以每 80ms 或 64 行批量发送 Tauri 事件 `remote-log-event`：
  ```rust
  #[derive(Clone, Serialize)]
  #[serde(tag = "type", rename_all = "snake_case")]
  pub enum RemoteLogEvent {
      Batch { stream_id: String, lines: Vec<RemoteLogLine> },
      State { stream_id: String, status: String, message: Option<String> }, // connected | ended | error
  }
  ```
- **宝塔模式**：若对宝塔服务器调用 `start_remote_log_stream`，直接返回友好提示错误；前端对宝塔服务器自动禁用「实时跟随」并切换为手动刷新 / 可选 5s・10s 低频刷新。

### 3.3 日志净化与级别识别

- `strip_ansi(s: &str) -> String`：移除常见 CSI 转义序列（`\x1b\[[0-9;?]*[a-zA-Z]`），保证日志洁净可读。
- `classify_log_level(line: &str) -> &'static str`：
  - 含 `ERROR` / `FATAL` / `SEVERE` / `Exception` / `Traceback (most recent call last)` / `Caused by:` / `[error]` / `panic:` → `"error"`；
  - 含 `WARN` / `WARNING` / `[warn]` → `"warn"`；
  - 含 `INFO` / `[info]` → `"info"`；
  - 其余 → `"stdout"`。

## 4. Tauri IPC 与前端工作台设计

### 4.1 新增 Tauri Commands（注册于 `main.rs`）

| Command | 参数 | 返回 | 说明 |
|---|---|---|---|
| `discover_remote_logs` | `server_id: i64, req: LogDiscoverRequest` | `Result<Vec<DiscoveredLogSource>, String>` | 自动嗅探候选日志源 |
| `fetch_remote_log` | `server_id: i64, source: LogSource, tail_lines: u32, grep: Option<String>` | `Result<RemoteLogSnapshot, String>` | 拉取最近 N 行日志快照 |
| `start_remote_log_stream` | `server_id: i64, source: LogSource, tail_lines: u32` | `Result<String, String>` | 启动 SSH 实时日志流，返回 `stream_id` |
| `stop_remote_log_stream` | `stream_id: String` | `Result<(), String>` | 停止指定日志流并断开连接 |

### 4.2 统一日志抽屉（`src/components/RemoteLogDrawer.vue`）

Props：
- `serverId: number`、`serverName: string`、`serverType: "ssh" | "bt"`、`title: string`
- `discoverReq: LogDiscoverRequest`
- `initialSource?: LogSource | null`
- `canSaveDefault?: boolean`（项目部署页或固定服务打开时为 `true`，触发 `@save-default(logSpec: string)` 回写 `deploy_profile.log_path` 或 `remote_service.log_path`）

核心交互：
- 打开时自动调用 `discoverRemoteLogs` 列出所有候选源，并优先打开 `initialSource` 或首个候选源；无候选时展示清晰引导（可直接输入绝对路径回车打开）；
- 工具条：候选源下拉 + 手动路径输入 +「重新嗅探」+「设为默认日志」；行数选择（100 / 300 / 1000 / 3000）；SSH「实时跟随」开关 / 宝塔「自动刷新（关/5s/10s）」；远端过滤（回车重新拉取）；本地级别胶囊（全部 / ERROR / WARN / INFO）与本地关键词过滤高亮；自动滚底（向上滚动自动暂停、拉到底自动恢复）、一键 **「复制报错给 AI」**（提取最近一段真实 ERROR/Exception 堆栈及前后上下文复制到剪贴板）、导出 `.log` 与清屏；
- 内存上限：缓冲区保留最新 5000 行；关闭抽屉、切换日志源、按 `Esc` 或组件卸载时立即调用 `stopRemoteLogStream` 清理活跃流，并用递增序号丢弃过期异步回调。

### 4.3 多入口联动

1. **`ProfileModal.vue`**：新增「运行日志路径（可选）」输入框（支持绝对路径或 `journalctl:<服务名>`）。
2. **`ProjectView.vue`**：页头新增「运行日志」按钮（打开 `RemoteLogDrawer`，传入 `remote_dir`、`restart_command`、`profile?.log_path`，并支持一键「设为默认日志」回写当前 `deploy_profile.log_path`）。
3. **`ServerMonitorView.vue`**：在以下 5 处均新增「日志」按钮：
   - 固定常用服务卡片（支持「设为默认日志」回写 `remote_service.log_path`）；
   - 云梭关联项目卡片（支持「设为默认日志」回写对应 `deploy_profile.log_path`）；
   - 运行进程表格行（自动带入 `pid`、`cwd`、`systemd_unit` 嗅探）；
   - Systemd 服务表格行（直开 `LogSource::Systemd`）；
   - Docker 容器表格行（直开 `LogSource::Docker`）。

## 5. 测试与验证计划

1. **Rust 单元测试（`cargo test`）**：
   - `store.rs`：`deploy_profile.log_path` 老库迁移默认空串、保存读取与 `clone_project` 复制测试。
   - `remote_log.rs`：
     - `parse_log_spec` / `format_log_spec` 双向解析与非法路径/注入字符（`..`、相对路径、`-` 开头、控制符）拦截测试；
     - `build_fetch_script` 与 `build_stream_script` 断言（大文件 `tail -n 20000 | grep -iF --`、无匹配不报错、systemd/docker 白名单）；
     - `strip_ansi` 与 `classify_log_level` 覆盖 Spring Boot 彩色日志、Python Traceback、Nginx error、普通输出；
     - `parse_discover_output` 测试（过滤 `/dev/null` / `.jar`、去重、按 `configured` → `proc_fd` → `systemd`/`docker` → `dir_scan` 优先级排序）。
2. **前端 Mock 与全量构建验证**：
   - `src/ipc/index.ts` 的 `mockApi` 补齐 4 个新 IPC 与 `onRemoteLogEvent` 模拟流式推送；
   - 运行 `npm run build`、`cargo test` 与 `cargo check`（`yunsuo-cli`）全量通过。
