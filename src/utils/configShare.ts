import type {
  DeployProfile,
  LocalRunMode,
  LocalService,
  LocalServiceInput,
  Project,
  ProjectDeployMode,
  ProjectInput,
  ProjectSourceType,
  ProjectType,
  Server,
} from "@/ipc/types";

export const SHARE_APP_ID = "yunsuo";
export const SHARE_SCHEMA_VERSION = 1;

/** 可分享的部署配置（已剥离本机 server_id 与任何凭据信息） */
export interface SharedDeployProfile {
  env_name: string;
  server_name_hint?: string;
  server_type_hint?: "ssh" | "bt";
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

/** 可分享的项目配置（local_path 仅在用户主动勾选时导出） */
export interface SharedProject {
  name: string;
  type: ProjectType;
  source_type: ProjectSourceType;
  deploy_mode: ProjectDeployMode;
  local_path?: string;
  build_command: string;
  artifact_path: string;
  pre_build_command: string | null;
}

/** 可分享的本地运行服务配置（work_dir 与敏感环境变量可选剥离/脱敏） */
export interface SharedLocalService {
  name: string;
  group_name: string;
  work_dir?: string;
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

export interface ProjectShareBundle {
  app: typeof SHARE_APP_ID;
  version: typeof SHARE_SCHEMA_VERSION;
  kind: "project_bundle";
  exported_at: string;
  project: SharedProject;
  profiles: SharedDeployProfile[];
}

export interface DeployProfileShareBundle {
  app: typeof SHARE_APP_ID;
  version: typeof SHARE_SCHEMA_VERSION;
  kind: "deploy_profile";
  exported_at: string;
  project_name_hint?: string;
  profiles: SharedDeployProfile[];
}

export interface LocalServicesShareBundle {
  app: typeof SHARE_APP_ID;
  version: typeof SHARE_SCHEMA_VERSION;
  kind: "local_services";
  exported_at: string;
  services: SharedLocalService[];
}

export type AnyShareBundle =
  | ProjectShareBundle
  | DeployProfileShareBundle
  | LocalServicesShareBundle;

const SENSITIVE_KEY_RE =
  /(PASS(WORD)?|PWD|SECRET|TOKEN|API[_-]?KEY|ACCESS[_-]?KEY|PRIVATE[_-]?KEY|CREDENTIAL|COOKIE)/i;

function nowIso(): string {
  return new Date().toISOString().slice(0, 19).replace("T", " ");
}

/** 清理文件名中的非法字符 */
export function sanitizeFileName(raw: string): string {
  return (
    raw
      .trim()
      .replace(/[<>:"/\\|?*\x00-\x1f]+/g, "-")
      .replace(/\s+/g, "-")
      .replace(/-+/g, "-")
      .replace(/^-|-$/g, "") || "yunsuo-config"
  );
}

/** 判断环境变量文本中是否包含疑似敏感键名 */
export function hasSensitiveEnvVars(envVars: string): boolean {
  if (!envVars.trim()) return false;
  return envVars.split(/\r?\n/).some((line) => {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) return false;
    const eqIdx = trimmed.indexOf("=");
    if (eqIdx <= 0) return false;
    const key = trimmed.slice(0, eqIdx).trim();
    return SENSITIVE_KEY_RE.test(key);
  });
}

/** 对环境变量文本中的疑似敏感键做脱敏替换，保留键名便于接收者补填 */
export function maskSensitiveEnvVars(envVars: string): string {
  if (!envVars.trim()) return "";
  return envVars
    .split(/\r?\n/)
    .map((line) => {
      const trimmed = line.trim();
      if (!trimmed || trimmed.startsWith("#")) return line;
      const eqIdx = line.indexOf("=");
      if (eqIdx <= 0) return line;
      const key = line.slice(0, eqIdx).trim();
      if (SENSITIVE_KEY_RE.test(key)) {
        return `${line.slice(0, eqIdx)}=<请填写>`;
      }
      return line;
    })
    .join("\n");
}

/**
 * 对命令行、JVM 参数与 URL 中常见的内联凭据做脱敏，防止配置分享时意外泄露密码或 Token
 */
export function maskSensitiveCommandText(text: string): string {
  if (!text) return text;
  let masked = text;
  // 1. URL Basic Auth: https://user:pass@host -> https://user:<请填写>@host
  masked = masked.replace(/(https?:\/\/[^/\s:@]+:)([^@\s/]+)(@)/gi, "$1<请填写>$3");
  // 2. Bearer / Basic Authorization 头
  masked = masked.replace(/\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]{6,}/gi, "$1 <请填写>");
  // 3. -Dxxx.password=val / --password=val / --token=val / KEY=val 形式
  masked = masked.replace(
    /((?:-D|--?)[A-Za-z0-9._-]*(?:pass(?:word)?|pwd|secret|token|api[_-]?key|access[_-]?key|private[_-]?key)[A-Za-z0-9._-]*=)("[^"]*"|'[^']*'|\S+)/gi,
    "$1<请填写>"
  );
  // 4. --password val / -p val（不含 -p 8080 这种纯数字端口）
  masked = masked.replace(
    /(--(?:pass(?:word)?|secret|token|api[_-]?key)\s+)("[^"]*"|'[^']*'|\S+)/gi,
    "$1<请填写>"
  );
  return masked;
}

function toSharedProfile(
  profile: DeployProfile,
  servers: Server[]
): SharedDeployProfile {
  const srv = servers.find((s) => s.id === profile.server_id);
  return {
    env_name: profile.env_name || "default",
    ...(srv ? { server_name_hint: srv.name, server_type_hint: srv.server_type } : {}),
    remote_dir: profile.remote_dir,
    site_dir: profile.site_dir || "current",
    jar_name: profile.jar_name,
    restart_command: maskSensitiveCommandText(profile.restart_command),
    health_check_url: maskSensitiveCommandText(profile.health_check_url),
    backup_keep: Number(profile.backup_keep) || 3,
    is_prod: !!profile.is_prod,
    strip_root: profile.strip_root !== false,
    log_path: profile.log_path,
  };
}

/** 构建「项目 + 部署配置」分享包 */
export function buildProjectShareBundle(
  project: Project,
  profiles: DeployProfile[],
  servers: Server[],
  options: { includeLocalPath: boolean }
): ProjectShareBundle {
  return {
    app: SHARE_APP_ID,
    version: SHARE_SCHEMA_VERSION,
    kind: "project_bundle",
    exported_at: nowIso(),
    project: {
      name: project.name,
      type: project.type,
      source_type: project.source_type,
      deploy_mode: project.deploy_mode,
      ...(options.includeLocalPath && project.local_path.trim()
        ? { local_path: project.local_path.trim() }
        : {}),
      build_command: maskSensitiveCommandText(project.build_command),
      artifact_path: project.artifact_path,
      pre_build_command: project.pre_build_command
        ? maskSensitiveCommandText(project.pre_build_command)
        : project.pre_build_command,
    },
    profiles: profiles.map((p) => toSharedProfile(p, servers)),
  };
}

/** 构建「仅部署配置」分享包 */
export function buildProfileShareBundle(
  profiles: DeployProfile[],
  servers: Server[],
  projectNameHint?: string
): DeployProfileShareBundle {
  return {
    app: SHARE_APP_ID,
    version: SHARE_SCHEMA_VERSION,
    kind: "deploy_profile",
    exported_at: nowIso(),
    ...(projectNameHint ? { project_name_hint: projectNameHint } : {}),
    profiles: profiles.map((p) => toSharedProfile(p, servers)),
  };
}

/** 构建「本地运行服务」分享包 */
export function buildLocalServicesShareBundle(
  services: LocalService[],
  options: {
    includeWorkDir: boolean;
    includeEnvVars: boolean;
    maskSecrets: boolean;
  }
): LocalServicesShareBundle {
  return {
    app: SHARE_APP_ID,
    version: SHARE_SCHEMA_VERSION,
    kind: "local_services",
    exported_at: nowIso(),
    services: services.map((s) => {
      const envVars = options.includeEnvVars
        ? options.maskSecrets
          ? maskSensitiveEnvVars(s.env_vars)
          : s.env_vars
        : "";
      return {
        name: s.name,
        group_name: s.group_name,
        ...(options.includeWorkDir && s.work_dir.trim()
          ? { work_dir: s.work_dir.trim() }
          : {}),
        module_path: s.module_path,
        run_mode: s.run_mode,
        build_command: options.maskSecrets
          ? maskSensitiveCommandText(s.build_command)
          : s.build_command,
        run_command: options.maskSecrets
          ? maskSensitiveCommandText(s.run_command)
          : s.run_command,
        spring_profile: s.spring_profile,
        jvm_args: options.maskSecrets
          ? maskSensitiveCommandText(s.jvm_args)
          : s.jvm_args,
        env_vars: envVars,
        port: Number(s.port) || 0,
        jdwp_port: Number(s.jdwp_port) || 0,
        sort_order: Number(s.sort_order) || 0,
      };
    }),
  };
}

/** 将分享包序列化为可读性良好的 JSON 文本 */
export function stringifyShareBundle(bundle: AnyShareBundle): string {
  return JSON.stringify(bundle, null, 2);
}

function asStr(v: unknown, fallback = ""): string {
  return typeof v === "string" ? v : fallback;
}

function asOptStr(v: unknown): string | undefined {
  return typeof v === "string" && v.trim() ? v.trim() : undefined;
}

function asNum(v: unknown, fallback = 0): number {
  const n = typeof v === "number" ? v : Number(v);
  return Number.isFinite(n) ? n : fallback;
}

function asBool(v: unknown, fallback = false): boolean {
  return typeof v === "boolean" ? v : fallback;
}

function normalizeProjectType(v: unknown): ProjectType {
  if (v === "java" || v === "package") return v;
  return "frontend";
}

function normalizeSourceType(v: unknown): ProjectSourceType {
  return v === "package" ? "package" : "source";
}

function normalizeDeployMode(v: unknown): ProjectDeployMode {
  if (v === "extract" || v === "file") return v;
  return "";
}

function normalizeRunMode(v: unknown): LocalRunMode {
  if (v === "jar" || v === "custom") return v;
  return "maven";
}

function parseSharedProfile(raw: unknown): SharedDeployProfile | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const o = raw as Record<string, unknown>;
  const remoteDir = asStr(o.remote_dir).trim();
  if (!remoteDir) return null;
  const serverType =
    o.server_type_hint === "ssh" || o.server_type_hint === "bt"
      ? o.server_type_hint
      : undefined;
  return {
    env_name: asStr(o.env_name, "default").trim() || "default",
    ...(asOptStr(o.server_name_hint) ? { server_name_hint: asOptStr(o.server_name_hint) } : {}),
    ...(serverType ? { server_type_hint: serverType } : {}),
    remote_dir: remoteDir,
    site_dir: asStr(o.site_dir, "current").trim() || "current",
    jar_name: asStr(o.jar_name).trim(),
    restart_command: asStr(o.restart_command).trim(),
    health_check_url: asStr(o.health_check_url).trim(),
    backup_keep: Math.max(1, Math.min(20, Math.round(asNum(o.backup_keep, 3)))),
    is_prod: asBool(o.is_prod, false),
    strip_root: asBool(o.strip_root, true),
    log_path: asStr(o.log_path).trim(),
  };
}

function parseSharedLocalService(raw: unknown): SharedLocalService | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const o = raw as Record<string, unknown>;
  const name = asStr(o.name).trim();
  if (!name) return null;
  const port = Math.max(0, Math.min(65535, Math.round(asNum(o.port, 0))));
  const jdwpPort = Math.max(0, Math.min(65535, Math.round(asNum(o.jdwp_port, 0))));
  return {
    name,
    group_name: asStr(o.group_name).trim(),
    ...(asOptStr(o.work_dir) ? { work_dir: asOptStr(o.work_dir) } : {}),
    module_path: asStr(o.module_path).trim(),
    run_mode: normalizeRunMode(o.run_mode),
    build_command: asStr(o.build_command).trim(),
    run_command: asStr(o.run_command).trim(),
    spring_profile: asStr(o.spring_profile).trim(),
    jvm_args: asStr(o.jvm_args).trim(),
    env_vars: asStr(o.env_vars),
    port,
    jdwp_port: jdwpPort,
    sort_order: Math.round(asNum(o.sort_order, 0)),
  };
}

/** 解析并校验用户粘贴或从文件读取的分享配置 JSON */
export function parseSharePayload(
  rawText: string
): { ok: true; bundle: AnyShareBundle } | { ok: false; error: string } {
  const trimmed = rawText.trim();
  if (!trimmed) {
    return { ok: false, error: "请先粘贴分享配置内容或选择 JSON 配置文件" };
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    return { ok: false, error: "内容不是有效的 JSON 格式，请确认是否完整复制" };
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    return { ok: false, error: "配置格式无效：顶层必须为 JSON 对象" };
  }
  const obj = parsed as Record<string, unknown>;
  if (obj.app !== undefined && obj.app !== SHARE_APP_ID) {
    return { ok: false, error: "这不是云梭生成的分享配置（app 标识不匹配）" };
  }
  const version = asNum(obj.version, SHARE_SCHEMA_VERSION);
  if (version > SHARE_SCHEMA_VERSION) {
    return {
      ok: false,
      error: `配置版本（v${version}）高于当前客户端支持的版本，请先更新云梭`,
    };
  }

  const kind = obj.kind;
  if (kind === "project_bundle") {
    const rawProj = obj.project;
    if (!rawProj || typeof rawProj !== "object" || Array.isArray(rawProj)) {
      return { ok: false, error: "项目分享配置缺少 project 字段" };
    }
    const p = rawProj as Record<string, unknown>;
    const name = asStr(p.name).trim();
    if (!name) {
      return { ok: false, error: "项目分享配置缺少有效的项目名称" };
    }
    const rawProfiles = Array.isArray(obj.profiles) ? obj.profiles : [];
    const profiles = rawProfiles
      .map(parseSharedProfile)
      .filter((x): x is SharedDeployProfile => x !== null);
    return {
      ok: true,
      bundle: {
        app: SHARE_APP_ID,
        version: SHARE_SCHEMA_VERSION,
        kind: "project_bundle",
        exported_at: asStr(obj.exported_at),
        project: {
          name,
          type: normalizeProjectType(p.type),
          source_type: normalizeSourceType(p.source_type),
          deploy_mode: normalizeDeployMode(p.deploy_mode),
          ...(asOptStr(p.local_path) ? { local_path: asOptStr(p.local_path) } : {}),
          build_command: asStr(p.build_command),
          artifact_path: asStr(p.artifact_path),
          pre_build_command:
            typeof p.pre_build_command === "string" ? p.pre_build_command : null,
        },
        profiles,
      },
    };
  }

  if (kind === "deploy_profile") {
    const rawProfiles = Array.isArray(obj.profiles) ? obj.profiles : [];
    const profiles = rawProfiles
      .map(parseSharedProfile)
      .filter((x): x is SharedDeployProfile => x !== null);
    if (profiles.length === 0) {
      return { ok: false, error: "部署配置分享包中未找到有效条目（缺少 remote_dir）" };
    }
    return {
      ok: true,
      bundle: {
        app: SHARE_APP_ID,
        version: SHARE_SCHEMA_VERSION,
        kind: "deploy_profile",
        exported_at: asStr(obj.exported_at),
        ...(asOptStr(obj.project_name_hint)
          ? { project_name_hint: asOptStr(obj.project_name_hint) }
          : {}),
        profiles,
      },
    };
  }

  if (kind === "local_services") {
    const rawServices = Array.isArray(obj.services) ? obj.services : [];
    const services = rawServices
      .map(parseSharedLocalService)
      .filter((x): x is SharedLocalService => x !== null);
    if (services.length === 0) {
      return { ok: false, error: "本地运行分享包中未找到有效的服务配置" };
    }
    return {
      ok: true,
      bundle: {
        app: SHARE_APP_ID,
        version: SHARE_SCHEMA_VERSION,
        kind: "local_services",
        exported_at: asStr(obj.exported_at),
        services,
      },
    };
  }

  return {
    ok: false,
    error: "无法识别的配置类型（仅支持项目配置、部署配置与本地运行配置）",
  };
}

/** 将 SharedProject 转为创建用的 ProjectInput */
export function sharedProjectToInput(
  shared: SharedProject,
  overrides: { name: string; local_path: string }
): ProjectInput {
  return {
    name: overrides.name.trim() || shared.name,
    type: shared.type,
    source_type: shared.source_type,
    deploy_mode: shared.deploy_mode,
    local_path: overrides.local_path.trim(),
    build_command: shared.build_command,
    artifact_path: shared.artifact_path,
    pre_build_command: shared.pre_build_command,
  };
}

/** 将 SharedLocalService 转为创建用的 LocalServiceInput */
export function sharedServiceToInput(
  shared: SharedLocalService,
  overrides: { work_dir: string; group_name?: string; sort_order?: number }
): LocalServiceInput {
  return {
    name: shared.name,
    group_name: overrides.group_name !== undefined ? overrides.group_name : shared.group_name,
    work_dir: overrides.work_dir.trim(),
    module_path: shared.module_path,
    run_mode: shared.run_mode,
    build_command: shared.build_command,
    run_command: shared.run_command,
    spring_profile: shared.spring_profile,
    jvm_args: shared.jvm_args,
    env_vars: shared.env_vars,
    port: shared.port,
    jdwp_port: shared.jdwp_port,
    sort_order: overrides.sort_order ?? shared.sort_order,
  };
}
