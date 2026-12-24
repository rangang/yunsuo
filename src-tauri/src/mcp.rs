//! 云梭无头服务与标准 stdio MCP Server（JSON-RPC 2.0）。
//! 设计目标：
//! 1. 与桌面端共享 SQLite 数据库与系统凭据保险箱，AI Agent 无需重复填写服务器密码或密钥。
//! 2. 生产环境默认开启安全护栏（is_prod=true 必须显式传入 confirm_prod=true），防止 AI 误触发线上发版。
//! 3. 零额外第三方 MCP 依赖，保持二进制轻量化。

use crate::model::{DeployOptions, DeployProfile, HistoryRecord, Project, Server};
use crate::{pipeline, scripts, store, vault};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const SUPPORTED_MCP_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const DEFAULT_MCP_PROTOCOL_VERSION: &str = "2024-11-05";
const MAX_RETURNED_LOG_LINES: usize = 80;

/// 校验 MCP 传入的 package_override 路径，防止 AI 遭遇提示词注入后上传本机敏感文件
fn validate_mcp_package_override(project: &Project, pkg_path: &str) -> Result<String, String> {
    let trimmed = pkg_path.trim();
    if trimmed.is_empty() {
        return Err("package_path 不能为空".into());
    }
    let canonical_pkg = std::fs::canonicalize(Path::new(trimmed))
        .map_err(|e| format!("无法访问指定的 package_path（{trimmed}）: {e}"))?;

    // 显式拒绝常见敏感目录或云梭自身数据库文件
    let pkg_lower = canonical_pkg.to_string_lossy().to_lowercase();
    if pkg_lower.contains(".ssh")
        || pkg_lower.contains(".gnupg")
        || pkg_lower.contains(".aws")
        || canonical_pkg
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case("data.db"))
            .unwrap_or(false)
    {
        return Err("安全拦截：禁止通过 package_path 上传敏感目录或数据库文件".into());
    }

    let base_raw = project.local_path.trim();
    if base_raw.is_empty() {
        return Err("安全拦截：项目未配置本地路径，不允许通过 MCP 覆盖 package_path".into());
    }
    let base_path = Path::new(base_raw);
    let allowed_root = if base_path.is_file() {
        base_path.parent().unwrap_or(base_path)
    } else {
        base_path
    };
    let canonical_root = std::fs::canonicalize(allowed_root)
        .map_err(|e| format!("无法解析项目根目录（{}）: {e}", allowed_root.display()))?;

    if !canonical_pkg.starts_with(&canonical_root) {
        return Err(format!(
            "安全拦截：package_path 必须位于项目目录（{}）内部",
            canonical_root.display()
        ));
    }
    Ok(canonical_pkg.to_string_lossy().to_string())
}

/// 无头运行上下文（供 CLI 与 MCP 共用）
pub struct HeadlessContext {
    pub db: Arc<Mutex<Connection>>,
    pub log_dir: PathBuf,
}

impl HeadlessContext {
    /// 打开共享数据库与日志目录，若目录不存在则自动创建
    pub fn open(data_dir: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&data_dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
        let log_dir = data_dir.join("logs");
        std::fs::create_dir_all(&log_dir).map_err(|e| format!("创建日志目录失败: {e}"))?;
        let conn = Connection::open(data_dir.join("data.db"))
            .map_err(|e| format!("打开数据库失败: {e}"))?;
        store::init(&conn).map_err(|e| format!("初始化数据库失败: {e}"))?;
        Ok(Self {
            db: Arc::new(Mutex::new(conn)),
            log_dir,
        })
    }

    pub fn list_projects(&self) -> Result<Vec<Project>, String> {
        let conn = self.db.lock().map_err(|e| e.to_string())?;
        store::list_projects(&conn)
    }

    pub fn list_servers(&self) -> Result<Vec<Server>, String> {
        let conn = self.db.lock().map_err(|e| e.to_string())?;
        store::list_servers(&conn)
    }

    /// 按项目 ID 或名称解析项目（优先匹配 ID；精确名称或忽略大小写命中多个同名项目时显式报错防误发）
    pub fn resolve_project(&self, selector: &str) -> Result<Project, String> {
        let trimmed = selector.trim();
        if trimmed.is_empty() {
            return Err("请提供项目 ID 或名称".into());
        }
        let projects = self.list_projects()?;
        if let Ok(id) = trimmed.parse::<i64>() {
            if let Some(p) = projects.iter().find(|p| p.id == id) {
                return Ok(p.clone());
            }
        }
        let exact: Vec<&Project> = projects.iter().filter(|p| p.name == trimmed).collect();
        if exact.len() == 1 {
            return Ok(exact[0].clone());
        }
        if exact.len() > 1 {
            let ids = exact
                .iter()
                .map(|p| format!("id={} ({})", p.id, p.local_path))
                .collect::<Vec<_>>()
                .join("；");
            return Err(format!(
                "存在多个同名项目「{trimmed}」，请改用数字 project ID 指定：{ids}"
            ));
        }
        let lower = trimmed.to_lowercase();
        let matches: Vec<&Project> = projects
            .iter()
            .filter(|p| p.name.to_lowercase() == lower)
            .collect();
        match matches.len() {
            1 => Ok(matches[0].clone()),
            0 => Err(format!("未找到项目「{trimmed}」，请先通过 list_projects 查看已配置项目")),
            _ => {
                let ids = matches
                    .iter()
                    .map(|p| format!("id={} ({})", p.id, p.local_path))
                    .collect::<Vec<_>>()
                    .join("；");
                Err(format!(
                    "存在多个同名项目「{trimmed}」，请改用数字 project ID 指定：{ids}"
                ))
            }
        }
    }

    /// 查询项目下所有已配置环境（附带服务器名称，便于展示与 AI 选择）
    pub fn list_project_environments(&self, project_selector: &str) -> Result<Vec<EnvTargetSummary>, String> {
        let project = self.resolve_project(project_selector)?;
        let (profiles, servers) = {
            let conn = self.db.lock().map_err(|e| e.to_string())?;
            (
                store::list_profiles_by_project(&conn, project.id)?,
                store::list_servers(&conn)?,
            )
        };
        Ok(profiles
            .into_iter()
            .map(|p| {
                let server = servers.iter().find(|s| s.id == p.server_id);
                EnvTargetSummary {
                    project_id: p.project_id,
                    project_name: project.name.clone(),
                    server_id: p.server_id,
                    server_name: server.map(|s| s.name.clone()).unwrap_or_else(|| format!("#{}", p.server_id)),
                    server_type: server.map(|s| s.server_type.clone()).unwrap_or_else(|| "ssh".into()),
                    env_name: p.env_name,
                    remote_dir: p.remote_dir,
                    health_check_url: p.health_check_url,
                    is_prod: p.is_prod,
                }
            })
            .collect())
    }

    /// 解析部署目标（当项目仅有一个部署环境时自动选中，否则按 server / env 过滤）
    fn resolve_target(
        &self,
        project_selector: &str,
        server_selector: Option<&str>,
        env_name: Option<&str>,
    ) -> Result<(Project, Server, DeployProfile), String> {
        let project = self.resolve_project(project_selector)?;
        let (profiles, servers) = {
            let conn = self.db.lock().map_err(|e| e.to_string())?;
            (
                store::list_profiles_by_project(&conn, project.id)?,
                store::list_servers(&conn)?,
            )
        };
        if profiles.is_empty() {
            return Err(format!(
                "项目「{}」尚未配置任何部署环境，请先在云梭桌面端完成一次部署配置",
                project.name
            ));
        }

        let server_filter_id = if let Some(sel) = server_selector.map(str::trim).filter(|s| !s.is_empty()) {
            let sid = if let Ok(id) = sel.parse::<i64>() {
                servers
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.id)
                    .ok_or_else(|| format!("未找到服务器 ID={id}"))?
            } else {
                let exact: Vec<&Server> = servers.iter().filter(|s| s.name == sel).collect();
                if exact.len() == 1 {
                    exact[0].id
                } else if exact.len() > 1 {
                    let ids = exact
                        .iter()
                        .map(|s| format!("id={}", s.id))
                        .collect::<Vec<_>>()
                        .join("、");
                    return Err(format!("存在多个同名服务器「{sel}」，请改用数字 server ID：{ids}"));
                } else {
                    let lower = sel.to_lowercase();
                    let ci: Vec<&Server> = servers
                        .iter()
                        .filter(|s| s.name.to_lowercase() == lower)
                        .collect();
                    match ci.len() {
                        1 => ci[0].id,
                        0 => return Err(format!("未找到服务器「{sel}」")),
                        _ => {
                            let ids = ci
                                .iter()
                                .map(|s| format!("id={}", s.id))
                                .collect::<Vec<_>>()
                                .join("、");
                            return Err(format!("存在多个同名服务器「{sel}」，请改用数字 server ID：{ids}"));
                        }
                    }
                }
            };
            Some(sid)
        } else {
            None
        };

        let env_filter = env_name.map(str::trim).filter(|s| !s.is_empty());

        let candidates: Vec<DeployProfile> = profiles
            .into_iter()
            .filter(|p| server_filter_id.map_or(true, |sid| p.server_id == sid))
            .filter(|p| env_filter.map_or(true, |env| p.env_name == env))
            .collect();

        match candidates.len() {
            0 => Err(format!(
                "未找到匹配的部署配置（项目={}，服务器={:?}，环境={:?}）",
                project.name, server_selector, env_name
            )),
            1 => {
                let profile = candidates.into_iter().next().unwrap();
                let server = servers
                    .into_iter()
                    .find(|s| s.id == profile.server_id)
                    .ok_or_else(|| format!("关联的服务器 ID={} 不存在", profile.server_id))?;
                Ok((project, server, profile))
            }
            _ => {
                let options: Vec<String> = candidates
                    .iter()
                    .map(|p| {
                        let sname = servers
                            .iter()
                            .find(|s| s.id == p.server_id)
                            .map(|s| s.name.as_str())
                            .unwrap_or("unknown");
                        format!("server={}({}) env={}", sname, p.server_id, p.env_name)
                    })
                    .collect();
                Err(format!(
                    "匹配到多个部署目标，请通过 server 和 env 参数明确指定：{}",
                    options.join("；")
                ))
            }
        }
    }

    /// 执行完整一键部署流水线（含生产环境二次确认护栏，支持跳过构建或临时指定成品包）
    pub async fn deploy(
        &self,
        project_selector: &str,
        server_selector: Option<&str>,
        env_name: Option<&str>,
        confirm_prod: bool,
        options: DeployOptions,
    ) -> Result<HeadlessActionReport, String> {
        self.deploy_with_cancel(
            project_selector,
            server_selector,
            env_name,
            confirm_prod,
            options,
            Arc::new(AtomicBool::new(false)),
            false,
        )
        .await
    }

    async fn deploy_with_cancel(
        &self,
        project_selector: &str,
        server_selector: Option<&str>,
        env_name: Option<&str>,
        confirm_prod: bool,
        mut options: DeployOptions,
        cancel: Arc<AtomicBool>,
        enforce_package_boundary: bool,
    ) -> Result<HeadlessActionReport, String> {
        let (project, server, profile) =
            self.resolve_target(project_selector, server_selector, env_name)?;

        // NOTE: 生产环境安全护栏，防止 AI Agent 未经用户明确同意直接覆盖线上服务
        if profile.is_prod && !confirm_prod {
            return Err(format!(
                "安全拦截：目标「{} / {} / {}」已标记为生产环境（is_prod=true）。请先向用户确认目标服务器、目录（{}）与重启命令，获得明确授权后再以 confirm_prod=true 调用。",
                project.name, server.name, profile.env_name, profile.remote_dir
            ));
        }

        if enforce_package_boundary {
            if let Some(pkg) = options.package_override.as_deref() {
                if !pkg.trim().is_empty() {
                    let safe = validate_mcp_package_override(&project, pkg)?;
                    options.package_override = Some(safe);
                }
            }
        }

        let secret = vault::get_secret(server.id)?;
        let child_pid = Arc::new(Mutex::new(None));
        let outcome = pipeline::run_headless(
            self.db.clone(),
            self.log_dir.clone(),
            project.clone(),
            server.clone(),
            secret,
            profile.clone(),
            options,
            cancel,
            child_pid,
        )
        .await;

        Ok(HeadlessActionReport::from_outcome(
            "deploy", &project, &server, &profile, outcome,
        ))
    }

    /// 执行一键回滚（含生产环境二次确认护栏）
    pub async fn rollback(
        &self,
        project_selector: &str,
        server_selector: Option<&str>,
        env_name: Option<&str>,
        backup_ts: Option<String>,
        confirm_prod: bool,
    ) -> Result<HeadlessActionReport, String> {
        self.rollback_with_cancel(
            project_selector,
            server_selector,
            env_name,
            backup_ts,
            confirm_prod,
            Arc::new(AtomicBool::new(false)),
        )
        .await
    }

    async fn rollback_with_cancel(
        &self,
        project_selector: &str,
        server_selector: Option<&str>,
        env_name: Option<&str>,
        backup_ts: Option<String>,
        confirm_prod: bool,
        cancel: Arc<AtomicBool>,
    ) -> Result<HeadlessActionReport, String> {
        let safe_ts = match backup_ts {
            Some(ts) if !ts.trim().is_empty() => Some(scripts::validate_backup_ts(&ts)?),
            _ => None,
        };
        let (project, server, profile) =
            self.resolve_target(project_selector, server_selector, env_name)?;

        if profile.is_prod && !confirm_prod {
            return Err(format!(
                "安全拦截：目标「{} / {} / {}」已标记为生产环境（is_prod=true）。请先向用户确认回滚版本，获得明确授权后再以 confirm_prod=true 调用。",
                project.name, server.name, profile.env_name
            ));
        }

        let secret = vault::get_secret(server.id)?;
        let outcome = pipeline::run_rollback_headless(
            self.db.clone(),
            self.log_dir.clone(),
            project.clone(),
            server.clone(),
            secret,
            profile.clone(),
            safe_ts,
            cancel,
        )
        .await;

        Ok(HeadlessActionReport::from_outcome(
            "rollback", &project, &server, &profile, outcome,
        ))
    }

    /// 查询近期部署/回滚历史记录
    pub fn list_history(
        &self,
        project_selector: Option<&str>,
        limit: usize,
    ) -> Result<Vec<HistoryRecord>, String> {
        let project_id = match project_selector.map(str::trim).filter(|s| !s.is_empty()) {
            Some(sel) => Some(self.resolve_project(sel)?.id),
            None => None,
        };
        let conn = self.db.lock().map_err(|e| e.to_string())?;
        let mut records = store::list_records(&conn, project_id)?;
        records.truncate(limit.clamp(1, 50));
        Ok(records)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EnvTargetSummary {
    pub project_id: i64,
    pub project_name: String,
    pub server_id: i64,
    pub server_name: String,
    pub server_type: String,
    pub env_name: String,
    pub remote_dir: String,
    pub health_check_url: String,
    pub is_prod: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct HeadlessActionReport {
    pub action: String,
    pub project_name: String,
    pub server_name: String,
    pub env_name: String,
    pub is_prod: bool,
    pub ok: bool,
    pub status: String,
    pub failed_step: Option<String>,
    pub message: String,
    pub duration_ms: u64,
    pub backup_ref: Option<String>,
    pub log_file: String,
    pub log_tail: Vec<String>,
}

impl HeadlessActionReport {
    fn from_outcome(
        action: &str,
        project: &Project,
        server: &Server,
        profile: &DeployProfile,
        outcome: pipeline::DeployRunOutcome,
    ) -> Self {
        let total = outcome.logs.len();
        let start = total.saturating_sub(MAX_RETURNED_LOG_LINES);
        Self {
            action: action.to_string(),
            project_name: project.name.clone(),
            server_name: server.name.clone(),
            env_name: profile.env_name.clone(),
            is_prod: profile.is_prod,
            ok: outcome.ok,
            status: outcome.status,
            failed_step: outcome.failed_step,
            message: outcome.message,
            duration_ms: outcome.duration_ms,
            backup_ref: outcome.backup_ref,
            log_file: outcome.log_file,
            log_tail: outcome.logs[start..].to_vec(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

/// 将 JSON-RPC requestId 规范化为哈希键，用于关联 notifications/cancelled
fn request_id_key(id: &Value) -> String {
    match id {
        Value::String(s) => format!("s:{s}"),
        Value::Number(n) => format!("n:{n}"),
        other => other.to_string(),
    }
}

/// 与客户端协商 MCP 协议版本，兼容新旧客户端
fn negotiate_protocol_version(params: &Value) -> &'static str {
    if let Some(requested) = params.get("protocolVersion").and_then(Value::as_str) {
        if let Some(&matched) = SUPPORTED_MCP_VERSIONS.iter().find(|&&v| v == requested) {
            return matched;
        }
    }
    DEFAULT_MCP_PROTOCOL_VERSION
}

/// 启动标准 stdio MCP Server（异步非阻塞读写，支持并发响应 ping 与 notifications/cancelled）
pub async fn run_mcp_stdio(ctx: HeadlessContext) -> Result<(), String> {
    let ctx = Arc::new(ctx);
    let stdout = Arc::new(tokio::sync::Mutex::new(tokio::io::stdout()));
    let in_flight: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let mut lines = BufReader::new(tokio::io::stdin()).lines();

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| format!("读取 stdin 失败: {e}"))?
    {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Invalid JSON: {e}") }
                });
                write_json_line_async(&stdout, &err).await?;
                continue;
            }
        };

        if req.jsonrpc.as_deref() != Some("2.0") {
            if let Some(id) = req.id {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32600, "message": "Invalid Request: jsonrpc must be '2.0'" }
                });
                write_json_line_async(&stdout, &err).await?;
            }
            continue;
        }

        // JSON-RPC 通知（无 id）：处理取消通知，其余通知静默确认
        if req.id.is_none() {
            if req.method == "notifications/cancelled" {
                if let Some(req_id) = req.params.get("requestId") {
                    let key = request_id_key(req_id);
                    if let Ok(map) = in_flight.lock() {
                        if let Some(flag) = map.get(&key) {
                            flag.store(true, Ordering::SeqCst);
                        }
                    }
                }
            }
            continue;
        }
        let id = req.id.unwrap_or(Value::Null);

        match req.method.as_str() {
            "initialize" => {
                let version = negotiate_protocol_version(&req.params);
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": version,
                        "capabilities": { "tools": {} },
                        "serverInfo": {
                            "name": "yunsuo-mcp",
                            "version": env!("CARGO_PKG_VERSION")
                        }
                    }
                });
                write_json_line_async(&stdout, &resp).await?;
            }
            "ping" => {
                let resp = json!({ "jsonrpc": "2.0", "id": id, "result": {} });
                write_json_line_async(&stdout, &resp).await?;
            }
            "tools/list" => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": { "tools": tool_definitions() }
                });
                write_json_line_async(&stdout, &resp).await?;
            }
            "tools/call" => {
                let Some(name) = req.params.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                    let err = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": "Invalid params: missing tool name" }
                    });
                    write_json_line_async(&stdout, &err).await?;
                    continue;
                };
                let args = req
                    .params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));

                // 同步校验参数合法性（未知工具 / 缺失必填参数 / 类型错误直接返回 JSON-RPC -32602）
                if let Err(param_err) = validate_tool_params(name, &args) {
                    let err = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": param_err }
                    });
                    write_json_line_async(&stdout, &err).await?;
                    continue;
                }

                // 派发后台任务执行工具调用，主循环立即继续处理 ping 与 notifications/cancelled
                let ctx_cloned = Arc::clone(&ctx);
                let stdout_cloned = Arc::clone(&stdout);
                let in_flight_cloned = Arc::clone(&in_flight);
                let name_owned = name.to_string();
                let id_key = request_id_key(&id);
                let cancel_flag = Arc::new(AtomicBool::new(false));
                if let Ok(mut map) = in_flight.lock() {
                    map.insert(id_key.clone(), Arc::clone(&cancel_flag));
                }

                tokio::spawn(async move {
                    let call_result =
                        handle_tool_call(&ctx_cloned, &name_owned, &args, cancel_flag).await;
                    if let Ok(mut map) = in_flight_cloned.lock() {
                        map.remove(&id_key);
                    }
                    let resp = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": call_result
                    });
                    let _ = write_json_line_async(&stdout_cloned, &resp).await;
                });
            }
            other => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": format!("Method not found: {other}") }
                });
                write_json_line_async(&stdout, &resp).await?;
            }
        }
    }

    Ok(())
}

async fn write_json_line_async(
    out: &Arc<tokio::sync::Mutex<tokio::io::Stdout>>,
    value: &Value,
) -> Result<(), String> {
    let mut serialized = serde_json::to_string(value).map_err(|e| e.to_string())?;
    serialized.push('\n');
    let mut guard = out.lock().await;
    guard
        .write_all(serialized.as_bytes())
        .await
        .map_err(|e| format!("写入 stdout 失败: {e}"))?;
    guard
        .flush()
        .await
        .map_err(|e| format!("刷新 stdout 失败: {e}"))
}

fn check_optional_bool(args: &Value, key: &str) -> Result<(), String> {
    if let Some(v) = args.get(key) {
        if !v.is_null() && !v.is_boolean() {
            return Err(format!("Invalid params: '{key}' must be a boolean"));
        }
    }
    Ok(())
}

fn validate_tool_params(name: &str, args: &Value) -> Result<(), String> {
    if !args.is_object() {
        return Err("Invalid params: arguments must be a JSON object".into());
    }
    match name {
        "list_projects" | "list_servers" => Ok(()),
        "list_environments" => {
            if args
                .get("project")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            {
                return Err("Invalid params: 'project' is required".into());
            }
            Ok(())
        }
        "deploy" => {
            if args
                .get("project")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            {
                return Err("Invalid params: 'project' is required".into());
            }
            check_optional_bool(args, "skip_build")?;
            check_optional_bool(args, "confirm_prod")?;
            Ok(())
        }
        "rollback" => {
            if args
                .get("project")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
            {
                return Err("Invalid params: 'project' is required".into());
            }
            check_optional_bool(args, "confirm_prod")?;
            Ok(())
        }
        "list_history" => {
            if let Some(v) = args.get("limit") {
                if !v.is_null() && v.as_u64().is_none() {
                    return Err("Invalid params: 'limit' must be a non-negative integer".into());
                }
            }
            Ok(())
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_projects",
            "description": "列出云梭（YunSuo）已配置的所有项目（含 ID、名称、源码/成品包来源、部署模式、路径与构建命令）。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "list_servers",
            "description": "列出云梭已配置的所有服务器（含 SSH 与宝塔 API 模式，不返回敏感凭据）。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "list_environments",
            "description": "列出指定项目已配置的部署环境（含服务器、远程目录、健康检查地址与是否生产环境 is_prod）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "项目 ID 或项目名称" }
                },
                "required": ["project"]
            }
        },
        {
            "name": "deploy",
            "description": "触发云梭一键部署流水线（支持源码构建部署、跳过构建及成品包直传）。若目标环境 is_prod=true，必须先向用户确认并获得明确同意后再传 confirm_prod=true。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "项目 ID 或名称" },
                    "server": { "type": "string", "description": "可选：服务器 ID 或名称（项目有多个目标时必填）" },
                    "env": { "type": "string", "description": "可选：环境名称，如 test / staging / prod" },
                    "skip_build": { "type": "boolean", "description": "可选：源码项目是否跳过本地构建直接上传已有产物", "default": false },
                    "package_path": { "type": "string", "description": "可选：本次临时指定本地成品包文件或目录绝对路径（自动跳过构建）" },
                    "confirm_prod": { "type": "boolean", "description": "生产环境二次确认标志；仅在用户明确确认后设为 true", "default": false }
                },
                "required": ["project"]
            }
        },
        {
            "name": "rollback",
            "description": "将指定项目环境回滚到最近或指定的远程备份版本并重启服务。生产环境同样需要用户确认后传入 confirm_prod=true。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "项目 ID 或名称" },
                    "server": { "type": "string", "description": "可选：服务器 ID 或名称" },
                    "env": { "type": "string", "description": "可选：环境名称" },
                    "backup": { "type": "string", "description": "可选：备份时间戳（如 20261208_120000），留空则回滚至最新备份" },
                    "confirm_prod": { "type": "boolean", "description": "生产环境二次确认标志", "default": false }
                },
                "required": ["project"]
            }
        },
        {
            "name": "list_history",
            "description": "查询云梭最近的部署与回滚历史记录（含状态、耗时、失败步骤与可回滚备份标识）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "可选：按项目 ID 或名称过滤" },
                    "limit": { "type": "integer", "description": "返回条数上限（默认 10，最大 50）", "default": 10 }
                }
            }
        }
    ])
}

async fn handle_tool_call(
    ctx: &HeadlessContext,
    name: &str,
    args: &Value,
    cancel: Arc<AtomicBool>,
) -> Value {
    let result: Result<Value, String> = match name {
        "list_projects" => ctx
            .list_projects()
            .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string())),
        "list_servers" => ctx
            .list_servers()
            .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string())),
        "list_environments" => {
            let project = args.get("project").and_then(Value::as_str).unwrap_or("");
            ctx.list_project_environments(project)
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        "deploy" => {
            let project = args.get("project").and_then(Value::as_str).unwrap_or("");
            let server = args.get("server").and_then(Value::as_str);
            let env = args.get("env").and_then(Value::as_str);
            let confirm_prod = args
                .get("confirm_prod")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let options = DeployOptions {
                skip_build: args
                    .get("skip_build")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                package_override: args
                    .get("package_path")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            };
            ctx.deploy_with_cancel(project, server, env, confirm_prod, options, cancel, true)
                .await
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        "rollback" => {
            let project = args.get("project").and_then(Value::as_str).unwrap_or("");
            let server = args.get("server").and_then(Value::as_str);
            let env = args.get("env").and_then(Value::as_str);
            let backup = args
                .get("backup")
                .and_then(Value::as_str)
                .map(str::to_string);
            let confirm_prod = args
                .get("confirm_prod")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            ctx.rollback_with_cancel(project, server, env, backup, confirm_prod, cancel)
                .await
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        "list_history" => {
            let project = args.get("project").and_then(Value::as_str);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(10) as usize;
            ctx.list_history(project, limit)
                .and_then(|v| serde_json::to_value(v).map_err(|e| e.to_string()))
        }
        other => Err(format!("未知工具: {other}")),
    };

    match result {
        Ok(data) => {
            let is_action_failed = data.get("ok").and_then(Value::as_bool) == Some(false);
            let text = serde_json::to_string_pretty(&data).unwrap_or_else(|_| data.to_string());
            json!({
                "content": [{ "type": "text", "text": text }],
                "isError": is_action_failed
            })
        }
        Err(msg) => json!({
            "content": [{ "type": "text", "text": msg }],
            "isError": true
        }),
    }
}
