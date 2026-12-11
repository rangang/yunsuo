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

export interface DetectResult {
  type: "frontend" | "java" | null;
  build_command: string | null;
  artifact_path: string | null;
  name: string | null;
}

export type DeployEvent =
  | { type: "step"; project_id: number; step: string; status: "running" | "done" | "failed"; detail: string | null }
  | { type: "log"; project_id: number; line: string; level: "info" | "stdout" | "stderr" | "error" | "ok" }
  | { type: "progress"; project_id: number; uploaded: number; total: number; speed_bps: number }
  | { type: "finished"; project_id: number; ok: boolean; cancelled: boolean; message: string; duration_ms: number };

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
}

export interface HistoryRecord {
  id: number;
  project_id: number;
  server_id: number;
  env_name: string;
  kind: "deploy" | "rollback";
  status: "success" | "failed" | "cancelled";
  started_at: string;
  duration_ms: number;
  failed_step: string | null;
  message: string | null;
  log_file: string | null;
  backup_ref: string | null;
  remote_dir: string | null;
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