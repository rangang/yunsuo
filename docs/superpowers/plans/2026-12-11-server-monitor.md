# 服务器运行状态与进程可视化运维 实现计划

> **面向 AI 代理的工作者：** 必需子技能：使用 subagent-driven-development（推荐）或 executing-plans 逐任务实现此计划。步骤使用复选框（`- [ ]`）语法来跟踪进度。

**目标：** 在云梭（`deploypilot`）中新增零侵入「服务器监控」能力，支持 SSH 与宝塔双通道一键查看服务器系统资源、自动分类展示 Nginx / Nacos / Java / Python / Node / 数据库等业务进程与端口、管理固定常用服务与关联云梭项目，并安全执行启停、重启、校验重载与强杀等可视化运维操作。

**架构：** 新增后端核心模块 `src-tauri/src/monitor.rs`，封装按 `server_id` 细粒度隔离的 `SshPool`、单次复合只读探针、纯函数解析分类引擎与受控白名单动作脚本生成器；在 SQLite 新增 `remote_service` 表并预留 `log_path` 衔接后续子模块 C；通过 5 个 Tauri IPC 与前端 `ServerMonitorView.vue` / `RemoteServiceModal.vue` 协同呈现。

**技术栈：** Tauri 2、Rust（russh / tokio / rusqlite / serde / chrono）、Vue 3 + TypeScript + Pinia + Vite

**规格：** [docs/superpowers/specs/2026-12-11-server-monitor-design.md](../specs/2026-12-11-server-monitor-design.md)

## 全局约束

- 所有回复、注释、错误提示与 UI 文案使用简体中文；代码标识符保持英文，不使用拼音。
- 双通道一致：SSH 经 `SshPool` 执行，宝塔经 `BtClient::exec_script` 执行；探针单次复合执行且纯 POSIX `/bin/sh` 兼容（无 `jq` / `python` 硬依赖）。
- 安全边界：前端绝不传入任意裸 shell 字符串执行；所有 `systemd` 单元名与 `docker` 容器 ID 必须通过严格字符白名单校验；强制禁止终止 `PID <= 1`、`sshd`、`systemd`、`init`、`BT-Panel`、`BT-Task` 及当前 shell 进程。
- 数据库向后兼容：使用 `CREATE TABLE IF NOT EXISTS remote_service`，删服务器时级联删除关联 `remote_service`。
- 浏览器调试模式（`npm run dev`）必须完整可用：`src/ipc/index.ts` 的 `mockApi` 提供全套拟真快照与动作模拟。

## 审查重点（Review Focus）

1. **防误杀关键进程导致服务器失联**：尝试终止 `pid <= 1`、`sshd`、`systemd`、`init`、`BT-Panel`、`BT-Task` 或当前执行 shell 时，后端与远端脚本必须双重拦截并拒绝 `kill`。→ 钉入任务 3 单测。
2. **systemd 单元名 / Docker ID 命令注入**：传入含空格、分号、管道或路径穿越的 `unit` / `container_id`（如 `nginx; id`）时，必须在构造脚本前直接报错拒绝。→ 钉入任务 3 单测。
3. **残缺/老旧 Linux 发行版输出兼容**：无 `ss` 仅 `netstat`、无 `MemAvailable`、无 `systemctl`、无 `docker`、IPv6 `[::]:80` 端口、Nginx 多 worker 折叠等情况必须稳定解析不崩不误判。→ 钉入任务 2 单测。
4. **SSH 会话缓存跨修改失效与多服务器并发隔离**：修改或删除服务器后旧连接必须立刻驱逐；不同 `server_id` 的槽位锁隔离，互不阻塞。→ 钉入任务 3 单测 + 任务 4 接入。
5. **快速切换服务器 / 离开页面时的异步竞态与定时轮询泄漏**：早发起的慢请求晚返回时不得覆盖当前选中服务器的视图；切到宝塔服务器或卸载组件时必须立刻销毁自动刷新定时器。→ 钉入任务 6 `ServerMonitorView.vue` 实现与审查检查。

---

## 文件结构规划

| 文件 | 操作 | 职责 |
|---|---|---|
| `src-tauri/src/model.rs` | 修改 | 新增 `RemoteService`、`RemoteServiceInput`、`SystemSummary`、`RemoteProcess`、`SystemdService`、`DockerContainer`、`RemoteServiceStatus`、`LinkedProjectStatus`、`ServerSnapshot`、`ServerActionRequest`、`ServerActionResult` |
| `src-tauri/src/store.rs` | 修改 | 新建 `remote_service` 表、CRUD、`delete_server` 级联清理、`list_profiles_by_server` 及单测 |
| `src-tauri/src/monitor.rs` | 创建 | `SshPool`、双通道执行器、单次复合探针生成、纯函数解析与分类、固定服务/项目匹配、受控运维动作校验与脚本生成及完备单测 |
| `src-tauri/src/lib.rs` | 修改 | 导出 `pub mod monitor;` |
| `src-tauri/src/commands.rs` | 修改 | `AppState` 挂载 `ssh_pool`；`save_server` / `delete_server` 驱逐缓存；新增 5 个服务器监控与固定服务 Tauri 命令 |
| `src-tauri/src/main.rs` | 修改 | 初始化 `SshPool`、退出时清理连接、注册 5 个新 IPC 命令 |
| `src/ipc/types.ts` | 修改 | 同步全部服务器监控与固定服务 TypeScript 类型 |
| `src/ipc/index.ts` | 修改 | 封装 5 个新 API 并补齐拟真浏览器 `mockApi` |
| `src/stores/app.ts` | 修改 | 新增 `monitor` 视图、`monitorServerId` 与 `openServerMonitor(serverId)` |
| `src/components/Sidebar.vue` | 修改 | 新增「服务器监控」一级菜单入口 |
| `src/views/ServersView.vue` | 修改 | 服务器卡片新增「运行监控」快捷按钮 |
| `src/components/RemoteServiceModal.vue` | 创建 | 新增/编辑固定常用服务弹窗（支持从进程/项目一键预填与 `log_path` 预留） |
| `src/views/ServerMonitorView.vue` | 创建 | 服务器监控主视图（资源概览、自动轮询、4 页签、分类筛选与搜索、危险操作二次确认与执行回显） |
| `src/App.vue` | 修改 | 挂载 `ServerMonitorView` |

---

### 任务 1：数据模型与 SQLite `remote_service` 存储层

**文件：**
- 修改：`deploypilot/src-tauri/src/model.rs`
- 修改：`deploypilot/src-tauri/src/store.rs`

- [ ] **步骤 1：编写失败的存储层单元测试**

在 `deploypilot/src-tauri/src/store.rs` 的 `#[cfg(test)] mod tests` 新增测试 `remote_service_crud_and_cascade_delete` 与 `list_profiles_by_server_returns_server_bindings`：
- 插入服务器 1 与服务器 2，在服务器 1 上插入两条 `remote_service`（含 `log_path` 与 `sort_order`），更新其中一条并断言字段回环一致；
- 删除服务器 1，断言服务器 1 的 `remote_service` 已被级联清空且服务器 2 的记录不受影响；
- 插入不同服务器的 `deploy_profile`，断言 `list_profiles_by_server(&conn, 1)` 只返回服务器 1 的记录。

- [ ] **步骤 2：运行测试验证失败**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml store::tests`
预期：FAIL，编译报错提示 `RemoteServiceInput`、`save_remote_service`、`list_profiles_by_server` 未定义。

- [ ] **步骤 3：更新 `model.rs` 与 `store.rs`**

- 在 `deploypilot/src-tauri/src/model.rs` 新增：
  - `RemoteService`、`RemoteServiceInput`（按规格 §2.2 字段定义）
  - `SystemSummary`（`hostname`, `os_name`, `uptime_secs`, `load_avg: [f64; 3]`, `cpu_cores: u32`, `cpu_percent: Option<f64>`, `mem_total_mb: u64`, `mem_used_mb: u64`, `mem_percent: f64`, `disk_mount: String`, `disk_total_gb: f64`, `disk_used_gb: f64`, `disk_percent: f64`）
  - `RemoteProcess`（`pid: u32`, `ppid: u32`, `user: String`, `category: String`, `display_name: String`, `comm: String`, `args: String`, `cpu_percent: f64`, `mem_percent: f64`, `rss_kb: u64`, `uptime_secs: Option<u64>`, `ports: Vec<u16>`, `cwd: String`, `systemd_unit: Option<String>`, `worker_count: u32`, `is_system: bool`, `protected: bool`）
  - `SystemdService`（`unit: String`, `load_state: String`, `active_state: String`, `sub_state: String`, `description: String`, `category: String`, `is_system: bool`）
  - `DockerContainer`（`id: String`, `name: String`, `image: String`, `status: String`, `running: bool`, `ports: String`）
  - `RemoteServiceStatus`（`service: RemoteService`, `status: String`, `pids: Vec<u32>`, `ports: Vec<u16>`, `cpu_percent: f64`, `rss_kb: u64`, `matched_unit: Option<String>`）
  - `LinkedProjectStatus`（`project_id: i64`, `project_name: String`, `project_type: String`, `deploy_mode: String`, `env_name: String`, `remote_dir: String`, `site_dir: String`, `jar_name: String`, `restart_command: String`, `is_prod: bool`, `status: String`, `pids: Vec<u32>`, `ports: Vec<u16>`, `detail: String`）
  - `ServerSnapshot`（`server_id: i64`, `server_name: String`, `server_type: String`, `is_prod_server: bool`, `sampled_at: String`, `latency_ms: u64`, `system: SystemSummary`, `processes: Vec<RemoteProcess>`, `systemd_services: Vec<SystemdService>`, `has_systemd: bool`, `docker_containers: Vec<DockerContainer>`, `has_docker: bool`, `remote_services: Vec<RemoteServiceStatus>`, `linked_projects: Vec<LinkedProjectStatus>`, `total_listening_ports: usize`, `active_business_procs: usize`）
  - `ServerActionRequest`、`ServerActionResult`（按规格 §4.1 定义）
- 在 `deploypilot/src-tauri/src/store.rs`：
  - `init` 中建表 `remote_service`；
  - `delete_server` 同步清理 `DELETE FROM remote_service WHERE server_id=?1`；
  - 实现 `list_remote_services`、`get_remote_service`、`save_remote_service`、`delete_remote_service`、`list_profiles_by_server`。

- [ ] **步骤 4：运行测试验证通过**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml store::tests`
预期：PASS。

- [ ] **步骤 5：Commit**

```bash
cd deploypilot
git add src-tauri/src/model.rs src-tauri/src/store.rs
git commit -m "feat: 新增服务器监控与固定常用服务数据模型及 SQLite 存储"
```

---

### 任务 2：单次复合只读探针与 Rust 结构化解析分类引擎

**文件：**
- 创建：`deploypilot/src-tauri/src/monitor.rs`
- 修改：`deploypilot/src-tauri/src/lib.rs`

**接口定义（供任务 3、4 复用）：**
- `pub fn build_probe_script() -> String`
- `pub fn parse_probe(raw: &str) -> ParsedProbe`
- `pub fn assemble_snapshot(server: &Server, sampled_at: String, latency_ms: u64, probe: ParsedProbe, remote_services: Vec<RemoteService>, linked_profiles: Vec<(DeployProfile, Project)>) -> ServerSnapshot`

- [ ] **步骤 1：创建 `monitor.rs` 骨架与失败解析单测**

在 `deploypilot/src-tauri/src/lib.rs` 导出 `pub mod monitor;`。创建 `monitor.rs` 声明 `ParsedProbe` 及上述函数占位，并编写两个覆盖规格 §3 及「审查重点」第 3 项的单测：
1. `parse_probe_handles_fallbacks_nginx_collapse_and_classification`：
   - 构造完整模拟探针文本：含 `CPU1`/`CPU2`（计算精确使用率）、无 `MemAvailable` 降级用 `MemFree+Buffers+Cached`、`df -Pk /`、`ss -tlnp`（含 IPv4/IPv6 `[::]:80` 与 `pid=101`）、`ps`（含内核线程 `[kworker/0:1]`、`sshd`、Nginx master + 2 个 worker、Nacos Java 进程、Spring Boot `-jar /opt/order/order-service.jar`、Python `uvicorn main:app`、Node `vite`、MySQL `mysqld`、自研 Go 二进制）、`===YS_PROC_META===`（带 `cwd` 与 `systemd_unit`）、`===YS_SYSTEMD===` 与 `===YS_DOCKER===`；
   - 断言 CPU%/内存/磁盘数值、Nginx 折叠为 1 条 `worker_count == 2` 且累加 RSS 与端口 `[80, 443]`、Nacos 分类为 `"nacos"` 而非 `"java"`、Java 提取 `"order-service.jar"`、Python 提取 `"uvicorn main:app"`、`sshd` 标为 `is_system && protected`、内核线程被过滤。
   - 再构造一条降级文本（无 `ss` 改用 `netstat -tlnp`、无 `systemd`、无 `docker`），断言端口正确解析且 `has_systemd == false`、`has_docker == false`。
2. `assemble_snapshot_matches_remote_services_and_linked_projects`：
   - 验证固定服务三种 `match_type`（`systemd` / `keyword` / `port`）的 `running`/`stopped` 判定；
   - 验证关联云梭 Java 项目（按 `jar_name`）与前端项目（按 Nginx 运行态）匹配，以及 `is_prod_server` 判定。

- [ ] **步骤 2：运行测试验证失败**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml monitor::tests`
预期：FAIL（函数未实现）。

- [ ] **步骤 3：实现探针脚本、解析器、分类器与快照装配**

按规格 §3.1、§3.2 完整实现 `build_probe_script`、`parse_probe`、`classify_process`、Nginx worker 折叠、`assemble_snapshot`。

- [ ] **步骤 4：运行测试验证通过**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml monitor::tests`
预期：PASS。

- [ ] **步骤 5：Commit**

```bash
cd deploypilot
git add src-tauri/src/monitor.rs src-tauri/src/lib.rs
git commit -m "feat: 实现单次复合服务器探针、智能进程分类与快照聚合引擎"
```

---

### 任务 3：受控运维动作安全校验与 `SshPool` 会话复用池

**文件：**
- 修改：`deploypilot/src-tauri/src/monitor.rs`

**接口定义（供任务 4 复用）：**
- `pub struct SshPool`（方法：`new()`、`exec(...)`、`invalidate(server_id: i64)`、`close_all()`）
- `pub async fn exec_on_server(pool: &SshPool, server: &Server, secret: Option<&str>, script: &str, timeout_secs: u64, retry_on_disconnect: bool) -> Result<(i32, String), String>`
- `pub fn build_action_script(action: &ServerActionRequest, remote_service: Option<&RemoteService>, linked_profile: Option<&DeployProfile>) -> Result<(String, String), String>`（返回 `(summary, shell_script)`）

- [ ] **步骤 1：编写失败的安全校验、动作脚本与会话池单测**

在 `deploypilot/src-tauri/src/monitor.rs` 新增以下单测（覆盖规格 §4.2 及「审查重点」第 1、2、4 项）：
1. `action_script_protects_critical_processes_and_blocks_injection`：
   - `Systemd { unit: "nginx; rm -rf /", op: "restart" }` → `Err`
   - `Systemd { unit: "../etc", op: "start" }` → `Err`
   - `Systemd { unit: "nginx.service", op: "exec" }` → `Err`
   - `Docker { container_id: "abc && id", op: "restart" }` → `Err`
   - `ProcessSignal { pid: 1, signal: "kill" }` → `Err`
   - `ProcessSignal { pid: 0, signal: "term" }` → `Err`
   - `ProcessSignal { pid: 1234, signal: "hup" }` → `Err`
   - `ProcessSignal { pid: 1234, signal: "kill" }` → `Ok`，断言脚本含 `PROTECTED_PROCESS`、`sshd`、`BT-Panel`、`/proc/$PID/comm` 与 `kill -9`
   - `NginxReload` → `Ok`，断言脚本先执行 `nginx -t` 再 `reload`
2. `remote_service_action_fallbacks_and_restart_chain`：
   - `systemd` 类型无自定义命令时自动生成安全 `systemctl` 命令；
   - `restart` 命令留空但同时存在 `stop_command` + `start_command` 时自动串联执行；
   - 非法或全空命令时返回清晰中文错误。
3. `ssh_pool_slot_isolation_and_invalidate`：
   - 验证 `SshPool::new()` 为不同 `server_id` 分配独立槽位，调用 `invalidate(id)` 能安全清理。

- [ ] **步骤 2：运行测试验证失败**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml monitor::tests`
预期：FAIL（函数与结构体未定义）。

- [ ] **步骤 3：实现 `SshPool`、`exec_on_server` 与 `build_action_script`**

按规格 §2.1、§4.1、§4.2 实现：
- `SshPool`：外层 `std::sync::Mutex<HashMap<i64, Arc<tokio::sync::Mutex<Option<PooledSession>>>>>`，每个 `server_id` 拥有独立异步槽位；空闲超过 300 秒失效；`retry_on_disconnect` 仅在连接/通道打开失败或只读探针断连时透明重连 1 次；
- `build_action_script`：全套白名单校验、`SUDO` 自适应前缀、Nginx `nginx -t` 先验重载、`ProcessSignal` 远端防失联黑名单二次校验、`RemoteServiceOp` 命令回退与串联、`ProjectRestart` 校验非空重启命令。

- [ ] **步骤 4：运行测试验证通过**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml monitor::tests`
预期：PASS。

- [ ] **步骤 5：Commit**

```bash
cd deploypilot
git add src-tauri/src/monitor.rs
git commit -m "feat: 实现受控运维动作安全脚本生成与按服务器隔离的 SSH 会话池"
```

---

### 任务 4：Tauri IPC 命令集成与 `AppState` 生命周期接入

**文件：**
- 修改：`deploypilot/src-tauri/src/commands.rs`
- 修改：`deploypilot/src-tauri/src/main.rs`

- [ ] **步骤 1：更新 `AppState`、`save_server` / `delete_server` 与新增 5 个 IPC 命令**

- `commands.rs`：
  - `AppState` 新增 `pub ssh_pool: Arc<monitor::SshPool>`；
  - `save_server` 与 `delete_server` 改为 `pub async fn`（或异步触发驱逐）并在保存/删除后调用 `state.ssh_pool.invalidate(id).await`；
  - 新增 5 个 `#[tauri::command]`：
    - `get_server_snapshot(state, server_id: i64) -> Result<ServerSnapshot, String>`：读取服务器、凭据、固定服务列表、绑定到此服务器的 `(DeployProfile, Project)` 列表，执行 `monitor::exec_on_server(..., retry_on_disconnect = true)`，解析并组装返回 `ServerSnapshot`。
    - `execute_server_action(state, server_id: i64, action: ServerActionRequest) -> Result<ServerActionResult, String>`：按需读取 `remote_service` 或 `deploy_profile`，调用 `monitor::build_action_script`，经 `monitor::exec_on_server(..., retry_on_disconnect = false)` 执行（超时 30s），若输出含 `PROTECTED_PROCESS` 返回清晰中文错误并标 `ok: false`。
    - `list_remote_services(state, server_id: i64)`
    - `save_remote_service(state, input: RemoteServiceInput)`（校验名称非空与匹配值非空）
    - `delete_remote_service(state, id: i64)`
- `main.rs`：
  - `AppState` 初始化 `ssh_pool: Arc::new(monitor::SshPool::new())`；
  - `invoke_handler!` 注册上述 5 个命令；
  - 在退出流程中非阻塞触发 `ssh_pool` 清理（避免阻塞退出）。

- [ ] **步骤 2：全量 Rust 测试与 CLI 编译验证**

运行：
- `cargo test --manifest-path deploypilot/src-tauri/Cargo.toml`
- `cargo check --manifest-path deploypilot/yunsuo-cli/Cargo.toml --target-dir deploypilot/src-tauri/target`
预期：全部测试 PASS，无编译错误。

- [ ] **步骤 3：Commit**

```bash
cd deploypilot
git add src-tauri/src/commands.rs src-tauri/src/main.rs
git commit -m "feat: 注册服务器监控与固定服务 Tauri IPC 命令并接入 SSH 会话生命周期"
```

---

### 任务 5：前端类型、IPC/Mock、双入口导航与固定服务弹窗

**文件：**
- 修改：`deploypilot/src/ipc/types.ts`
- 修改：`deploypilot/src/ipc/index.ts`
- 修改：`deploypilot/src/stores/app.ts`
- 修改：`deploypilot/src/components/Sidebar.vue`
- 修改：`deploypilot/src/views/ServersView.vue`
- 创建：`deploypilot/src/components/RemoteServiceModal.vue`

- [ ] **步骤 1：同步前端类型与 `ipc/index.ts`（含完整拟真 Mock）**

- `src/ipc/types.ts`：补全 `ServiceCategory`、`RemoteServiceMatchType`、`RemoteService`、`RemoteServiceInput`、`SystemSummary`、`RemoteProcess`、`SystemdService`、`DockerContainer`、`RemoteServiceStatus`、`LinkedProjectStatus`、`ServerSnapshot`、`ServerActionRequest`、`ServerActionResult`。
- `src/ipc/index.ts`：新增 `getServerSnapshot`、`executeServerAction`、`listRemoteServices`、`saveRemoteService`、`deleteRemoteService` 五个 API 与拟真 `mockApi` 实现（涵盖 Nginx 4 workers、Nacos `:8848`、Spring Boot Java `:8080`、Python Uvicorn `:8000`、Node/Vite `:5173`、MySQL、Redis、Systemd 服务、Docker 容器及启停状态变更模拟）。

- [ ] **步骤 2：更新导航入口与创建 `RemoteServiceModal.vue`**

- `src/stores/app.ts`：`View` 增加 `{ kind: "monitor" }`，新增 `monitorServerId` 状态与 `openServerMonitor(serverId: number)` 方法。
- `src/components/Sidebar.vue`：在「本地运行」与「服务器」之间新增「服务器监控」导航项。
- `src/views/ServersView.vue`：卡片操作栏新增「运行监控」按钮，点击调用 `store.openServerMonitor(s.id)`。
- `src/components/RemoteServiceModal.vue`：实现新建/编辑及预填（`prefill`）固定服务弹窗，包含分类、匹配方式与匹配值、工作目录、启动/停止/重启命令、`log_path`（注明供后续远程日志查看使用）及后台启动防 SSH 阻塞提示。

- [ ] **步骤 3：运行前端构建验证**

运行：`npm --prefix deploypilot run build`
预期：`vue-tsc --noEmit && vite build` 零错误通过。

- [ ] **步骤 4：Commit**

```bash
cd deploypilot
git add src/ipc/types.ts src/ipc/index.ts src/stores/app.ts src/components/Sidebar.vue src/views/ServersView.vue src/components/RemoteServiceModal.vue
git commit -m "feat: 新增服务器监控前端 IPC/Mock、双入口导航与固定常用服务弹窗"
```

---

### 任务 6：服务器监控主视图（`ServerMonitorView.vue`）与全量验收

**文件：**
- 创建：`deploypilot/src/views/ServerMonitorView.vue`
- 修改：`deploypilot/src/App.vue`

- [ ] **步骤 1：实现 `ServerMonitorView.vue` 并挂载到 `App.vue`**

按规格 §5.2 及「审查重点」第 5 项完整实现：
- **服务器选择与刷新控制**：
  - 优先读取 `store.monitorServerId`（无则取第一台服务器），切换时同步回写 `store.monitorServerId`；
  - 递增请求序号 `refreshSeq` 丢弃过时异步响应；`loading` 防并发重入；
  - 定时自动刷新下拉（关闭 / 5s / 10s / 30s）仅对 `server_type === "ssh"` 生效，切到宝塔服务器或卸载组件（`onUnmounted`）时立即 `clearInterval`。
- **4 张紧凑资源概览卡**：CPU、内存、磁盘（≥85% 红 / ≥70% 黄）、系统与端口/活跃业务进程摘要。
- **操作回显条**：展示动作结果、耗时、可展开原始输出与关闭按钮；操作成功后延迟 800ms 自动刷新快照。
- **4 个页签（智能默认 Tab）**：
  - 首次加载若当前服务器无固定服务且无关联项目则自动展示「运行进程」，否则展示「关注与项目服务」；
  - **关注与项目服务**：固定常用服务卡片/列表（含未配 `stop_command` 且仅命中 1 个非受保护 PID 时复用 `ProcessSignal(term)` 优雅停止、命中多个 PID 时禁用并提示）+ 云梭已配置项目列表（一键重启 + 一键固定为服务）；
  - **运行进程**：8 类分类胶囊带计数 + 实时搜索 + 「显示系统进程」开关；展示业务名、分类标签、`master + N workers` 徽标、systemd 归属标签、端口胶囊、PID/用户、CPU/内存、运行时长、展开行详情（完整命令行 + `cwd`）、快捷操作（重启/校验重载/停止/强杀/固定为服务；受保护进程禁用停止/强杀）；
  - **Systemd 服务**（`has_systemd` 时展示）与 **Docker 容器**（`has_docker && containers.length > 0` 时展示）。
- **二次确认护栏**：所有停止 / 强杀 / 重启操作通过 `useDialogs().confirm` 弹窗确认，`is_prod_server` 醒目标红警示，`kill -9` 危险确认。
- 在 `src/App.vue` 注册渲染 `<ServerMonitorView v-else-if="store.view.kind === 'monitor'" />`。

- [ ] **步骤 2：全量自动化验证**

运行：
1. `npm --prefix deploypilot run build`
2. `cargo test --manifest-path deploypilot/src-tauri/Cargo.toml`
3. `cargo check --manifest-path deploypilot/yunsuo-cli/Cargo.toml --target-dir deploypilot/src-tauri/target`
预期：三项全部退出码 0，零报错零未处理警告。

- [ ] **步骤 3：Commit**

```bash
cd deploypilot
git add src/views/ServerMonitorView.vue src/App.vue
git commit -m "feat: 实现服务器运行监控主视图与可视化进程运维操作面板"
```
