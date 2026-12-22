export interface Server {
  id: number;
  name: string;
  host: string;
  port: number;
  username: string;
  auth_type: "password" | "key" | "apikey";
  key_path: string | null;
  has_credential: boolean;
  created_at: string;
  server_type: "ssh" | "bt";
  panel_url: string | null;
  tls_insecure: boolean;
  pinned: boolean;
  sort_order: number;
}

export interface ServerInput {
  id?: number;
  name: string;
  host: string;
  port: number;
  username: string;
  auth_type: "password" | "key" | "apikey";
  key_path: string | null;
  secret?: string;
  server_type: "ssh" | "bt";
  panel_url?: string | null;
  tls_insecure?: boolean;
}

export type ProjectType = "frontend" | "java" | "package";
export type ProjectSourceType = "source" | "package";
export type ProjectDeployMode = "extract" | "file" | "";

export interface Project {
  id: number;
  name: string;
  type: ProjectType;
  source_type: ProjectSourceType;
  deploy_mode: ProjectDeployMode;
  local_path: string;
  build_command: string;
  artifact_path: string;
  pre_build_command: string | null;
  created_at: string;
  pinned: boolean;
  sort_order: number;
}

export interface ProjectInput {
  id?: number;
  name: string;
  type: ProjectType;
  source_type: ProjectSourceType;
  deploy_mode: ProjectDeployMode;
  local_path: string;
  build_command: string;
  artifact_path: string;
  pre_build_command: string | null;
}

export interface PackageInspectResult {
  path: string;
  name: string;
  exists: boolean;
  is_dir: boolean;
  size_bytes: number;
  modified_at: string | null;
  suggested_project_name: string;
  suggested_type: ProjectType;
  suggested_deploy_mode: "extract" | "file";
  format_label: string;
}

export interface DeployOptions {
  skip_build?: boolean;
  package_override?: string | null;
}

export interface PackageOptions {
  skip_build?: boolean;
  package_name?: string | null;
}

export interface FileDropEvent {
  kind: "over" | "drop" | "leave";
  paths: string[];
}

/** 计算项目生效的远程部署方式（兼容未显式设置 deploy_mode 的老项目） */
export function effectiveDeployMode(
  project: Pick<Project, "type" | "deploy_mode">
): "extract" | "file" {
  if (project.deploy_mode === "extract") return "extract";
  if (project.deploy_mode === "file") return "file";
  return project.type === "frontend" ? "extract" : "file";
}

/** 判断是否为成品包直传项目 */
export function isPackageProject(project: Pick<Project, "source_type">): boolean {
  return project.source_type === "package";
}

export interface TestResult {
  ok: boolean;
  latency_ms: number;
  os_info: string | null;
  message: string;
}

export interface DetectBuildOption {
  label: string;
  build_command: string;
  artifact_path: string;
  suggested_name: string | null;
  detail: string | null;
}

export interface EnvCheckItem {
  name: string;
  status: "ok" | "warn" | "missing";
  message: string;
}

export interface DetectResult {
  type: "frontend" | "java" | null;
  build_command: string | null;
  artifact_path: string | null;
  name: string | null;
  suggested_source_type: "source" | "package";
  framework: string | null;
  os_name: string;
  build_options: DetectBuildOption[];
  pre_build_command: string | null;
  needs_install: boolean;
  env_checks: EnvCheckItem[];
  warnings: string[];
  summary: string | null;
}

export type DeployEvent =
  | { type: "step"; project_id: number; step: string; status: "running" | "done" | "failed"; detail: string | null }
  | { type: "log"; project_id: number; line: string; level: "info" | "stdout" | "stderr" | "error" | "ok" }
  | { type: "progress"; project_id: number; uploaded: number; total: number; speed_bps: number }
  | {
      type: "finished";
      project_id: number;
      kind?: "deploy" | "rollback" | "package";
      env_name?: string;
      ok: boolean;
      cancelled: boolean;
      failed_step?: string | null;
      message: string;
      duration_ms: number;
      output_path?: string | null;
      backup_ref?: string | null;
    };

export interface DeployProfile {
  project_id: number;
  server_id: number;
  env_name: string;
  remote_dir: string;
  site_dir: string;
  jar_name: string;
  restart_command: string;
  health_check_url: string;
  backup_keep: number;
  is_prod: boolean;
  strip_root: boolean;
  log_path: string;
}

export interface SuggestProfileRequest {
  server_id: number;
  project_name: string;
  type: ProjectType;
  deploy_mode: "extract" | "file" | "";
  source_type: ProjectSourceType;
}

export interface RemoteDeployCandidate {
  label: string;
  source: string;
  score: number;
  remote_dir: string;
  site_dir: string;
  jar_name: string;
  restart_command: string;
  log_path: string;
  detail: string;
}

export interface SuggestedProfileResult {
  remote_dir: string;
  site_dir: string;
  jar_name: string;
  restart_command: string;
  health_check_url: string;
  backup_keep: number;
  is_prod: boolean;
  strip_root: boolean;
  log_path: string;
  probed_remote: boolean;
  matched_existing: boolean;
  summary: string;
  notes: string[];
  candidates: RemoteDeployCandidate[];
}

export interface HistoryRecord {
  id: number;
  project_id: number;
  server_id: number;
  env_name: string;
  kind: "deploy" | "rollback" | "package";
  status: "success" | "failed" | "cancelled";
  started_at: string;
  duration_ms: number;
  failed_step: string | null;
  message: string | null;
  log_file: string | null;
  backup_ref: string | null;
  remote_dir: string | null;
}

export interface HistoryPage {
  items: HistoryRecord[];
  total: number;
  page: number;
  page_size: number;
  success_count: number;
  avg_duration_ms: number;
}

export type LocalRunMode = "maven" | "jar" | "custom";

export interface LocalService {
  id: number;
  name: string;
  group_name: string;
  work_dir: string;
  module_path: string;
  run_mode: LocalRunMode;
  build_command: string;
  run_command: string;
  spring_profile: string;
  jvm_args: string;
  env_vars: string;
  port: number;
  jdwp_port: number;
  pinned: boolean;
  sort_order: number;
  created_at: string;
}

export interface LocalServiceInput {
  id?: number;
  name: string;
  group_name: string;
  work_dir: string;
  module_path: string;
  run_mode: LocalRunMode;
  build_command: string;
  run_command: string;
  spring_profile: string;
  jvm_args: string;
  env_vars: string;
  port: number;
  jdwp_port: number;
  sort_order: number;
}

export interface ScannedMavenModule {
  name: string;
  module_path: string;
  is_bootable: boolean;
  detected_port: number;
  reason: string;
}

export interface LocalLogLine {
  ts: string;
  text: string;
  level: "info" | "stdout" | "stderr" | "warn" | "error" | "ok";
}

export type LocalServiceStatus =
  | "stopped"
  | "building"
  | "starting"
  | "running"
  | "stopping"
  | "error";

export interface LocalServiceState {
  service_id: number;
  status: LocalServiceStatus;
  pid: number | null;
  detected_port: number | null;
  started_at: number | null;
  exit_code: number | null;
  port_conflict: boolean;
  stale_target: boolean;
  message: string | null;
}

export type LocalRunEvent =
  | { type: "state"; state: LocalServiceState }
  | { type: "log"; service_id: number; line: LocalLogLine }
  | { type: "log_batch"; service_id: number; lines: LocalLogLine[] }
  | { type: "cleared"; service_id: number };

/* ==================== 服务器运行监控与固定常用服务 ==================== */

export type ServiceCategory =
  | "nginx"
  | "nacos"
  | "java"
  | "python"
  | "node"
  | "database"
  | "other";

export type RemoteServiceMatchType = "systemd" | "keyword" | "port";

export interface RemoteService {
  id: number;
  server_id: number;
  name: string;
  category: ServiceCategory;
  match_type: RemoteServiceMatchType;
  match_value: string;
  start_command: string;
  stop_command: string;
  restart_command: string;
  log_path: string;
  work_dir: string;
  sort_order: number;
  created_at: string;
}

export interface RemoteServiceInput {
  id?: number;
  server_id: number;
  name: string;
  category: ServiceCategory;
  match_type: RemoteServiceMatchType;
  match_value: string;
  start_command: string;
  stop_command: string;
  restart_command: string;
  log_path: string;
  work_dir: string;
  sort_order: number;
}

export interface DiskMount {
  filesystem: string;
  mount: string;
  total_gb: number;
  used_gb: number;
  avail_gb: number;
  percent: number;
}

export interface TcpSummary {
  established: number;
  time_wait: number;
  close_wait: number;
  listen: number;
}

export interface PortBinding {
  proto: string;
  listen_addr: string;
  port: number;
  pid: number | null;
  process_name: string;
  category: ServiceCategory;
  user: string;
  cwd: string;
  args: string;
  systemd_unit: string | null;
  protected: boolean;
}

export interface SystemSummary {
  hostname: string;
  os_name: string;
  uptime_secs: number;
  load_avg: [number, number, number];
  cpu_cores: number;
  cpu_percent: number | null;
  mem_total_mb: number;
  mem_used_mb: number;
  mem_percent: number;
  swap_total_mb: number;
  swap_used_mb: number;
  swap_percent: number;
  net_rx_kbps: number | null;
  net_tx_kbps: number | null;
  tcp: TcpSummary;
  disk_mount: string;
  disk_total_gb: number;
  disk_used_gb: number;
  disk_percent: number;
  disks: DiskMount[];
}

export interface ServerNodeMetrics {
  server_id: number;
  online: boolean;
  latency_ms: number;
  sampled_at: string;
  hostname: string;
  os_name: string;
  cpu_cores: number | null;
  cpu_percent: number | null;
  mem_total_mb: number | null;
  mem_used_mb: number | null;
  mem_percent: number | null;
  disk_percent: number | null;
  disk_avail_gb: number | null;
  load_1m: number | null;
  uptime_secs: number | null;
  error: string | null;
}

export interface RemoteProcess {
  pid: number;
  ppid: number;
  user: string;
  category: ServiceCategory;
  display_name: string;
  comm: string;
  args: string;
  cpu_percent: number;
  mem_percent: number;
  rss_kb: number;
  uptime_secs: number | null;
  ports: number[];
  cwd: string;
  systemd_unit: string | null;
  worker_count: number;
  is_system: boolean;
  protected: boolean;
}

export interface SystemdService {
  unit: string;
  load_state: string;
  active_state: string;
  sub_state: string;
  description: string;
  category: ServiceCategory;
  is_system: boolean;
}

export interface DockerContainer {
  id: string;
  name: string;
  image: string;
  status: string;
  running: boolean;
  ports: string;
}

export interface RemoteServiceStatus {
  service: RemoteService;
  status: "running" | "stopped" | "failed" | string;
  pids: number[];
  ports: number[];
  cpu_percent: number;
  rss_kb: number;
  matched_unit: string | null;
}

export interface LinkedProjectStatus {
  project_id: number;
  project_name: string;
  project_type: ProjectType;
  deploy_mode: "extract" | "file";
  env_name: string;
  remote_dir: string;
  site_dir: string;
  jar_name: string;
  restart_command: string;
  log_path: string;
  is_prod: boolean;
  status: "running" | "stopped" | "failed" | "nginx_running" | "unknown" | string;
  pids: number[];
  ports: number[];
  detail: string;
}

export interface ServerSnapshot {
  server_id: number;
  server_name: string;
  server_type: "ssh" | "bt";
  is_prod_server: boolean;
  sampled_at: string;
  latency_ms: number;
  system: SystemSummary;
  processes: RemoteProcess[];
  systemd_services: SystemdService[];
  has_systemd: boolean;
  docker_containers: DockerContainer[];
  has_docker: boolean;
  remote_services: RemoteServiceStatus[];
  linked_projects: LinkedProjectStatus[];
  listening_ports: PortBinding[];
  total_listening_ports: number;
  active_business_procs: number;
}

export type ServerActionRequest =
  | { kind: "systemd"; unit: string; op: "start" | "stop" | "restart" | "reload" }
  | { kind: "nginx_reload" }
  | { kind: "process_signal"; pid: number; signal: "term" | "kill" }
  | { kind: "remote_service_op"; service_id: number; op: "start" | "stop" | "restart" }
  | { kind: "project_restart"; project_id: number; env_name: string }
  | { kind: "docker"; container_id: string; op: "start" | "stop" | "restart" }
  | { kind: "scan_large_dirs"; path: string }
  | { kind: "clean_deploy_backups"; remote_dir: string; keep: number };

export interface ServerActionResult {
  ok: boolean;
  exit_code: number;
  output: string;
  duration_ms: number;
  summary: string;
}

/* ==================== 远程项目与服务日志查看 ==================== */

export type LogSource =
  | { kind: "file"; path: string }
  | { kind: "systemd"; unit: string }
  | { kind: "docker"; container_id: string };

export interface LogDiscoverRequest {
  base_dir?: string | null;
  pid?: number | null;
  systemd_unit?: string | null;
  docker_id?: string | null;
  restart_command?: string | null;
  configured_log_path?: string | null;
}

export interface DiscoveredLogSource {
  source: LogSource;
  label: string;
  origin: "configured" | "proc_fd" | "systemd" | "docker" | "dir_scan" | string;
  size_bytes: number | null;
  modified_at: string | null;
}

export interface RemoteLogLine {
  text: string;
  level: "error" | "warn" | "info" | "stdout" | string;
}

export interface RemoteLogSnapshot {
  source: LogSource;
  source_label: string;
  lines: RemoteLogLine[];
  file_size_bytes: number | null;
  modified_at: string | null;
  truncated: boolean;
}

export type RemoteLogEvent =
  | { type: "batch"; stream_id: string; lines: RemoteLogLine[] }
  | { type: "state"; stream_id: string; status: "connected" | "ended" | "error" | string; message: string | null };

/* ==================== 内置交互式 SSH 终端与宝塔控制台 ==================== */

export interface BtTermExecResult {
  exit_code: number;
  output: string;
  cwd: string;
}

export type RemoteTermEvent =
  | { type: "output"; session_id: string; data: string }
  | { type: "state"; session_id: string; status: "connected" | "ended" | "error" | string; message: string | null };

function isSafeLogPath(path: string): boolean {
  if (!path.startsWith("/") || path.length < 2 || path.length > 1024) return false;
  if (/[\x00-\x1f\x7f]/.test(path)) return false;
  if (path.split("/").some((seg) => seg === "..")) return false;
  return true;
}

function isSafeSystemdUnit(unit: string): boolean {
  if (!unit || unit.length > 128 || unit.startsWith("-")) return false;
  return /^[A-Za-z0-9@._:-]+$/.test(unit);
}

function isSafeDockerId(id: string): boolean {
  if (!id || id.length > 128 || id.startsWith("-")) return false;
  return /^[A-Za-z0-9._:-]+$/.test(id);
}

/** 将 log_path 字符串解析为强类型 LogSource（与后端 remote_log.rs 白名单规则严格对齐） */
export function parseLogSpec(spec: string | null | undefined): LogSource | null {
  const trimmed = (spec ?? "").trim();
  if (!trimmed) return null;
  if (trimmed.startsWith("journalctl:")) {
    const unit = trimmed.slice("journalctl:".length).trim();
    if (!isSafeSystemdUnit(unit)) return null;
    return { kind: "systemd", unit: unit.endsWith(".service") ? unit : `${unit}.service` };
  }
  if (trimmed.startsWith("docker:")) {
    const id = trimmed.slice("docker:".length).trim();
    return isSafeDockerId(id) ? { kind: "docker", container_id: id } : null;
  }
  if (isSafeLogPath(trimmed)) {
    return { kind: "file", path: trimmed };
  }
  return null;
}

/** 将 LogSource 转为持久化用 log_path 规格字符串 */
export function formatLogSpec(source: LogSource): string {
  if (source.kind === "file") return source.path.trim();
  if (source.kind === "systemd") return `journalctl:${source.unit.trim()}`;
  return `docker:${source.container_id.trim()}`;
}