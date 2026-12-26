//! 纯浏览器 UI 调试用内存 Mock（仅在 import.meta.env.DEV 且非 Tauri 环境下按需加载，不打包进生产客户端）。
import type {
  BtTermExecResult,
  DeployEvent,
  DeployOptions,
  DeployProfile,
  DetectResult,
  DiscoveredLogSource,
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
  RemoteService,
  RemoteServiceInput,
  RemoteTermEvent,
  ScannedMavenModule,
  Server,
  ServerInput,
  SuggestProfileRequest,
  SuggestedProfileResult,
  TestResult,
} from "./types";

/* ---------- 浏览器 mock（仅 UI 调试用） ---------- */
export type DeployListener = (e: DeployEvent) => void;
export const mockListeners = new Set<DeployListener>();
export type LocalRunListener = (e: LocalRunEvent) => void;
export const mockLocalListeners = new Set<LocalRunListener>();
export type RemoteLogListener = (e: RemoteLogEvent) => void;
export const mockRemoteLogListeners = new Set<RemoteLogListener>();
export type RemoteTermListener = (e: RemoteTermEvent) => void;
export const mockRemoteTermListeners = new Set<RemoteTermListener>();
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

export const mockApi = {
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
    // NOTE: 生产环境标记默认不开启，需由用户按需手动开启
    const isProd = false;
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

