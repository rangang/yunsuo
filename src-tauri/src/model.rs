use serde::{Deserialize, Serialize};

fn default_server_type() -> String {
    "ssh".into()
}

fn default_source_type() -> String {
    "source".into()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
pub struct Server {
    pub id: i64,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: String,
    pub key_path: Option<String>,
    pub has_credential: bool,
    pub created_at: String,
    pub server_type: String,
    pub panel_url: Option<String>,
    pub tls_insecure: bool,
    pub pinned: bool,
    pub sort_order: i64,
}

#[derive(Debug, Deserialize)]
pub struct ServerInput {
    pub id: Option<i64>,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: String,
    pub key_path: Option<String>,
    /// 密码或私钥口令；None/空 = 保留已存凭据
    pub secret: Option<String>,
    #[serde(default = "default_server_type")]
    pub server_type: String,
    #[serde(default)]
    pub panel_url: Option<String>,
    #[serde(default)]
    pub tls_insecure: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Project {
    pub id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub source_type: String,
    pub deploy_mode: String,
    pub local_path: String,
    pub build_command: String,
    pub artifact_path: String,
    pub pre_build_command: Option<String>,
    pub created_at: String,
    pub pinned: bool,
    pub sort_order: i64,
}

impl Project {
    /// 判断是否为成品包直传项目（无源码、跳过本地构建）
    pub fn is_package_source(&self) -> bool {
        self.source_type == "package"
    }

    /// 返回生效的远程部署模式："extract"（解压覆盖目录）或 "file"（单文件原子替换）
    pub fn effective_deploy_mode(&self) -> &str {
        match self.deploy_mode.as_str() {
            "extract" => "extract",
            "file" => "file",
            _ => {
                if self.kind == "frontend" {
                    "extract"
                } else {
                    "file"
                }
            }
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ProjectInput {
    pub id: Option<i64>,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default = "default_source_type")]
    pub source_type: String,
    #[serde(default)]
    pub deploy_mode: String,
    #[serde(default)]
    pub local_path: String,
    #[serde(default)]
    pub build_command: String,
    #[serde(default)]
    pub artifact_path: String,
    pub pre_build_command: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub os_info: Option<String>,
    pub message: String,
}

/// 探测出的可选构建方案（前端多 build 脚本 / Maven 多模块）
#[derive(Debug, Clone, Serialize)]
pub struct DetectBuildOption {
    pub label: String,
    pub build_command: String,
    pub artifact_path: String,
    pub suggested_name: Option<String>,
    pub detail: Option<String>,
}

/// 本机运行环境检测条目
#[derive(Debug, Clone, Serialize)]
pub struct EnvCheckItem {
    pub name: String,
    /// "ok" | "warn" | "missing"
    pub status: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectResult {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub build_command: Option<String>,
    pub artifact_path: Option<String>,
    pub name: Option<String>,
    /// 建议来源模式："source" | "package"
    pub suggested_source_type: String,
    /// 识别出的框架/技术栈名称，如 "Vue + Vite"、"Spring Boot (Maven 多模块)"
    pub framework: Option<String>,
    /// 当前操作系统名称："Windows" | "macOS" | "Linux"
    pub os_name: String,
    /// 可选构建方案列表
    pub build_options: Vec<DetectBuildOption>,
    /// 建议的构建前钩子（例如缺失 node_modules 时建议安装依赖）
    pub pre_build_command: Option<String>,
    /// 前端项目是否缺少 node_modules
    pub needs_install: bool,
    /// 本机工具链环境体检结果
    pub env_checks: Vec<EnvCheckItem>,
    /// 面向用户的友好提示或告警
    pub warnings: Vec<String>,
    /// 简短识别摘要
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeployProfile {
    pub project_id: i64,
    pub server_id: i64,
    pub env_name: String,
    pub remote_dir: String,
    pub site_dir: String,
    pub jar_name: String,
    pub restart_command: String,
    pub health_check_url: String,
    pub backup_keep: i64,
    pub is_prod: bool,
    pub strip_root: bool,
    pub log_path: String,
}

#[derive(Debug, Deserialize)]
pub struct ProfileInput {
    pub project_id: i64,
    pub server_id: i64,
    pub env_name: String,
    pub remote_dir: String,
    pub site_dir: String,
    pub jar_name: String,
    pub restart_command: String,
    pub health_check_url: String,
    pub backup_keep: i64,
    pub is_prod: bool,
    #[serde(default = "default_true")]
    pub strip_root: bool,
    #[serde(default)]
    pub log_path: String,
}

/// 智能推荐部署配置请求
#[derive(Debug, Deserialize)]
pub struct SuggestProfileRequest {
    pub server_id: i64,
    pub project_name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub deploy_mode: String,
    #[serde(default = "default_source_type")]
    pub source_type: String,
}

/// 从目标服务器真实扫描出的部署位置候选项（运行中 Java 服务 / Nginx 站点 / 宝塔目录 / 已有目录）
#[derive(Debug, Clone, Serialize)]
pub struct RemoteDeployCandidate {
    /// 面向用户的展示名称，如 "yjl-auth.jar（运行中服务）" 或 "school.cn（Nginx 站点）"
    pub label: String,
    /// 来源标签："运行中服务" | "Nginx 站点" | "服务器目录" | "新建默认目录"
    pub source: String,
    /// 与当前项目的相似度评分（越高越靠前）
    pub score: i32,
    pub remote_dir: String,
    pub site_dir: String,
    pub jar_name: String,
    pub restart_command: String,
    pub log_path: String,
    pub detail: String,
}

/// 智能推荐部署配置结果（结合服务器远程探测与常规最佳实践）
#[derive(Debug, Clone, Serialize)]
pub struct SuggestedProfileResult {
    pub remote_dir: String,
    pub site_dir: String,
    pub jar_name: String,
    pub restart_command: String,
    pub health_check_url: String,
    pub backup_keep: i64,
    pub is_prod: bool,
    pub strip_root: bool,
    pub log_path: String,
    /// 是否成功连接服务器完成了远程探测
    pub probed_remote: bool,
    /// 是否在服务器上命中了已有运行服务或同名目录
    pub matched_existing: bool,
    /// 面向用户的简短中文说明
    pub summary: String,
    /// 补充说明（如探测明细或离线降级提示）
    pub notes: Vec<String>,
    /// 从服务器扫描出的真实部署目标候选列表（供用户直接点选回填全套配置）
    pub candidates: Vec<RemoteDeployCandidate>,
}

/// 成品包本地探测结果（供添加项目与部署页选包/拖放自动识别）
#[derive(Debug, Clone, Serialize)]
pub struct PackageInspectResult {
    pub path: String,
    pub name: String,
    pub exists: bool,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_at: Option<String>,
    pub suggested_project_name: String,
    pub suggested_type: String,
    pub suggested_deploy_mode: String,
    pub format_label: String,
}

/// 单次部署附加选项：支持源码跳过构建或临时替换成品包
#[derive(Debug, Clone, Default, Deserialize)]
pub struct DeployOptions {
    #[serde(default)]
    pub skip_build: bool,
    #[serde(default)]
    pub package_override: Option<String>,
}

/// 单次「仅打包」导出选项
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PackageOptions {
    #[serde(default)]
    pub skip_build: bool,
    #[serde(default)]
    pub package_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryRecord {
    pub id: i64,
    pub project_id: i64,
    pub server_id: i64,
    pub env_name: String,
    pub kind: String,
    pub status: String,
    pub started_at: String,
    pub duration_ms: i64,
    pub failed_step: Option<String>,
    pub message: Option<String>,
    pub log_file: Option<String>,
    pub backup_ref: Option<String>,
    pub remote_dir: Option<String>,
}

/// 部署历史分页查询结果（包含筛选条件下的全量统计，避免统计卡片仅反映当前页）
#[derive(Debug, Clone, Serialize)]
pub struct HistoryPage {
    pub items: Vec<HistoryRecord>,
    pub total: i64,
    pub page: u32,
    pub page_size: u32,
    pub success_count: i64,
    pub avg_duration_ms: i64,
}

/// 本地运行服务配置（支持 Maven 多模块快启、JAR 运行与自定义命令）
#[derive(Debug, Clone, Serialize)]
pub struct LocalService {
    pub id: i64,
    pub name: String,
    pub group_name: String,
    pub work_dir: String,
    pub module_path: String,
    pub run_mode: String,
    pub build_command: String,
    pub run_command: String,
    pub spring_profile: String,
    pub jvm_args: String,
    pub env_vars: String,
    pub port: u16,
    pub jdwp_port: u16,
    pub pinned: bool,
    pub sort_order: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LocalServiceInput {
    pub id: Option<i64>,
    pub name: String,
    #[serde(default)]
    pub group_name: String,
    pub work_dir: String,
    #[serde(default)]
    pub module_path: String,
    #[serde(default = "default_run_mode")]
    pub run_mode: String,
    #[serde(default)]
    pub build_command: String,
    #[serde(default)]
    pub run_command: String,
    #[serde(default)]
    pub spring_profile: String,
    #[serde(default)]
    pub jvm_args: String,
    #[serde(default)]
    pub env_vars: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub jdwp_port: u16,
    #[serde(default)]
    pub sort_order: i64,
}

fn default_run_mode() -> String {
    "maven".into()
}

/// 扫描 Maven 多模块返回的候选模块
#[derive(Debug, Clone, Serialize)]
pub struct ScannedMavenModule {
    pub name: String,
    pub module_path: String,
    pub is_bootable: bool,
    pub detected_port: u16,
    pub reason: String,
}

/// 本地运行单行日志
#[derive(Debug, Clone, Serialize)]
pub struct LocalLogLine {
    pub ts: String,
    pub text: String,
    pub level: String,
}

/// 本地服务实时状态快照
#[derive(Debug, Clone, Serialize)]
pub struct LocalServiceState {
    pub service_id: i64,
    pub status: String,
    pub pid: Option<u32>,
    pub detected_port: Option<u16>,
    pub started_at: Option<i64>,
    pub exit_code: Option<i32>,
    pub port_conflict: bool,
    pub stale_target: bool,
    pub message: Option<String>,
}

fn default_service_category() -> String {
    "other".into()
}

fn default_match_type() -> String {
    "keyword".into()
}

/// 远程服务器固定/常用服务配置（停机时仍展示，支持一键启停与日志路径预留）
#[derive(Debug, Clone, Serialize)]
pub struct RemoteService {
    pub id: i64,
    pub server_id: i64,
    pub name: String,
    pub category: String,
    pub match_type: String,
    pub match_value: String,
    pub start_command: String,
    pub stop_command: String,
    pub restart_command: String,
    pub log_path: String,
    pub work_dir: String,
    pub sort_order: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RemoteServiceInput {
    pub id: Option<i64>,
    pub server_id: i64,
    pub name: String,
    #[serde(default = "default_service_category")]
    pub category: String,
    #[serde(default = "default_match_type")]
    pub match_type: String,
    #[serde(default)]
    pub match_value: String,
    #[serde(default)]
    pub start_command: String,
    #[serde(default)]
    pub stop_command: String,
    #[serde(default)]
    pub restart_command: String,
    #[serde(default)]
    pub log_path: String,
    #[serde(default)]
    pub work_dir: String,
    #[serde(default)]
    pub sort_order: i64,
}

/// 单个真实磁盘分区挂载点容量信息
#[derive(Debug, Clone, Default, Serialize)]
pub struct DiskMount {
    pub filesystem: String,
    pub mount: String,
    pub total_gb: f64,
    pub used_gb: f64,
    pub avail_gb: f64,
    pub percent: f64,
}

/// TCP 连接状态统计（直接源自 /proc/net/tcp 与 /proc/net/tcp6）
#[derive(Debug, Clone, Default, Serialize)]
pub struct TcpSummary {
    pub established: u32,
    pub time_wait: u32,
    pub close_wait: u32,
    pub listen: u32,
}

/// 监听端口与占用进程映射条目（供端口占用速查器使用）
#[derive(Debug, Clone, Serialize)]
pub struct PortBinding {
    pub proto: String,
    pub listen_addr: String,
    pub port: u16,
    pub pid: Option<u32>,
    pub process_name: String,
    pub category: String,
    pub user: String,
    pub cwd: String,
    pub args: String,
    pub systemd_unit: Option<String>,
    pub protected: bool,
}

/// 服务器系统资源概览
#[derive(Debug, Clone, Default, Serialize)]
pub struct SystemSummary {
    pub hostname: String,
    pub os_name: String,
    pub uptime_secs: u64,
    pub load_avg: [f64; 3],
    pub cpu_cores: u32,
    pub cpu_percent: Option<f64>,
    pub mem_total_mb: u64,
    pub mem_used_mb: u64,
    pub mem_percent: f64,
    pub swap_total_mb: u64,
    pub swap_used_mb: u64,
    pub swap_percent: f64,
    pub net_rx_kbps: Option<f64>,
    pub net_tx_kbps: Option<f64>,
    pub tcp: TcpSummary,
    pub disk_mount: String,
    pub disk_total_gb: f64,
    pub disk_used_gb: f64,
    pub disk_percent: f64,
    pub disks: Vec<DiskMount>,
}

/// 侧边栏「服务器节点」轻量探测返回的真实遥测摘要
#[derive(Debug, Clone, Serialize)]
pub struct ServerNodeMetrics {
    pub server_id: i64,
    pub online: bool,
    pub latency_ms: u64,
    pub sampled_at: String,
    pub hostname: String,
    pub os_name: String,
    pub cpu_cores: Option<u32>,
    pub cpu_percent: Option<f64>,
    pub mem_total_mb: Option<u64>,
    pub mem_used_mb: Option<u64>,
    pub mem_percent: Option<f64>,
    pub disk_percent: Option<f64>,
    pub disk_avail_gb: Option<f64>,
    pub load_1m: Option<f64>,
    pub uptime_secs: Option<u64>,
    pub error: Option<String>,
}

/// 服务器上发现的单个运行进程（Nginx worker 折叠至 master）
#[derive(Debug, Clone, Serialize)]
pub struct RemoteProcess {
    pub pid: u32,
    pub ppid: u32,
    pub user: String,
    pub category: String,
    pub display_name: String,
    pub comm: String,
    pub args: String,
    pub cpu_percent: f64,
    pub mem_percent: f64,
    pub rss_kb: u64,
    pub uptime_secs: Option<u64>,
    pub ports: Vec<u16>,
    pub cwd: String,
    pub systemd_unit: Option<String>,
    pub worker_count: u32,
    pub is_system: bool,
    pub protected: bool,
}

/// 服务器上的 systemd 服务条目
#[derive(Debug, Clone, Serialize)]
pub struct SystemdService {
    pub unit: String,
    pub load_state: String,
    pub active_state: String,
    pub sub_state: String,
    pub description: String,
    pub category: String,
    pub is_system: bool,
}

/// 服务器上的 Docker 容器摘要
#[derive(Debug, Clone, Serialize)]
pub struct DockerContainer {
    pub id: String,
    pub name: String,
    pub image: String,
    pub status: String,
    pub running: bool,
    pub ports: String,
}

/// 固定常用服务结合实时快照计算出的运行态
#[derive(Debug, Clone, Serialize)]
pub struct RemoteServiceStatus {
    pub service: RemoteService,
    pub status: String,
    pub pids: Vec<u32>,
    pub ports: Vec<u16>,
    pub cpu_percent: f64,
    pub rss_kb: u64,
    pub matched_unit: Option<String>,
}

/// 绑定到该服务器的云梭项目及其实时推断状态
#[derive(Debug, Clone, Serialize)]
pub struct LinkedProjectStatus {
    pub project_id: i64,
    pub project_name: String,
    pub project_type: String,
    pub deploy_mode: String,
    pub env_name: String,
    pub remote_dir: String,
    pub site_dir: String,
    pub jar_name: String,
    pub restart_command: String,
    pub log_path: String,
    pub is_prod: bool,
    pub status: String,
    pub pids: Vec<u32>,
    pub ports: Vec<u16>,
    pub detail: String,
}

/// 服务器完整监控快照
#[derive(Debug, Clone, Serialize)]
pub struct ServerSnapshot {
    pub server_id: i64,
    pub server_name: String,
    pub server_type: String,
    pub is_prod_server: bool,
    pub sampled_at: String,
    pub latency_ms: u64,
    pub system: SystemSummary,
    pub processes: Vec<RemoteProcess>,
    pub systemd_services: Vec<SystemdService>,
    pub has_systemd: bool,
    pub docker_containers: Vec<DockerContainer>,
    pub has_docker: bool,
    pub remote_services: Vec<RemoteServiceStatus>,
    pub linked_projects: Vec<LinkedProjectStatus>,
    pub listening_ports: Vec<PortBinding>,
    pub total_listening_ports: usize,
    pub active_business_procs: usize,
}

/// 受控服务器运维动作（白名单枚举，禁止前端透传裸 shell）
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ServerActionRequest {
    Systemd { unit: String, op: String },
    NginxReload,
    ProcessSignal { pid: u32, signal: String },
    RemoteServiceOp { service_id: i64, op: String },
    ProjectRestart { project_id: i64, env_name: String },
    Docker { container_id: String, op: String },
    ScanLargeDirs { path: String },
    CleanDeployBackups { remote_dir: String, keep: u32 },
}

/// 服务器运维动作执行结果
#[derive(Debug, Clone, Serialize)]
pub struct ServerActionResult {
    pub ok: bool,
    pub exit_code: i32,
    pub output: String,
    pub duration_ms: u64,
    pub summary: String,
}

/* ==================== 远程项目与服务日志查看 ==================== */

/// 受控远程日志源（禁止前端传入裸命令）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogSource {
    File { path: String },
    Systemd { unit: String },
    Docker { container_id: String },
}

/// 远程日志自动嗅探上下文请求
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LogDiscoverRequest {
    #[serde(default)]
    pub base_dir: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub systemd_unit: Option<String>,
    #[serde(default)]
    pub docker_id: Option<String>,
    #[serde(default)]
    pub restart_command: Option<String>,
    #[serde(default)]
    pub configured_log_path: Option<String>,
}

/// 嗅探到的候选日志源
#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredLogSource {
    pub source: LogSource,
    pub label: String,
    pub origin: String,
    pub size_bytes: Option<u64>,
    pub modified_at: Option<String>,
}

/// 单行远程日志（已剥离 ANSI 与敏感信息脱敏）
#[derive(Debug, Clone, Serialize)]
pub struct RemoteLogLine {
    pub text: String,
    pub level: String,
}

/// 远程日志快照返回结果
#[derive(Debug, Clone, Serialize)]
pub struct RemoteLogSnapshot {
    pub source: LogSource,
    pub source_label: String,
    pub lines: Vec<RemoteLogLine>,
    pub file_size_bytes: Option<u64>,
    pub modified_at: Option<String>,
    pub truncated: bool,
}

/// SSH 实时跟随推送事件（通过 Tauri event `remote-log-event` 推送）
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RemoteLogEvent {
    Batch {
        stream_id: String,
        lines: Vec<RemoteLogLine>,
    },
    State {
        stream_id: String,
        status: String,
        message: Option<String>,
    },
}

/// 内置交互式 SSH 终端推送事件（通过 Tauri event `remote-term-event` 推送）
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RemoteTermEvent {
    Output {
        session_id: String,
        data: String,
    },
    State {
        session_id: String,
        status: String,
        message: Option<String>,
    },
}