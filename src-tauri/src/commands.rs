use crate::model::{
    DeployOptions, DeployProfile, DetectResult, DiscoveredLogSource, HistoryPage, HistoryRecord,
    LocalLogLine, LocalService, LocalServiceInput, LocalServiceState, LogDiscoverRequest,
    LogSource, PackageInspectResult, PackageOptions, ProfileInput, Project, ProjectInput,
    RemoteLogSnapshot, RemoteService, RemoteServiceInput, ScannedMavenModule, Server,
    ServerActionRequest, ServerActionResult, ServerInput, ServerNodeMetrics, ServerSnapshot,
    SuggestProfileRequest, SuggestedProfileResult, TestResult,
};
use crate::pipeline::DeployControl;
use crate::{bt, builder, monitor, package, remote_log, remote_term, runner, ssh, store, vault};
use rusqlite::Connection;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, State};

pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    /// 按 project_id 隔离的运行中部署/回滚/打包任务表，支持多项目同时并发执行
    pub deploy: Arc<Mutex<HashMap<i64, DeployControl>>>,
    pub runner: Arc<runner::ServiceManager>,
    pub ssh_pool: Arc<monitor::SshPool>,
    pub remote_logs: Arc<remote_log::RemoteLogManager>,
    pub remote_terms: Arc<remote_term::RemoteTermManager>,
    pub log_dir: PathBuf,
}

#[tauri::command]
pub fn list_servers(state: State<AppState>) -> Result<Vec<Server>, String> {
    let db = state.db.lock().unwrap();
    store::list_servers(&db)
}

#[tauri::command]
pub async fn save_server(state: State<'_, AppState>, input: ServerInput) -> Result<Server, String> {
    let existing_id = input.id;
    let res: Result<(i64, Server), String> = {
        let db = state.db.lock().unwrap();
        let id = match input.id {
            Some(id) => {
                store::update_server(&db, id, &input)?;
                id
            }
            None => store::insert_server(&db, &input)?,
        };
        if let Some(secret) = input.secret.as_deref() {
            if !secret.is_empty() {
                vault::set_secret(id, secret)?;
                store::set_has_credential(&db, id, true)?;
            }
        }
        let server = store::get_server(&db, id)?;
        Ok((id, server))
    };
    // 即使在 update_server 后 vault 写入失败，只要改过旧服务器配置也主动驱逐缓存连接并停止活跃日志流
    match res {
        Ok((id, server)) => {
            state.ssh_pool.invalidate(id).await;
            state.remote_logs.stop_by_server(id);
            state.remote_terms.stop_by_server(id);
            Ok(server)
        }
        Err(e) => {
            if let Some(id) = existing_id {
                state.ssh_pool.invalidate(id).await;
                state.remote_logs.stop_by_server(id);
                state.remote_terms.stop_by_server(id);
            }
            Err(e)
        }
    }
}

#[tauri::command]
pub async fn delete_server(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    {
        let db = state.db.lock().unwrap();
        store::delete_server(&db, id)?;
        vault::delete_secret(id)?;
    }
    state.ssh_pool.invalidate(id).await;
    state.remote_logs.stop_by_server(id);
    state.remote_terms.stop_by_server(id);
    Ok(())
}

#[tauri::command]
pub fn toggle_server_pin(
    state: State<AppState>,
    id: i64,
    pinned: bool,
) -> Result<Server, String> {
    let db = state.db.lock().unwrap();
    store::toggle_server_pin(&db, id, pinned)
}

#[tauri::command]
pub fn reorder_servers(
    state: State<AppState>,
    ordered_ids: Vec<i64>,
) -> Result<(), String> {
    let db = state.db.lock().unwrap();
    store::reorder_servers(&db, &ordered_ids)
}

#[tauri::command]
pub async fn test_server(state: State<'_, AppState>, id: i64) -> Result<TestResult, String> {
    let (server, secret) = {
        let db = state.db.lock().unwrap();
        let server = store::get_server(&db, id)?;
        let secret = vault::get_secret(id)?;
        (server, secret)
    };
    if server.server_type == "bt" {
        let url = server.panel_url.as_deref().filter(|s| !s.trim().is_empty())
            .ok_or("未配置面板地址")?;
        let sk = secret.as_deref().filter(|s| !s.is_empty())
            .ok_or("未保存 API 密钥")?;
        let client = bt::BtClient::new(url, sk, server.tls_insecure)?;
        return Ok(client.test_connection().await);
    }
    let auth = ssh::build_auth(
        &server.auth_type,
        server.key_path.as_deref(),
        secret.as_deref(),
    )?;
    Ok(ssh::test_connection(&server.host, server.port, &server.username, auth).await)
}

#[tauri::command]
pub async fn test_server_draft(input: ServerInput) -> Result<TestResult, String> {
    if input.server_type == "bt" {
        let url = input.panel_url.as_deref().filter(|s| !s.trim().is_empty())
            .ok_or("未配置面板地址")?;
        let sk = input.secret.as_deref().filter(|s| !s.is_empty())
            .ok_or("请填写 API 密钥")?;
        let client = bt::BtClient::new(url, sk, input.tls_insecure)?;
        return Ok(client.test_connection().await);
    }
    let auth = ssh::build_auth(
        &input.auth_type,
        input.key_path.as_deref(),
        input.secret.as_deref(),
    )?;
    Ok(ssh::test_connection(&input.host, input.port, &input.username, auth).await)
}

#[tauri::command]
pub fn list_projects(state: State<AppState>) -> Result<Vec<Project>, String> {
    let db = state.db.lock().unwrap();
    store::list_projects(&db)
}

#[tauri::command]
pub fn save_project(state: State<AppState>, input: ProjectInput) -> Result<Project, String> {
    let db = state.db.lock().unwrap();
    store::save_project(&db, &input)
}

#[tauri::command]
pub fn clone_project(
    state: State<AppState>,
    source_id: i64,
    input: ProjectInput,
    copy_profiles: bool,
) -> Result<Project, String> {
    let db = state.db.lock().unwrap();
    store::clone_project(&db, source_id, &input, copy_profiles)
}

#[tauri::command]
pub fn delete_project(state: State<AppState>, id: i64) -> Result<(), String> {
    let db = state.db.lock().unwrap();
    store::delete_project(&db, id)
}

#[tauri::command]
pub fn toggle_project_pin(
    state: State<AppState>,
    id: i64,
    pinned: bool,
) -> Result<Project, String> {
    let db = state.db.lock().unwrap();
    store::toggle_project_pin(&db, id, pinned)
}

#[tauri::command]
pub fn reorder_projects(
    state: State<AppState>,
    ordered_ids: Vec<i64>,
) -> Result<(), String> {
    let db = state.db.lock().unwrap();
    store::reorder_projects(&db, &ordered_ids)
}

#[tauri::command]
pub async fn detect_project(state: State<'_, AppState>, path: String) -> Result<DetectResult, String> {
    let maven_setting = {
        let db = state.db.lock().unwrap();
        store::get_setting(&db, "maven_path", "")
    };
    tokio::task::spawn_blocking(move || crate::detect::detect_project(&path, &maven_setting))
        .await
        .map_err(|e| format!("项目识别任务异常: {e}"))
}

#[tauri::command]
pub async fn suggest_deploy_profile(
    state: State<'_, AppState>,
    req: SuggestProfileRequest,
) -> Result<SuggestedProfileResult, String> {
    let (server, secret, backup_keep) = {
        let db = state.db.lock().unwrap();
        let server = store::get_server(&db, req.server_id)?;
        let secret = vault::get_secret(req.server_id).ok().flatten();
        let keep = store::get_setting(&db, "default_backup_keep", "3")
            .parse::<i64>()
            .unwrap_or(3);
        (server, secret, keep)
    };

    let slug = crate::detect::sanitize_slug(&req.project_name);
    let script = crate::detect::build_remote_probe_script(&slug, req.kind == "java");

    match monitor::exec_on_server(
        &state.ssh_pool,
        &server,
        secret.as_deref(),
        &script,
        15,
        true,
    )
    .await
    {
        Ok((_code, output)) => Ok(crate::detect::build_suggested_profile(
            &server,
            &req,
            backup_keep,
            Some(&output),
            None,
        )),
        Err(err) => Ok(crate::detect::build_suggested_profile(
            &server,
            &req,
            backup_keep,
            None,
            Some(&err),
        )),
    }
}

#[tauri::command]
pub fn get_profile(
    state: State<AppState>,
    project_id: i64,
    server_id: i64,
    env_name: String,
) -> Result<Option<DeployProfile>, String> {
    let db = state.db.lock().unwrap();
    store::get_profile(&db, project_id, server_id, &env_name)
}

#[tauri::command]
pub fn inspect_package(path: String) -> Result<PackageInspectResult, String> {
    package::inspect_package(&path)
}

pub(crate) fn validate_profile_input(mut input: ProfileInput) -> Result<ProfileInput, String> {
    let site = input.site_dir.trim().to_string();
    if package::validate_safe_filename(&site).is_err() {
        return Err("站点文件夹名只能包含字母、数字、. _ -，且不能包含 ..（如 current、www、my-site）".into());
    }
    input.site_dir = site;
    let target = input.jar_name.trim().to_string();
    if !target.is_empty() && package::validate_safe_filename(&target).is_err() {
        return Err("远程目标文件名只能包含字母、数字、. _ -，且不能包含 ..（如 order-service.jar）".into());
    }
    input.jar_name = target;
    Ok(input)
}

#[tauri::command]
pub fn save_profile(state: State<AppState>, input: ProfileInput) -> Result<DeployProfile, String> {
    let input = validate_profile_input(input)?;
    let db = state.db.lock().unwrap();
    store::save_profile(&db, &input)
}

#[tauri::command]
pub fn list_environments(state: State<AppState>, project_id: i64, server_id: i64) -> Result<Vec<String>, String> {
    let db = state.db.lock().unwrap();
    store::list_environments(&db, project_id, server_id)
}

#[tauri::command]
pub fn list_profiles_by_project(state: State<AppState>, project_id: i64) -> Result<Vec<DeployProfile>, String> {
    let db = state.db.lock().unwrap();
    store::list_profiles_by_project(&db, project_id)
}

#[tauri::command]
pub fn get_setting(state: State<AppState>, key: String, default: Option<String>) -> Result<String, String> {
    let db = state.db.lock().unwrap();
    Ok(store::get_setting(&db, &key, &default.unwrap_or_else(|| "1".into())))
}

#[tauri::command]
pub fn set_setting(state: State<AppState>, key: String, value: String) -> Result<(), String> {
    let db = state.db.lock().unwrap();
    store::set_setting(&db, &key, &value)
}

/// 发送一条测试桌面通知，帮助用户验证系统通知权限、图标、提示音与交互按钮效果
#[tauri::command]
pub fn send_test_notification(
    state: State<AppState>,
    app: AppHandle,
    kind: Option<String>,
) -> Result<(), String> {
    let sound_mode = state
        .db
        .lock()
        .map(|db| store::get_setting(&db, "notify_sound_mode", "default"))
        .unwrap_or_else(|_| "default".into());
    let is_error = kind.as_deref() == Some("error");
    let payload = if is_error {
        crate::notify::DesktopNotifyPayload {
            project_id: None,
            project_name: "order-service".into(),
            kind: "deploy".into(),
            env_name: "prod".into(),
            ok: false,
            failed_step: Some("verify".into()),
            message: "HTTP 502 Bad Gateway，点击通知可快速回到云梭查看日志或回滚".into(),
            duration_ms: 18_400,
            output_path: None,
            sound_mode,
            is_test: true,
        }
    } else {
        crate::notify::DesktopNotifyPayload {
            project_id: None,
            project_name: "my-vue-app".into(),
            kind: "deploy".into(),
            env_name: "prod".into(),
            ok: true,
            failed_step: None,
            message: "产物已发布并完成健康检查，系统桌面通知工作正常".into(),
            duration_ms: 12_300,
            output_path: None,
            sound_mode,
            is_test: true,
        }
    };
    crate::notify::send_desktop_notification(&app, payload)
}

/// 校验 IPC 文本文件读写路径：禁止路径穿越、敏感密钥目录及非纯文本扩展名
fn validate_text_file_path(path: &str) -> Result<PathBuf, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("文件路径不能为空".into());
    }
    let pb = PathBuf::from(trimmed);
    for comp in pb.components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err("文件路径不允许包含路径穿越（..）".into());
        }
        if let std::path::Component::Normal(seg) = comp {
            let lower = seg.to_string_lossy().to_lowercase();
            if lower == ".ssh" || lower == ".gnupg" || lower == ".aws" {
                return Err("禁止读写系统敏感凭据目录".into());
            }
        }
    }
    let ext = pb
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    if !matches!(
        ext.as_str(),
        "json" | "txt" | "log" | "md" | "yml" | "yaml" | "conf" | "ini" | "properties" | "xml" | "sh" | "env"
    ) {
        return Err(format!("仅允许读写纯文本/配置文件，不支持的扩展名: .{ext}"));
    }
    Ok(pb)
}

#[tauri::command]
pub fn save_text_file(path: String, content: String) -> Result<(), String> {
    let safe_path = validate_text_file_path(&path)?;
    std::fs::write(&safe_path, content).map_err(|e| format!("写入文件失败: {e}"))
}

#[tauri::command]
pub fn read_text_file(path: String) -> Result<String, String> {
    const MAX_BYTES: u64 = 5 * 1024 * 1024;
    let safe_path = validate_text_file_path(&path)?;
    let meta = std::fs::metadata(&safe_path).map_err(|e| format!("读取文件信息失败: {e}"))?;
    if !meta.is_file() {
        return Err("所选路径不是有效文件".into());
    }
    if meta.len() > MAX_BYTES {
        return Err("配置文件体积超过 5 MB 上限，无法读取".into());
    }
    std::fs::read_to_string(&path).map_err(|e| format!("读取文件失败: {e}"))
}

#[tauri::command]
pub fn open_log_dir(state: State<AppState>) -> Result<(), String> {
    #[cfg(windows)]
    let program = "explorer.exe";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    std::process::Command::new(program)
        .arg(&state.log_dir)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 在系统文件管理器中打开或高亮定位指定文件/目录（供打包导出后快速获取成品包）
#[tauri::command]
pub fn reveal_path(path: String) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("路径不能为空".into());
    }
    let p = std::path::Path::new(trimmed);
    if !p.exists() {
        return Err(format!("路径不存在: {trimmed}"));
    }
    #[cfg(windows)]
    {
        if p.is_file() {
            std::process::Command::new("explorer.exe")
                .arg(format!("/select,{}", p.display()))
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            std::process::Command::new("explorer.exe")
                .arg(p)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        if p.is_file() {
            cmd.arg("-R");
        }
        cmd.arg(p).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let target = if p.is_file() {
            p.parent().unwrap_or(p)
        } else {
            p
        };
        std::process::Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn cleanup_old_logs(state: State<AppState>, days: u64) -> Result<u64, String> {
    let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86400);
    let mut removed = 0u64;
    let entries = std::fs::read_dir(&state.log_dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().map(|e| e == "log").unwrap_or(false) {
            if let Ok(meta) = entry.metadata() {
                if let Ok(modified) = meta.modified() {
                    if modified < cutoff && std::fs::remove_file(&path).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
    }
    Ok(removed)
}

#[tauri::command]
pub fn list_history(state: State<AppState>, project_id: Option<i64>) -> Result<Vec<HistoryRecord>, String> {
    let db = state.db.lock().unwrap();
    store::list_records(&db, project_id)
}

#[tauri::command]
pub fn list_history_page(
    state: State<AppState>,
    project_id: Option<i64>,
    page: u32,
    page_size: u32,
) -> Result<HistoryPage, String> {
    let db = state.db.lock().unwrap();
    store::list_records_page(&db, project_id, page, page_size)
}

#[tauri::command]
pub fn list_project_deploy_statuses(
    state: State<AppState>,
) -> Result<std::collections::HashMap<i64, String>, String> {
    let db = state.db.lock().unwrap();
    store::list_latest_deploy_statuses(&db)
}

#[tauri::command]
pub fn get_history_log(state: State<AppState>, id: i64) -> Result<String, String> {
    let record = {
        let db = state.db.lock().unwrap();
        store::get_record(&db, id)?
    };
    let file = record.log_file.ok_or("该记录没有日志文件")?;
    // NOTE: 校验日志文件名，禁止包含路径分隔符或穿越片段
    if file.is_empty()
        || file.contains('/')
        || file.contains('\\')
        || file.contains("..")
    {
        return Err("非法日志文件名".into());
    }
    std::fs::read_to_string(state.log_dir.join(file)).map_err(|e| format!("读取日志失败: {e}"))
}

/// 读取项目+服务器+凭据+部署配置（部署/回滚共用）
fn load_deploy_context(
    state: &State<AppState>,
    project_id: i64,
    server_id: i64,
    env_name: &str,
) -> Result<(Project, Server, Option<String>, DeployProfile), String> {
    let db = state.db.lock().unwrap();
    let project = store::get_project(&db, project_id)?;
    let server = store::get_server(&db, server_id)?;
    let secret = vault::get_secret(server_id)?;
    let profile = store::get_profile(&db, project_id, server_id, env_name)?
        .ok_or("请先在该环境下填写远程目录等部署配置")?;
    Ok((project, server, secret, profile))
}

fn acquire_control(state: &State<AppState>, project_id: i64) -> Result<DeployControl, String> {
    let mut active = state.deploy.lock().unwrap();
    if active.contains_key(&project_id) {
        return Err("该项目已有部署/回滚/打包任务进行中，请等待完成或先取消".into());
    }
    let c = DeployControl {
        cancel: Arc::new(AtomicBool::new(false)),
        cancel_locked: Arc::new(AtomicBool::new(false)),
        child_pid: Arc::new(Mutex::new(None)),
    };
    active.insert(project_id, c.clone());
    Ok(c)
}

#[tauri::command]
pub async fn start_deploy(
    state: State<'_, AppState>,
    app: AppHandle,
    project_id: i64,
    server_id: i64,
    env_name: String,
    remote_dir: String,
    options: Option<DeployOptions>,
) -> Result<(), String> {
    let remote_dir = remote_dir.trim().to_string();
    if !remote_dir.starts_with('/') || remote_dir.len() < 2 {
        return Err("远程目录必须是绝对路径（以 / 开头）".into());
    }
    let (project, server, secret, mut profile) = load_deploy_context(&state, project_id, server_id, &env_name)?;
    profile.remote_dir = remote_dir;
    {
        let db = state.db.lock().unwrap();
        store::save_profile(&db, &ProfileInput {
            project_id,
            server_id,
            env_name: profile.env_name.clone(),
            remote_dir: profile.remote_dir.clone(),
            site_dir: profile.site_dir.clone(),
            jar_name: profile.jar_name.clone(),
            restart_command: profile.restart_command.clone(),
            health_check_url: profile.health_check_url.clone(),
            backup_keep: profile.backup_keep,
            is_prod: profile.is_prod,
            strip_root: profile.strip_root,
            log_path: profile.log_path.clone(),
        })?;
    }
    let control = acquire_control(&state, project_id)?;
    let slot = state.deploy.clone();
    let db = state.db.clone();
    let log_dir = state.log_dir.clone();
    let deploy_options = options.unwrap_or_default();
    tokio::spawn(async move {
        crate::pipeline::run(
            app, db, log_dir, project, server, secret, profile, deploy_options,
            control.cancel, control.child_pid,
        ).await;
        slot.lock().unwrap().remove(&project_id);
    });
    Ok(())
}

#[tauri::command]
pub async fn start_package(
    state: State<'_, AppState>,
    app: AppHandle,
    project_id: i64,
    output_dir: String,
    options: Option<PackageOptions>,
) -> Result<(), String> {
    let output_dir = output_dir.trim().to_string();
    if output_dir.is_empty() {
        return Err("请选择打包输出目录".into());
    }
    let project = {
        let db = state.db.lock().unwrap();
        let proj = store::get_project(&db, project_id)?;
        if proj.is_package_source() {
            return Err("成品包项目本身已是成品包，无需再次打包".into());
        }
        // 记住上次使用的打包输出目录，减少重复选择
        let _ = store::set_setting(&db, "package_output_dir", &output_dir);
        proj
    };
    let control = acquire_control(&state, project_id)?;
    let slot = state.deploy.clone();
    let db = state.db.clone();
    let log_dir = state.log_dir.clone();
    let pkg_options = options.unwrap_or_default();
    tokio::spawn(async move {
        crate::pipeline::run_package(
            app,
            db,
            log_dir,
            project,
            PathBuf::from(output_dir),
            pkg_options,
            control.cancel,
            control.child_pid,
        )
        .await;
        slot.lock().unwrap().remove(&project_id);
    });
    Ok(())
}

#[tauri::command]
pub async fn rollback(
    state: State<'_, AppState>,
    app: AppHandle,
    project_id: i64,
    server_id: i64,
    env_name: String,
    backup_ts: Option<String>,
) -> Result<(), String> {
    let backup_ts = match backup_ts {
        Some(ts) if !ts.trim().is_empty() => Some(crate::scripts::validate_backup_ts(&ts)?),
        _ => None,
    };
    let (project, server, secret, profile) = load_deploy_context(&state, project_id, server_id, &env_name)?;
    let control = acquire_control(&state, project_id)?;
    let slot = state.deploy.clone();
    let db = state.db.clone();
    let log_dir = state.log_dir.clone();
    tokio::spawn(async move {
        crate::pipeline::run_rollback(
            app, db, log_dir, project, server, secret, profile,
            backup_ts, control.cancel, control.cancel_locked,
        ).await;
        slot.lock().unwrap().remove(&project_id);
    });
    Ok(())
}

#[tauri::command]
pub fn cancel_deploy(state: State<AppState>, project_id: Option<i64>) -> Result<(), String> {
    let active = state.deploy.lock().unwrap();
    if let Some(pid) = project_id {
        match active.get(&pid) {
            Some(c) => {
                if c.cancel_locked.load(Ordering::SeqCst) {
                    return Err("回滚正在远端恢复备份与重启服务，为防止线上状态损坏，当前阶段不可取消".into());
                }
                c.cancel.store(true, Ordering::SeqCst);
                if let Some(child_pid) = *c.child_pid.lock().unwrap() {
                    builder::kill_tree(child_pid);
                }
                Ok(())
            }
            None => Err("该项目当前没有进行中的部署任务".into()),
        }
    } else {
        if active.is_empty() {
            return Err("当前没有进行中的部署任务".into());
        }
        let mut locked_count = 0usize;
        let mut cancelled_count = 0usize;
        for c in active.values() {
            if c.cancel_locked.load(Ordering::SeqCst) {
                locked_count += 1;
                continue;
            }
            c.cancel.store(true, Ordering::SeqCst);
            if let Some(child_pid) = *c.child_pid.lock().unwrap() {
                builder::kill_tree(child_pid);
            }
            cancelled_count += 1;
        }
        if cancelled_count == 0 && locked_count > 0 {
            return Err("回滚正在远端恢复备份与重启服务，为防止线上状态损坏，当前阶段不可取消".into());
        }
        Ok(())
    }
}

/* ==================== 本地服务运行管理 ==================== */

#[tauri::command]
pub fn list_local_services(state: State<AppState>) -> Result<Vec<LocalService>, String> {
    let db = state.db.lock().unwrap();
    store::list_local_services(&db)
}

#[tauri::command]
pub fn save_local_service(
    state: State<AppState>,
    input: LocalServiceInput,
) -> Result<LocalService, String> {
    let db = state.db.lock().unwrap();
    store::save_local_service(&db, &input)
}

#[tauri::command]
pub fn batch_save_local_services(
    state: State<AppState>,
    inputs: Vec<LocalServiceInput>,
) -> Result<Vec<LocalService>, String> {
    let db = state.db.lock().unwrap();
    let mut saved = Vec::with_capacity(inputs.len());
    for input in &inputs {
        saved.push(store::save_local_service(&db, input)?);
    }
    Ok(saved)
}

#[tauri::command]
pub fn delete_local_service(
    state: State<AppState>,
    app: AppHandle,
    id: i64,
) -> Result<(), String> {
    state.runner.stop_service(&app, id);
    let db = state.db.lock().unwrap();
    store::delete_local_service(&db, id)
}

#[tauri::command]
pub fn toggle_local_service_pin(
    state: State<AppState>,
    id: i64,
    pinned: bool,
) -> Result<LocalService, String> {
    let db = state.db.lock().unwrap();
    store::toggle_local_service_pin(&db, id, pinned)
}

#[tauri::command]
pub fn reorder_local_services(
    state: State<AppState>,
    ordered_ids: Vec<i64>,
) -> Result<(), String> {
    let db = state.db.lock().unwrap();
    store::reorder_local_services(&db, &ordered_ids)
}

#[tauri::command]
pub fn scan_maven_modules(root_dir: String) -> Result<Vec<ScannedMavenModule>, String> {
    runner::scan_maven_modules(&root_dir)
}

#[tauri::command]
pub fn list_local_states(state: State<AppState>) -> Vec<LocalServiceState> {
    state.runner.list_states()
}

#[tauri::command]
pub async fn get_local_memory_usage(
    state: State<'_, AppState>,
) -> Result<std::collections::HashMap<i64, u64>, String> {
    let runner = state.runner.clone();
    tokio::task::spawn_blocking(move || runner.sample_memory_mb())
        .await
        .map_err(|e| format!("内存采样失败: {e}"))
}

#[tauri::command]
pub fn get_local_logs(state: State<AppState>, service_id: i64) -> Vec<LocalLogLine> {
    state.runner.get_logs(service_id)
}

#[tauri::command]
pub fn clear_local_logs(state: State<AppState>, app: AppHandle, service_id: i64) {
    state.runner.clear_logs(&app, service_id);
}

#[tauri::command]
pub async fn start_local_service(
    state: State<'_, AppState>,
    app: AppHandle,
    id: i64,
    with_build: bool,
    clean_target: Option<bool>,
) -> Result<(), String> {
    let (service, maven_setting) = {
        let db = state.db.lock().unwrap();
        let s = store::get_local_service(&db, id)?;
        let mvn = store::get_setting(&db, "maven_path", "");
        (s, mvn)
    };
    state.runner.start_service(
        app,
        service,
        with_build,
        clean_target.unwrap_or(false),
        maven_setting,
    )
}

#[tauri::command]
pub fn stop_local_service(state: State<AppState>, app: AppHandle, id: i64) {
    state.runner.stop_service(&app, id);
}

#[tauri::command]
pub fn stop_all_local_services(state: State<AppState>, app: AppHandle) {
    state.runner.stop_all(Some(&app));
}

#[tauri::command]
pub fn kill_local_port(
    state: State<AppState>,
    app: AppHandle,
    port: u16,
    service_id: Option<i64>,
) -> Result<usize, String> {
    let n = runner::kill_port(port)?;
    if let Some(id) = service_id {
        state.runner.clear_port_conflict(&app, id);
    }
    Ok(n)
}

#[tauri::command]
pub fn open_local_url(url: String) -> Result<(), String> {
    let url = url.trim();
    let parsed = reqwest::Url::parse(url).map_err(|_| "链接格式无效".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("仅支持打开 http/https 链接".into());
    }
    // 禁止控制字符及可能被 shell 解释的危险字符
    let safe_url = parsed.as_str();
    if safe_url
        .chars()
        .any(|c| c.is_control() || matches!(c, '"' | '\'' | '`' | '|' | '>' | '<' | '^'))
    {
        return Err("链接包含非法字符".into());
    }
    #[cfg(windows)]
    {
        // NOTE: 直接使用 Win32 ShellExecuteW 打开浏览器，彻底绕过 cmd.exe，消除命令注入风险
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = safe_url.encode_utf16().chain(std::iter::once(0)).collect();
        // SW_SHOWNORMAL = 1
        let ret = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
            )
        };
        if (ret.0 as isize) <= 32 {
            return Err(format!("打开浏览器失败 (code={})", ret.0 as isize));
        }
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg(safe_url)
        .spawn()
        .map_err(|e| e.to_string())?;
    #[cfg(all(not(windows), not(target_os = "macos")))]
    std::process::Command::new("xdg-open")
        .arg(safe_url)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/* ==================== 服务器运行监控与固定常用服务 ==================== */

#[tauri::command]
pub fn list_remote_services(
    state: State<AppState>,
    server_id: i64,
) -> Result<Vec<RemoteService>, String> {
    let db = state.db.lock().unwrap();
    store::list_remote_services(&db, server_id)
}

#[tauri::command]
pub fn save_remote_service(
    state: State<AppState>,
    mut input: RemoteServiceInput,
) -> Result<RemoteService, String> {
    input.name = input.name.trim().to_string();
    input.match_value = input.match_value.trim().to_string();
    if input.name.is_empty() {
        return Err("请填写服务名称".into());
    }
    if input.match_value.is_empty() {
        return Err("请填写状态匹配值（systemd 服务名、进程关键字或监听端口）".into());
    }
    if input.match_type == "port" {
        match input.match_value.parse::<u16>() {
            Ok(p) if p > 0 => {}
            _ => return Err("监听端口必须是 1~65535 之间的整数".into()),
        }
    }
    let db = state.db.lock().unwrap();
    store::save_remote_service(&db, &input)
}

#[tauri::command]
pub fn delete_remote_service(state: State<AppState>, id: i64) -> Result<(), String> {
    let db = state.db.lock().unwrap();
    store::delete_remote_service(&db, id)
}

#[tauri::command]
pub async fn probe_server_node(
    state: State<'_, AppState>,
    server_id: i64,
) -> Result<ServerNodeMetrics, String> {
    let (server, secret) = {
        let db = state.db.lock().unwrap();
        let server = store::get_server(&db, server_id)?;
        let secret = vault::get_secret(server_id)?;
        (server, secret)
    };

    if server.server_type == "bt" {
        let sampled_at = chrono::Local::now().format("%H:%M:%S").to_string();
        let url = match server.panel_url.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(u) => u,
            None => {
                return Ok(ServerNodeMetrics {
                    server_id,
                    online: false,
                    latency_ms: 0,
                    sampled_at,
                    hostname: String::new(),
                    os_name: String::new(),
                    cpu_cores: None,
                    cpu_percent: None,
                    mem_total_mb: None,
                    mem_used_mb: None,
                    mem_percent: None,
                    disk_percent: None,
                    disk_avail_gb: None,
                    load_1m: None,
                    uptime_secs: None,
                    error: Some("未配置宝塔面板地址".into()),
                });
            }
        };
        let sk = match secret.as_deref().filter(|s| !s.is_empty()) {
            Some(k) => k,
            None => {
                return Ok(ServerNodeMetrics {
                    server_id,
                    online: false,
                    latency_ms: 0,
                    sampled_at,
                    hostname: String::new(),
                    os_name: String::new(),
                    cpu_cores: None,
                    cpu_percent: None,
                    mem_total_mb: None,
                    mem_used_mb: None,
                    mem_percent: None,
                    disk_percent: None,
                    disk_avail_gb: None,
                    load_1m: None,
                    uptime_secs: None,
                    error: Some("未保存宝塔 API 密钥".into()),
                });
            }
        };
        let client = match bt::BtClient::new(url, sk, server.tls_insecure) {
            Ok(c) => c,
            Err(e) => {
                return Ok(ServerNodeMetrics {
                    server_id,
                    online: false,
                    latency_ms: 0,
                    sampled_at,
                    hostname: String::new(),
                    os_name: String::new(),
                    cpu_cores: None,
                    cpu_percent: None,
                    mem_total_mb: None,
                    mem_used_mb: None,
                    mem_percent: None,
                    disk_percent: None,
                    disk_avail_gb: None,
                    load_1m: None,
                    uptime_secs: None,
                    error: Some(e),
                });
            }
        };
        return Ok(client.probe_node_metrics(server_id).await);
    }

    let start = Instant::now();
    let script = monitor::build_node_probe_script();
    let exec_res = state
        .ssh_pool
        .exec(&server, secret.as_deref(), &script, 12, true)
        .await;
    let latency_ms = start.elapsed().as_millis() as u64;
    let sampled_at = chrono::Local::now().format("%H:%M:%S").to_string();

    match exec_res {
        Ok((code, output)) => {
            if !output.contains("===YS_SYS===") {
                let snippet: String = output.trim().chars().take(160).collect();
                let msg = if snippet.is_empty() {
                    format!("节点探测失败（退出码 {code}）")
                } else {
                    format!("节点探测失败（退出码 {code}）: {snippet}")
                };
                return Ok(ServerNodeMetrics {
                    server_id,
                    online: false,
                    latency_ms,
                    sampled_at,
                    hostname: String::new(),
                    os_name: String::new(),
                    cpu_cores: None,
                    cpu_percent: None,
                    mem_total_mb: None,
                    mem_used_mb: None,
                    mem_percent: None,
                    disk_percent: None,
                    disk_avail_gb: None,
                    load_1m: None,
                    uptime_secs: None,
                    error: Some(msg),
                });
            }
            match monitor::parse_node_probe(server_id, &output, sampled_at.clone(), latency_ms) {
                Ok(metrics) => Ok(metrics),
                Err(e) => Ok(ServerNodeMetrics {
                    server_id,
                    online: false,
                    latency_ms,
                    sampled_at,
                    hostname: String::new(),
                    os_name: String::new(),
                    cpu_cores: None,
                    cpu_percent: None,
                    mem_total_mb: None,
                    mem_used_mb: None,
                    mem_percent: None,
                    disk_percent: None,
                    disk_avail_gb: None,
                    load_1m: None,
                    uptime_secs: None,
                    error: Some(e),
                }),
            }
        }
        Err(e) => Ok(ServerNodeMetrics {
            server_id,
            online: false,
            latency_ms,
            sampled_at,
            hostname: String::new(),
            os_name: String::new(),
            cpu_cores: None,
            cpu_percent: None,
            mem_total_mb: None,
            mem_used_mb: None,
            mem_percent: None,
            disk_percent: None,
            disk_avail_gb: None,
            load_1m: None,
            uptime_secs: None,
            error: Some(e),
        }),
    }
}

#[tauri::command]
pub async fn get_server_snapshot(
    state: State<'_, AppState>,
    server_id: i64,
) -> Result<ServerSnapshot, String> {
    let (server, secret, remote_services, linked_profiles) = {
        let db = state.db.lock().unwrap();
        let server = store::get_server(&db, server_id)?;
        let secret = vault::get_secret(server_id)?;
        let remote_services = store::list_remote_services(&db, server_id)?;
        let profiles = store::list_profiles_by_server(&db, server_id)?;
        let mut linked = Vec::with_capacity(profiles.len());
        for prof in profiles {
            if let Ok(proj) = store::get_project(&db, prof.project_id) {
                linked.push((prof, proj));
            }
        }
        (server, secret, remote_services, linked)
    };

    let start = Instant::now();
    let script = monitor::build_probe_script();
    let (code, output) = monitor::exec_on_server(
        &state.ssh_pool,
        &server,
        secret.as_deref(),
        &script,
        25,
        true,
    )
    .await?;
    let latency_ms = start.elapsed().as_millis() as u64;
    if !output.contains("===YS_SYS===") {
        let snippet: String = output.trim().chars().take(240).collect();
        return Err(format!("服务器采集失败（退出码 {code}）: {snippet}"));
    }

    let probe = monitor::parse_probe(&output);
    let sampled_at = chrono::Local::now().format("%H:%M:%S").to_string();
    Ok(monitor::assemble_snapshot(
        &server,
        sampled_at,
        latency_ms,
        probe,
        remote_services,
        linked_profiles,
    ))
}

#[tauri::command]
pub async fn execute_server_action(
    state: State<'_, AppState>,
    server_id: i64,
    action: ServerActionRequest,
) -> Result<ServerActionResult, String> {
    let (server, secret, remote_service, linked_profile, mask_secret) = {
        let db = state.db.lock().unwrap();
        let server = store::get_server(&db, server_id)?;
        let secret = vault::get_secret(server_id)?;
        let mask_secret = store::get_setting(&db, "log_masking", "1") == "1";
        let remote_service = match &action {
            ServerActionRequest::RemoteServiceOp { service_id, .. } => {
                let svc = store::get_remote_service(&db, *service_id)?;
                if svc.server_id != server_id {
                    return Err("目标固定服务不属于当前服务器".into());
                }
                Some(svc)
            }
            _ => None,
        };
        let linked_profile = match &action {
            ServerActionRequest::ProjectRestart {
                project_id,
                env_name,
            } => store::get_profile(&db, *project_id, server_id, env_name)?,
            _ => None,
        };
        (server, secret, remote_service, linked_profile, mask_secret)
    };

    let (summary, script) =
        monitor::build_action_script(&action, remote_service.as_ref(), linked_profile.as_ref())?;
    let start = Instant::now();
    let (code, mut output) = monitor::exec_on_server(
        &state.ssh_pool,
        &server,
        secret.as_deref(),
        &script,
        30,
        false,
    )
    .await?;
    let duration_ms = start.elapsed().as_millis() as u64;

    if mask_secret {
        if let Some(sec) = secret.as_deref().filter(|s| !s.is_empty()) {
            output = output.replace(sec, "***");
        }
    }

    if output.contains("PROTECTED_PROCESS") {
        return Ok(ServerActionResult {
            ok: false,
            exit_code: if code == 0 { 1 } else { code },
            output: output.trim().to_string(),
            duration_ms,
            summary: format!("{summary} 被安全拦截：禁止终止系统或面板关键进程"),
        });
    }

    Ok(ServerActionResult {
        ok: code == 0,
        exit_code: code,
        output: output.trim().to_string(),
        duration_ms,
        summary: if code == 0 {
            format!("{summary} 成功")
        } else {
            format!("{summary} 失败（退出码 {code}）")
        },
    })
}

/* ==================== 远程项目与服务日志查看 ==================== */

#[tauri::command]
pub async fn discover_remote_logs(
    state: State<'_, AppState>,
    server_id: i64,
    req: LogDiscoverRequest,
) -> Result<Vec<DiscoveredLogSource>, String> {
    let script = remote_log::build_discover_script(&req);
    // 既无进程 PID 又无有效业务目录（如纯 Systemd/Docker 入口）时跳过无意义的远端执行
    if script.trim().is_empty() {
        return Ok(remote_log::parse_discover_output("", &req));
    }
    let (server, secret) = {
        let db = state.db.lock().unwrap();
        (store::get_server(&db, server_id)?, vault::get_secret(server_id)?)
    };
    let (_code, output) = monitor::exec_on_server(
        &state.ssh_pool,
        &server,
        secret.as_deref(),
        &script,
        20,
        true,
    )
    .await?;
    Ok(remote_log::parse_discover_output(&output, &req))
}

#[tauri::command]
pub async fn fetch_remote_log(
    state: State<'_, AppState>,
    server_id: i64,
    source: LogSource,
    tail_lines: u32,
    grep: Option<String>,
) -> Result<RemoteLogSnapshot, String> {
    let (server, secret, mask_on) = {
        let db = state.db.lock().unwrap();
        (
            store::get_server(&db, server_id)?,
            vault::get_secret(server_id)?,
            store::get_setting(&db, "log_masking", "1") == "1",
        )
    };
    let script = remote_log::build_fetch_script(&source, tail_lines, grep.as_deref())?;
    let (code, output) = monitor::exec_on_server(
        &state.ssh_pool,
        &server,
        secret.as_deref(),
        &script,
        25,
        true,
    )
    .await?;
    let mask = if mask_on { secret.as_deref() } else { None };
    remote_log::parse_fetch_output(&source, &output, code, mask)
}

#[tauri::command]
pub async fn start_remote_log_stream(
    state: State<'_, AppState>,
    app: AppHandle,
    server_id: i64,
    source: LogSource,
    tail_lines: u32,
) -> Result<String, String> {
    let (server, secret, mask_on) = {
        let db = state.db.lock().unwrap();
        (
            store::get_server(&db, server_id)?,
            vault::get_secret(server_id)?,
            store::get_setting(&db, "log_masking", "1") == "1",
        )
    };
    let mask_secret = if mask_on { secret.clone() } else { None };
    state
        .remote_logs
        .start_stream(app, server, secret, source, tail_lines, mask_secret)
        .await
}

#[tauri::command]
pub fn stop_remote_log_stream(state: State<AppState>, stream_id: String) {
    state.remote_logs.stop_stream(&stream_id);
}

/* ==================== 内置交互式 SSH 终端与宝塔控制台 ==================== */

#[tauri::command]
pub async fn start_remote_term(
    state: State<'_, AppState>,
    app: AppHandle,
    server_id: i64,
    cols: u32,
    rows: u32,
    initial_dir: Option<String>,
) -> Result<String, String> {
    let (server, secret) = {
        let db = state.db.lock().unwrap();
        (
            store::get_server(&db, server_id)?,
            vault::get_secret(server_id)?,
        )
    };
    state
        .remote_terms
        .start_session(app, server, secret, cols, rows, initial_dir)
        .await
}

#[tauri::command]
pub fn write_remote_term(
    state: State<AppState>,
    session_id: String,
    data: String,
) -> Result<(), String> {
    state.remote_terms.write_input(&session_id, &data)
}

#[tauri::command]
pub fn resize_remote_term(
    state: State<AppState>,
    session_id: String,
    cols: u32,
    rows: u32,
) -> Result<(), String> {
    state.remote_terms.resize(&session_id, cols, rows)
}

#[tauri::command]
pub fn stop_remote_term(state: State<AppState>, session_id: String) {
    state.remote_terms.stop_session(&session_id);
}

#[tauri::command]
pub async fn exec_bt_term_command(
    state: State<'_, AppState>,
    server_id: i64,
    cwd: String,
    command: String,
) -> Result<remote_term::BtTermExecResult, String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Ok(remote_term::BtTermExecResult {
            exit_code: 0,
            output: String::new(),
            cwd,
        });
    }
    let (server, secret) = {
        let db = state.db.lock().unwrap();
        (
            store::get_server(&db, server_id)?,
            vault::get_secret(server_id)?,
        )
    };
    let script = remote_term::build_bt_term_script(&cwd, trimmed);
    let (code, output) = monitor::exec_on_server(
        &state.ssh_pool,
        &server,
        secret.as_deref(),
        &script,
        30,
        false,
    )
    .await?;
    Ok(remote_term::parse_bt_term_output(code, &output, &cwd))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_input(site_dir: &str, jar_name: &str) -> ProfileInput {
        ProfileInput {
            project_id: 1,
            server_id: 1,
            env_name: "default".into(),
            remote_dir: "/opt/app".into(),
            site_dir: site_dir.into(),
            jar_name: jar_name.into(),
            restart_command: "".into(),
            health_check_url: "".into(),
            backup_keep: 3,
            is_prod: false,
            strip_root: true,
            log_path: "".into(),
        }
    }

    #[test]
    fn validate_profile_allows_empty_or_generic_target_name() {
        let empty = validate_profile_input(mk_input("current", "")).unwrap();
        assert_eq!(empty.jar_name, "");

        let war = validate_profile_input(mk_input("current", "demo-1.0.war")).unwrap();
        assert_eq!(war.jar_name, "demo-1.0.war");

        let bin = validate_profile_input(mk_input("current", "my-server")).unwrap();
        assert_eq!(bin.jar_name, "my-server");

        assert!(validate_profile_input(mk_input("current", "../evil.jar")).is_err());
        assert!(validate_profile_input(mk_input("current", "含空格 app.jar")).is_err());
        assert!(validate_profile_input(mk_input("../bad", "app.jar")).is_err());
    }
}