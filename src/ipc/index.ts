//! IPC 封装：Tauri 环境走 invoke；纯浏览器（npm run dev 调试 UI）走内存 mock。
import { invoke } from "@tauri-apps/api/core";
import type {
  BtTermExecResult,
  DeployEvent,
  DeployOptions,
  DeployProfile,
  DetectResult,
  DiscoveredLogSource,
  FileDropEvent,
  HistoryPage,
  HistoryRecord,
  LocalLogLine,
  LocalRunEvent,
  LocalService,
  LocalServiceInput,
  LocalServiceState,
  LogDiscoverRequest,
  LogSource,
  PackageInspectResult,
  PackageOptions,
  Project,
  ProjectInput,
  RemoteLogEvent,
  RemoteLogSnapshot,
  RemoteProcess,
  RemoteService,
  RemoteServiceInput,
  RemoteTermEvent,
  ScannedMavenModule,
  Server,
  ServerActionRequest,
  ServerActionResult,
  ServerInput,
  ServerNodeMetrics,
  ServerSnapshot,
  SuggestProfileRequest,
  SuggestedProfileResult,
  TestResult,
} from "./types";

export const isTauri =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/* ---------- 浏览器 mock（仅 UI 调试用） ---------- */
type DeployListener = (e: DeployEvent) => void;
const mockListeners = new Set<DeployListener>();
type LocalRunListener = (e: LocalRunEvent) => void;
const mockLocalListeners = new Set<LocalRunListener>();
type RemoteLogListener = (e: RemoteLogEvent) => void;
const mockRemoteLogListeners = new Set<RemoteLogListener>();
type RemoteTermListener = (e: RemoteTermEvent) => void;
const mockRemoteTermListeners = new Set<RemoteTermListener>();
const mockRemoteLogTimers = new Map<
  string,
  { init: ReturnType<typeof setTimeout>; tick: ReturnType<typeof setInterval> }
>();
let mockRemoteLogSeq = 1;

let mockLocalSeq = 3;
const mockLocalServices: LocalService[] = [
  {
    id: 1, name: "app-gateway", group_name: "my-cloud",
    work_dir: "D:\\projects\\my-cloud", module_path: "app-gateway",
    run_mode: "maven", build_command: "mvn install -pl app-gateway -am -DskipTests",
    run_command: "", spring_profile: "dev", jvm_args: "-Xmx512m -Xms256m",
    env_vars: "", port: 8080, jdwp_port: 5005, pinned: false, sort_order: 1,
    created_at: "2026-12-08 09:00:00",
  },
  {
    id: 2, name: "app-auth", group_name: "my-cloud",
    work_dir: "D:\\projects\\my-cloud", module_path: "app-auth",
    run_mode: "maven", build_command: "mvn install -pl app-auth -am -DskipTests",
    run_command: "", spring_profile: "dev", jvm_args: "-Xmx512m",
    env_vars: "", port: 9200, jdwp_port: 0, pinned: false, sort_order: 2,
    created_at: "2026-12-08 09:01:00",
  },
  {
    id: 3, name: "my-admin-web", group_name: "前端联调",
    work_dir: "D:\\projects\\my-admin-web", module_path: "",
    run_mode: "custom", build_command: "", run_command: "npm run dev",
    spring_profile: "", jvm_args: "", env_vars: "", port: 5173, jdwp_port: 0, pinned: false, sort_order: 1,
    created_at: "2026-12-08 09:02:00",
  },
];
const mockLocalStates = new Map<number, LocalServiceState>();
const mockLocalLogs = new Map<number, LocalLogLine[]>();

let mockRemoteSeq = 2;
const mockRemoteServices: RemoteService[] = [
  {
    id: 1, server_id: 1, name: "Nginx 网关", category: "nginx",
    match_type: "systemd", match_value: "nginx.service",
    start_command: "", stop_command: "", restart_command: "",
    log_path: "/var/log/nginx/error.log", work_dir: "/etc/nginx",
    sort_order: 1, created_at: "2026-12-11 09:00:00",
  },
  {
    id: 2, server_id: 1, name: "Nacos 注册中心", category: "nacos",
    match_type: "port", match_value: "8848",
    start_command: "sh /opt/nacos/bin/startup.sh -m standalone </dev/null >/opt/nacos/logs/start.out 2>&1 &",
    stop_command: "sh /opt/nacos/bin/shutdown.sh", restart_command: "",
    log_path: "/opt/nacos/logs/start.out", work_dir: "/opt/nacos",
    sort_order: 2, created_at: "2026-12-11 09:05:00",
  },
];
const mockStoppedPids = new Set<number>();

let mockSeq = 3;
const mockServers: Server[] = [
  {
    id: 1, name: "生产服务器", host: "47.98.12.34", port: 22, username: "root",
    auth_type: "key", key_path: "C:\\Users\\me\\.ssh\\id_ed25519",
    has_credential: true, created_at: "2026-11-18 10:00:00",
    server_type: "ssh", panel_url: null, tls_insecure: false,
    pinned: false, sort_order: 0,
  },
  {
    id: 2, name: "测试服务器", host: "192.168.1.100", port: 22, username: "deploy",
    auth_type: "password", key_path: null,
    has_credential: true, created_at: "2026-11-18 10:05:00",
    server_type: "ssh", panel_url: null, tls_insecure: false,
    pinned: false, sort_order: 1,
  },
  {
    id: 3, name: "宝塔面板（生产）", host: "47.98.12.34", port: 0, username: "",
    auth_type: "apikey", key_path: null,
    has_credential: true, created_at: "2026-11-18 10:08:00",
    server_type: "bt", panel_url: "https://47.98.12.34:8888", tls_insecure: true,
    pinned: false, sort_order: 2,
  },
];
const mockProjects: Project[] = [
  {
    id: 1, name: "my-vue-app", type: "frontend", source_type: "source", deploy_mode: "extract",
    local_path: "D:\\projects\\my-vue-app",
    build_command: "npm run build", artifact_path: "dist",
    pre_build_command: null, created_at: "2026-11-18 10:10:00",
    pinned: false, sort_order: 0,
  },
  {
    id: 2, name: "order-service", type: "java", source_type: "source", deploy_mode: "file",
    local_path: "D:\\projects\\order-service",
    build_command: "mvn -DskipTests package", artifact_path: "target/*.jar",
    pre_build_command: null, created_at: "2026-11-18 10:12:00",
    pinned: false, sort_order: 1,
  },
  {
    id: 3, name: "gateway-pkg", type: "java", source_type: "package", deploy_mode: "file",
    local_path: "",
    build_command: "", artifact_path: "D:\\packages\\gateway-1.2.0.jar",
    pre_build_command: null, created_at: "2026-12-11 10:00:00",
    pinned: false, sort_order: 2,
  },
];
const delay = (ms: number) => new Promise((r) => setTimeout(r, ms));

const mockApi = {
  async list_servers(): Promise<Server[]> {
    await delay(80);
    return [...mockServers]
      .sort((a, b) => Number(b.pinned) - Number(a.pinned) || a.sort_order - b.sort_order || a.id - b.id)
      .map((s) => ({ ...s }));
  },
  async save_server({ input }: { input: ServerInput }): Promise<Server> {
    await delay(80);
    if (input.id) {
      const s = mockServers.find((x) => x.id === input.id)!;
      Object.assign(s, input, {
        has_credential: s.has_credential || !!input.secret,
      });
      return { ...s };
    }
    const maxOrder = mockServers
      .filter((x) => !x.pinned)
      .reduce((acc, x) => Math.max(acc, x.sort_order), 0);
    const s: Server = {
      ...input,
      id: ++mockSeq,
      key_path: input.key_path ?? null,
      panel_url: input.panel_url ?? null,
      tls_insecure: input.tls_insecure ?? false,
      has_credential: !!input.secret,
      created_at: new Date().toISOString().slice(0, 19).replace("T", " "),
      pinned: false,
      sort_order: maxOrder + 1,
    };
    mockServers.push(s);
    return { ...s };
  },
  async delete_server({ id }: { id: number }): Promise<void> {
    const i = mockServers.findIndex((x) => x.id === id);
    if (i >= 0) mockServers.splice(i, 1);
  },
  async toggle_server_pin({ id, pinned }: { id: number; pinned: boolean }): Promise<Server> {
    const s = mockServers.find((x) => x.id === id);
    if (!s) throw new Error(`服务器不存在 (id=${id})`);
    const peers = mockServers.filter((x) => x.pinned === pinned && x.id !== id);
    const minOrder = peers.length > 0 ? Math.min(...peers.map((x) => x.sort_order)) : 1;
    s.pinned = pinned;
    s.sort_order = peers.length > 0 ? minOrder - 1 : 0;
    return { ...s };
  },
  async reorder_servers({ orderedIds }: { orderedIds: number[] }): Promise<void> {
    orderedIds.forEach((id, idx) => {
      const s = mockServers.find((x) => x.id === id);
      if (s) s.sort_order = idx;
    });
  },
  async test_server(): Promise<TestResult> {
    await delay(600);
    return { ok: true, latency_ms: 32, os_info: "Linux 5.15.0 (mock)", message: "连接成功" };
  },
  async test_server_draft(): Promise<TestResult> {
    await delay(600);
    return { ok: true, latency_ms: 45, os_info: "Linux 5.15.0 (mock)", message: "连接成功" };
  },
  async list_projects(): Promise<Project[]> {
    await delay(80);
    return [...mockProjects]
      .sort((a, b) => Number(b.pinned) - Number(a.pinned) || a.sort_order - b.sort_order || a.id - b.id)
      .map((p) => ({ ...p }));
  },
  async save_project({ input }: { input: ProjectInput }): Promise<Project> {
    await delay(80);
    if (input.id) {
      const p = mockProjects.find((x) => x.id === input.id)!;
      Object.assign(p, input);
      return { ...p };
    }
    const maxOrder = mockProjects
      .filter((x) => !x.pinned)
      .reduce((acc, x) => Math.max(acc, x.sort_order), 0);
    const p: Project = {
      ...input,
      id: ++mockSeq,
      created_at: new Date().toISOString().slice(0, 19).replace("T", " "),
      pinned: false,
      sort_order: maxOrder + 1,
    };
    mockProjects.push(p);
    return { ...p };
  },
  async clone_project({ input }: { sourceId: number; input: ProjectInput; copyProfiles: boolean }): Promise<Project> {
    await delay(80);
    const maxOrder = mockProjects
      .filter((x) => !x.pinned)
      .reduce((acc, x) => Math.max(acc, x.sort_order), 0);
    const p: Project = {
      ...input,
      id: ++mockSeq,
      created_at: new Date().toISOString().slice(0, 19).replace("T", " "),
      pinned: false,
      sort_order: maxOrder + 1,
    };
    mockProjects.push(p);
    return { ...p };
  },
  async delete_project({ id }: { id: number }): Promise<void> {
    const i = mockProjects.findIndex((x) => x.id === id);
    if (i >= 0) mockProjects.splice(i, 1);
  },
  async toggle_project_pin({ id, pinned }: { id: number; pinned: boolean }): Promise<Project> {
    const p = mockProjects.find((x) => x.id === id);
    if (!p) throw new Error(`项目不存在 (id=${id})`);
    const peers = mockProjects.filter((x) => x.pinned === pinned && x.id !== id);
    const minOrder = peers.length > 0 ? Math.min(...peers.map((x) => x.sort_order)) : 1;
    p.pinned = pinned;
    p.sort_order = peers.length > 0 ? minOrder - 1 : 0;
    return { ...p };
  },
  async reorder_projects({ orderedIds }: { orderedIds: number[] }): Promise<void> {
    orderedIds.forEach((id, idx) => {
      const p = mockProjects.find((x) => x.id === id);
      if (p) p.sort_order = idx;
    });
  },
  async detect_project({ path }: { path: string }): Promise<DetectResult> {
    await delay(120);
    const name = path.split(/[\\/]/).filter(Boolean).pop() ?? null;
    const isJava = /java|service|cloud|boot|backend|api/i.test(path);
    if (isJava) {
      return {
        type: "java",
        build_command: "mvn -DskipTests -pl app-admin -am package",
        artifact_path: "app-admin/target/*.jar",
        name: "app-admin",
        suggested_source_type: "source",
        framework: "Spring Boot (Maven 多模块)",
        os_name: "Windows",
        build_options: [
          {
            label: "app-admin（可启动服务）",
            build_command: "mvn -DskipTests -pl app-admin -am package",
            artifact_path: "app-admin/target/*.jar",
            suggested_name: "app-admin",
            detail: "含 Spring Boot 启动类",
          },
          {
            label: "app-gateway（可启动服务）",
            build_command: "mvn -DskipTests -pl app-gateway -am package",
            artifact_path: "app-gateway/target/*.jar",
            suggested_name: "app-gateway",
            detail: "含 Spring Boot 启动类",
          },
        ],
        pre_build_command: null,
        needs_install: false,
        env_checks: [
          { name: "Java", status: "ok", message: "v17.0.10" },
          { name: "Maven", status: "ok", message: "已自动适配 IDEA 内置 Maven" },
        ],
        warnings: [],
        summary: "已识别为 Spring Boot (Maven 多模块)，扫描到 2 个模块，已默认选中「app-admin」",
      };
    }
    return {
      type: "frontend",
      build_command: "pnpm run build:prod",
      artifact_path: "dist",
      name,
      suggested_source_type: "source",
      framework: "Vue + Vite",
      os_name: "Windows",
      build_options: [
        {
          label: "生产环境构建 (build:prod)",
          build_command: "pnpm run build:prod",
          artifact_path: "dist",
          suggested_name: null,
          detail: "vite build --mode production",
        },
        {
          label: "默认构建 (build)",
          build_command: "pnpm run build",
          artifact_path: "dist",
          suggested_name: null,
          detail: "vite build",
        },
      ],
      pre_build_command: null,
      needs_install: false,
      env_checks: [
        { name: "Node.js", status: "ok", message: "v20.11.1" },
        { name: "pnpm", status: "ok", message: "v9.15.0（已自动匹配项目锁文件）" },
        { name: "项目依赖", status: "ok", message: "已安装 node_modules" },
      ],
      warnings: [],
      summary: "已识别为 Vue + Vite 前端项目，已按当前 Windows 环境（pnpm）自动适配",
    };
  },
  async suggest_deploy_profile({ req }: { req: SuggestProfileRequest }): Promise<SuggestedProfileResult> {
    await delay(260);
    const server = mockServers.find((s) => s.id === req.server_id);
    const isBt = server?.server_type === "bt";
    const slug = (req.project_name || "app").toLowerCase().replace(/[^a-z0-9_-]+/g, "-").replace(/^-|-$/g, "") || "app";
    const isFile = req.deploy_mode === "file" || (req.deploy_mode === "" && req.type !== "frontend");
    const isProd = !!server && /生产|线上|prod/i.test(server.name);
    if (isFile) {
      const remoteDir = isBt ? `/www/server/java/${slug}` : `/opt/${slug}`;
      const jarName = req.type === "java" && req.source_type !== "package" ? `${slug}.jar` : "";
      return {
        remote_dir: remoteDir,
        site_dir: "current",
        jar_name: jarName,
        restart_command: `systemctl restart ${slug}`,
        health_check_url: "",
        backup_keep: 3,
        is_prod: isProd,
        strip_root: true,
        log_path: `journalctl:${slug}`,
        probed_remote: true,
        matched_existing: true,
        summary: `已从「${server?.name ?? "目标服务器"}」识别到匹配的部署位置，也可在下方下拉切换`,
        notes: [`已匹配运行目录与服务：${slug}`],
        candidates: [
          {
            label: `${jarName || slug}（运行中服务）`,
            source: "运行中服务",
            score: 130,
            remote_dir: remoteDir,
            site_dir: "current",
            jar_name: jarName,
            restart_command: `systemctl restart ${slug}`,
            log_path: `journalctl:${slug}`,
            detail: `${remoteDir}/${jarName}`,
          },
          {
            label: `新建默认目录（${remoteDir}）`,
            source: "新建默认目录",
            score: 0,
            remote_dir: remoteDir,
            site_dir: "current",
            jar_name: jarName,
            restart_command: "",
            log_path: "",
            detail: remoteDir,
          },
        ],
      };
    }
    const webDir = isBt ? `/www/wwwroot/${slug}` : `/var/www/${slug}`;
    return {
      remote_dir: webDir,
      site_dir: "current",
      jar_name: "",
      restart_command: isBt ? "" : "systemctl reload nginx",
      health_check_url: "",
      backup_keep: 3,
      is_prod: isProd,
      strip_root: true,
      log_path: "",
      probed_remote: true,
      matched_existing: false,
      summary: `已连通「${server?.name ?? "目标服务器"}」并按服务器规范自动生成部署配置`,
      notes: [],
      candidates: [
        {
          label: `${slug}.example.com（Nginx 站点）`,
          source: "Nginx 站点",
          score: 125,
          remote_dir: webDir,
          site_dir: "current",
          jar_name: "",
          restart_command: isBt ? "" : "systemctl reload nginx",
          log_path: "",
          detail: `${webDir}/current`,
        },
        {
          label: `新建默认目录（${webDir}）`,
          source: "新建默认目录",
          score: 0,
          remote_dir: webDir,
          site_dir: "current",
          jar_name: "",
          restart_command: isBt ? "" : "systemctl reload nginx",
          log_path: "",
          detail: webDir,
        },
      ],
    };
  },
  async inspect_package({ path }: { path: string }): Promise<PackageInspectResult> {
    await delay(50);
    const trimmed = path.trim();
    const name = trimmed.split(/[\\/]/).filter(Boolean).pop() ?? trimmed;
    const lower = name.toLowerCase();
    const isDir = !name.includes(".");
    let suggestedType: PackageInspectResult["suggested_type"] = "package";
    let suggestedMode: "extract" | "file" = "file";
    let formatLabel = "单文件";
    let stem = name;
    if (isDir) {
      suggestedType = "frontend";
      suggestedMode = "extract";
      formatLabel = "目录";
    } else if (lower.endsWith(".tar.gz")) {
      suggestedType = "frontend";
      suggestedMode = "extract";
      formatLabel = "TAR.GZ 压缩包";
      stem = name.slice(0, -7) || name;
    } else if (lower.endsWith(".tgz")) {
      suggestedType = "frontend";
      suggestedMode = "extract";
      formatLabel = "TAR.GZ 压缩包";
      stem = name.slice(0, -4) || name;
    } else if (lower.endsWith(".zip")) {
      suggestedType = "frontend";
      suggestedMode = "extract";
      formatLabel = "ZIP 压缩包";
      stem = name.slice(0, -4) || name;
    } else if (lower.endsWith(".jar")) {
      suggestedType = "java";
      suggestedMode = "file";
      formatLabel = "JAR 包";
      stem = name.slice(0, -4) || name;
    } else if (lower.endsWith(".war")) {
      suggestedType = "java";
      suggestedMode = "file";
      formatLabel = "WAR 包";
      stem = name.slice(0, -4) || name;
    } else {
      stem = name.replace(/\.[^.]+$/, "") || name;
    }
    return {
      path: trimmed,
      name,
      exists: true,
      is_dir: isDir,
      size_bytes: 28.4 * 1048576,
      modified_at: "2026-12-11 10:30:00",
      suggested_project_name: stem,
      suggested_type: suggestedType,
      suggested_deploy_mode: suggestedMode,
      format_label: formatLabel,
    };
  },
  async get_profile(): Promise<DeployProfile | null> {
    return {
      project_id: 1, server_id: 1, env_name: "default", remote_dir: "/var/www/myapp",
      site_dir: "current", jar_name: "app.jar",
      restart_command: "sudo systemctl reload nginx",
      health_check_url: "https://myapp.example.com", backup_keep: 3, is_prod: true,
      strip_root: true, log_path: "/var/log/nginx/error.log",
    };
  },
  async save_profile({ input }: { input: DeployProfile }): Promise<DeployProfile> {
    return { ...input };
  },
  async list_environments(): Promise<string[]> {
    return ["default", "生产"];
  },
  async list_profiles_by_project({ projectId }: { projectId: number }): Promise<DeployProfile[]> {
    return [
      {
        project_id: projectId,
        server_id: 1,
        env_name: "default",
        remote_dir: "/var/www/myapp",
        site_dir: "current",
        jar_name: "app.jar",
        restart_command: "sudo systemctl reload nginx",
        health_check_url: "https://myapp.example.com",
        backup_keep: 3,
        is_prod: true,
        strip_root: true,
        log_path: "/var/log/nginx/error.log",
      },
    ];
  },
  async get_setting({ key, default: def }: { key: string; default?: string }): Promise<string> {
    if (key === "maven_path") return "";
    return def ?? "1";
  },
  async set_setting(): Promise<void> {},
  async send_test_notification(): Promise<void> {},
  async save_text_file(): Promise<void> {},
  async read_text_file(): Promise<string> {
    throw new Error("浏览器调试模式请通过文件选择器读取");
  },
  async open_log_dir(): Promise<void> {},
  async reveal_path(): Promise<void> {},
  async cleanup_old_logs(): Promise<number> {
    return 0;
  },
  async list_history({ projectId }: { projectId?: number | null } = {}): Promise<HistoryRecord[]> {
    const all: HistoryRecord[] = [
      {
        id: 28, project_id: 1, server_id: 1, env_name: "生产", kind: "deploy", status: "success",
        started_at: "2026-12-22 14:33:01", duration_ms: 133000, failed_step: null,
        message: "部署成功（mock）", log_file: "deploy_mock.log", backup_ref: "20261222_143201",
        remote_dir: "/var/www/myapp",
      },
      {
        id: 27, project_id: 2, server_id: 1, env_name: "default", kind: "deploy", status: "failed",
        started_at: "2026-12-22 11:20:12", duration_ms: 101000, failed_step: "deploy",
        message: "远程部署失败（退出码 1）", log_file: "deploy_mock2.log", backup_ref: "20261222_111712",
        remote_dir: "/opt/order-service",
      },
      {
        id: 26, project_id: 1, server_id: 1, env_name: "生产", kind: "rollback", status: "success",
        started_at: "2026-12-21 18:05:44", duration_ms: 12000, failed_step: null,
        message: "已回滚到最新备份（mock）", log_file: null, backup_ref: null,
        remote_dir: "/var/www/myapp",
      },
    ];
    // 补充更多 mock 历史记录，方便在纯浏览器调试模式下验证分页切换
    for (let id = 25; id >= 1; id--) {
      const pid = (id % 3) + 1;
      const isPkg = pid === 3 && id % 4 === 0;
      const status: HistoryRecord["status"] =
        id % 7 === 0 ? "failed" : id % 11 === 0 ? "cancelled" : "success";
      const day = String(Math.max(1, 20 - Math.floor((25 - id) / 2))).padStart(2, "0");
      const hour = String(9 + (id % 12)).padStart(2, "0");
      const min = String((id * 7) % 60).padStart(2, "0");
      all.push({
        id,
        project_id: pid,
        server_id: isPkg ? 0 : pid === 2 ? 2 : 1,
        env_name: isPkg ? "local" : pid === 1 ? "生产" : "default",
        kind: isPkg ? "package" : id % 9 === 0 ? "rollback" : "deploy",
        status,
        started_at: `2026-12-${day} ${hour}:${min}:15`,
        duration_ms: 18000 + (id % 9) * 14500,
        failed_step: status === "failed" ? "deploy" : null,
        message: status === "failed" ? "远程重启超时（mock）" : "操作完成（mock）",
        log_file: `deploy_mock_${id}.log`,
        backup_ref: status === "success" && !isPkg ? `202612${day}_${hour}${min}15` : null,
        remote_dir: isPkg ? "D:\\exports\\gateway-pkg.jar" : pid === 1 ? "/var/www/myapp" : "/opt/order-service",
      });
    }
    return projectId != null ? all.filter((r) => r.project_id === projectId) : all;
  },
  async list_history_page({
    projectId,
    page = 1,
    pageSize = 20,
  }: {
    projectId?: number | null;
    page?: number;
    pageSize?: number;
  }): Promise<HistoryPage> {
    await delay(60);
    const all = await mockApi.list_history({ projectId });
    const safeSize = Math.min(100, Math.max(1, Math.floor(pageSize)));
    const total = all.length;
    const totalPages = Math.max(1, Math.ceil(total / safeSize));
    const effectivePage = Math.min(Math.max(1, Math.floor(page)), totalPages);
    const start = (effectivePage - 1) * safeSize;
    const successCount = all.filter((r) => r.status === "success").length;
    const avgDurationMs = total
      ? Math.round(all.reduce((acc, r) => acc + r.duration_ms, 0) / total)
      : 0;
    return {
      items: all.slice(start, start + safeSize),
      total,
      page: effectivePage,
      page_size: safeSize,
      success_count: successCount,
      avg_duration_ms: avgDurationMs,
    };
  },
  async list_project_deploy_statuses(): Promise<Record<number, string>> {
    const records = await mockApi.list_history();
    const map: Record<number, string> = {};
    for (const r of records) {
      if (r.kind === "package") continue;
      if (!(r.project_id in map)) map[r.project_id] = r.status;
    }
    return map;
  },
  async get_history_log(): Promise<string> {
    return "[2026-04-12 14:32:01] ▶ 步骤 1/7 · 本地构建 npm run build\n[2026-04-12 14:32:39] ✓ built in 38.2s\n[2026-04-12 14:33:38] DEPLOY_OK — 部署成功（mock 日志）";
  },
  async rollback({ projectId: project_id }: { projectId: number }): Promise<void> {
    const emit = (e: DeployEvent) => mockListeners.forEach((cb) => cb(e));
    const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
    (async () => {
      emit({ type: "step", project_id, step: "connect", status: "running", detail: null });
      await sleep(400);
      emit({ type: "step", project_id, step: "connect", status: "done", detail: null });
      emit({ type: "step", project_id, step: "rollback", status: "running", detail: null });
      emit({ type: "log", project_id, line: "▶ 回滚到 最新备份：恢复备份 → 重启服务", level: "info" });
      await sleep(800);
      emit({ type: "step", project_id, step: "rollback", status: "done", detail: null });
      emit({ type: "finished", project_id, ok: true, cancelled: false, message: "已回滚到最新备份并重启服务（mock）", duration_ms: 1200 });
    })();
  },
  async start_deploy({
    projectId: project_id,
    options,
  }: {
    projectId: number;
    options?: DeployOptions;
  }): Promise<void> {
    // 浏览器调试：模拟一次完整流水线事件流（支持成品包直传与跳过构建）
    const emit = (e: DeployEvent) => mockListeners.forEach((cb) => cb(e));
    const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
    const proj = mockProjects.find((p) => p.id === project_id);
    const directPkg = proj?.source_type === "package" || !!options?.package_override;
    const skipBuild = directPkg || !!options?.skip_build;
    (async () => {
      const step = (s: string, status: "running" | "done" | "failed", detail: string | null = null) =>
        emit({ type: "step", project_id, step: s, status, detail });
      const log = (line: string, level: "info" | "stdout" | "stderr" = "stdout") =>
        emit({ type: "log", project_id, line, level });
      step("prepare", "running"); await sleep(200); step("prepare", "done");
      if (skipBuild) {
        log(directPkg ? "▶ 成品包直传模式，跳过本地构建" : "▶ 已开启「跳过构建」，直接使用本地现有产物", "info");
        step("build", "done", directPkg ? "跳过" : "已跳过");
      } else {
        step("build", "running"); log("▶ 构建命令: npm run build", "info");
        await sleep(400); log("vite v5.4.8 building for production...");
        await sleep(600); log("✓ 1287 modules transformed.");
        await sleep(300); log("✓ built in 38.2s"); step("build", "done", "38.2s");
      }
      step("package", "running"); await sleep(350);
      log("定位成品包（27.8 MB）", "info"); step("package", "done", "27.8 MB");
      step("connect", "running"); await sleep(350); step("connect", "done");
      step("upload", "running");
      const total = 27.8 * 1048576;
      for (let i = 1; i <= 10; i++) {
        await sleep(200);
        emit({ type: "progress", project_id, uploaded: (total * i) / 10, total, speed_bps: 3.2 * 1048576 });
      }
      step("upload", "done", "27.8 MB");
      step("deploy", "running"); log("▶ 远程部署：备份旧版 → 原子替换 → 重启服务", "info");
      await sleep(500); log("DEPLOY_OK"); step("deploy", "done", "备份+切换+重启");
      step("verify", "running"); await sleep(300);
      log("HTTP 200 OK", "info"); step("verify", "done", "HTTP 200");
      emit({ type: "finished", project_id, ok: true, cancelled: false, message: "部署成功（mock 模拟）", duration_ms: 4800 });
    })();
  },
  async start_package({
    projectId: project_id,
    outputDir,
    options,
  }: {
    projectId: number;
    outputDir: string;
    options?: PackageOptions;
  }): Promise<void> {
    const emit = (e: DeployEvent) => mockListeners.forEach((cb) => cb(e));
    const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
    const proj = mockProjects.find((p) => p.id === project_id);
    const skipBuild = !!options?.skip_build;
    const ext = proj?.type === "java" ? "jar" : "zip";
    const baseName = options?.package_name?.trim() || proj?.name || "package";
    const fileName = baseName.toLowerCase().endsWith(`.${ext}`) ? baseName : `${baseName}.${ext}`;
    const outPath = `${outputDir.replace(/[\\/]+$/, "")}\\${fileName}`;
    (async () => {
      const step = (s: string, status: "running" | "done" | "failed", detail: string | null = null) =>
        emit({ type: "step", project_id, step: s, status, detail });
      const log = (line: string, level: "info" | "stdout" | "stderr" = "stdout") =>
        emit({ type: "log", project_id, line, level });
      step("prepare", "running"); await sleep(200); step("prepare", "done");
      if (skipBuild) {
        log("▶ 已开启「跳过构建」，直接使用本地现有产物打包", "info");
        step("build", "done", "已跳过");
      } else {
        step("build", "running"); log(`▶ 构建命令: ${proj?.build_command || "npm run build"}`, "info");
        await sleep(500); log("✓ built in 12.4s"); step("build", "done", "12.4s");
      }
      step("package", "running");
      log(`▶ 导出成品包至 ${outputDir}`, "info");
      await sleep(400);
      log(`${proj?.artifact_path || "dist"} → ${outPath}（18.6 MB）`, "info");
      step("package", "done", "18.6 MB");
      emit({
        type: "finished",
        project_id,
        ok: true,
        cancelled: false,
        message: `打包成功：已导出 ${fileName}（18.6 MB）`,
        duration_ms: 1400,
        output_path: outPath,
      });
    })();
  },
  async cancel_deploy(): Promise<void> {},
  async list_local_services(): Promise<LocalService[]> {
    await delay(60);
    return [...mockLocalServices]
      .sort(
        (a, b) =>
          Number(b.pinned) - Number(a.pinned) ||
          a.group_name.localeCompare(b.group_name) ||
          a.sort_order - b.sort_order ||
          a.id - b.id,
      )
      .map((s) => ({ ...s }));
  },
  async save_local_service({ input }: { input: LocalServiceInput }): Promise<LocalService> {
    await delay(60);
    if (input.id) {
      const s = mockLocalServices.find((x) => x.id === input.id)!;
      Object.assign(s, input);
      return { ...s };
    }
    const maxOrder = mockLocalServices
      .filter((x) => !x.pinned && x.group_name === input.group_name)
      .reduce((acc, x) => Math.max(acc, x.sort_order), 0);
    const s: LocalService = {
      ...input,
      id: ++mockLocalSeq,
      pinned: false,
      sort_order: input.sort_order > 0 ? input.sort_order : maxOrder + 1,
      created_at: new Date().toISOString().slice(0, 19).replace("T", " "),
    };
    mockLocalServices.push(s);
    return { ...s };
  },
  async batch_save_local_services({ inputs }: { inputs: LocalServiceInput[] }): Promise<LocalService[]> {
    const out: LocalService[] = [];
    for (const input of inputs) {
      out.push(await mockApi.save_local_service({ input }));
    }
    return out;
  },
  async delete_local_service({ id }: { id: number }): Promise<void> {
    const idx = mockLocalServices.findIndex((x) => x.id === id);
    if (idx >= 0) mockLocalServices.splice(idx, 1);
    mockLocalStates.delete(id);
    mockLocalLogs.delete(id);
  },
  async toggle_local_service_pin({ id, pinned }: { id: number; pinned: boolean }): Promise<LocalService> {
    const s = mockLocalServices.find((x) => x.id === id);
    if (!s) throw new Error(`本地服务不存在 (id=${id})`);
    const peers = mockLocalServices.filter((x) =>
      pinned ? x.pinned && x.id !== id : !x.pinned && x.group_name === s.group_name && x.id !== id,
    );
    const minOrder = peers.length > 0 ? Math.min(...peers.map((x) => x.sort_order)) : 1;
    s.pinned = pinned;
    s.sort_order = peers.length > 0 ? minOrder - 1 : 0;
    return { ...s };
  },
  async reorder_local_services({ orderedIds }: { orderedIds: number[] }): Promise<void> {
    orderedIds.forEach((id, idx) => {
      const s = mockLocalServices.find((x) => x.id === id);
      if (s) s.sort_order = idx;
    });
  },
  async scan_maven_modules(): Promise<ScannedMavenModule[]> {
    await delay(250);
    return [
      { name: "app-gateway", module_path: "app-gateway", is_bootable: true, detected_port: 8080, reason: "Spring Boot 可启动" },
      { name: "app-auth", module_path: "app-auth", is_bootable: true, detected_port: 9200, reason: "Spring Boot 可启动" },
      { name: "app-system", module_path: "app-modules/app-system", is_bootable: true, detected_port: 9201, reason: "Spring Boot 可启动" },
      { name: "app-common", module_path: "app-common", is_bootable: false, detected_port: 0, reason: "公共依赖模块" },
    ];
  },
  async list_local_states(): Promise<LocalServiceState[]> {
    return Array.from(mockLocalStates.values());
  },
  async get_local_logs({ serviceId }: { serviceId: number }): Promise<LocalLogLine[]> {
    return [...(mockLocalLogs.get(serviceId) ?? [])];
  },
  async clear_local_logs({ serviceId }: { serviceId: number }): Promise<void> {
    mockLocalLogs.set(serviceId, []);
    mockLocalListeners.forEach((cb) => cb({ type: "cleared", service_id: serviceId }));
  },
  async start_local_service({
    id,
    withBuild,
    cleanTarget = false,
  }: {
    id: number;
    withBuild: boolean;
    cleanTarget?: boolean;
  }): Promise<void> {
    const svc = mockLocalServices.find((x) => x.id === id);
    if (!svc) return;
    const emit = (e: LocalRunEvent) => mockLocalListeners.forEach((cb) => cb(e));
    mockLocalLogs.set(id, []);
    emit({ type: "cleared", service_id: id });
    const log = (text: string, level: LocalLogLine["level"] = "stdout") => {
      const line: LocalLogLine = { ts: new Date().toTimeString().slice(0, 8), text, level };
      const list = mockLocalLogs.get(id) ?? [];
      list.push(line);
      mockLocalLogs.set(id, list);
      emit({ type: "log", service_id: id, line });
    };
    const setState = (patch: Partial<LocalServiceState>) => {
      const next: LocalServiceState = {
        service_id: id, status: "stopped", pid: null, detected_port: null,
        started_at: null, exit_code: null, port_conflict: false, stale_target: false, message: null,
        ...(mockLocalStates.get(id) ?? {}),
        ...patch,
      };
      mockLocalStates.set(id, next);
      emit({ type: "state", state: next });
    };
    (async () => {
      if (cleanTarget) {
        log("▶ 已手动清理旧编译产物目录: target（mock）", "info");
      }
      if (withBuild && svc.build_command) {
        setState({ status: "building", message: "正在执行前置编译..." });
        log(`▶ 执行前置编译: ${svc.build_command}`, "info");
        await delay(600);
        log("✓ 前置编译完成，开始启动服务", "ok");
      }
      setState({ status: "starting", pid: 18400 + id, started_at: Date.now(), message: "正在启动服务..." });
      log(`▶ 启动服务 ${svc.name}（mock）`, "info");
      await delay(700);
      log(`Started ${svc.name} in 1.82 seconds (port ${svc.port || 8080})`, "ok");
      setState({ status: "running", detected_port: svc.port || 8080, message: `运行中 (:${svc.port || 8080})` });
    })();
  },
  async stop_local_service({ id }: { id: number }): Promise<void> {
    const next: LocalServiceState = {
      service_id: id, status: "stopped", pid: null, detected_port: null,
      started_at: null, exit_code: 0, port_conflict: false, stale_target: false, message: "已停止",
    };
    mockLocalStates.set(id, next);
    mockLocalListeners.forEach((cb) => cb({ type: "state", state: next }));
  },
  async stop_all_local_services(): Promise<void> {
    for (const svc of mockLocalServices) {
      await mockApi.stop_local_service({ id: svc.id });
    }
  },
  async kill_local_port(): Promise<number> {
    return 1;
  },
  async get_local_memory_usage(): Promise<Record<number, number>> {
    const out: Record<number, number> = {};
    for (const [id, st] of mockLocalStates.entries()) {
      if (st.status === "running") out[id] = 138 + (id % 5) * 14;
    }
    return out;
  },
  async open_local_url({ url }: { url: string }): Promise<void> {
    window.open(url, "_blank");
  },
  async list_remote_services({ serverId }: { serverId: number }): Promise<RemoteService[]> {
    await delay(50);
    return mockRemoteServices.filter((s) => s.server_id === serverId).map((s) => ({ ...s }));
  },
  async save_remote_service({ input }: { input: RemoteServiceInput }): Promise<RemoteService> {
    await delay(60);
    if (input.id) {
      const target = mockRemoteServices.find((x) => x.id === input.id)!;
      Object.assign(target, input);
      return { ...target };
    }
    const created: RemoteService = {
      ...input,
      id: ++mockRemoteSeq,
      created_at: new Date().toISOString().slice(0, 19).replace("T", " "),
    };
    mockRemoteServices.push(created);
    return { ...created };
  },
  async delete_remote_service({ id }: { id: number }): Promise<void> {
    const idx = mockRemoteServices.findIndex((x) => x.id === id);
    if (idx >= 0) mockRemoteServices.splice(idx, 1);
  },
  async probe_server_node({ serverId }: { serverId: number }): Promise<ServerNodeMetrics> {
    await delay(140);
    return {
      server_id: serverId,
      online: false,
      latency_ms: 0,
      sampled_at: new Date().toTimeString().slice(0, 8),
      hostname: "",
      os_name: "",
      cpu_cores: null,
      cpu_percent: null,
      mem_total_mb: null,
      mem_used_mb: null,
      mem_percent: null,
      disk_percent: null,
      disk_avail_gb: null,
      load_1m: null,
      uptime_secs: null,
      error: "当前为纯浏览器调试模式，无法直连真实服务器，请在云梭桌面端运行",
    };
  },
  async get_server_snapshot({ serverId }: { serverId: number }): Promise<ServerSnapshot> {
    await delay(180);
    const server = mockServers.find((s) => s.id === serverId) ?? mockServers[0];
    const baseProcs: RemoteProcess[] = [
      {
        pid: 101, ppid: 1, user: "root", category: "nginx", display_name: "Nginx",
        comm: "nginx", args: "nginx: master process /usr/sbin/nginx -g daemon on;",
        cpu_percent: 0.8, mem_percent: 0.6, rss_kb: 48200, uptime_secs: 432000,
        ports: [80, 443], cwd: "/etc/nginx", systemd_unit: "nginx.service",
        worker_count: 4, is_system: false, protected: false,
      },
      {
        pid: 201, ppid: 1, user: "root", category: "nacos", display_name: "Nacos",
        comm: "java", args: "/usr/bin/java -Dnacos.home=/opt/nacos -Xmx512m -jar /opt/nacos/target/nacos-server.jar",
        cpu_percent: 2.1, mem_percent: 9.8, rss_kb: 802400, uptime_secs: 259200,
        ports: [8848, 9848], cwd: "/opt/nacos", systemd_unit: null,
        worker_count: 0, is_system: false, protected: false,
      },
      {
        pid: 202, ppid: 1, user: "root", category: "java", display_name: "order-service.jar",
        comm: "java", args: "/usr/bin/java -Xmx1g -jar /opt/order-service/app.jar --spring.profiles.active=prod",
        cpu_percent: 3.4, mem_percent: 12.6, rss_kb: 1032000, uptime_secs: 18420,
        ports: [8080], cwd: "/opt/order-service", systemd_unit: "order-service.service",
        worker_count: 0, is_system: false, protected: false,
      },
      {
        pid: 301, ppid: 1, user: "deploy", category: "python", display_name: "uvicorn main:app",
        comm: "python3", args: "/opt/ai-api/.venv/bin/python3 -m uvicorn main:app --host 0.0.0.0 --port 8000",
        cpu_percent: 1.5, mem_percent: 3.2, rss_kb: 262000, uptime_secs: 54000,
        ports: [8000], cwd: "/opt/ai-api", systemd_unit: "ai-api.service",
        worker_count: 0, is_system: false, protected: false,
      },
      {
        pid: 401, ppid: 1, user: "deploy", category: "node", display_name: "PM2",
        comm: "node", args: "PM2 v5.4.2: God Daemon (/root/.pm2)",
        cpu_percent: 0.4, mem_percent: 1.1, rss_kb: 91000, uptime_secs: 86400,
        ports: [3000], cwd: "/var/www/ssr-portal", systemd_unit: null,
        worker_count: 0, is_system: false, protected: false,
      },
      {
        pid: 501, ppid: 1, user: "mysql", category: "database", display_name: "MySQL",
        comm: "mysqld", args: "/usr/sbin/mysqld --daemonize",
        cpu_percent: 1.9, mem_percent: 14.5, rss_kb: 1188000, uptime_secs: 864000,
        ports: [3306], cwd: "/var/lib/mysql", systemd_unit: "mysql.service",
        worker_count: 0, is_system: false, protected: false,
      },
      {
        pid: 80, ppid: 1, user: "root", category: "other", display_name: "sshd",
        comm: "sshd", args: "sshd: /usr/sbin/sshd -D",
        cpu_percent: 0.0, mem_percent: 0.1, rss_kb: 9200, uptime_secs: 864000,
        ports: [22], cwd: "/", systemd_unit: "sshd.service",
        worker_count: 0, is_system: true, protected: true,
      },
    ];
    const processes = baseProcs.filter((p) => !mockStoppedPids.has(p.pid));
    const svcs = mockRemoteServices.filter((s) => s.server_id === server.id);
    const remoteServices = svcs.map((service) => {
      const hit = processes.filter((p) =>
        service.match_type === "port"
          ? p.ports.includes(Number(service.match_value))
          : service.match_type === "systemd"
            ? p.systemd_unit === service.match_value
            : p.args.toLowerCase().includes(service.match_value.toLowerCase())
      );
      return {
        service: { ...service },
        status: hit.length ? "running" : "stopped",
        pids: hit.map((p) => p.pid),
        ports: Array.from(new Set(hit.flatMap((p) => p.ports))),
        cpu_percent: hit.reduce((a, b) => a + b.cpu_percent, 0),
        rss_kb: hit.reduce((a, b) => a + b.rss_kb, 0),
        matched_unit: hit[0]?.systemd_unit ?? null,
      };
    });
    const orderRunning = processes.some((p) => p.pid === 202);
    const nginxRunning = processes.some((p) => p.pid === 101);
    return {
      server_id: server.id,
      server_name: server.name,
      server_type: server.server_type,
      is_prod_server: server.id === 1 || server.id === 3,
      sampled_at: new Date().toTimeString().slice(0, 8),
      latency_ms: server.server_type === "bt" ? 1680 : 128,
      system: {
        hostname: server.id === 1 ? "prod-ecs-01" : "test-ecs-02",
        os_name: "Ubuntu 22.04.4 LTS",
        uptime_secs: 864200,
        load_avg: [0.48, 0.36, 0.29],
        cpu_cores: 4,
        cpu_percent: 24.6,
        mem_total_mb: 8192,
        mem_used_mb: 4410,
        mem_percent: 53.8,
        swap_total_mb: 2048,
        swap_used_mb: 128,
        swap_percent: 6.3,
        net_rx_kbps: 142.5,
        net_tx_kbps: 68.2,
        tcp: { established: 28, time_wait: 12, close_wait: 0, listen: 9 },
        disk_mount: "/",
        disk_total_gb: 100.0,
        disk_used_gb: 42.5,
        disk_percent: 42.5,
        disks: [
          { filesystem: "/dev/vda1", mount: "/", total_gb: 100.0, used_gb: 42.5, avail_gb: 57.5, percent: 42.5 },
        ],
      },
      processes,
      systemd_services: [
        { unit: "nginx.service", load_state: "loaded", active_state: nginxRunning ? "active" : "inactive", sub_state: nginxRunning ? "running" : "dead", description: "A high performance web server", category: "nginx", is_system: false },
        { unit: "order-service.service", load_state: "loaded", active_state: orderRunning ? "active" : "inactive", sub_state: orderRunning ? "running" : "dead", description: "Order Microservice", category: "java", is_system: false },
        { unit: "ai-api.service", load_state: "loaded", active_state: "active", sub_state: "running", description: "Python FastAPI Service", category: "python", is_system: false },
        { unit: "mysql.service", load_state: "loaded", active_state: "active", sub_state: "running", description: "MySQL Community Server", category: "database", is_system: false },
      ],
      has_systemd: true,
      docker_containers: [
        { id: "a1b2c3d4e5f6", name: "redis-cache", image: "redis:7-alpine", status: "Up 10 days", running: true, ports: "0.0.0.0:6379->6379/tcp" },
      ],
      has_docker: true,
      remote_services: remoteServices,
      linked_projects: [
        {
          project_id: 2, project_name: "order-service", project_type: "java", deploy_mode: "file",
          env_name: "生产", remote_dir: "/opt/order-service", site_dir: "current", jar_name: "app.jar",
          restart_command: "sudo systemctl restart order-service", log_path: "/opt/order-service/logs/app.log", is_prod: true,
          status: orderRunning ? "running" : "stopped", pids: orderRunning ? [202] : [], ports: orderRunning ? [8080] : [],
          detail: orderRunning ? "匹配进程 1 个（PID: 202）" : "未检测到运行中的匹配进程",
        },
        {
          project_id: 1, project_name: "my-vue-app", project_type: "frontend", deploy_mode: "extract",
          env_name: "生产", remote_dir: "/var/www/myapp", site_dir: "current", jar_name: "",
          restart_command: "sudo systemctl reload nginx", log_path: "/var/log/nginx/access.log", is_prod: true,
          status: nginxRunning ? "nginx_running" : "unknown", pids: nginxRunning ? [101] : [], ports: nginxRunning ? [80, 443] : [],
          detail: "静态站点由 Nginx 托管 · /var/www/myapp/current",
        },
      ],
      total_listening_ports: 9,
      listening_ports: processes.flatMap((p) =>
        p.ports.map((port) => ({
          proto: "tcp",
          listen_addr: `0.0.0.0:${port}`,
          port,
          pid: p.pid,
          process_name: p.display_name,
          category: p.category,
          user: p.user,
          cwd: p.cwd,
          args: p.args,
          systemd_unit: p.systemd_unit,
          protected: p.protected,
        }))
      ),
      active_business_procs: processes.filter((p) => !p.is_system).length,
    };
  },
  async execute_server_action({ action }: { serverId: number; action: ServerActionRequest }): Promise<ServerActionResult> {
    await delay(320);
    if (action.kind === "process_signal") {
      mockStoppedPids.add(action.pid);
      return { ok: true, exit_code: 0, output: `已向 PID ${action.pid} 发送 ${action.signal}（mock）`, duration_ms: 320, summary: `已停止 PID ${action.pid}` };
    }
    if (action.kind === "nginx_reload") {
      return { ok: true, exit_code: 0, output: "nginx: the configuration file /etc/nginx/nginx.conf syntax is ok\nnginx: configuration file /etc/nginx/nginx.conf test is successful", duration_ms: 320, summary: "校验并重载 Nginx 配置 成功" };
    }
    if (action.kind === "systemd" && action.op === "start") {
      mockStoppedPids.clear();
    }
    return { ok: true, exit_code: 0, output: "命令执行完成（mock）", duration_ms: 320, summary: "操作执行成功" };
  },
  async discover_remote_logs({ req }: { serverId: number; req: LogDiscoverRequest }): Promise<DiscoveredLogSource[]> {
    await delay(140);
    const list: DiscoveredLogSource[] = [];
    if (req.configured_log_path?.trim()) {
      const p = req.configured_log_path.trim();
      const source: LogSource = p.startsWith("journalctl:")
        ? { kind: "systemd", unit: p.slice("journalctl:".length) }
        : p.startsWith("docker:")
          ? { kind: "docker", container_id: p.slice("docker:".length) }
          : { kind: "file", path: p };
      list.push({ source, label: `${p.split("/").pop() || p}（已配置默认）`, origin: "configured", size_bytes: 524288, modified_at: "2026-12-11 12:30:00" });
    }
    if (req.docker_id) {
      list.push({ source: { kind: "docker", container_id: req.docker_id }, label: `docker logs · ${req.docker_id}`, origin: "docker", size_bytes: null, modified_at: null });
    }
    if (req.systemd_unit) {
      list.push({ source: { kind: "systemd", unit: req.systemd_unit }, label: `journalctl · ${req.systemd_unit}`, origin: "systemd", size_bytes: null, modified_at: null });
    }
    const base = (req.base_dir || "/opt/order-service").replace(/\/+$/, "");
    list.push(
      { source: { kind: "file", path: `${base}/logs/app.log` }, label: "app.log（进程写入中）", origin: "proc_fd", size_bytes: 2_480_120, modified_at: "2026-12-11 12:35:18" },
      { source: { kind: "file", path: `${base}/logs/error.log` }, label: "error.log", origin: "dir_scan", size_bytes: 48_320, modified_at: "2026-12-11 12:31:02" },
    );
    return list;
  },
  async fetch_remote_log({ source, grep }: { serverId: number; source: LogSource; tailLines: number; grep?: string | null }): Promise<RemoteLogSnapshot> {
    await delay(180);
    const label = source.kind === "file" ? source.path.split("/").pop() || source.path : source.kind === "systemd" ? `journalctl · ${source.unit}` : `docker logs · ${source.container_id}`;
    const all = [
      { text: "2026-12-11 12:30:01.102 INFO  [main] c.y.OrderApplication - Started OrderApplication in 3.42 seconds", level: "info" },
      { text: "2026-12-11 12:31:15.421 INFO  [http-nio-8080-exec-2] c.y.c.OrderController - GET /api/orders/list status=200 cost=18ms", level: "info" },
      { text: "2026-12-11 12:32:08.889 WARN  [http-nio-8080-exec-5] c.y.s.InventoryClient - Retry attempt 1/3 for sku=SKU-1008", level: "warn" },
      { text: "2026-12-11 12:33:42.512 ERROR [http-nio-8080-exec-7] c.y.c.OrderController - Create order failed: orderNo=ORD20261211009", level: "error" },
      { text: "java.sql.SQLTransientConnectionException: HikariPool-1 - Connection is not available, request timed out after 30000ms.", level: "error" },
      { text: "    at com.zaxxer.hikari.pool.HikariPool.createTimeoutException(HikariPool.java:696)", level: "stdout" },
      { text: "    at com.yunsuo.order.service.OrderServiceImpl.create(OrderServiceImpl.java:142)", level: "stdout" },
      { text: "2026-12-11 12:34:05.004 INFO  [scheduler-1] c.y.j.HealthJob - Heartbeat OK (activeThreads=12)", level: "info" },
    ];
    const kw = (grep ?? "").trim().toLowerCase();
    const lines = kw ? all.filter((l) => l.text.toLowerCase().includes(kw)) : all;
    return {
      source,
      source_label: label,
      lines,
      file_size_bytes: source.kind === "file" ? 2_480_120 : null,
      modified_at: source.kind === "file" ? "2026-12-11 12:35:18" : null,
      truncated: false,
    };
  },
  async start_remote_log_stream({ serverId }: { serverId: number; source: LogSource; tailLines: number }): Promise<string> {
    const server = mockServers.find((s) => s.id === serverId);
    if (server?.server_type === "bt") {
      throw new Error("宝塔 API 模式暂不支持长连接实时流，请使用快照刷新或自动轮询");
    }
    const streamId = `mock-rlog-${++mockRemoteLogSeq}`;
    const init = setTimeout(() => {
      if (!mockRemoteLogTimers.has(streamId)) return;
      mockRemoteLogListeners.forEach((cb) => cb({ type: "state", stream_id: streamId, status: "connected", message: null }));
      mockRemoteLogListeners.forEach((cb) =>
        cb({
          type: "batch",
          stream_id: streamId,
          lines: [
            { text: "2026-12-11 12:35:01.001 INFO  [stream] 已建立实时日志流（mock）", level: "info" },
            { text: "2026-12-11 12:35:01.240 WARN  [stream] Cache miss for key=order:summary", level: "warn" },
          ],
        })
      );
    }, 100);
    let tickCount = 0;
    const tick = setInterval(() => {
      tickCount += 1;
      const ts = new Date().toTimeString().slice(0, 8);
      const isErr = tickCount % 4 === 0;
      mockRemoteLogListeners.forEach((cb) =>
        cb({
          type: "batch",
          stream_id: streamId,
          lines: [
            {
              text: isErr
                ? `${ts} ERROR [http-nio-8080-exec-${tickCount}] Upstream timeout after 5000ms (mock)`
                : `${ts} INFO  [http-nio-8080-exec-${tickCount}] GET /api/health 200 OK 9ms`,
              level: isErr ? "error" : "info",
            },
          ],
        })
      );
    }, 1500);
    mockRemoteLogTimers.set(streamId, { init, tick });
    return streamId;
  },
  async stop_remote_log_stream({ streamId }: { streamId: string }): Promise<void> {
    const entry = mockRemoteLogTimers.get(streamId);
    if (entry) {
      clearTimeout(entry.init);
      clearInterval(entry.tick);
      mockRemoteLogTimers.delete(streamId);
    }
    mockRemoteLogListeners.forEach((cb) => cb({ type: "state", stream_id: streamId, status: "ended", message: null }));
  },
  async start_remote_term(): Promise<string> {
    throw new Error("纯浏览器调试模式无法建立真实 SSH PTY 会话，请在云梭桌面端运行");
  },
  async write_remote_term(): Promise<void> {},
  async resize_remote_term(): Promise<void> {},
  async stop_remote_term(): Promise<void> {},
  async exec_bt_term_command({ cwd }: { cwd: string; command: string }): Promise<BtTermExecResult> {
    return { exit_code: 1, output: "纯浏览器调试模式无法执行远端命令，请在桌面端使用", cwd };
  },
};

/* ---------- 统一出口 ---------- */
function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri) return invoke<T>(cmd, args);
  const fn = (mockApi as Record<string, (a: unknown) => Promise<unknown>>)[cmd];
  return fn(args ?? {}) as Promise<T>;
}

export const api = {
  listServers: () => call<Server[]>("list_servers"),
  saveServer: (input: ServerInput) => call<Server>("save_server", { input }),
  deleteServer: (id: number) => call<void>("delete_server", { id }),
  toggleServerPin: (id: number, pinned: boolean) =>
    call<Server>("toggle_server_pin", { id, pinned }),
  reorderServers: (orderedIds: number[]) =>
    call<void>("reorder_servers", { orderedIds }),
  testServer: (id: number) => call<TestResult>("test_server", { id }),
  testServerDraft: (input: ServerInput) => call<TestResult>("test_server_draft", { input }),
  listProjects: () => call<Project[]>("list_projects"),
  saveProject: (input: ProjectInput) => call<Project>("save_project", { input }),
  cloneProject: (sourceId: number, input: ProjectInput, copyProfiles = true) =>
    call<Project>("clone_project", { sourceId, input, copyProfiles }),
  deleteProject: (id: number) => call<void>("delete_project", { id }),
  toggleProjectPin: (id: number, pinned: boolean) =>
    call<Project>("toggle_project_pin", { id, pinned }),
  reorderProjects: (orderedIds: number[]) =>
    call<void>("reorder_projects", { orderedIds }),
  detectProject: (path: string) => call<DetectResult>("detect_project", { path }),
  suggestDeployProfile: (req: SuggestProfileRequest) =>
    call<SuggestedProfileResult>("suggest_deploy_profile", { req }),
  inspectPackage: (path: string) => call<PackageInspectResult>("inspect_package", { path }),
  getProfile: (projectId: number, serverId: number, envName: string) =>
    call<DeployProfile | null>("get_profile", { projectId, serverId, envName }),
  saveProfile: (input: DeployProfile) => call<DeployProfile>("save_profile", { input }),
  listEnvironments: (projectId: number, serverId: number) =>
    call<string[]>("list_environments", { projectId, serverId }),
  listProfilesByProject: (projectId: number) =>
    call<DeployProfile[]>("list_profiles_by_project", { projectId }),
  getSetting: (key: string, defaultVal = "1") => call<string>("get_setting", { key, default: defaultVal }),
  setSetting: (key: string, value: string) => call<void>("set_setting", { key, value }),
  sendTestNotification: (kind: "success" | "error" = "success") =>
    call<void>("send_test_notification", { kind }),
  saveTextFile: (path: string, content: string) => call<void>("save_text_file", { path, content }),
  readTextFile: (path: string) => call<string>("read_text_file", { path }),
  openLogDir: () => call<void>("open_log_dir"),
  revealPath: (path: string) => call<void>("reveal_path", { path }),
  cleanupOldLogs: (days: number) => call<number>("cleanup_old_logs", { days }),
  startDeploy: (
    projectId: number,
    serverId: number,
    envName: string,
    remoteDir: string,
    options?: DeployOptions
  ) => call<void>("start_deploy", { projectId, serverId, envName, remoteDir, options: options ?? null }),
  startPackage: (projectId: number, outputDir: string, options?: PackageOptions) =>
    call<void>("start_package", { projectId, outputDir, options: options ?? null }),
  cancelDeploy: () => call<void>("cancel_deploy"),
  rollback: (projectId: number, serverId: number, envName: string, backupTs?: string | null) =>
    call<void>("rollback", { projectId, serverId, envName, backupTs: backupTs ?? null }),
  listHistory: (projectId?: number | null) =>
    call<HistoryRecord[]>("list_history", { projectId: projectId ?? null }),
  listHistoryPage: (projectId: number | null, page: number, pageSize: number) =>
    call<HistoryPage>("list_history_page", { projectId: projectId ?? null, page, pageSize }),
  listProjectDeployStatuses: () =>
    call<Record<number, string>>("list_project_deploy_statuses"),
  getHistoryLog: (id: number) => call<string>("get_history_log", { id }),
  listLocalServices: () => call<LocalService[]>("list_local_services"),
  saveLocalService: (input: LocalServiceInput) =>
    call<LocalService>("save_local_service", { input }),
  batchSaveLocalServices: (inputs: LocalServiceInput[]) =>
    call<LocalService[]>("batch_save_local_services", { inputs }),
  deleteLocalService: (id: number) => call<void>("delete_local_service", { id }),
  toggleLocalServicePin: (id: number, pinned: boolean) =>
    call<LocalService>("toggle_local_service_pin", { id, pinned }),
  reorderLocalServices: (orderedIds: number[]) =>
    call<void>("reorder_local_services", { orderedIds }),
  scanMavenModules: (rootDir: string) =>
    call<ScannedMavenModule[]>("scan_maven_modules", { rootDir }),
  listLocalStates: () => call<LocalServiceState[]>("list_local_states"),
  getLocalMemoryUsage: () => call<Record<number, number>>("get_local_memory_usage"),
  getLocalLogs: (serviceId: number) => call<LocalLogLine[]>("get_local_logs", { serviceId }),
  clearLocalLogs: (serviceId: number) => call<void>("clear_local_logs", { serviceId }),
  startLocalService: (id: number, withBuild: boolean, cleanTarget = false) =>
    call<void>("start_local_service", { id, withBuild, cleanTarget }),
  stopLocalService: (id: number) => call<void>("stop_local_service", { id }),
  stopAllLocalServices: () => call<void>("stop_all_local_services"),
  killLocalPort: (port: number, serviceId?: number | null) =>
    call<number>("kill_local_port", { port, serviceId: serviceId ?? null }),
  openLocalUrl: (url: string) => call<void>("open_local_url", { url }),
  listRemoteServices: (serverId: number) =>
    call<RemoteService[]>("list_remote_services", { serverId }),
  saveRemoteService: (input: RemoteServiceInput) =>
    call<RemoteService>("save_remote_service", { input }),
  deleteRemoteService: (id: number) => call<void>("delete_remote_service", { id }),
  probeServerNode: (serverId: number) =>
    call<ServerNodeMetrics>("probe_server_node", { serverId }),
  getServerSnapshot: (serverId: number) =>
    call<ServerSnapshot>("get_server_snapshot", { serverId }),
  executeServerAction: (serverId: number, action: ServerActionRequest) =>
    call<ServerActionResult>("execute_server_action", { serverId, action }),
  discoverRemoteLogs: (serverId: number, req: LogDiscoverRequest) =>
    call<DiscoveredLogSource[]>("discover_remote_logs", { serverId, req }),
  fetchRemoteLog: (
    serverId: number,
    source: LogSource,
    tailLines: number,
    grep?: string | null
  ) =>
    call<RemoteLogSnapshot>("fetch_remote_log", {
      serverId,
      source,
      tailLines,
      grep: grep ?? null,
    }),
  startRemoteLogStream: (serverId: number, source: LogSource, tailLines: number) =>
    call<string>("start_remote_log_stream", { serverId, source, tailLines }),
  stopRemoteLogStream: (streamId: string) =>
    call<void>("stop_remote_log_stream", { streamId }),
  startRemoteTerm: (
    serverId: number,
    cols: number,
    rows: number,
    initialDir?: string | null
  ) =>
    call<string>("start_remote_term", {
      serverId,
      cols,
      rows,
      initialDir: initialDir ?? null,
    }),
  writeRemoteTerm: (sessionId: string, data: string) =>
    call<void>("write_remote_term", { sessionId, data }),
  resizeRemoteTerm: (sessionId: string, cols: number, rows: number) =>
    call<void>("resize_remote_term", { sessionId, cols, rows }),
  stopRemoteTerm: (sessionId: string) =>
    call<void>("stop_remote_term", { sessionId }),
  execBtTermCommand: (serverId: number, cwd: string, command: string) =>
    call<BtTermExecResult>("exec_bt_term_command", { serverId, cwd, command }),
};

/** 开机自启动（Tauri 插件 / 浏览器 mock） */
export const autostart = {
  async isEnabled(): Promise<boolean> {
    if (isTauri) {
      const { isEnabled } = await import("@tauri-apps/plugin-autostart");
      return isEnabled();
    }
    return localStorage.getItem("mock_autostart") === "1";
  },
  async setEnabled(on: boolean): Promise<void> {
    if (isTauri) {
      const m = await import("@tauri-apps/plugin-autostart");
      if (on) await m.enable();
      else await m.disable();
      return;
    }
    localStorage.setItem("mock_autostart", on ? "1" : "0");
  },
};

/** 导出文本文件：Tauri 用系统保存对话框，浏览器降级为下载 */
export async function exportTextFile(defaultName: string, content: string): Promise<boolean> {
  if (isTauri) {
    const { save } = await import("@tauri-apps/plugin-dialog");
    const path = await save({ defaultPath: defaultName, filters: [{ name: "日志文件", extensions: ["log", "txt"] }] });
    if (!path) return false;
    await api.saveTextFile(path, content);
    return true;
  }
  const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = defaultName;
  a.click();
  URL.revokeObjectURL(a.href);
  return true;
}

/** 导出 JSON 配置文件：Tauri 用系统保存对话框，浏览器降级为下载 */
export async function exportJsonFile(defaultName: string, content: string): Promise<boolean> {
  if (isTauri) {
    const { save } = await import("@tauri-apps/plugin-dialog");
    const path = await save({
      defaultPath: defaultName,
      filters: [{ name: "云梭配置 (JSON)", extensions: ["json"] }],
    });
    if (!path) return false;
    await api.saveTextFile(path, content);
    return true;
  }
  const blob = new Blob([content], { type: "application/json;charset=utf-8" });
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = defaultName;
  a.click();
  URL.revokeObjectURL(a.href);
  return true;
}

/** 选择并读取 JSON 配置文件内容：Tauri 用系统文件对话框 + Rust 读取，浏览器降级为 file input */
export async function pickJsonFileContent(): Promise<{ name: string; content: string } | null> {
  if (isTauri) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const selected = await open({
      directory: false,
      multiple: false,
      filters: [{ name: "云梭配置 (JSON)", extensions: ["json"] }],
    });
    if (typeof selected !== "string") return null;
    const content = await api.readTextFile(selected);
    const name = selected.split(/[\\/]/).filter(Boolean).pop() ?? "config.json";
    return { name, content };
  }
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = ".json,application/json";
    input.onchange = async () => {
      const file = input.files?.[0];
      if (!file) {
        resolve(null);
        return;
      }
      resolve({ name: file.name, content: await file.text() });
    };
    input.click();
  });
}

/** 订阅部署事件（Tauri event / 浏览器 mock 事件总线） */
export async function onDeployEvent(cb: DeployListener): Promise<() => void> {
  if (isTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<DeployEvent>("deploy-event", (e) => cb(e.payload));
  }
  mockListeners.add(cb);
  return () => {
    mockListeners.delete(cb);
  };
}

/** 订阅本地运行事件（Tauri event / 浏览器 mock 事件总线） */
export async function onLocalRunEvent(cb: LocalRunListener): Promise<() => void> {
  if (isTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<LocalRunEvent>("local-run-event", (e) => cb(e.payload));
  }
  mockLocalListeners.add(cb);
  return () => {
    mockLocalListeners.delete(cb);
  };
}

/** 订阅远程日志实时跟随事件（Tauri event / 浏览器 mock 事件总线） */
export async function onRemoteLogEvent(cb: RemoteLogListener): Promise<() => void> {
  if (isTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<RemoteLogEvent>("remote-log-event", (e) => cb(e.payload));
  }
  mockRemoteLogListeners.add(cb);
  return () => {
    mockRemoteLogListeners.delete(cb);
  };
}

/** 订阅内置交互式 SSH 终端事件 */
export async function onRemoteTermEvent(cb: RemoteTermListener): Promise<() => void> {
  if (isTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<RemoteTermEvent>("remote-term-event", (e) => cb(e.payload));
  }
  mockRemoteTermListeners.add(cb);
  return () => {
    mockRemoteTermListeners.delete(cb);
  };
}

/** 订阅系统桌面通知点击/按钮回调事件 */
export async function onNotificationAction(
  cb: (ev: { action: string; project_id?: number | null }) => void
): Promise<() => void> {
  if (!isTauri) {
    return () => {};
  }
  const { listen } = await import("@tauri-apps/api/event");
  return listen<{ action: string; project_id?: number | null }>("notification-action", (e) =>
    cb(e.payload)
  );
}

/** 选择本地目录（Tauri 用系统对话框，浏览器降级为 prompt） */
export async function pickDirectory(): Promise<string | null> {
  if (isTauri) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const r = await open({ directory: true, multiple: false });
    return typeof r === "string" ? r : null;
  }
  return window.prompt("输入目录路径（浏览器调试模式）");
}

/** 选择本地单个文件（Tauri 用系统文件对话框，浏览器降级为 prompt） */
export async function pickFile(): Promise<string | null> {
  if (isTauri) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const r = await open({ directory: false, multiple: false });
    return typeof r === "string" ? r : null;
  }
  return window.prompt("输入成品包文件路径（浏览器调试模式）");
}

/** 订阅 Tauri 原生窗口文件拖拽事件（浏览器调试模式返回空注销函数） */
export async function onFileDrop(cb: (ev: FileDropEvent) => void): Promise<() => void> {
  if (!isTauri) {
    return () => {};
  }
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  return getCurrentWebview().onDragDropEvent((event) => {
    const payload = event.payload;
    if (payload.type === "enter") {
      cb({ kind: "over", paths: payload.paths });
    } else if (payload.type === "over") {
      cb({ kind: "over", paths: [] });
    } else if (payload.type === "drop") {
      cb({ kind: "drop", paths: payload.paths });
    } else {
      cb({ kind: "leave", paths: [] });
    }
  });
}