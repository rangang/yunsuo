# 服务器运行状态与进程可视化运维 设计规格

日期：2026-12-11
状态：已经用户逐节批准
范围：deploypilot（云梭）子模块 B（服务器运行监控、业务进程发现、固定服务管理与可视化运维操作）

## 1. 背景与目标

用户希望在云梭桌面端直接查看目标服务器上各类项目与中间件的运行状况（如 Nginx、Nacos、Java、前端/Node、Python、数据库等），并直接在界面上执行启动、停止、重启、重载、强杀等运维操作，减少频繁登录服务器敲命令的成本。

已确认的核心需求与约束：

- **双通道全支持**：同时支持 SSH 服务器（引入轻量 SSH 会话复用，毫秒级响应，支持可选定时自动刷新）与宝塔面板 API 服务器（单次复合探针，按需手动刷新）。
- **零侵入设计**：不在目标服务器安装任何常驻 Agent，纯依赖标准 Linux 命令通过现有连接通道采集与控制。
- **三层覆盖**：
  1. 服务器系统资源概览（CPU、内存、磁盘、系统负载、运行时长）；
  2. 自动发现运行中的业务进程与监听端口（智能识别并分类 Nginx / Nacos / Java / Python / Node / 数据库中间件 / 其他，自动折叠 Nginx worker、默认去噪系统进程、识别所属 systemd 服务与可选 Docker 容器）；
  3. 固定/常用服务管理 + 自动关联云梭已配置项目（即使进程已停止也可一键启动），并预留 `log_path` 字段，为下一阶段 **子模块 C（远程项目日志查看）** 无缝打通入口。
- **双入口导航**：侧边栏新增「服务器监控」一级入口，「服务器」页每张卡片提供「运行监控」直达按钮。

明确不做（范围外）：远程日志实时查看与检索（子模块 C）、服务器常驻监控 Agent、历史时序监控曲线持久化、Nginx 配置文件在线可视化编辑器、Docker 镜像拉取/编排。

## 2. 后端架构与 SSH 会话复用

### 2.1 模块划分

新增独立模块 `src-tauri/src/monitor.rs`（导出至 `lib.rs`），内部划分为四个高内聚单元：

1. **`SshPool`（轻量 SSH 会话复用池，挂载于 `AppState`）**：
   - 结构：外层 `Mutex<HashMap<i64, Arc<tokio::sync::Mutex<Option<PooledSession>>>>>`，外层短锁只用于获取按 `server_id` 隔离的独立异步互斥槽位，确保不同服务器之间完全并发、互不阻塞；`PooledSession` 持有 `russh::client::Handle<ssh::TestHandler>` 与 `last_used: Instant`。
   - **空闲回收**：超过 300 秒（5 分钟）未使用的会话在下次取用前丢弃并重连。
   - **透明自愈**：复用会话执行命令若通道打开失败或断开，自动清除旧条目并透明重新建立一次新连接重试执行（仅对只读探针自动重试；对有副作用的运维动作仅在建连/打开 channel 阶段失败时重连一次，命令已发往远端后不重复执行，避免重复启停）。
   - **主动失效**：在 `commands::save_server` 与 `commands::delete_server` 成功后调用 `state.ssh_pool.invalidate(id).await` 主动断开并移除对应缓存，确保凭据或地址修改后立刻生效。
   - **应用退出清理**：退出时静默断开缓存中的会话。
2. **统一双通道执行入口**：
   - `exec_on_server(pool, server, secret, script, timeout_secs, retry_on_disconnect)`：
     - `server_type == "bt"` → 构造 `BtClient` 调用 `exec_script`（每次单条脚本，避免并发冲突可在同一 `server_id` 上复用取消标志与合理超时）；
     - `server_type == "ssh"` → 走 `SshPool`。
3. **只读探针生成与纯函数解析器**：`build_probe_script()` 与 `parse_snapshot(raw: &str) -> ParsedProbe`，100% 离线可单测。
4. **运维动作安全校验与脚本生成器**：`build_action_script(action, ctx) -> Result<ActionScript, String>`，所有远端操作命令由 Rust 白名单模板生成，禁止前端传入任意裸 shell 命令。

### 2.2 数据模型扩展（`remote_service` 表）

在 `store.rs::init` 中新增 `remote_service` 表（存储用户在各服务器上固定的常用服务）：

```sql
CREATE TABLE IF NOT EXISTS remote_service (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    server_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    category TEXT NOT NULL DEFAULT 'other',
    match_type TEXT NOT NULL DEFAULT 'keyword',
    match_value TEXT NOT NULL DEFAULT '',
    start_command TEXT NOT NULL DEFAULT '',
    stop_command TEXT NOT NULL DEFAULT '',
    restart_command TEXT NOT NULL DEFAULT '',
    log_path TEXT NOT NULL DEFAULT '',
    work_dir TEXT NOT NULL DEFAULT '',
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
);
```

数据完整性与取值约定：

- `category` 取值：`nginx` \| `nacos` \| `java` \| `python` \| `node` \| `database` \| `other`。
- `match_type` 取值：`systemd`（匹配 systemd 单元名，如 `nginx.service`） \| `keyword`（匹配运行进程命令行或可执行名关键字，不区分大小写） \| `port`（匹配监听端口号，如 `8848`）。
- 删除服务器时（`store::delete_server`）联动执行 `DELETE FROM remote_service WHERE server_id=?1`，避免孤儿记录。
- `log_path` 预留给子模块 C（可填写远程日志绝对路径如 `/opt/order/logs/app.log`，或 `journalctl:order-service` 等单元标识），本阶段仅负责持久化与表单展示。

## 3. 单次复合只读探针与智能分类解析

### 3.1 复合只读探针脚本（`build_probe_script()`）

单次执行即采集完整快照（POSIX `/bin/sh` 兼容，无 jq / python 硬依赖，任意单个探测命令不可用时均以 `2>/dev/null || true` 降级跳过），使用独占哨兵行分段：

1. **`===YS_SYS===`**：
   - `HOSTNAME=<hostname>`
   - `OS=<读取 /etc/os-release 的 PRETTY_NAME，兜底 uname -srm>`
   - `UPTIME=<读取 /proc/uptime 第一列>`
   - `LOAD=<读取 /proc/loadavg 前三列>`
   - `CORES=<nproc 兜底 grep -c ^processor /proc/cpuinfo>`
   - `CPU1=<head -n 1 /proc/stat>` → `sleep 0.2`（若 `sleep 0.2` 不支持小数则自动跳过第二次并退化显示 load）→ `CPU2=<head -n 1 /proc/stat>`
   - `MEM_TOTAL=<MemTotal KB>`、`MEM_AVAIL=<MemAvailable KB，缺失时用 MemFree+Buffers+Cached 计算>`
   - `DISK=<df -Pk / | tail -n 1>`（挂载点、总 KB、已用 KB、使用率%）
2. **`===YS_PORTS===`**：
   - 若 `command -v ss` 可用，执行 `ss -tlnp 2>/dev/null || true`；否则若 `command -v netstat` 可用，执行 `netstat -tlnp 2>/dev/null || true`。
3. **`===YS_PROCS===` 与 `===YS_PROC_META===`**：
   - 优先 `ps -eo pid=,ppid=,user:24=,pcpu=,pmem=,rss=,etimes=,comm=,args= --sort=-rss 2>/dev/null`，若不支持 `--sort` 或 `etimes` 则降级 `ps -eo pid=,ppid=,user=,pcpu=,pmem=,rss=,comm=,args= 2>/dev/null`。
   - 随后输出 `===YS_PROC_META===`：取内存靠前的前 80 个非内核进程 PID，逐一读取 `readlink /proc/$p/cwd`（将控制符/制表符规范为空格）与 `/proc/$p/cgroup` 中首个 `*.service` 单元名，按 `<pid>\t<cwd>\t<systemd_unit>` 输出，无权限时留空不报错。
4. **`===YS_SYSTEMD===`**：
   - 若 `command -v systemctl` 可用，先输出 `HAS_SYSTEMD=1`，再输出 `systemctl list-units --type=service --all --no-pager --no-legend --plain 2>/dev/null || true`（最多取前 300 行）。
5. **`===YS_DOCKER===`**：
   - 若 `command -v docker` 可用，先输出 `HAS_DOCKER=1`，再输出 `docker ps -a --format '{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}' 2>/dev/null || true`。

### 3.2 Rust 侧结构化解析与分类规则

1. **系统指标解析（`SystemSummary`）**：
   - CPU 使用率由 `CPU1` 与 `CPU2` 的 `(total_delta - idle_delta) / total_delta * 100.0` 精确计算（夹紧到 `0.0..=100.0`）；无 `CPU2` 时为 `None`。
   - 内存：`used_mb = (total_kb - avail_kb) / 1024`，`total_mb = total_kb / 1024`，计算 `mem_percent`。
   - 磁盘：解析 `df -Pk /` 输出的总量 GB、已用 GB、使用率百分比与挂载点。
2. **端口映射解析**：
   - 从 `ss -tlnp` 提取 `Local Address:Port`（兼容 IPv4 `0.0.0.0:8080`、`127.0.0.1:8848` 与 IPv6 `[::]:80`、`*:80`）和 `pid=(\d+)`；
   - 从 `netstat -tlnp` 提取第 4 列端口与最后一列 `(\d+)/`；
   - 聚合为 `HashMap<u32, Vec<u16>>`（升序去重）。
3. **进程分类（`classify_process`）与业务名提取**：
   按严格优先级依次匹配（均忽略大小写）：
   - `nginx`：`comm` 或 `args` 含 `nginx` → 展示名 `Nginx`（识别 master / worker）。
   - `nacos`：`args` 含 `nacos-server`、`com.alibaba.nacos` 或 `nacos.home` → 展示名 `Nacos`（**优先于 `java`**）。
   - `java`：`comm == "java"` 或 `args` 含 `.jar` / `catalina` / `org.springframework` → 依次尝试提取 `-Dspring.application.name=<name>`、`-jar <...>/<file>.jar`（取文件名）、Tomcat `catalina.base` 目录名，兜底 `Java 进程`。
   - `python`：`comm` 以 `python` 开头，或 `args` 含 `uvicorn` / `gunicorn` / `celery` / `flask` / `manage.py` / `.py` → 提取 `uvicorn <app>`、`gunicorn <app>`、或第一个 `.py` 脚本文件名。
   - `node`：`comm` 为 `node` / `nodejs` / `npm` / `pnpm` / `bun` / `deno` / `pm2`，或 `args` 含 `vite` / `next-server` / `nuxt` / `pm2` → 提取 `pm2`、入口 `.js`/`.ts`/`.mjs` 文件名或工作目录末段名。
   - `database`：`comm` 或 `args` 命中 `mysqld` / `mariadbd` / `postgres` / `redis-server` / `mongod` / `rabbitmq` / `kafka` / `elasticsearch` / `minio` / `etcd` / `zookeeper` / `clickhouse` → 提取对应标准服务名（如 `MySQL`、`Redis`、`PostgreSQL`、`MinIO`）。
   - `other`：其余非系统基础进程（如 Go / Rust 自研二进制、Caddy、Frp 等），展示名为可执行文件名。
4. **Nginx Worker 自动折叠**：
   - 将同属一个 Nginx master（`ppid == master_pid`，且 `args` 含 `nginx: worker process` 或 `cache manager`）的子进程合并折叠至 master 条目：记录 `worker_count`、累加 `cpu_percent` 与 `rss_kb`、合并监听端口。
5. **系统噪声标注（`is_system: bool`）**：
   - 过滤掉内核线程（`comm` 或 `args` 被 `[...]` 包裹）与本次探针自身进程；
   - 将 `pid <= 1`、以及已知纯系统底座进程（`sshd`、`systemd`、`systemd-*`、`dbus-daemon`、`rsyslogd`、`crond`、`cron`、`agetty`、`udevd`、`irqbalance`、`polkitd`、`networkd`、`chronyd`、`BT-Panel`、`BT-Task`）标注 `is_system = true`（且同时标注 `protected = true` 表示受保护不可终止）；
   - 前端默认仅显示 `!is_system`（或监听了业务端口的进程），勾选「显示系统进程」可切换查看全部。
6. **固定服务与云梭关联项目状态自动匹配**：
   - **固定服务（`RemoteServiceStatus`）**：按 `match_type` 匹配：
     - `systemd` → 查 `systemd_services` 中同名单元（自动兼容省略 `.service` 后缀），`active == "active"` 判定 `running`，否则 `stopped`/`failed`；并从 `processes` 中关联出同 `systemd_unit` 的主进程获取 PID、端口、CPU、内存。
     - `keyword` → 在运行进程中不区分大小写匹配 `args`、`display_name` 或 `comm` 包含 `match_value`，汇总所有命中 PID、端口、CPU、内存；有命中即 `running`，无命中为 `stopped`。
     - `port` → 在运行进程中匹配 `ports` 包含该端口号的进程。
   - **云梭关联项目（`LinkedProjectStatus`）**：查询绑定到当前 `server_id` 的所有 `deploy_profile` 与对应 `project`：
     - `file` 模式项目：优先按 `jar_name`（非空时）或 `remote_dir`（含文件名/目录名）匹配运行进程；若 `restart_command` 含 `systemctl restart <unit>` 同时交叉匹配该 systemd 单元；
     - `extract`（前端）模式项目：关联服务器上的 Nginx 运行状态（有 Nginx 在跑标为 `nginx_running` 并标注站点路径 `remote_dir/site_dir`，方便一键校验重载 Nginx）。

## 4. 运维操作与安全护栏

### 4.1 强类型动作请求（`ServerActionRequest`）

所有运维动作经由统一 Tauri IPC `execute_server_action(server_id: i64, action: ServerActionRequest) -> Result<ServerActionResult, String>` 执行：

```rust
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ServerActionRequest {
    Systemd { unit: String, op: String },                // op: start | stop | restart | reload
    NginxReload,                                         // nginx -t && (systemctl reload nginx || nginx -s reload)
    ProcessSignal { pid: u32, signal: String },          // signal: term | kill
    RemoteServiceOp { service_id: i64, op: String },     // op: start | stop | restart
    ProjectRestart { project_id: i64, env_name: String },// 执行 deploy_profile.restart_command
    Docker { container_id: String, op: String },         // op: start | stop | restart
}

#[derive(Debug, Serialize)]
pub struct ServerActionResult {
    pub ok: bool,
    pub exit_code: i32,
    pub output: String,
    pub duration_ms: u64,
    pub summary: String,
}
```

### 4.2 安全校验与防失联规则

1. **参数白名单校验**：
   - `Systemd.unit`：非空且仅允许 ASCII 字母、数字、`. _ - @`（禁止空格、`/`、`..` 及任意 shell 元字符）；`op` 仅限 `start` \| `stop` \| `restart` \| `reload`。
   - `Docker.container_id`：非空且仅允许 ASCII 字母、数字、`. _ -`；`op` 仅限 `start` \| `stop` \| `restart`。
   - `ProcessSignal.signal`：仅限 `term`（`-15`）或 `kill`（`-9`）。
2. **进程防误杀黑名单（双端防御）**：
   - Rust 后端直接拒绝 `pid <= 1`；
   - 生成的远端脚本在 `kill` 前读取 `/proc/$PID/comm` 与 `/proc/$PID/cmdline`，若匹配 `sshd`、`systemd`、`init`、`BT-Panel`、`BT-Task` 或等于当前 shell `$$` / `$PPID`，输出 `PROTECTED_PROCESS` 并以非 0 退出，绝不执行 `kill`。
3. **权限自适应包装（`sudo_prefix`）**：
   - 对于 `systemctl`、`nginx`、`kill` 等特权操作，脚本开头自动检测：`if [ "$(id -u)" -eq 0 ]; then SUDO=""; elif command -v sudo >/dev/null 2>&1 && sudo -n true 2>/dev/null; then SUDO="sudo -n"; else SUDO=""; fi`，兼顾 root、宝塔（root）与配置了 `NOPASSWD` 的非 root SSH 用户；失败时返回完整 stderr（如权限不足提示）。
4. **Nginx 配置校验并重载**：
   - 先执行 `$SUDO nginx -t 2>&1`，失败立即退出并原样返回错误行；成功再执行 `if command -v systemctl >/dev/null 2>&1 && systemctl is-active --quiet nginx 2>/dev/null; then $SUDO systemctl reload nginx; else $SUDO nginx -s reload; fi`。
5. **固定服务命令执行与防 SSH 阻塞**：
   - 若 `RemoteServiceOp` 对应记录的自定义命令为空且 `match_type == "systemd"`，自动回退执行安全白名单 `systemctl <op> <match_value>`；
   - 若 `op == "restart"` 且 `restart_command` 为空但同时配了 `stop_command` 与 `start_command`，按顺序执行 `stop_command` → `sleep 1` → `start_command`；
   - 非 `systemd` 类型的固定服务若 `stop_command` 留空：前端在仅命中 1 个非受保护 PID 时直接复用 `ProcessSignal { pid, signal: "term" }` 优雅停止；命中多个 PID 时禁用快捷停止并提示「请编辑填写停止命令或到运行进程页按 PID 操作」，避免误杀无关进程。
   - 对于用户自定义启动命令，弹窗表单明确提示后台启动建议追加 `</dev/null >/path/to/app.log 2>&1 &`，同时后端对动作设置 30 秒超时保护，防止误写前台阻塞命令导致无限挂起。
6. **二次确认护栏（前端强制）**：
   - `ServerSnapshot` 直接附带 `is_prod_server: bool`（由后端根据 `deploy_profile` 中是否存在 `server_id = 当前服务器 AND is_prod = 1` 计算返回）；
   - 所有 `stop`、`kill`、`term`、`restart` 操作必须经确认弹窗（使用现有 `useDialogs().confirm`）确认后方可执行，弹窗标明目标服务器、服务/进程名、PID/端口；若 `is_prod_server == true`，标题与文案醒目标注「生产服务器」警示；`kill -9`（强杀）以危险红按钮提示强制终止风险。

## 5. 前端界面与交互设计

### 5.1 导航与状态管理

- `src/stores/app.ts`：`View` 类型新增 `{ kind: "monitor" }`；新增 `monitorServerId: ref<number | null>(null)` 与 `openServerMonitor(serverId: number)` 方法，支持记住上次查看的服务器并从「服务器」页一键跳转。
- `src/components/Sidebar.vue`：在「本地运行」与「服务器」之间新增一级导航项 **「服务器监控」**。
- `src/views/ServersView.vue`：每张服务器卡片操作区在「测试连接」旁新增 **「运行监控」** 按钮，点击调用 `store.openServerMonitor(s.id)`。

### 5.2 主视图（`src/views/ServerMonitorView.vue`）

1. **顶部工具栏**：
   - 服务器下拉选择器（显示名称、SSH/宝塔标识、主机/面板地址，挂载生产环境时展示红色「生产」徽标）；
   - 「刷新」按钮 + 上次采样时间与耗时（如 `11:52:03 · 142ms`）；
   - 自动刷新下拉（关闭 / 5 秒 / 10 秒 / 30 秒）：仅 `server_type === "ssh"` 启用，切离页面或组件卸载时立即清理定时器，且并发防重入（上一轮刷新未结束时不重叠触发）；宝塔服务器禁用自动刷新并显示「宝塔模式仅手动刷新」；
   - 「＋ 添加固定服务」按钮。
2. **资源概览卡片区（4 列栅格）**：
   - **CPU**：实时使用率百分比 + 进度条 + 核心数与 1/5/15 分钟负载；
   - **内存**：已用 / 总内存（GB）+ 百分比进度条；
   - **磁盘（`/`）**：已用 / 总容量（GB）+ 百分比进度条（≥85% 标红、≥70% 标黄）；
   - **系统与服务摘要**：OS 名称、运行时长、监听端口数、活跃业务进程数。
3. **操作执行回显条**：
   - 执行任意启停/重载/强杀后出现在资源卡下方，展示成功/失败徽标、耗时与摘要；提供「查看输出」折叠区展示命令原始 stdout/stderr 及关闭按钮；操作成功后延迟约 800ms 自动触发一次快照刷新以同步最新状态。
4. **多页签视图（智能默认 Tab）**：
   - **Tab 1：关注与项目服务**（当服务器已有固定服务或关联云梭项目时默认选中；否则首次自动切到 Tab 2「运行进程」）：
     - **固定常用服务**：展示名称、分类徽标、运行状态点（绿运行/灰停止/红失败）、匹配规则、PID、监听端口、CPU/内存，操作按钮含 **启动 / 重启 / 停止 / 编辑 / 删除**（`nginx` 分类额外带 **校验并重载**；`log_path` 已配置时展示路径提示，留待子模块 C 点击查看）；
     - **云梭已配置项目**：展示项目名、环境徽标（含生产标红）、远程目录、推断运行态与匹配进程摘要，操作按钮含 **执行重启命令**（未配重启命令则提示）与 **固定为服务**（预填项目信息快速创建固定服务）。
   - **Tab 2：运行进程**：
     - 分类过滤胶囊：**全部 / Nginx / Nacos / Java / Python / Node·前端 / 数据库中间件 / 其他**（带每类计数）；
     - 关键字搜索框（实时过滤名称、端口、PID、用户、命令行、工作目录）+ 「显示系统进程」复选框；
     - 进程表格：业务名（含分类色标、`master + N workers` 徽标、若识别出 `systemd_unit` 显示服务标签）、监听端口胶囊（如 `:80` `:8848`）、PID / 用户、CPU% / 内存、运行时长、操作栏（**重启[仅识别出 systemd 时] / 校验重载[仅 Nginx] / 停止 / 强杀 / 固定为服务**；受保护进程禁用停止/强杀并 hover 提示原因；点击行展开完整命令行与工作目录 `cwd`）。
   - **Tab 3：Systemd 服务**（仅当 `has_systemd` 为真时显示）：
     - 状态筛选（全部 / 运行中 / 失败 / 已停止）+ 关键词搜索 +「仅看常见与业务服务」过滤开关；
     - 操作栏：**启动 / 重启 / 重载 / 停止**。
   - **Tab 4：Docker 容器**（仅当 `has_docker && docker_containers.length > 0` 时显示）：
     - 展示容器名、镜像、状态、端口映射，操作栏：**启动 / 重启 / 停止**。

### 5.3 固定服务弹窗（`src/components/RemoteServiceModal.vue`）

- 支持新建、编辑及从运行进程/云梭项目一键预填。
- 字段：服务名称（必填）、分类、匹配方式（systemd 服务名 / 进程关键字 / 监听端口）与匹配值（必填）、工作目录（可选）、启动命令、停止命令、重启命令、日志路径（可选，注明“供后续远程日志查看功能使用”）。
- 底部给出后台启动防 SSH 阻塞提示（`nohup ... </dev/null >app.log 2>&1 &`）。

## 6. Tauri IPC 与浏览器 Mock 清单

新增 Tauri Commands（注册于 `main.rs`）：

| Command | 参数 | 返回 | 说明 |
|---|---|---|---|
| `get_server_snapshot` | `server_id: i64` | `Result<ServerSnapshot, String>` | 执行复合探针并聚合固定服务、云梭项目、进程、systemd、Docker |
| `execute_server_action` | `server_id: i64, action: ServerActionRequest` | `Result<ServerActionResult, String>` | 执行受控运维动作 |
| `list_remote_services` | `server_id: i64` | `Result<Vec<RemoteService>, String>` | 查询指定服务器的固定服务 |
| `save_remote_service` | `input: RemoteServiceInput` | `Result<RemoteService, String>` | 新建或更新固定服务 |
| `delete_remote_service` | `id: i64` | `Result<(), String>` | 删除固定服务 |

浏览器调试模式（`src/ipc/index.ts` 的 `mockApi`）完整模拟上述 5 个接口：提供包含 Nginx（含 4 workers）、Nacos（`:8848`）、Spring Boot Java（`:8080`）、Python Uvicorn（`:8000`）、Node/Vite、MySQL、Redis、Systemd 服务与 Docker 容器的拟真快照数据，并模拟启停/重载/强杀后的状态更新。

## 7. 测试与验证计划

1. **Rust 单元测试（`cargo test`）**：
   - `store.rs`：`remote_service` 表的增删改查、排序，以及 `delete_server` 联动清理测试。
   - `monitor.rs`（探针解析与分类）：
     - 多发行版模拟输出（`ss` 正常与降级 `netstat`、`MemAvailable` 存在与缺失降级、CPU 两帧差值计算、无 systemd/无 Docker 降级）；
     - 分类与可读名提取（Nacos 优先于 Java、`-jar` 与 `-Dspring.application.name`、Python `uvicorn`/`.py`、Node/PM2、数据库中间件、Go 二进制）；
     - Nginx master + 多 worker 折叠与内存/CPU/端口合并；
     - 系统进程去噪与 `protected` 标记；
     - 固定服务（`systemd` / `keyword` / `port` 三种模式）与云梭关联项目状态匹配。
   - `monitor.rs`（安全校验与动作脚本）：
     - `systemd` 单元名与 `docker` 容器 ID 注入拦截；
     - `ProcessSignal` 拒绝 `pid <= 1`、非法信号，且脚本包含远端防失联黑名单二次校验；
     - `NginxReload` 包含 `nginx -t` 先验再 reload 逻辑；
     - `RemoteServiceOp` 在 `systemd` 模式缺省自定义命令时正确回退 `systemctl`。
2. **前端与全局构建验证**：
   - `npm run build`（`vue-tsc --noEmit && vite build`）零错误通过；
   - `cargo test --manifest-path src-tauri/Cargo.toml` 全套通过；
   - `cargo check --manifest-path yunsuo-cli/Cargo.toml --target-dir src-tauri/target` 编译通过。
