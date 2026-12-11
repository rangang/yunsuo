# 远程项目日志查看 实现计划

> **面向 AI 代理的工作者：** 必需子技能：使用 subagent-driven-development（推荐）或 executing-plans 逐任务实现此计划。步骤使用复选框（`- [ ]`）语法来跟踪进度。

**目标：** 为云梭（`deploypilot`）增加统一远程项目与服务日志查看能力，覆盖远程日志文件（含进程打开句柄与目录自动嗅探）、Systemd `journalctl` 与 Docker 容器日志，支持 SSH 独立流式实时跟随与宝塔快照刷新，并打通项目部署页和服务器监控页全部入口。

**架构：** 扩展 `deploy_profile` 新增 `log_path`（与子模块 B 预留的 `remote_service.log_path` 形成双持久化）；新增 Rust 模块 `src-tauri/src/remote_log.rs` 封装强类型 `LogSource` 白名单校验、自动嗅探脚本/解析、大文件保护快照拉取、跨 chunk UTF-8 安全解码器及独立的 SSH PTY 实时流管理器 `RemoteLogManager`；前端构建统一复用抽屉组件 `RemoteLogDrawer.vue` 挂载到 `ProjectView.vue` 与 `ServerMonitorView.vue`。

**技术栈：** Tauri 2、Rust（russh / tokio / rusqlite / serde / chrono）、Vue 3 + TypeScript + Pinia + Vite

**规格：** [docs/superpowers/specs/2026-12-11-remote-log-design.md](../specs/2026-12-11-remote-log-design.md)

## 全局约束

- 所有回复、注释、错误提示与 UI 文案使用简体中文；代码标识符保持英文，不使用拼音。
- 安全边界：禁止前端传入裸命令；文件路径必须以 `/` 开头且禁止 `..` 与控制符；Systemd 单元名与 Docker ID 必须严格白名单校验且禁止以 `-` 开头；远端过滤强制使用 `grep -iF --` 固定字符串匹配；日志输出遵循全局 `log_masking` 设置脱敏服务器凭据。
- 双通道体验一致：SSH 实时跟随建立独立连接（不占 `SshPool`），关闭/退出通过 PTY 断开触发远端 `SIGHUP` 防僵尸进程；宝塔平滑降级为快照 + 手动/低频刷新。
- 向后兼容：`deploy_profile.log_path` 使用忽略式 `ALTER TABLE` 迁移，老库默认空串。
- 浏览器调试模式（`npm run dev`）必须完整可用：`mockApi` 同步模拟自动嗅探、快照拉取与实时流推送。

## 审查重点（Review Focus）

1. **路径穿越与命令/选项注入拦截**：传入相对路径、`..`、控制符、`-f` 选项或 `nginx; id` 等，必须在构造脚本前直接报错拒绝。→ 钉入任务 2 单测。
2. **超大日志远端搜索防打爆磁盘 I/O 及无匹配误报**：文件过滤必须先 `tail -n 20000` 再 `grep -iF -- <kw> | tail -n <N>`，且 `grep` 无匹配（退出码 1）不得触发报错。→ 钉入任务 2 单测。
3. **跨 chunk UTF-8 多字节字符切分与 ANSI 颜色码清理**：中文 3 字节 UTF-8 恰好被拆在两次网络数据块边界时不得出现乱码，且 ANSI 转义码需完整清除。→ 钉入任务 3 单测。
4. **切换日志源 / 关闭抽屉 / 快速连点时的流与定时器泄漏**：若异步 `startRemoteLogStream` 晚于关闭抽屉或切换源返回，必须立即反调 `stopRemoteLogStream` 释放远端进程与连接。→ 钉入任务 3 单测 + 任务 5 组件生命周期。
5. **文件不存在 / 无权限明确区分与老库迁移兼容**：精确识别 `YS_LOG_NOT_FOUND` 与 `YS_LOG_NO_PERM` 给出中文提示；老库 `deploy_profile` 升级自动补默认空串 `log_path` 并随克隆复制。→ 钉入任务 1、2 单测。

---

## 文件结构规划

| 文件 | 操作 | 职责 |
|---|---|---|
| `src-tauri/src/model.rs` | 修改 | `DeployProfile` / `ProfileInput` / `LinkedProjectStatus` 新增 `log_path`；新增 `LogSource`、`LogDiscoverRequest`、`DiscoveredLogSource`、`RemoteLogLine`、`RemoteLogSnapshot`、`RemoteLogEvent` |
| `src-tauri/src/store.rs` | 修改 | `deploy_profile` 迁移 `log_path` 列并更新 CRUD / `clone_project` + 迁移测试 |
| `src-tauri/src/monitor.rs` | 修改 | `match_linked_project` 透传 `profile.log_path`；微调 `extract_systemd_unit_from_cmd` 为 `pub(crate)` 供嗅探复用 |
| `src-tauri/src/remote_log.rs` | 创建 | 日志源安全校验、快捷规格互转、自动嗅探脚本与解析、大文件保护快照脚本与解析、ANSI 清理与级别识别、跨 chunk UTF-8 增量行解码器、`RemoteLogManager` 独立 SSH PTY 实时流引擎及完备单测 |
| `src-tauri/src/lib.rs` | 修改 | 导出 `pub mod remote_log;` |
| `src-tauri/src/commands.rs` | 修改 | `AppState` 挂载 `remote_logs: Arc<remote_log::RemoteLogManager>`；`start_deploy` 透传 `log_path`；新增 4 个远程日志 IPC 命令 |
| `src-tauri/src/main.rs` | 修改 | 初始化与退出停止 `remote_logs`，注册 4 个新 IPC 命令 |
| `src/ipc/types.ts` | 修改 | 同步 `log_path` 与全部远程日志 TypeScript 类型 |
| `src/ipc/index.ts` | 修改 | 封装 4 个远程日志 API + `onRemoteLogEvent`，补齐拟真浏览器 `mockApi`（含流式推送模拟） |
| `src/components/ProfileModal.vue` | 修改 | 新增「运行日志路径（可选）」输入框 |
| `src/components/RemoteLogDrawer.vue` | 创建 | 统一右侧大抽屉日志工作台（自动嗅探切换、手动路径、设为默认、SSH 实时跟随/宝塔低频刷新、远端过滤、本地级别/搜索高亮、智能滚底、复制报错给 AI、导出 `.log`） |
| `src/views/ProjectView.vue` | 修改 | 页头新增「运行日志」按钮并挂载 `RemoteLogDrawer`（支持设为默认回写 `deploy_profile.log_path`） |
| `src/views/ServerMonitorView.vue` | 修改 | 固定服务、关联项目、运行进程、Systemd 服务、Docker 容器 5 处均新增「日志」入口并挂载 `RemoteLogDrawer` |

---

### 任务 1：数据模型扩展与 `deploy_profile.log_path` 向后兼容迁移

**文件：**
- 修改：`deploypilot/src-tauri/src/model.rs`
- 修改：`deploypilot/src-tauri/src/store.rs`
- 修改：`deploypilot/src-tauri/src/monitor.rs`
- 修改：`deploypilot/src-tauri/src/commands.rs`

- [ ] **步骤 1：编写失败的迁移与克隆单元测试**

在 `deploypilot/src-tauri/src/store.rs` 现有 `package_project_and_profile_roundtrip` 与 `legacy_project_and_profile_get_defaults` 中补充（或新增 `deploy_profile_log_path_roundtrip_and_legacy_default` 测试）：
- 保存带 `log_path = "/opt/apps/logs/order.log"` 的 `deploy_profile` 并克隆项目，断言原配置与克隆配置均保留 `log_path`；
- 老表无 `log_path` 列执行 `init(&conn)` 后查询，断言默认 `log_path == ""`。

- [ ] **步骤 2：运行测试验证失败**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml store::tests`
预期：FAIL（`ProfileInput` / `DeployProfile` 缺少 `log_path`）。

- [ ] **步骤 3：更新 `model.rs`、`store.rs`、`monitor.rs`、`commands.rs`**

- `model.rs`：`DeployProfile` / `ProfileInput`（`#[serde(default)]`）/`LinkedProjectStatus` 均增加 `pub log_path: String`；新增 `LogSource`、`LogDiscoverRequest`、`DiscoveredLogSource`、`RemoteLogLine`、`RemoteLogSnapshot`、`RemoteLogEvent`（按规格 §2.2、§2.3、§3.1、§3.2 定义）。
- `store.rs`：`init` 建表、忽略式 `ALTER TABLE deploy_profile ADD COLUMN log_path TEXT NOT NULL DEFAULT ''`、M3 重建表路径及所有 `deploy_profile` 查询/写入/`clone_project` 同步补齐 `log_path`。
- `monitor.rs`：`match_linked_project` 透传 `log_path: profile.log_path`；将 `extract_systemd_unit_from_cmd` 改为 `pub(crate)` 供 `remote_log.rs` 复用。
- `commands.rs`：`start_deploy` 构造 `ProfileInput` 时透传 `log_path: profile.log_path.clone()`（及测试辅助 `mk_input` 同步补齐）。

- [ ] **步骤 4：运行测试验证通过**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml`
预期：PASS。

- [ ] **步骤 5：Commit**

```bash
cd deploypilot
git add src-tauri/src/model.rs src-tauri/src/store.rs src-tauri/src/monitor.rs src-tauri/src/commands.rs
git commit -m "feat: 扩展部署配置新增 log_path 并定义远程日志数据模型"
```

---

### 任务 2：日志源校验、自动嗅探与快照引擎（`remote_log.rs`）

**文件：**
- 创建：`deploypilot/src-tauri/src/remote_log.rs`
- 修改：`deploypilot/src-tauri/src/lib.rs`

**接口定义（供任务 3 复用）：**
- `pub fn validate_log_path(path: &str) -> Result<String, String>`
- `pub fn parse_log_spec(spec: &str) -> Option<LogSource>`
- `pub fn format_log_spec(source: &LogSource) -> String`
- `pub fn source_display_label(source: &LogSource) -> String`
- `pub fn strip_ansi(s: &str) -> String`
- `pub fn classify_log_level(line: &str) -> &'static str`
- `pub fn build_discover_script(req: &LogDiscoverRequest) -> String`
- `pub fn parse_discover_output(raw: &str, req: &LogDiscoverRequest) -> Vec<DiscoveredLogSource>`
- `pub fn build_fetch_script(source: &LogSource, tail_lines: u32, grep: Option<&str>) -> Result<String, String>`
- `pub fn parse_fetch_output(source: &LogSource, raw: &str, code: i32, mask_secret: Option<&str>) -> Result<RemoteLogSnapshot, String>`

- [ ] **步骤 1：创建 `remote_log.rs` 骨架与失败单元测试**

在 `lib.rs` 导出 `pub mod remote_log;`。在 `remote_log.rs` 编写 4 个单元测试（覆盖规格 §2.2、§2.3、§3.1、§3.3 及「审查重点」第 1、2、5 项）：
1. `log_spec_validation_and_injection_blocking`：验证 `journalctl:` / `docker:` / `/var/log/a.log` 双向互转，拒绝相对路径 `app.log`、`/opt/../etc/shadow`、换行符、`-f` 选项、`nginx; id` 等。
2. `build_fetch_script_protects_large_files_and_escapes_grep`：断言带关键词时含 `tail -n 20000 --`、`grep -iF --` 与 `|| true`；断言文件检查含 `YS_LOG_NOT_FOUND` 与 `YS_LOG_NO_PERM`；断言 `Systemd` / `Docker` 白名单。
3. `ansi_stripping_level_classification_and_fetch_errors`：验证剥离 `\x1b[32mINFO\x1b[0m`、分级 Spring ERROR / Python Traceback / WARN / INFO、脱敏密钥、以及遇到 `YS_LOG_NOT_FOUND` / `YS_LOG_NO_PERM` 返回明确中文错误。
4. `parse_discover_output_filters_non_logs_dedupes_and_orders`：模拟 `===YS_FD===` 与 `===YS_FIND===` 含 `/dev/null`、`/opt/app/app.jar`、`/opt/app/logs/app.log`（同时在 fd 与 find 中出现）和 `restart_command = "sudo systemctl restart order"`，断言按 `configured` → `proc_fd` → `systemd` → `dir_scan` 排序、自动去重、过滤 `.jar` 与 `/dev/null`。

- [ ] **步骤 2：运行测试验证失败**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml remote_log::tests`
预期：FAIL（函数未实现）。

- [ ] **步骤 3：实现 `remote_log.rs` 嗅探、校验与快照逻辑**

按规格 §2.2、§2.3、§3.1、§3.3 完整实现上述全部纯函数（`stat -c '%s|%Y'` 兜底 `wc -c`，时间戳在 Rust 中用 `chrono::DateTime::from_timestamp` 转本地 `YYYY-MM-DD HH:MM:SS`）。

- [ ] **步骤 4：运行测试验证通过**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml remote_log::tests`
预期：PASS。

- [ ] **步骤 5：Commit**

```bash
cd deploypilot
git add src-tauri/src/remote_log.rs src-tauri/src/lib.rs
git commit -m "feat: 实现远程日志源校验、自动嗅探与大文件保护快照引擎"
```

---

### 任务 3：SSH 独立流式实时跟随引擎、增量解码器与 Tauri IPC 接入

**文件：**
- 修改：`deploypilot/src-tauri/src/remote_log.rs`
- 修改：`deploypilot/src-tauri/src/commands.rs`
- 修改：`deploypilot/src-tauri/src/main.rs`

**接口定义：**
- `pub struct IncrementalLineDecoder`（`push(&mut self, bytes: &[u8]) -> Vec<RemoteLogLine>`、`finish(&mut self) -> Option<RemoteLogLine>`）
- `pub struct RemoteLogManager`（`new()`、`start_stream(...) -> Result<String, String>`、`stop_stream(&self, stream_id: &str)`、`stop_all(&self)`）
- `pub fn build_stream_script(source: &LogSource, tail_lines: u32) -> Result<String, String>`

- [ ] **步骤 1：编写失败的跨 chunk UTF-8 解码与流脚本/管理器单元测试**

在 `deploypilot/src-tauri/src/remote_log.rs` 新增测试（覆盖「审查重点」第 3、4 项）：
1. `incremental_decoder_handles_split_utf8_crlf_ansi_and_mask`：将含中文、ANSI 颜色码、密码和 `\r\n` 的日志字节流故意在多字节中文中间切分成多个 chunk 喂给 `IncrementalLineDecoder`，断言输出行完整无乱码、ANSI 已清除、密码已脱敏为 `***`、级别正确。
2. `build_stream_script_uses_follow_flags_and_manager_stops_cleanly`：断言 `File` 生成 `tail -n <N> -F --`、`Systemd` 生成 `journalctl -u ... -f`、`Docker` 生成 `docker logs --tail <N> -f`；验证 `RemoteLogManager` 注册与 `stop_stream` / `stop_all` 正确触发取消信号并清空表项。

- [ ] **步骤 2：运行测试验证失败**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml remote_log::tests`
预期：FAIL（`IncrementalLineDecoder` / `RemoteLogManager` / `build_stream_script` 未定义）。

- [ ] **步骤 3：实现流式引擎并接入 `commands.rs` 与 `main.rs`**

- `remote_log.rs`：
  - 实现 `IncrementalLineDecoder`（使用 `std::str::from_utf8` 的 `error_len() == None` 保留末尾不完整 UTF-8 字节待下个 chunk 拼接；按 `\n` 切行去 `\r`）；
  - 实现 `build_stream_script` 与 `RemoteLogManager`：独立 `ssh::connect_and_auth` 建连 + `channel.request_pty(false, "dumb", 240, 50, 0, 0, &[])` + `channel.exec(true, script)`；使用 `tokio::select!` 同时监听 `channel.wait()`、`80ms` flush 定时器与 `cancel_rx`；收到取消信号时主动关闭 channel 并 `disconnect`，退出循环前刷出剩余缓冲并发送 `ended` 状态事件。
- `commands.rs` 与 `main.rs`：
  - `AppState` 新增 `pub remote_logs: Arc<remote_log::RemoteLogManager>`；
  - 新增并注册 4 个命令：`discover_remote_logs`、`fetch_remote_log`、`start_remote_log_stream`、`stop_remote_log_stream`；
  - 在 `main.rs` 的 `RunEvent::Exit` 中调用 `state.remote_logs.stop_all()`。

- [ ] **步骤 4：全量 Rust 测试与 `yunsuo-cli` 编译验证**

运行：
- `cargo test --manifest-path deploypilot/src-tauri/Cargo.toml`
- `cargo check --manifest-path deploypilot/yunsuo-cli/Cargo.toml --target-dir deploypilot/src-tauri/target`
预期：全部测试 PASS，无编译错误与警告。

- [ ] **步骤 5：Commit**

```bash
cd deploypilot
git add src-tauri/src/remote_log.rs src-tauri/src/commands.rs src-tauri/src/main.rs
git commit -m "feat: 实现 SSH 独立流式实时日志引擎与远程日志 Tauri IPC 命令"
```

---

### 任务 4：前端类型、IPC/Mock 与 `ProfileModal` 日志路径配置

**文件：**
- 修改：`deploypilot/src/ipc/types.ts`
- 修改：`deploypilot/src/ipc/index.ts`
- 修改：`deploypilot/src/components/ProfileModal.vue`

- [ ] **步骤 1：同步 TypeScript 类型、IPC 封装与浏览器 Mock**

- `src/ipc/types.ts`：
  - `DeployProfile` 与 `LinkedProjectStatus` 新增 `log_path: string`；
  - 新增 `LogSource`、`LogDiscoverRequest`、`DiscoveredLogSource`、`RemoteLogLine`、`RemoteLogSnapshot`、`RemoteLogEvent` 以及 `parseLogSpec` / `formatLogSpec` 前端辅助函数。
- `src/ipc/index.ts`：
  - `mockApi.get_profile` 与 `mockApi.get_server_snapshot` 的 `linked_projects` 补齐 `log_path`；
  - 新增 `api.discoverRemoteLogs`、`api.fetchRemoteLog`、`api.startRemoteLogStream`、`api.stopRemoteLogStream` 与 `onRemoteLogEvent(cb)`；
  - 补全 `mockApi`：模拟自动嗅探返回多候选日志源、快照拉取返回含 Spring Boot 异常堆栈 / WARN / INFO 的拟真日志、以及流式跟随每 1.2 秒推送实时日志行并支持精准停止。
- `src/components/ProfileModal.vue`：
  - 表单新增「运行日志路径（可选）」输入框（placeholder：`如：/opt/order-service/logs/app.log 或 journalctl:order-service`），保存时传 `log_path`。

- [ ] **步骤 2：运行前端构建验证**

运行：`npm --prefix deploypilot run build`
预期：`vue-tsc --noEmit && vite build` 零错误通过。

- [ ] **步骤 3：Commit**

```bash
cd deploypilot
git add src/ipc/types.ts src/ipc/index.ts src/components/ProfileModal.vue
git commit -m "feat: 前端 IPC/Mock 与部署配置弹窗支持远程运行日志路径"
```

---

### 任务 5：统一日志抽屉（`RemoteLogDrawer.vue`）与多入口全打通及全量验收

**文件：**
- 创建：`deploypilot/src/components/RemoteLogDrawer.vue`
- 修改：`deploypilot/src/views/ProjectView.vue`
- 修改：`deploypilot/src/views/ServerMonitorView.vue`

- [ ] **步骤 1：创建 `RemoteLogDrawer.vue` 并接入 `ProjectView.vue` 与 `ServerMonitorView.vue`**

1. **`RemoteLogDrawer.vue`**：
   - 右侧大尺寸工作台抽屉（宽 `min(980px, 88vw)`），监听 `Escape` 键与遮罩点击关闭；
   - **严格流与竞态生命周期（Review Focus #4）**：
     - 维护 `activeStreamId`、`streamSeq`、`fetchSeq`、`disposed`、`btTimer`；
     - 每次切换日志源、停止跟随、关闭抽屉或 `onUnmounted` 时：递增 `streamSeq` & `fetchSeq`、清理 `btTimer`、若 `activeStreamId` 存在立即调 `api.stopRemoteLogStream`；若异步 `startRemoteLogStream` 返回时已 `disposed` 或 `seq !== streamSeq`，立刻反调 `api.stopRemoteLogStream(newId)` 彻底防泄漏；
   - **日志源与嗅探栏**：候选日志下拉 +「重新嗅探」+ 手动路径输入框回车加载 +（`canSaveDefault` 且当前源与已保存不同时显示）「设为默认日志」按钮；
   - **排查工具条**：行数选择（100 / 300 / 1000 / 3000）；SSH「实时跟随」开关 + 刷新快照；宝塔「刷新」+ 自动刷新（关 / 5s / 10s）；远端过滤输入框（回车重新拉取）；本地级别胶囊（全部 / ERROR / WARN / INFO）+ 本地关键词即时高亮（纯 Vue 文本拆分渲染，绝不用 `v-html` 避免 XSS！）；自动滚底开关（手动上滑自动暂停）；一键 **「复制报错给 AI」**（定位最近一条 `error` 行提取前后上下文与连续堆栈行复制到剪贴板）；导出 `.log`；清屏；缓冲区上限 5000 行。
2. **`ProjectView.vue`**：
   - 页头右侧「部署配置」旁新增 **「运行日志」** 按钮（选中服务器时可用）；
   - 点击打开 `RemoteLogDrawer`，传入 `remote_dir`、`restart_command`、`profile?.log_path`；收到 `@save-default` 时若已有 `profile` 则直接调用 `api.saveProfile({ ...profile, log_path })` 持久保存并更新页面状态。
3. **`ServerMonitorView.vue`**：
   - 在 **固定常用服务卡片**（支持 `@save-default` 回写 `remote_service.log_path`）、**云梭关联项目卡片**（支持 `@save-default` 回写 `deploy_profile.log_path`）、**运行进程表格行**（传入 `pid` / `cwd` / `systemd_unit`）、**Systemd 服务表格行**（直开 `Systemd` 源）、**Docker 容器表格行**（直开 `Docker` 源）全部新增 **「日志」** 按钮，统一驱动一个 `RemoteLogDrawer` 实例。

- [ ] **步骤 2：全量自动化验证**

运行：
1. `npm --prefix deploypilot run build`
2. `cargo test --manifest-path deploypilot/src-tauri/Cargo.toml`
3. `cargo check --manifest-path deploypilot/yunsuo-cli/Cargo.toml --target-dir deploypilot/src-tauri/target`
预期：三项全部退出码 0，零报错零警告。

- [ ] **步骤 3：Commit**

```bash
cd deploypilot
git add src/components/RemoteLogDrawer.vue src/views/ProjectView.vue src/views/ServerMonitorView.vue
git commit -m "feat: 实现统一远程日志工作台抽屉并打通项目部署页与服务器监控页全部入口"
```
