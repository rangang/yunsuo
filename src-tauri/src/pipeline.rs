//! 部署流水线引擎（M3：prepare → build → package → connect → upload → deploy → verify）。
//! 每步状态 / 日志 / 进度通过 Tauri event 推给前端；日志落盘 + 历史入库；支持取消与回滚。
use crate::model::{DeployOptions, DeployProfile, PackageOptions, Project, Server};
use crate::{bt, builder, notify, package, scripts, ssh, store};
use rusqlite::Connection;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Clone)]
pub struct DeployControl {
    pub cancel: Arc<AtomicBool>,
    /// 标记任务已进入不可中断阶段（如远端回滚恢复备份与重启），防止中断导致线上半覆盖
    pub cancel_locked: Arc<AtomicBool>,
    pub child_pid: Arc<Mutex<Option<u32>>>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DeployEvent {
    Step { project_id: i64, step: String, status: String, detail: Option<String> },
    Log { project_id: i64, line: String, level: String },
    Progress { project_id: i64, uploaded: u64, total: u64, speed_bps: u64 },
    Finished {
        project_id: i64,
        kind: String,
        env_name: String,
        ok: bool,
        cancelled: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        failed_step: Option<String>,
        message: String,
        duration_ms: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        output_path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        backup_ref: Option<String>,
    },
}

const EVENT: &str = "deploy-event";

/// 从设置表读取的流水线行为参数
pub struct RunSettings {
    pub ssh_timeout: u64,
    pub upload_retry: u64,
    pub auto_health_check: bool,
    pub log_masking: bool,
    pub quiet_start: u32,
    pub quiet_end: u32,
    pub notify_desktop_mode: String,
    pub notify_sound_mode: String,
    pub notify_flash_taskbar: bool,
    pub maven_path: String,
}

impl RunSettings {
    pub fn load(conn: &Connection) -> Self {
        Self {
            ssh_timeout: store::get_setting(conn, "ssh_timeout", "10").parse().unwrap_or(10),
            upload_retry: store::get_setting(conn, "upload_retry", "2").parse().unwrap_or(2),
            auto_health_check: store::get_setting(conn, "auto_health_check", "1") == "1",
            log_masking: store::get_setting(conn, "log_masking", "1") == "1",
            quiet_start: store::get_setting(conn, "quiet_start", "0").parse().unwrap_or(0),
            quiet_end: store::get_setting(conn, "quiet_end", "0").parse().unwrap_or(0),
            notify_desktop_mode: store::get_setting(conn, "notify_desktop_mode", "always"),
            notify_sound_mode: store::get_setting(conn, "notify_sound_mode", "default"),
            notify_flash_taskbar: store::get_setting(conn, "notify_flash_taskbar", "1") == "1",
            maven_path: store::get_setting(conn, "maven_path", ""),
        }
    }
    fn in_quiet_hours(&self) -> bool {
        if self.quiet_start == self.quiet_end {
            return false;
        }
        let h = chrono::Local::now().format("%H").to_string().parse::<u32>().unwrap_or(0);
        if self.quiet_start < self.quiet_end {
            h >= self.quiet_start && h < self.quiet_end
        } else {
            h >= self.quiet_start || h < self.quiet_end
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DeployRunOutcome {
    pub ok: bool,
    pub cancelled: bool,
    pub status: String,
    pub failed_step: Option<String>,
    pub message: String,
    pub duration_ms: u64,
    pub backup_ref: Option<String>,
    pub output_path: Option<String>,
    pub log_file: String,
    pub logs: Vec<String>,
}

/// 事件广播 + 日志收集（落盘用，敏感信息脱敏；app 为 None 时以 CLI/MCP 无头模式运行）
struct Ctx {
    app: Option<AppHandle>,
    pid: i64,
    lines: Mutex<Vec<String>>,
    mask: Option<String>,
}

impl Ctx {
    fn new(app: Option<AppHandle>, pid: i64, mask: Option<String>) -> Self {
        Self { app, pid, lines: Mutex::new(Vec::new()), mask }
    }
    fn step(&self, name: &str, status: &str, detail: Option<String>) {
        if let Some(app) = &self.app {
            let _ = app.emit(EVENT, DeployEvent::Step {
                project_id: self.pid, step: name.into(), status: status.into(), detail,
            });
        }
    }
    fn log(&self, line: impl Into<String>, level: &str) {
        let mut line = line.into();
        if let Some(secret) = &self.mask {
            if !secret.is_empty() && line.contains(secret.as_str()) {
                line = line.replace(secret.as_str(), "***");
            }
        }
        // NOTE: 日志统一携带完整年月日时分秒，确保实时展示与历史落盘格式一致
        let ts = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let formatted = format!("[{ts}] {line}");
        {
            const MAX_IN_MEMORY_LINES: usize = 20_000;
            let mut guard = self.lines.lock().unwrap();
            if guard.len() >= MAX_IN_MEMORY_LINES {
                let drop_count = guard.len() - MAX_IN_MEMORY_LINES + 1000;
                guard.drain(0..drop_count);
            }
            guard.push(formatted.clone());
        }
        if let Some(app) = &self.app {
            let _ = app.emit(EVENT, DeployEvent::Log { project_id: self.pid, line: formatted, level: level.into() });
        }
    }
    fn progress(&self, uploaded: u64, total: u64, speed_bps: u64) {
        if let Some(app) = &self.app {
            let _ = app.emit(EVENT, DeployEvent::Progress { project_id: self.pid, uploaded, total, speed_bps });
        }
    }
}

#[async_trait::async_trait]
trait Transport: Send + Sync {
    async fn exec(&self, ctx: &Ctx, script: &str, timeout_secs: u64, cancel: &AtomicBool) -> Result<(i32, String), String>;
    async fn upload(&self, ctx: &Ctx, local_file: &Path, upload_name: &str, remote_dir: &str, ts: &str, total: u64, cancel: &Arc<AtomicBool>) -> Result<String, String>;
    async fn close(&self);
}

struct SshTransport {
    session: russh::client::Handle<ssh::TestHandler>,
}

#[async_trait::async_trait]
impl Transport for SshTransport {
    async fn exec(&self, _ctx: &Ctx, script: &str, timeout_secs: u64, _cancel: &AtomicBool) -> Result<(i32, String), String> {
        ssh::exec_script(&self.session, script, timeout_secs).await.map_err(|e| e.to_string())
    }
    async fn upload(&self, ctx: &Ctx, local_file: &Path, upload_name: &str, remote_dir: &str, ts: &str, total: u64, cancel: &Arc<AtomicBool>) -> Result<String, String> {
        // NOTE: 优先使用 SSH 通道流式直写（绕过 SFTP 协议分帧与逐包 ACK 往返），仅在远端不支持 exec 时降级 SFTP
        match upload_ssh_stream(ctx, &self.session, local_file, upload_name, remote_dir, ts, total, cancel).await {
            Ok(path) => Ok(path),
            Err(StreamUploadErr::FallbackToSftp(reason)) => {
                ctx.log(format!("SSH 流式直写不可用（{reason}），自动降级为 SFTP 上传…"), "info");
                upload_sftp(ctx, &self.session, local_file, upload_name, remote_dir, ts, total, cancel).await
            }
            Err(StreamUploadErr::Fatal(e)) => Err(e),
        }
    }
    async fn close(&self) {
        let _ = self.session.disconnect(russh::Disconnect::ByApplication, "finished", "").await;
    }
}

struct BtTransport {
    client: bt::BtClient,
    retry: u64,
}

#[async_trait::async_trait]
impl Transport for BtTransport {
    async fn exec(&self, ctx: &Ctx, script: &str, timeout_secs: u64, cancel: &AtomicBool) -> Result<(i32, String), String> {
        let o = self.client.exec_script(script, timeout_secs, cancel).await?;
        if let Some(w) = o.cleanup_warning {
            ctx.log(w, "stderr");
        }
        Ok((o.code, o.output))
    }

    async fn upload(&self, ctx: &Ctx, local_file: &Path, upload_name: &str, remote_dir: &str, ts: &str, total: u64, cancel: &Arc<AtomicBool>) -> Result<String, String> {
        const CHUNK: u64 = 8 * 1024 * 1024;
        let base = format!("{}/.deploy_tmp/{}", remote_dir.trim_end_matches('/'), ts);
        let mkdir = self.client.exec_script(&format!("mkdir -p {}", bt::sh_quote(&base)), 30, cancel).await?;
        if mkdir.code != 0 {
            return Err(format!("创建远程临时目录失败: {}", mkdir.output));
        }
        let remote_path = format!("{base}/{upload_name}");
        ctx.log(format!("宝塔 API → {remote_path}"), "info");

        let parts = (total + CHUNK - 1) / CHUNK;
        let mut file = tokio::fs::File::open(local_file).await.map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; CHUNK as usize];
        let mut names: Vec<String> = Vec::new();
        let mut uploaded: u64 = 0;
        let mut last_emit = Instant::now();
        let mut last_bytes: u64 = 0;
        for i in 0..parts {
            check_cancel(cancel)?;
            let want = CHUNK.min(total - uploaded) as usize;
            tokio::io::AsyncReadExt::read_exact(&mut file, &mut buf[..want]).await.map_err(|e| e.to_string())?;
            let name = if parts == 1 { upload_name.to_string() } else { bt::part_name(upload_name, i) };
            let mut attempt = 0u64;
            loop {
                match self.client.upload_file(&buf[..want], &base, &name).await {
                    Ok(()) => break,
                    Err(e) => {
                        if attempt >= self.retry {
                            return Err(format!("上传失败（分块 {}/{parts}，已重试 {attempt} 次）: {e}", i + 1));
                        }
                        attempt += 1;
                        ctx.log(format!("分块上传中断: {e} — 第 {attempt}/{} 次重试…", self.retry), "stderr");
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        check_cancel(cancel)?;
                    }
                }
            }
            names.push(name);
            uploaded += want as u64;
            let speed = ((uploaded - last_bytes) as f64 / last_emit.elapsed().as_secs_f64().max(0.001)) as u64;
            ctx.progress(uploaded, total, speed);
            last_emit = Instant::now();
            last_bytes = uploaded;
        }

        let verify_script = if parts == 1 {
            format!("wc -c < {}", bt::sh_quote(&remote_path))
        } else {
            bt::merge_script(&base, upload_name, &names)
        };
        let v = self.client.exec_script(&verify_script, 120, cancel).await?;
        let size: u64 = v.output.trim().parse().unwrap_or(0);
        if v.code != 0 || size != total {
            return Err(format!("上传校验失败：本地 {total} 字节，远程 {size} 字节"));
        }
        Ok(remote_path)
    }

    async fn close(&self) {}
}

async fn connect_transport(
    ctx: &Ctx,
    server: &Server,
    secret: Option<&str>,
    settings: &RunSettings,
    cancel: &AtomicBool,
) -> Result<Box<dyn Transport>, String> {
    check_cancel(cancel)?;
    if server.server_type == "bt" {
        let url = server.panel_url.as_deref().filter(|s| !s.trim().is_empty())
            .ok_or("宝塔服务器未配置面板地址")?;
        let sk = secret.filter(|s| !s.is_empty())
            .ok_or("未保存宝塔 API 密钥，请编辑服务器填写")?;
        ctx.log(format!("▶ 连接宝塔面板 {url}"), "info");
        let client = bt::BtClient::new(url, sk, server.tls_insecure)?;
        let t = tokio::select! {
            _ = wait_cancel(cancel) => return Err("已取消".into()),
            res = client.test_connection() => res,
        };
        if !t.ok {
            return Err(format!("宝塔面板连接失败: {}", t.message));
        }
        ctx.log(format!("面板连接成功 · {}ms · {}", t.latency_ms, t.os_info.unwrap_or_default()), "info");
        Ok(Box::new(BtTransport { client, retry: settings.upload_retry }))
    } else {
        ctx.log(format!("▶ 连接服务器 {}@{}:{}", server.username, server.host, server.port), "info");
        let auth = ssh::build_auth(&server.auth_type, server.key_path.as_deref(), secret)?;
        let connect_fut = tokio::time::timeout(
            std::time::Duration::from_secs(settings.ssh_timeout),
            ssh::connect_and_auth(&server.host, server.port, &server.username, auth),
        );
        let session = tokio::select! {
            _ = wait_cancel(cancel) => return Err("已取消".into()),
            res = connect_fut => res
                .map_err(|_| format!("SSH 连接超时（{} 秒）", settings.ssh_timeout))
                .and_then(|r| r.map_err(|e| format!("SSH 连接失败: {e}")))?,
        };
        Ok(Box::new(SshTransport { session }))
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { Err("已取消".into()) } else { Ok(()) }
}

/// 异步等待取消标记置位，供连接等阻塞式异步操作在 tokio::select! 中立即响应取消
async fn wait_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Acquire) {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

fn mb(bytes: u64) -> String { format!("{:.1} MB", bytes as f64 / 1048576.0) }

/// 收尾：写日志文件 + 历史记录 + 系统桌面通知 + 任务栏提醒 + Finished 事件
#[allow(clippy::too_many_arguments)]
fn finish(
    ctx: &Ctx,
    db: &Arc<Mutex<Connection>>,
    log_dir: &Path,
    project_id: i64,
    project_name: &str,
    server_id: i64,
    env_name: &str,
    kind: &str,
    started_at: &str,
    start: Instant,
    result: Result<String, String>,
    current_step: &str,
    log_name: &str,
    backup_ref: Option<&str>,
    remote_dir: &str,
    output_path: Option<String>,
) -> DeployRunOutcome {
    let duration_ms = start.elapsed().as_millis() as u64;
    let (ok, cancelled, message) = match result {
        Ok(msg) => (true, false, msg),
        Err(e) if e == "已取消" => (false, true, "任务已取消".to_string()),
        Err(e) => (false, false, e),
    };
    let log_file = format!("{log_name}.log");
    let _ = std::fs::write(log_dir.join(&log_file), ctx.lines.lock().unwrap().join("\n"));
    let status = if ok { "success" } else if cancelled { "cancelled" } else { "failed" };
    let failed_step = if ok || cancelled { None } else { Some(current_step) };
    let (notify_on, desktop_mode, sound_mode, flash_taskbar) = {
        let conn = db.lock().unwrap();
        store::insert_record(
            &conn, project_id, server_id, env_name, kind, status, started_at,
            duration_ms as i64, failed_step, &message, &log_file, backup_ref, remote_dir,
        ).ok();
        let key = if ok { "notify_success" } else { "notify_failure" };
        let settings = RunSettings::load(&conn);
        let enabled = !cancelled && !settings.in_quiet_hours() && store::get_setting(&conn, key, "1") == "1";
        (
            enabled,
            settings.notify_desktop_mode,
            settings.notify_sound_mode,
            settings.notify_flash_taskbar,
        )
    };
    if notify_on {
        if let Some(app) = &ctx.app {
            let focused = notify::is_main_window_focused(app);
            let should_send_desktop = match desktop_mode.as_str() {
                "background" => !focused,
                "off" => false,
                _ => true,
            };
            if should_send_desktop {
                let _ = notify::send_desktop_notification(
                    app,
                    notify::DesktopNotifyPayload {
                        project_id: Some(project_id),
                        project_name: project_name.to_string(),
                        kind: kind.to_string(),
                        env_name: env_name.to_string(),
                        ok,
                        failed_step: failed_step.map(str::to_string),
                        message: message.clone(),
                        duration_ms,
                        output_path: output_path.clone(),
                        sound_mode,
                        is_test: false,
                    },
                );
            }
            if flash_taskbar && !focused {
                notify::flash_taskbar_if_needed(app, !ok);
            }
        }
    }
    ctx.log(message.clone(), if ok { "ok" } else if cancelled { "stderr" } else { "error" });
    if let Some(app) = &ctx.app {
        let _ = app.emit(EVENT, DeployEvent::Finished {
            project_id,
            kind: kind.to_string(),
            env_name: env_name.to_string(),
            ok,
            cancelled,
            failed_step: failed_step.map(str::to_string),
            message: message.clone(),
            duration_ms,
            output_path: output_path.clone(),
            backup_ref: backup_ref.map(str::to_string),
        });
    }
    DeployRunOutcome {
        ok,
        cancelled,
        status: status.to_string(),
        failed_step: failed_step.map(str::to_string),
        message,
        duration_ms,
        backup_ref: backup_ref.map(str::to_string),
        output_path,
        log_file,
        logs: ctx.lines.lock().unwrap().clone(),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn run(
    app: AppHandle,
    db: Arc<Mutex<Connection>>,
    log_dir: PathBuf,
    project: Project,
    server: Server,
    secret: Option<String>,
    profile: DeployProfile,
    options: DeployOptions,
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
) {
    let _ = run_with_app(
        Some(app), db, log_dir, project, server, secret, profile, options, cancel, child_pid,
    ).await;
}

/// 无头部署入口：供 CLI 与 MCP Server 复用同一套流水线逻辑并返回结构化结果
#[allow(clippy::too_many_arguments)]
pub async fn run_headless(
    db: Arc<Mutex<Connection>>,
    log_dir: PathBuf,
    project: Project,
    server: Server,
    secret: Option<String>,
    profile: DeployProfile,
    options: DeployOptions,
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
) -> DeployRunOutcome {
    run_with_app(None, db, log_dir, project, server, secret, profile, options, cancel, child_pid).await
}

#[allow(clippy::too_many_arguments)]
async fn run_with_app(
    app: Option<AppHandle>,
    db: Arc<Mutex<Connection>>,
    log_dir: PathBuf,
    project: Project,
    server: Server,
    secret: Option<String>,
    profile: DeployProfile,
    options: DeployOptions,
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
) -> DeployRunOutcome {
    let ctx = Ctx::new(app, project.id, None);
    let start = Instant::now();
    let started_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
    let settings = RunSettings::load(&db.lock().unwrap());
    let ctx = Ctx { mask: if settings.log_masking { secret.clone() } else { None }, ..ctx };
    let mut current_step = "prepare".to_string();
    let mut backup_created = false;
    let result = run_inner(
        &ctx, &project, &server, secret.as_deref(), &profile, &options, &cancel, &child_pid, &ts, &mut current_step, &mut backup_created, &settings,
    ).await;
    // NOTE: 仅在远程脚本实际生成了备份文件时记录 backup_ref，避免首次部署或本地失败误导用户触发回滚
    let backup_ref = if backup_created { Some(ts.as_str()) } else { None };
    finish(
        &ctx, &db, &log_dir, project.id, &project.name, server.id, &profile.env_name,
        "deploy", &started_at, start, result, &current_step, &format!("deploy_p{}_{ts}", project.id), backup_ref, &profile.remote_dir, None,
    )
}

/// 公共本地构建步骤（部署流水线与「仅打包」流水线共用）
async fn run_local_build(
    ctx: &Ctx,
    project: &Project,
    local_dir: &Path,
    cancel: &Arc<AtomicBool>,
    child_pid: &Arc<Mutex<Option<u32>>>,
    settings: &RunSettings,
) -> Result<(), String> {
    ctx.step("build", "running", None);
    if let Some(hook) = project.pre_build_command.as_deref().filter(|s| !s.trim().is_empty()) {
        let (hook_cmd, _) = builder::prepare_command(hook, &settings.maven_path).map_err(|e| {
            ctx.step("build", "failed", None);
            e
        })?;
        ctx.log(format!("▶ 构建前钩子: {hook_cmd}"), "info");
        let code = builder::run_streaming(local_dir, &hook_cmd, cancel.clone(), child_pid.clone(), |line, err| {
            ctx.log(line, if err { "stderr" } else { "stdout" });
        }).await?;
        if code != 0 {
            ctx.step("build", "failed", Some(format!("退出码 {code}")));
            return Err(format!("构建前钩子失败，退出码 {code}"));
        }
    }
    check_cancel(cancel)?;
    let (build_cmd, resolved_maven) = builder::prepare_command(&project.build_command, &settings.maven_path).map_err(|e| {
        ctx.step("build", "failed", None);
        e
    })?;
    if let Some(p) = resolved_maven {
        ctx.log(format!("已定位 Maven: {p}"), "info");
    }
    ctx.log(format!("▶ 构建命令: {build_cmd}"), "info");
    let build_start = Instant::now();
    let code = builder::run_streaming(local_dir, &build_cmd, cancel.clone(), child_pid.clone(), |line, err| {
        ctx.log(line, if err { "stderr" } else { "stdout" });
    }).await?;
    if code != 0 {
        ctx.step("build", "failed", Some(format!("退出码 {code}")));
        return Err(format!("构建失败，退出码 {code}"));
    }
    ctx.step("build", "done", Some(format!("{:.1}s", build_start.elapsed().as_secs_f64())));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_inner(
    ctx: &Ctx,
    project: &Project,
    server: &Server,
    secret: Option<&str>,
    profile: &DeployProfile,
    options: &DeployOptions,
    cancel: &Arc<AtomicBool>,
    child_pid: &Arc<Mutex<Option<u32>>>,
    ts: &str,
    current_step: &mut String,
    backup_created: &mut bool,
    settings: &RunSettings,
) -> Result<String, String> {
    let local_dir = PathBuf::from(&project.local_path);
    let remote_dir = &profile.remote_dir;

    // ---- 1. prepare ----
    ctx.step("prepare", "running", None);
    let direct_package = package::validate_prepare(project, options).map_err(|e| {
        ctx.step("prepare", "failed", None);
        e
    })?;
    ctx.step("prepare", "done", None);
    check_cancel(cancel)?;

    // ---- 2. build ----
    *current_step = "build".into();
    if direct_package {
        ctx.log("▶ 成品包直传模式，跳过本地构建", "info");
        ctx.step("build", "done", Some("跳过".into()));
    } else if options.skip_build {
        ctx.log("▶ 已开启「跳过构建」，直接使用本地现有产物", "info");
        ctx.step("build", "done", Some("已跳过".into()));
    } else {
        run_local_build(ctx, project, &local_dir, cancel, child_pid, settings).await?;
    }
    check_cancel(cancel)?;

    // ---- 3. package ----
    *current_step = "package".into();
    ctx.step("package", "running", None);
    // NOTE: 临时目录带上 project.id，防止多项目同秒并发部署时互相覆盖或误删
    let tmp_dir = std::env::temp_dir().join("deploypilot").join(format!("p{}_{ts}", project.id));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let (proj_c, prof_c, opts_c, tmp_c) = (project.clone(), profile.clone(), options.clone(), tmp_dir.clone());
    let prepared = tokio::task::spawn_blocking(move || {
        package::prepare_artifact(&proj_c, &prof_c, &opts_c, &tmp_c)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| {
        ctx.step("package", "failed", None);
        e
    })?;
    match &prepared.deploy_kind {
        package::PreparedDeployKind::Extract { .. } => {
            if prepared.local_file.starts_with(&tmp_dir) {
                ctx.log(
                    format!("{} → {}（{}）", prepared.display_name, prepared.upload_name, mb(prepared.size_bytes)),
                    "info",
                );
            } else {
                ctx.log(
                    format!("直传压缩包 {}（{}）", prepared.display_name, mb(prepared.size_bytes)),
                    "info",
                );
            }
        }
        package::PreparedDeployKind::File { target_name } => {
            if target_name == &prepared.display_name {
                ctx.log(format!("定位产物 {}（{}）", prepared.display_name, mb(prepared.size_bytes)), "info");
            } else {
                ctx.log(
                    format!("定位产物 {} → {}（{}）", prepared.display_name, target_name, mb(prepared.size_bytes)),
                    "info",
                );
            }
        }
    }
    let artifact_file = prepared.local_file;
    let upload_name = prepared.upload_name;
    let deploy_kind = prepared.deploy_kind;
    let total = prepared.size_bytes;
    ctx.step("package", "done", Some(mb(total)));
    check_cancel(cancel)?;

    // ---- 4. connect ----
    *current_step = "connect".into();
    ctx.step("connect", "running", None);
    let transport = connect_transport(ctx, server, secret, settings, cancel).await.map_err(|e| {
        if e == "已取消" {
            ctx.step("connect", "failed", Some("已取消".into()));
        } else {
            ctx.step("connect", "failed", None);
        }
        e
    })?;
    ctx.step("connect", "done", None);

    // connect 之后的所有步骤共用会话，结束时统一断开
    let result = async {
        check_cancel(cancel)?;
        // ---- 5. upload ----
        *current_step = "upload".into();
        ctx.step("upload", "running", None);
        let mut attempt = 0u64;
        let remote_path = loop {
            match transport.upload(ctx, &artifact_file, &upload_name, remote_dir, ts, total, cancel).await {
                Ok(p) => break p,
                Err(e) if e == "已取消" => return Err(e),
                Err(e) => {
                    if attempt >= settings.upload_retry {
                        ctx.step("upload", "failed", None);
                        return Err(format!("上传失败（已重试 {attempt} 次）: {e}"));
                    }
                    attempt += 1;
                    ctx.log(format!("上传中断: {e} — 第 {attempt}/{} 次重试…", settings.upload_retry), "stderr");
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    check_cancel(cancel)?;
                }
            }
        };
        ctx.step("upload", "done", Some(mb(total)));
        ctx.log(format!("上传完成，大小校验一致: {remote_path}"), "info");
        check_cancel(cancel)?;

        // ---- 6. deploy ----
        *current_step = "deploy".into();
        ctx.step("deploy", "running", None);
        ctx.log("▶ 远程部署：备份旧版 → 原子替换 → 重启服务", "info");
        let script = scripts::deploy_script(project, profile, ts, &upload_name, &deploy_kind);
        let (code, output) = transport.exec(ctx, &script, 180, cancel)
            .await.map_err(|e| {
                if e == "已取消" {
                    ctx.step("deploy", "failed", Some("已取消".into()));
                    e
                } else {
                    ctx.step("deploy", "failed", None);
                    format!("远程部署执行失败: {e}")
                }
            })?;
        for line in output.lines().filter(|l| !l.trim().is_empty()) {
            ctx.log(line, "stdout");
        }
        if output.contains("[deploy] backup created:") {
            *backup_created = true;
        }
        if code != 0 || !output.contains("DEPLOY_OK") {
            ctx.step("deploy", "failed", Some(format!("退出码 {code}")));
            let hint = if output.contains("RESTART_FAILED") {
                if *backup_created {
                    "产物已替换，但重启命令失败：请检查服务器上的服务日志，或回滚恢复旧版本。"
                } else {
                    "产物已部署，但重启命令失败：请检查服务器上的服务日志。"
                }
            } else if *backup_created {
                "旧版本已备份，可一键回滚。"
            } else {
                "未生成旧版本备份，请检查远程目录与服务端日志。"
            };
            return Err(format!("远程部署失败（退出码 {code}）。{hint}"));
        }
        ctx.step("deploy", "done", Some("备份+切换+重启".into()));
        check_cancel(cancel)?;

        // ---- 7. verify ----
        *current_step = "verify".into();
        let url = profile.health_check_url.trim();
        if !settings.auto_health_check {
            ctx.step("verify", "done", Some("已在设置中关闭".into()));
        } else if url.is_empty() {
            ctx.step("verify", "done", Some("未配置，跳过".into()));
        } else {
            ctx.step("verify", "running", None);
            ctx.log(format!("▶ 健康检查: {url}"), "info");
            let (code, output) = transport.exec(ctx, &scripts::health_check_script(url), 20, cancel)
                .await.map_err(|e| format!("健康检查执行失败: {e}"))?;
            let http = output.trim().to_string();
            if code == 127 {
                ctx.log("服务器未安装 curl，健康检查跳过", "stderr");
                ctx.step("verify", "done", Some("无 curl，跳过".into()));
            } else if code == 0 && http.parse::<u16>().map(|c| (200..400).contains(&c)).unwrap_or(false) {
                ctx.log(format!("HTTP {http} OK"), "info");
                ctx.step("verify", "done", Some(format!("HTTP {http}")));
            } else {
                ctx.step("verify", "failed", Some(format!("HTTP {http}")));
                return Err(format!("健康检查失败（HTTP {http}，curl 退出码 {code}）。建议回滚到上一版本。"));
            }
        }
        Ok(format!("部署成功：{} 已上线，备份 {ts} 可回滚。", project.name))
    }.await;

    transport.close().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
    result
}

enum StreamUploadErr {
    /// 远端尚未接收数据即拒绝 exec（如 SFTP-only 账号），可安全降级到 SFTP
    FallbackToSftp(String),
    /// 传输中断、取消或校验失败，直接上抛（由外层决定是否重试）
    Fatal(String),
}

/// 通过 SSH exec 通道直接将文件字节流写入远端 `cat > <path>`，绕过 SFTP 逐包 ACK 往返以跑满带宽。
async fn upload_ssh_stream(
    ctx: &Ctx,
    session: &russh::client::Handle<ssh::TestHandler>,
    local_file: &Path,
    upload_name: &str,
    remote_dir: &str,
    ts: &str,
    total: u64,
    cancel: &Arc<AtomicBool>,
) -> Result<String, StreamUploadErr> {
    let base = format!("{}/.deploy_tmp/{}", remote_dir.trim_end_matches('/'), ts);
    let remote_path = format!("{base}/{upload_name}");
    let cmd = format!(
        "mkdir -p {} && cat > {} && wc -c < {}",
        bt::sh_quote(&base),
        bt::sh_quote(&remote_path),
        bt::sh_quote(&remote_path),
    );

    let mut channel = session
        .channel_open_session()
        .await
        .map_err(|e| StreamUploadErr::FallbackToSftp(e.to_string()))?;
    if let Err(e) = channel.exec(true, cmd.as_bytes()).await {
        return Err(StreamUploadErr::FallbackToSftp(e.to_string()));
    }

    ctx.log(format!("SSH 流式直写 → {remote_path}"), "info");

    // 异步双缓冲预读本地文件（256 KiB/块，最多预读 16 块 = 4 MiB），让磁盘读取与 SSH 加密发送并行
    let local_path = local_file.to_path_buf();
    let cancel_reader = cancel.clone();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Result<Vec<u8>, String>>(16);
    let reader_task = tokio::spawn(async move {
        const CHUNK_SIZE: usize = 256 * 1024;
        let mut file = match tokio::fs::File::open(&local_path).await {
            Ok(f) => f,
            Err(e) => {
                let _ = tx.send(Err(e.to_string())).await;
                return;
            }
        };
        loop {
            if cancel_reader.load(Ordering::Relaxed) {
                return;
            }
            let mut buf = vec![0u8; CHUNK_SIZE];
            let mut filled = 0;
            // 尽量填满一个 CHUNK_SIZE 再投递，减少通道调度次数
            while filled < CHUNK_SIZE {
                match file.read(&mut buf[filled..]).await {
                    Ok(0) => break,
                    Ok(n) => filled += n,
                    Err(e) => {
                        let _ = tx.send(Err(e.to_string())).await;
                        return;
                    }
                }
            }
            if filled == 0 {
                break;
            }
            buf.truncate(filled);
            if tx.send(Ok(buf)).await.is_err() {
                return;
            }
        }
    });

    let mut writer = channel.make_writer();
    let mut uploaded: u64 = 0;
    let mut last_emit = Instant::now();
    let mut last_bytes: u64 = 0;

    let write_res: Result<(), String> = async {
        while let Some(chunk_res) = tokio::select! {
            _ = wait_cancel(cancel) => {
                ctx.step("upload", "failed", Some("已取消".into()));
                return Err("已取消".into());
            }
            item = rx.recv() => item,
        } {
            let chunk = chunk_res?;
            tokio::select! {
                _ = wait_cancel(cancel) => {
                    ctx.step("upload", "failed", Some("已取消".into()));
                    return Err("已取消".into());
                }
                res = writer.write_all(&chunk) => {
                    res.map_err(|e| format!("上传中断: {e}"))?;
                }
            }
            uploaded += chunk.len() as u64;
            if last_emit.elapsed().as_millis() >= 150 || uploaded == total {
                let speed = ((uploaded - last_bytes) as f64 / last_emit.elapsed().as_secs_f64().max(0.001)) as u64;
                ctx.progress(uploaded, total, speed);
                last_emit = Instant::now();
                last_bytes = uploaded;
            }
        }
        // shutdown 会发送 SSH EOF，通知远端 cat 结束并执行 wc -c 校验
        writer.shutdown().await.map_err(|e| format!("发送结束标记失败: {e}"))?;
        Ok(())
    }
    .await;

    drop(writer);
    drop(rx);
    let _ = reader_task.await;

    if let Err(e) = write_res {
        if e == "已取消" {
            let _ = channel.close().await;
            return Err(StreamUploadErr::Fatal(e));
        }
        // 尝试读取远端 stderr（如磁盘空间不足或权限拒绝），让报错更清晰
        let mut stderr = Vec::new();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while let Some(msg) = channel.wait().await {
                match msg {
                    russh::ChannelMsg::ExtendedData { data, ext: 1 } => stderr.extend_from_slice(&data),
                    russh::ChannelMsg::Close => break,
                    _ => {}
                }
            }
        })
        .await;
        let detail = String::from_utf8_lossy(&stderr).trim().to_string();
        let msg = if detail.is_empty() { e } else { format!("{e}（远端输出: {detail}）") };
        return Err(StreamUploadErr::Fatal(msg));
    }

    // 读取远端 wc -c 输出与退出码，确保落盘大小与本地严格一致
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut exit_code: i32 = -1;
    let wait_res = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while let Some(msg) = channel.wait().await {
            match msg {
                russh::ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                russh::ChannelMsg::ExtendedData { data, ext: 1 } => stderr.extend_from_slice(&data),
                russh::ChannelMsg::ExitStatus { exit_status } => exit_code = exit_status as i32,
                russh::ChannelMsg::Close => break,
                _ => {}
            }
        }
    })
    .await;

    if wait_res.is_err() {
        return Err(StreamUploadErr::Fatal("等待远端落盘校验超时（30 秒）".into()));
    }
    if exit_code != 0 {
        let err_text = String::from_utf8_lossy(&stderr).trim().to_string();
        // 若远端未成功写入任何字节且拒绝执行命令，降级为 SFTP 以兼容 SFTP-only 账号
        if uploaded == 0 {
            return Err(StreamUploadErr::FallbackToSftp(format!("exit {exit_code}: {err_text}")));
        }
        let detail = if err_text.is_empty() {
            format!("远端接收退出码 {exit_code}")
        } else {
            format!("远端接收失败（退出码 {exit_code}）: {err_text}")
        };
        return Err(StreamUploadErr::Fatal(detail));
    }

    let remote_size: u64 = String::from_utf8_lossy(&stdout).trim().parse().unwrap_or(0);
    if remote_size != total {
        ctx.step("upload", "failed", None);
        return Err(StreamUploadErr::Fatal(format!(
            "上传校验失败：本地 {total} 字节，远程 {remote_size} 字节"
        )));
    }
    Ok(remote_path)
}

async fn upload_sftp(
    ctx: &Ctx,
    session: &russh::client::Handle<ssh::TestHandler>,
    local_file: &Path,
    upload_name: &str,
    remote_dir: &str,
    ts: &str,
    total: u64,
    cancel: &Arc<AtomicBool>,
) -> Result<String, String> {
    let channel = session.channel_open_session().await.map_err(|e| e.to_string())?;
    channel.request_subsystem(true, "sftp").await.map_err(|e| e.to_string())?;
    // NOTE: 提高 SFTP 并发在途写请求数与单包超时，作为 SSH 流式直写不可用时的高性能降级通道
    let sftp_cfg = russh_sftp::client::Config {
        max_concurrent_writes: 32,
        request_timeout_secs: 30,
        ..Default::default()
    };
    let sftp = russh_sftp::client::SftpSession::new_with_config(channel.into_stream(), sftp_cfg)
        .await.map_err(|e| format!("SFTP 会话建立失败: {e}"))?;

    let base = format!("{}/.deploy_tmp/{}", remote_dir.trim_end_matches('/'), ts);
    let mut acc = String::new();
    for part in base.trim_start_matches('/').split('/') {
        acc = format!("{acc}/{part}");
        let _ = sftp.create_dir(&acc).await;
    }
    let remote_path = format!("{base}/{upload_name}");
    ctx.log(format!("SFTP → {remote_path}"), "info");

    let mut local = tokio::fs::File::open(local_file).await.map_err(|e| e.to_string())?;
    let mut remote = sftp.create(&remote_path).await.map_err(|e| format!("创建远程文件失败: {e}"))?;

    let mut buf = vec![0u8; 256 * 1024];
    let mut uploaded: u64 = 0;
    let mut last_emit = Instant::now();
    let mut last_bytes: u64 = 0;
    loop {
        check_cancel(cancel).map_err(|e| {
            ctx.step("upload", "failed", Some("已取消".into()));
            e
        })?;
        let n = local.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 { break; }
        remote.write_all(&buf[..n]).await.map_err(|e| format!("上传中断: {e}"))?;
        uploaded += n as u64;
        if last_emit.elapsed().as_millis() >= 150 || uploaded == total {
            let speed = ((uploaded - last_bytes) as f64 / last_emit.elapsed().as_secs_f64().max(0.001)) as u64;
            ctx.progress(uploaded, total, speed);
            last_emit = Instant::now();
            last_bytes = uploaded;
        }
    }
    remote.shutdown().await.map_err(|e| e.to_string())?;

    let meta = sftp.metadata(&remote_path).await.map_err(|e| e.to_string())?;
    let remote_size = meta.size.unwrap_or(0);
    if remote_size != total {
        ctx.step("upload", "failed", None);
        return Err(format!("上传校验失败：本地 {total} 字节，远程 {remote_size} 字节"));
    }
    Ok(remote_path)
}

/// 回滚运行器：connect → rollback（恢复备份 + 重启）
#[allow(clippy::too_many_arguments)]
pub async fn run_rollback(
    app: AppHandle,
    db: Arc<Mutex<Connection>>,
    log_dir: PathBuf,
    project: Project,
    server: Server,
    secret: Option<String>,
    profile: DeployProfile,
    backup_ts: Option<String>,
    cancel: Arc<AtomicBool>,
    cancel_locked: Arc<AtomicBool>,
) {
    let _ = run_rollback_with_app(
        Some(app), db, log_dir, project, server, secret, profile, backup_ts, cancel, cancel_locked,
    ).await;
}

/// 无头回滚入口：供 CLI 与 MCP Server 复用回滚流程并返回结构化结果
#[allow(clippy::too_many_arguments)]
pub async fn run_rollback_headless(
    db: Arc<Mutex<Connection>>,
    log_dir: PathBuf,
    project: Project,
    server: Server,
    secret: Option<String>,
    profile: DeployProfile,
    backup_ts: Option<String>,
    cancel: Arc<AtomicBool>,
) -> DeployRunOutcome {
    let cancel_locked = Arc::new(AtomicBool::new(false));
    run_rollback_with_app(None, db, log_dir, project, server, secret, profile, backup_ts, cancel, cancel_locked).await
}

#[allow(clippy::too_many_arguments)]
async fn run_rollback_with_app(
    app: Option<AppHandle>,
    db: Arc<Mutex<Connection>>,
    log_dir: PathBuf,
    project: Project,
    server: Server,
    secret: Option<String>,
    profile: DeployProfile,
    backup_ts: Option<String>,
    cancel: Arc<AtomicBool>,
    cancel_locked: Arc<AtomicBool>,
) -> DeployRunOutcome {
    let ctx = Ctx::new(app, project.id, None);
    let start = Instant::now();
    let started_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let log_ts = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
    let settings = RunSettings::load(&db.lock().unwrap());
    let ctx = Ctx { mask: if settings.log_masking { secret.clone() } else { None }, ..ctx };
    let mut current_step = "connect".to_string();

    let result = async {
        check_cancel(&cancel)?;
        ctx.step("connect", "running", None);
        let transport = connect_transport(&ctx, &server, secret.as_deref(), &settings, &cancel).await.map_err(|e| {
            if e == "已取消" {
                ctx.step("connect", "failed", Some("已取消".into()));
            } else {
                ctx.step("connect", "failed", None);
            }
            e
        })?;
        ctx.step("connect", "done", None);

        // NOTE: 无论回滚执行成功、失败还是取消，都确保统一断开连接，避免会话泄漏
        let exec_res = async {
            // NOTE: 进入远端回滚脚本前先锁定不可取消，再做最后一次 cancel 校验（与 cancel_deploy 的 SeqCst 读写配对），
            // 防止回滚已开始恢复备份时被中途打断导致线上处于半覆盖状态
            cancel_locked.store(true, Ordering::SeqCst);
            if cancel.load(Ordering::SeqCst) {
                return Err("已取消".into());
            }
            current_step = "rollback".into();
            ctx.step("rollback", "running", None);
            let target = backup_ts.clone().unwrap_or_else(|| "最新备份".into());
            ctx.log(format!("▶ 回滚到 {target}：恢复备份 → 重启服务（远端执行中不可取消）"), "info");
            let script = scripts::rollback_script(&project, &profile, backup_ts.as_deref());
            // NOTE: 传入永不置位的 cancel，确保宝塔等轮询通道也不会在远端恢复中途放弃等待
            let never_cancel = AtomicBool::new(false);
            let (code, output) = transport.exec(&ctx, &script, 180, &never_cancel)
                .await.map_err(|e| {
                    ctx.step("rollback", "failed", None);
                    format!("回滚执行失败: {e}")
                })?;
            for line in output.lines().filter(|l| !l.trim().is_empty()) {
                ctx.log(line, "stdout");
            }
            if output.contains("NO_BACKUP") {
                ctx.step("rollback", "failed", None);
                return Err("没有可用的备份，无法回滚".into());
            }
            if code != 0 || !output.contains("DEPLOY_OK") {
                ctx.step("rollback", "failed", Some(format!("退出码 {code}")));
                let hint = if output.contains("RESTART_FAILED") { "备份已恢复，但重启命令失败，请检查服务器日志。" } else { "请查看服务端日志。" };
                return Err(format!("回滚失败（退出码 {code}）。{hint}"));
            }
            ctx.step("rollback", "done", None);
            Ok(format!("已回滚到 {target} 并重启服务。"))
        }.await;

        transport.close().await;
        exec_res
    }.await;

    finish(
        &ctx, &db, &log_dir, project.id, &project.name, server.id, &profile.env_name,
        "rollback", &started_at, start, result, &current_step, &format!("rollback_p{}_{log_ts}", project.id), backup_ts.as_deref(), &profile.remote_dir, None,
    )
}

/// 「仅打包」运行器：prepare → build → package（导出成品包到本地目录，无需服务器）
#[allow(clippy::too_many_arguments)]
pub async fn run_package(
    app: AppHandle,
    db: Arc<Mutex<Connection>>,
    log_dir: PathBuf,
    project: Project,
    output_dir: PathBuf,
    options: PackageOptions,
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
) {
    let _ = run_package_with_app(
        Some(app), db, log_dir, project, output_dir, options, cancel, child_pid,
    ).await;
}

/// 无头「仅打包」入口：供 CLI / MCP 复用
#[allow(clippy::too_many_arguments)]
pub async fn run_package_headless(
    db: Arc<Mutex<Connection>>,
    log_dir: PathBuf,
    project: Project,
    output_dir: PathBuf,
    options: PackageOptions,
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
) -> DeployRunOutcome {
    run_package_with_app(None, db, log_dir, project, output_dir, options, cancel, child_pid).await
}

#[allow(clippy::too_many_arguments)]
async fn run_package_with_app(
    app: Option<AppHandle>,
    db: Arc<Mutex<Connection>>,
    log_dir: PathBuf,
    project: Project,
    output_dir: PathBuf,
    options: PackageOptions,
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
) -> DeployRunOutcome {
    let ctx = Ctx::new(app, project.id, None);
    let start = Instant::now();
    let started_at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let ts = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
    let settings = RunSettings::load(&db.lock().unwrap());
    let mut current_step = "prepare".to_string();
    let mut exported_path: Option<String> = None;

    let result = run_package_inner(
        &ctx, &project, &output_dir, &options, &cancel, &child_pid, &mut current_step, &mut exported_path, &settings,
    ).await;

    let record_target = exported_path
        .clone()
        .unwrap_or_else(|| output_dir.to_string_lossy().to_string());
    finish(
        &ctx, &db, &log_dir, project.id, &project.name, 0, "local",
        "package", &started_at, start, result, &current_step, &format!("package_p{}_{ts}", project.id), None, &record_target, exported_path,
    )
}

#[allow(clippy::too_many_arguments)]
async fn run_package_inner(
    ctx: &Ctx,
    project: &Project,
    output_dir: &Path,
    options: &PackageOptions,
    cancel: &Arc<AtomicBool>,
    child_pid: &Arc<Mutex<Option<u32>>>,
    current_step: &mut String,
    exported_path: &mut Option<String>,
    settings: &RunSettings,
) -> Result<String, String> {
    let local_dir = PathBuf::from(&project.local_path);

    // ---- 1. prepare ----
    ctx.step("prepare", "running", None);
    if project.is_package_source() {
        ctx.step("prepare", "failed", None);
        return Err("成品包项目本身已是成品包，无需再次打包".into());
    }
    if !local_dir.is_dir() {
        ctx.step("prepare", "failed", None);
        return Err(format!("项目路径不存在: {}", project.local_path));
    }
    ctx.step("prepare", "done", None);
    check_cancel(cancel)?;

    // ---- 2. build ----
    *current_step = "build".into();
    if options.skip_build {
        ctx.log("▶ 已开启「跳过构建」，直接使用本地现有产物打包", "info");
        ctx.step("build", "done", Some("已跳过".into()));
    } else {
        run_local_build(ctx, project, &local_dir, cancel, child_pid, settings).await?;
    }
    check_cancel(cancel)?;

    // ---- 3. package ----
    *current_step = "package".into();
    ctx.step("package", "running", None);
    ctx.log(format!("▶ 导出成品包至 {}", output_dir.display()), "info");
    let (proj_c, out_c, custom_name) = (
        project.clone(),
        output_dir.to_path_buf(),
        options.package_name.clone(),
    );
    let exported = tokio::task::spawn_blocking(move || {
        package::export_artifact(&proj_c, &out_c, custom_name.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| {
        ctx.step("package", "failed", None);
        e
    })?;
    let path_str = exported.output_path.to_string_lossy().to_string();
    ctx.log(
        format!("{} → {}（{}）", exported.display_name, path_str, mb(exported.size_bytes)),
        "info",
    );
    ctx.step("package", "done", Some(mb(exported.size_bytes)));
    *exported_path = Some(path_str.clone());
    Ok(format!("打包成功：已导出 {}（{}）", exported.file_name, mb(exported.size_bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn ctx_log_prefixes_full_date_and_time() {
        let ctx = Ctx::new(None, 1, None);
        ctx.log("deploy started", "info");
        let lines = ctx.lines.lock().unwrap();
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        // 格式应为 "[YYYY-MM-DD HH:MM:SS] deploy started"
        assert!(line.starts_with('[') && line.ends_with("] deploy started"));
        let ts = &line[1..20];
        assert_eq!(&ts[4..5], "-");
        assert_eq!(&ts[7..8], "-");
        assert_eq!(&ts[10..11], " ");
        assert_eq!(&ts[13..14], ":");
        assert_eq!(&ts[16..17], ":");
        assert!(chrono::NaiveDateTime::parse_from_str(ts, "%Y-%m-%d %H:%M:%S").is_ok());
    }

    #[tokio::test]
    async fn wait_cancel_wakes_promptly_when_cancelled() {
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            c.store(true, Ordering::SeqCst);
        });
        let res = tokio::time::timeout(Duration::from_secs(1), wait_cancel(&cancel)).await;
        assert!(res.is_ok(), "wait_cancel should return promptly after cancel is set");
    }
}