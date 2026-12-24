//! IPC 封装：Tauri 环境走 invoke；纯浏览器（npm run dev 调试 UI）在开发期按需动态加载 ./mock。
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

type DeployListener = (e: DeployEvent) => void;
type LocalRunListener = (e: LocalRunEvent) => void;
type RemoteLogListener = (e: RemoteLogEvent) => void;
type RemoteTermListener = (e: RemoteTermEvent) => void;

type MockModule = typeof import("./mock");
let mockModulePromise: Promise<MockModule> | null = null;

function loadMockModule(): Promise<MockModule> {
  if (!mockModulePromise) {
    mockModulePromise = import("./mock");
  }
  return mockModulePromise;
}

/* ---------- 统一出口 ---------- */
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri) return invoke<T>(cmd, args);
  if (import.meta.env.DEV) {
    const { mockApi } = await loadMockModule();
    const fn = (mockApi as Record<string, (a: unknown) => Promise<unknown>>)[cmd];
    if (fn) return fn(args ?? {}) as Promise<T>;
  }
  throw new Error(`非桌面端环境不支持 IPC 命令: ${cmd}`);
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
  cancelDeploy: (projectId?: number | null) =>
    call<void>("cancel_deploy", { projectId: projectId ?? null }),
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

/** 订阅部署事件（Tauri event / 开发期浏览器 mock 事件总线） */
export async function onDeployEvent(cb: DeployListener): Promise<() => void> {
  if (isTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<DeployEvent>("deploy-event", (e) => cb(e.payload));
  }
  if (import.meta.env.DEV) {
    const { mockListeners } = await loadMockModule();
    mockListeners.add(cb);
    return () => {
      mockListeners.delete(cb);
    };
  }
  return () => {};
}

/** 订阅本地运行事件（Tauri event / 开发期浏览器 mock 事件总线） */
export async function onLocalRunEvent(cb: LocalRunListener): Promise<() => void> {
  if (isTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<LocalRunEvent>("local-run-event", (e) => cb(e.payload));
  }
  if (import.meta.env.DEV) {
    const { mockLocalListeners } = await loadMockModule();
    mockLocalListeners.add(cb);
    return () => {
      mockLocalListeners.delete(cb);
    };
  }
  return () => {};
}

/** 订阅远程日志实时跟随事件（Tauri event / 开发期浏览器 mock 事件总线） */
export async function onRemoteLogEvent(cb: RemoteLogListener): Promise<() => void> {
  if (isTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<RemoteLogEvent>("remote-log-event", (e) => cb(e.payload));
  }
  if (import.meta.env.DEV) {
    const { mockRemoteLogListeners } = await loadMockModule();
    mockRemoteLogListeners.add(cb);
    return () => {
      mockRemoteLogListeners.delete(cb);
    };
  }
  return () => {};
}

/** 订阅内置交互式 SSH 终端事件 */
export async function onRemoteTermEvent(cb: RemoteTermListener): Promise<() => void> {
  if (isTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<RemoteTermEvent>("remote-term-event", (e) => cb(e.payload));
  }
  if (import.meta.env.DEV) {
    const { mockRemoteTermListeners } = await loadMockModule();
    mockRemoteTermListeners.add(cb);
    return () => {
      mockRemoteTermListeners.delete(cb);
    };
  }
  return () => {};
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
