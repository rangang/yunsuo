//! 本地服务运行引擎：支持 Maven 多模块扫描、多微服务并发启停、编译并重启、
//! 实时流式日志环形缓冲、端口占用检测与释放、以及退出时整棵进程树回收。
use crate::builder;
use crate::model::{LocalLogLine, LocalService, LocalServiceState, ScannedMavenModule};
use chrono::Local;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

const MAX_LOG_LINES: usize = 2000;
/// 默认轻量 MAVEN_OPTS：限制 Maven 自身堆大小并使用 SerialGC，防止编译/回退模式占用过多内存
const DEFAULT_MAVEN_OPTS: &str = "-Xms32m -Xmx256m -XX:TieredStopAtLevel=1 -XX:+UseSerialGC";

static JAVA_INFO_CACHE: OnceLock<Option<(PathBuf, u32)>> = OnceLock::new();

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LocalRunEvent {
    State {
        state: LocalServiceState,
    },
    LogBatch {
        service_id: i64,
        lines: Vec<LocalLogLine>,
    },
    Cleared {
        service_id: i64,
    },
}

struct ServiceRuntime {
    state: LocalServiceState,
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
    logs: VecDeque<LocalLogLine>,
    /// 递增代次：防止旧进程退出回调覆盖新一次启动的状态
    generation: u64,
    /// 上次启动时的 Git HEAD 指纹（分支 + commit），用于检测切分支/拉取代码后自动清理 target
    last_git_head: Option<String>,
}

impl ServiceRuntime {
    fn new(service_id: i64) -> Self {
        Self {
            state: LocalServiceState {
                service_id,
                status: "stopped".into(),
                pid: None,
                detected_port: None,
                started_at: None,
                exit_code: None,
                port_conflict: false,
                stale_target: false,
                message: None,
            },
            cancel: Arc::new(AtomicBool::new(false)),
            child_pid: Arc::new(Mutex::new(None)),
            logs: VecDeque::with_capacity(256),
            generation: 0,
            last_git_head: None,
        }
    }
}

pub struct ServiceManager {
    inner: Arc<Mutex<HashMap<i64, ServiceRuntime>>>,
}

impl ServiceManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn list_states(&self) -> Vec<LocalServiceState> {
        let map = self.inner.lock().unwrap();
        map.values().map(|r| r.state.clone()).collect()
    }

    /// 获取所有活跃本地服务的根 PID（用于隐藏托盘整理内存时排除本地服务子进程树）
    pub fn active_root_pids(&self) -> Vec<u32> {
        let map = self.inner.lock().unwrap();
        let mut pids = Vec::new();
        for rt in map.values() {
            if rt.state.status == "stopped" {
                continue;
            }
            if let Some(pid) = *rt.child_pid.lock().unwrap() {
                if !pids.contains(&pid) {
                    pids.push(pid);
                }
            }
            if let Some(pid) = rt.state.pid {
                if !pids.contains(&pid) {
                    pids.push(pid);
                }
            }
        }
        pids
    }

    /// 启动后台低频自动内存整理循环（仅 Windows 生效，避免 macOS / Linux 后台空转）
    pub fn start_auto_memory_trim_loop(&self) {
        #[cfg(windows)]
        {
            let inner = self.inner.clone();
            tauri::async_runtime::spawn(async move {
                let mut ticker = tokio::time::interval(std::time::Duration::from_secs(180));
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                // 跳过启动瞬间首次触发
                ticker.tick().await;
                loop {
                    ticker.tick().await;
                    let pids: Vec<u32> = {
                        let map = inner.lock().unwrap();
                        map.values()
                            .filter_map(|rt| {
                                if rt.state.status == "running" {
                                    rt.state.pid
                                } else {
                                    None
                                }
                            })
                            .collect()
                    };
                    if pids.is_empty() {
                        continue;
                    }
                    let _ = tokio::task::spawn_blocking(move || {
                        for pid in pids {
                            let _ = trim_process_tree_working_set(pid);
                        }
                    })
                    .await;
                }
            });
        }
    }

    /// 采样所有运行中本地服务（含子进程树）的实时物理内存占用（单位 MB），空闲时零系统调用
    pub fn sample_memory_mb(&self) -> HashMap<i64, u64> {
        let active: Vec<(i64, u32)> = {
            let map = self.inner.lock().unwrap();
            map.iter()
                .filter_map(|(&id, rt)| {
                    if matches!(rt.state.status.as_str(), "running" | "starting" | "building") {
                        rt.state.pid.map(|pid| (id, pid))
                    } else {
                        None
                    }
                })
                .collect()
        };
        if active.is_empty() {
            return HashMap::new();
        }
        let pid_mem =
            query_process_tree_memory_mb(&active.iter().map(|(_, p)| *p).collect::<Vec<_>>());
        active
            .into_iter()
            .filter_map(|(id, pid)| pid_mem.get(&pid).map(|&mb| (id, mb)))
            .collect()
    }

    pub fn get_logs(&self, service_id: i64) -> Vec<LocalLogLine> {
        let map = self.inner.lock().unwrap();
        map.get(&service_id)
            .map(|r| r.logs.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_logs(&self, app: &AppHandle, service_id: i64) {
        {
            let mut map = self.inner.lock().unwrap();
            if let Some(rt) = map.get_mut(&service_id) {
                rt.logs.clear();
            }
        }
        let _ = app.emit("local-run-event", LocalRunEvent::Cleared { service_id });
    }

    /// 释放端口后清除端口冲突红标并同步状态到前端
    pub fn clear_port_conflict(&self, app: &AppHandle, service_id: i64) {
        let snapshot = {
            let mut map = self.inner.lock().unwrap();
            let Some(rt) = map.get_mut(&service_id) else {
                return;
            };
            rt.state.port_conflict = false;
            if rt.state.status == "error" {
                rt.state.status = "stopped".into();
                rt.state.message = Some("端口已释放".into());
            }
            rt.state.clone()
        };
        let _ = app.emit("local-run-event", LocalRunEvent::State { state: snapshot });
    }

    /// 停止单个服务（异步回收进程树）
    pub fn stop_service(&self, app: &AppHandle, service_id: i64) {
        let (pid, state_snapshot) = {
            let mut map = self.inner.lock().unwrap();
            let Some(rt) = map.get_mut(&service_id) else {
                return;
            };
            rt.cancel.store(true, Ordering::Relaxed);
            let pid = *rt.child_pid.lock().unwrap();
            if rt.state.status != "stopped" {
                if pid.is_some() {
                    rt.state.status = "stopping".into();
                    rt.state.message = Some("正在停止...".into());
                } else {
                    rt.state.status = "stopped".into();
                    rt.state.pid = None;
                    rt.state.started_at = None;
                    rt.state.message = Some("已停止".into());
                }
            }
            (pid, rt.state.clone())
        };
        let _ = app.emit("local-run-event", LocalRunEvent::State { state: state_snapshot });
        if let Some(pid) = pid {
            kill_tree_quiet(pid);
        }
    }

    /// 停止所有运行中的本地服务（用于全部停止与退出云梭时清理）
    pub fn stop_all(&self, app: Option<&AppHandle>) {
        let pids: Vec<(i64, Option<u32>, LocalServiceState)> = {
            let mut map = self.inner.lock().unwrap();
            map.iter_mut()
                .filter_map(|(&id, rt)| {
                    if rt.state.status == "stopped" {
                        return None;
                    }
                    rt.cancel.store(true, Ordering::Relaxed);
                    let pid = *rt.child_pid.lock().unwrap();
                    rt.state.status = "stopped".into();
                    rt.state.pid = None;
                    rt.state.started_at = None;
                    rt.state.message = Some("已停止".into());
                    Some((id, pid, rt.state.clone()))
                })
                .collect()
        };
        for (_, pid, state) in pids {
            if let Some(p) = pid {
                kill_tree_quiet(p);
            }
            if let Some(app_handle) = app {
                let _ = app_handle.emit("local-run-event", LocalRunEvent::State { state });
            }
        }
    }

    /// 启动或编译并重启本地服务（支持显式清理 target 目录）
    pub fn start_service(
        &self,
        app: AppHandle,
        service: LocalService,
        with_build: bool,
        clean_target: bool,
        maven_setting: String,
    ) -> Result<(), String> {
        let dir = PathBuf::from(service.work_dir.trim());
        if !dir.is_dir() {
            return Err(format!("工作目录不存在: {}", service.work_dir));
        }

        // 先停止可能存在的旧实例，并清空上次运行的旧日志
        let (old_pid, prev_git_head) = {
            let mut map = self.inner.lock().unwrap();
            let rt = map
                .entry(service.id)
                .or_insert_with(|| ServiceRuntime::new(service.id));
            rt.cancel.store(true, Ordering::Relaxed);
            let old_pid = rt.child_pid.lock().unwrap().take();
            let prev_git_head = rt.last_git_head.clone();
            rt.generation += 1;
            rt.cancel = Arc::new(AtomicBool::new(false));
            rt.child_pid = Arc::new(Mutex::new(None));
            rt.logs.clear();
            rt.state.port_conflict = false;
            rt.state.stale_target = false;
            rt.state.exit_code = None;
            rt.state.detected_port = None;
            rt.state.pid = None;
            rt.state.started_at = None;
            rt.state.status = if with_build && !service.build_command.trim().is_empty() {
                "building".into()
            } else {
                "starting".into()
            };
            rt.state.message = Some(if rt.state.status == "building" {
                "正在执行前置编译...".into()
            } else {
                "正在启动服务...".into()
            });
            (old_pid, prev_git_head)
        };

        let (generation, cancel, child_pid, init_state) = {
            let map = self.inner.lock().unwrap();
            let rt = map.get(&service.id).unwrap();
            (
                rt.generation,
                rt.cancel.clone(),
                rt.child_pid.clone(),
                rt.state.clone(),
            )
        };

        let _ = app.emit("local-run-event", LocalRunEvent::Cleared { service_id: service.id });
        let _ = app.emit("local-run-event", LocalRunEvent::State { state: init_state });

        let inner = self.inner.clone();
        tauri::async_runtime::spawn(async move {
            if let Some(pid) = old_pid {
                push_log(&inner, &app, service.id, generation, "▶ 正在停止旧进程...".into(), "info");
                kill_tree_quiet(pid);
                // 轮询等待旧进程释放端口（每 200ms 检测一次，最长 3 秒），避免固定 sleep 误报端口冲突
                if service.port > 0 {
                    for _ in 0..15 {
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                        if !is_port_in_use(service.port) {
                            break;
                        }
                    }
                } else {
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                }
            }

            // 启动前端口占用检测
            if service.port > 0 && is_port_in_use(service.port) {
                push_log(
                    &inner,
                    &app,
                    service.id,
                    generation,
                    format!(
                        "✖ 端口 {} 已被其他进程占用，可点击右上角「释放端口」清理后再启动",
                        service.port
                    ),
                    "error",
                );
                update_state(&inner, &app, service.id, generation, |s| {
                    s.status = "error".into();
                    s.port_conflict = true;
                    s.message = Some(format!("端口 {} 被占用", service.port));
                });
                return;
            }

            let env_pairs = parse_env_vars(&service.env_vars);
            let maven_env_pairs = inject_default_maven_opts(&env_pairs);
            let mut ran_pre_build = false;

            // 步骤 0：Maven 编译产物清理（显式清理 / Git 变更自动清理 / 孤儿资源清理）
            if service.run_mode.trim() == "maven" {
                let current_git_head = read_git_head_fingerprint(&dir);
                if let Some(ref head) = current_git_head {
                    let mut map = inner.lock().unwrap();
                    if let Some(rt) = map.get_mut(&service.id) {
                        if rt.generation == generation {
                            rt.last_git_head = Some(head.clone());
                        }
                    }
                }
                let git_changed = match (&prev_git_head, &current_git_head) {
                    (Some(prev), Some(curr)) => prev != curr,
                    _ => false,
                };
                if clean_target || git_changed {
                    let reason = if clean_target {
                        "已手动清理旧编译产物目录"
                    } else {
                        "检测到 Git 分支/提交变更，已自动清理旧编译产物目录"
                    };
                    match clean_module_target(&dir, &service.module_path) {
                        Ok(Some(removed)) => {
                            push_log(
                                &inner,
                                &app,
                                service.id,
                                generation,
                                format!("▶ {reason}: {}", removed.display()),
                                "info",
                            );
                        }
                        Ok(None) => {
                            if clean_target {
                                push_log(
                                    &inner,
                                    &app,
                                    service.id,
                                    generation,
                                    "▶ target 目录不存在，跳过清理".into(),
                                    "info",
                                );
                            }
                        }
                        Err(e) => {
                            push_log(
                                &inner,
                                &app,
                                service.id,
                                generation,
                                format!("⚠ 清理 target 目录失败（将继续启动）: {e}"),
                                "warn",
                            );
                        }
                    }
                } else {
                    // 同分支增量启动时，毫秒级清理 target/classes 中已从源码删除的孤儿资源文件（如 Mapper.xml）
                    let removed = cleanup_orphan_target_resources(&dir, &service.module_path);
                    if !removed.is_empty() {
                        let sample = removed.iter().take(3).cloned().collect::<Vec<_>>().join("、");
                        let suffix = if removed.len() > 3 {
                            format!(" 等 {} 个文件", removed.len())
                        } else {
                            String::new()
                        };
                        push_log(
                            &inner,
                            &app,
                            service.id,
                            generation,
                            format!("▶ 已自动清理旧资源残留: {sample}{suffix}"),
                            "info",
                        );
                    }
                }
            }

            // 步骤 1：可选前置编译（适用于 Maven 多模块改了 common 依赖）
            if with_build && !service.build_command.trim().is_empty() {
                let raw_build = service.build_command.trim();
                let prepared = match builder::prepare_command(raw_build, &maven_setting) {
                    Ok((c, resolved)) => {
                        if let Some(p) = resolved {
                            push_log(&inner, &app, service.id, generation, format!("▶ 使用 Maven: {p}"), "info");
                        }
                        c
                    }
                    Err(e) => {
                        push_log(&inner, &app, service.id, generation, format!("✖ {e}"), "error");
                        update_state(&inner, &app, service.id, generation, |s| {
                            s.status = "error".into();
                            s.message = Some(e);
                        });
                        return;
                    }
                };
                push_log(
                    &inner,
                    &app,
                    service.id,
                    generation,
                    format!("▶ 执行前置编译: {raw_build}"),
                    "info",
                );
                match run_process_streaming(
                    &dir,
                    &prepared,
                    &maven_env_pairs,
                    cancel.clone(),
                    child_pid.clone(),
                    |pid| {
                        update_state(&inner, &app, service.id, generation, |s| {
                            s.pid = Some(pid);
                        });
                    },
                    |batch| {
                        let ts = Local::now().format("%H:%M:%S").to_string();
                        let entries: Vec<LocalLogLine> = batch
                            .into_iter()
                            .map(|(line, is_err)| {
                                let clean = strip_ansi(&line);
                                let level = classify_log_level(&clean, is_err).to_string();
                                LocalLogLine { ts: ts.clone(), text: clean, level }
                            })
                            .collect();
                        push_log_batch(&inner, &app, service.id, generation, entries);
                    },
                )
                .await
                {
                    Ok(0) => {
                        ran_pre_build = true;
                        push_log(&inner, &app, service.id, generation, "✓ 前置编译完成，开始启动服务".into(), "ok");
                    }
                    Ok(code) => {
                        push_log(
                            &inner,
                            &app,
                            service.id,
                            generation,
                            format!("✖ 前置编译失败（退出码 {code}）"),
                            "error",
                        );
                        update_state(&inner, &app, service.id, generation, |s| {
                            s.status = "error".into();
                            s.pid = None;
                            s.exit_code = Some(code);
                            s.message = Some(format!("编译失败 (code {code})"));
                        });
                        return;
                    }
                    Err(e) => {
                        let is_cancel = cancel.load(Ordering::Relaxed);
                        push_log(
                            &inner,
                            &app,
                            service.id,
                            generation,
                            if is_cancel { "■ 已取消编译".into() } else { format!("✖ {e}") },
                            if is_cancel { "info" } else { "error" },
                        );
                        update_state(&inner, &app, service.id, generation, |s| {
                            s.status = if is_cancel { "stopped".into() } else { "error".into() };
                            s.pid = None;
                            s.message = Some(if is_cancel { "已停止".into() } else { e });
                        });
                        return;
                    }
                }
            }

            if cancel.load(Ordering::Relaxed) {
                update_state(&inner, &app, service.id, generation, |s| {
                    s.status = "stopped".into();
                    s.pid = None;
                    s.message = Some("已停止".into());
                });
                return;
            }

            // 步骤 2：拼装并拉起运行进程
            // NOTE: Maven 默认快启模式优先走「单 JVM 直启」：Maven 仅在需要时短生命周期编译/生成 classpath
            // 后立即退出，再由云梭直接拉起唯一的 java 进程，彻底消除常驻 Maven JVM 的内存浪费（每服务省 ~260MB）
            let mut direct_launch: Option<DirectJavaLaunch> = None;
            if service.run_mode.trim() == "maven" && service.run_command.trim().is_empty() {
                if let Some((java_exe, java_major)) = resolve_java_executable() {
                    if java_major >= 9 {
                        if let Ok(mod_dir) = resolve_module_dir(&dir, &service.module_path) {
                            if let Some(main_class) = detect_spring_boot_main_class(&mod_dir) {
                                let prep = prepare_direct_maven_artifacts(
                                    &dir,
                                    &mod_dir,
                                    &service,
                                    clean_target,
                                    ran_pre_build,
                                    &maven_setting,
                                    &maven_env_pairs,
                                    &inner,
                                    &app,
                                    generation,
                                    cancel.clone(),
                                    child_pid.clone(),
                                )
                                .await;
                                match prep {
                                    Ok(cp_file) => {
                                        if let Ok(launch) = build_direct_java_launch(
                                            &java_exe,
                                            &mod_dir,
                                            &cp_file,
                                            &main_class,
                                            &service,
                                        ) {
                                            direct_launch = Some(launch);
                                        }
                                    }
                                    Err(DirectPrepError::Failed { code, message, diag }) => {
                                        let is_cancel = cancel.load(Ordering::Relaxed);
                                        if is_cancel {
                                            push_log(&inner, &app, service.id, generation, "■ 已停止".into(), "info");
                                            update_state(&inner, &app, service.id, generation, |s| {
                                                s.status = "stopped".into();
                                                s.pid = None;
                                                s.message = Some("已停止".into());
                                            });
                                        } else {
                                            push_log(&inner, &app, service.id, generation, format!("✖ {message}"), "error");
                                            let has_build_cmd = !service.build_command.trim().is_empty();
                                            let stale = diag.is_stale_target();
                                            let (short_msg, hint) = diag.summarize(
                                                code.unwrap_or(1),
                                                has_build_cmd,
                                                service.port,
                                                stale,
                                            );
                                            if let Some(h) = hint {
                                                push_log(&inner, &app, service.id, generation, format!("💡 诊断提示：{h}"), "warn");
                                            }
                                            update_state(&inner, &app, service.id, generation, |s| {
                                                s.status = "error".into();
                                                s.pid = None;
                                                s.exit_code = code;
                                                s.stale_target = stale;
                                                s.message = Some(short_msg);
                                            });
                                        }
                                        return;
                                    }
                                    Err(DirectPrepError::Fallback(reason)) => {
                                        push_log(
                                            &inner,
                                            &app,
                                            service.id,
                                            generation,
                                            format!("▶ 直启前置回退为 mvn spring-boot:run（{reason}）"),
                                            "info",
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if cancel.load(Ordering::Relaxed) {
                update_state(&inner, &app, service.id, generation, |s| {
                    s.status = "stopped".into();
                    s.pid = None;
                    s.message = Some("已停止".into());
                });
                return;
            }

            let configured_port = service.port;
            let has_build_cmd = !service.build_command.trim().is_empty();
            let diag_flags = Arc::new(Mutex::new(FailureHints::default()));
            let diag_for_line = diag_flags.clone();

            let on_pid = |pid| {
                update_state(&inner, &app, service.id, generation, |s| {
                    s.pid = Some(pid);
                });
            };
            let on_batch = |batch: Vec<(String, bool)>| {
                let ts = Local::now().format("%H:%M:%S").to_string();
                let mut entries = Vec::with_capacity(batch.len());
                let mut detected_port_hit: Option<u16> = None;
                let mut ready_hit = false;
                let mut conflict_hit = false;
                {
                    let mut diag = diag_for_line.lock().unwrap();
                    for (line, is_err) in batch {
                        let clean = strip_ansi(&line);
                        let level = classify_log_level(&clean, is_err).to_string();
                        diag.inspect(&clean);
                        if let Some(port) = detect_started_port(&clean) {
                            detected_port_hit = Some(port);
                        } else if detect_app_ready(&clean) {
                            ready_hit = true;
                        }
                        if clean.contains("Address already in use")
                            || (clean.contains("Port") && clean.contains("was already in use"))
                        {
                            conflict_hit = true;
                        }
                        entries.push(LocalLogLine {
                            ts: ts.clone(),
                            text: clean,
                            level,
                        });
                    }
                }
                if let Some(port) = detected_port_hit {
                    let newly_running = update_state(&inner, &app, service.id, generation, |s| {
                        let was_running = s.status == "running";
                        s.status = "running".into();
                        s.detected_port = Some(port);
                        s.message = Some(format!("运行中 (:{port})"));
                        !was_running
                    });
                    if newly_running == Some(true) {
                        schedule_post_startup_memory_trim(inner.clone(), service.id, generation);
                    }
                } else if ready_hit {
                    let newly_running = update_state(&inner, &app, service.id, generation, |s| {
                        let was_running = s.status == "running";
                        s.status = "running".into();
                        if s.detected_port.is_none() && configured_port > 0 {
                            s.detected_port = Some(configured_port);
                        }
                        s.message = Some("运行中".into());
                        !was_running
                    });
                    if newly_running == Some(true) {
                        schedule_post_startup_memory_trim(inner.clone(), service.id, generation);
                    }
                }
                if conflict_hit {
                    update_state(&inner, &app, service.id, generation, |s| {
                        s.port_conflict = true;
                    });
                }
                push_log_batch(&inner, &app, service.id, generation, entries);
            };

            let run_res = if let Some(launch) = direct_launch {
                let now_ms = Local::now().timestamp_millis();
                update_state(&inner, &app, service.id, generation, |s| {
                    s.status = "starting".into();
                    s.started_at = Some(now_ms);
                    s.message = Some("正在直启服务...".into());
                });
                push_log(
                    &inner,
                    &app,
                    service.id,
                    generation,
                    format!(
                        "▶ 单 JVM 直启（省内存模式）: {} {} {}",
                        launch.java_exe.file_name().and_then(|n| n.to_str()).unwrap_or("java"),
                        launch.jvm_summary,
                        launch.main_class
                    ),
                    "info",
                );
                run_direct_process_streaming(
                    &launch.work_dir,
                    &launch.java_exe,
                    &launch.args,
                    &env_pairs,
                    cancel.clone(),
                    child_pid.clone(),
                    on_pid,
                    on_batch,
                )
                .await
            } else {
                let raw_run = match compose_run_command(&service, &dir) {
                    Ok(c) => c,
                    Err(e) => {
                        push_log(&inner, &app, service.id, generation, format!("✖ {e}"), "error");
                        update_state(&inner, &app, service.id, generation, |s| {
                            s.status = "error".into();
                            s.message = Some(e);
                        });
                        return;
                    }
                };
                if raw_run.trim().is_empty() {
                    push_log(&inner, &app, service.id, generation, "✖ 启动命令为空，请先在配置中填写".into(), "error");
                    update_state(&inner, &app, service.id, generation, |s| {
                        s.status = "error".into();
                        s.message = Some("启动命令为空".into());
                    });
                    return;
                }

                let prepared_run = match builder::prepare_command(&raw_run, &maven_setting) {
                    Ok((c, resolved)) => {
                        if let Some(p) = resolved {
                            push_log(&inner, &app, service.id, generation, format!("▶ 使用 Maven: {p}"), "info");
                        }
                        c
                    }
                    Err(e) => {
                        push_log(&inner, &app, service.id, generation, format!("✖ {e}"), "error");
                        update_state(&inner, &app, service.id, generation, |s| {
                            s.status = "error".into();
                            s.message = Some(e);
                        });
                        return;
                    }
                };

                let now_ms = Local::now().timestamp_millis();
                update_state(&inner, &app, service.id, generation, |s| {
                    s.status = "starting".into();
                    s.started_at = Some(now_ms);
                    s.message = Some("正在启动服务...".into());
                });
                push_log(
                    &inner,
                    &app,
                    service.id,
                    generation,
                    format!("▶ 执行启动命令: {raw_run}"),
                    "info",
                );
                let run_envs = if service.run_mode.trim() == "maven" {
                    &maven_env_pairs
                } else {
                    &env_pairs
                };
                run_process_streaming(
                    &dir,
                    &prepared_run,
                    run_envs,
                    cancel.clone(),
                    child_pid.clone(),
                    on_pid,
                    on_batch,
                )
                .await
            };

            let is_cancel = cancel.load(Ordering::Relaxed);
            match run_res {
                Ok(code) => {
                    if is_cancel || code == 0 {
                        push_log(&inner, &app, service.id, generation, "■ 服务已停止".into(), "info");
                        update_state(&inner, &app, service.id, generation, |s| {
                            s.status = "stopped".into();
                            s.pid = None;
                            s.started_at = None;
                            s.exit_code = Some(code);
                            s.message = Some("已停止".into());
                        });
                    } else {
                        push_log(
                            &inner,
                            &app,
                            service.id,
                            generation,
                            format!("✖ 服务异常退出（退出码 {code}）"),
                            "error",
                        );
                        let (short_msg, hint, is_stale_target) = {
                            let diag = diag_flags.lock().unwrap();
                            let stale = service.run_mode.trim() == "maven" && diag.is_stale_target();
                            let (m, h) = diag.summarize(code, has_build_cmd, configured_port, stale);
                            (m, h, stale)
                        };
                        if let Some(h) = hint {
                            push_log(&inner, &app, service.id, generation, format!("💡 诊断提示：{h}"), "warn");
                        }
                        update_state(&inner, &app, service.id, generation, |s| {
                            s.status = "error".into();
                            s.pid = None;
                            s.started_at = None;
                            s.exit_code = Some(code);
                            s.stale_target = is_stale_target;
                            s.message = Some(short_msg);
                        });
                    }
                }
                Err(e) => {
                    push_log(
                        &inner,
                        &app,
                        service.id,
                        generation,
                        if is_cancel { "■ 服务已停止".into() } else { format!("✖ {e}") },
                        if is_cancel { "info" } else { "error" },
                    );
                    update_state(&inner, &app, service.id, generation, |s| {
                        s.status = if is_cancel { "stopped".into() } else { "error".into() };
                        s.pid = None;
                        s.started_at = None;
                        s.message = Some(if is_cancel { "已停止".into() } else { e });
                    });
                }
            }
        });

        Ok(())
    }
}

fn push_log(
    inner: &Arc<Mutex<HashMap<i64, ServiceRuntime>>>,
    app: &AppHandle,
    service_id: i64,
    generation: u64,
    text: String,
    level: &str,
) {
    let entry = LocalLogLine {
        ts: Local::now().format("%H:%M:%S").to_string(),
        text,
        level: level.to_string(),
    };
    push_log_batch(inner, app, service_id, generation, vec![entry]);
}

/// 批量写入缓冲并一次性 IPC 推送；校验 generation 防止旧进程尾日志串扰
fn push_log_batch(
    inner: &Arc<Mutex<HashMap<i64, ServiceRuntime>>>,
    app: &AppHandle,
    service_id: i64,
    generation: u64,
    entries: Vec<LocalLogLine>,
) {
    if entries.is_empty() {
        return;
    }
    {
        let mut map = inner.lock().unwrap();
        let Some(rt) = map.get_mut(&service_id) else {
            return;
        };
        if rt.generation != generation {
            return;
        }
        for e in &entries {
            if rt.logs.len() >= MAX_LOG_LINES {
                rt.logs.pop_front();
            }
            rt.logs.push_back(e.clone());
        }
    }
    let _ = app.emit(
        "local-run-event",
        LocalRunEvent::LogBatch {
            service_id,
            lines: entries,
        },
    );
}

fn update_state<R>(
    inner: &Arc<Mutex<HashMap<i64, ServiceRuntime>>>,
    app: &AppHandle,
    service_id: i64,
    generation: u64,
    f: impl FnOnce(&mut LocalServiceState) -> R,
) -> Option<R> {
    let (res, snapshot) = {
        let mut map = inner.lock().unwrap();
        let rt = map.get_mut(&service_id)?;
        if rt.generation != generation {
            return None;
        }
        let res = f(&mut rt.state);
        (res, rt.state.clone())
    };
    let _ = app.emit("local-run-event", LocalRunEvent::State { state: snapshot });
    Some(res)
}

/// 服务启动就绪后在 15 秒与 45 秒分别自动执行一次整树物理内存整理：
/// 覆盖 Spring Cloud 延迟订阅/懒加载以及 Vite 首次依赖预构建产生的一次性冷内存页
fn schedule_post_startup_memory_trim(
    inner: Arc<Mutex<HashMap<i64, ServiceRuntime>>>,
    service_id: i64,
    generation: u64,
) {
    tauri::async_runtime::spawn(async move {
        for delay_secs in [15u64, 30u64] {
            tokio::time::sleep(std::time::Duration::from_secs(delay_secs)).await;
            let pid = {
                let map = inner.lock().unwrap();
                map.get(&service_id).and_then(|rt| {
                    if rt.generation == generation && rt.state.status == "running" {
                        rt.state.pid
                    } else {
                        None
                    }
                })
            };
            let Some(p) = pid else {
                return;
            };
            let _ = tokio::task::spawn_blocking(move || {
                let _ = trim_process_tree_working_set(p);
            })
            .await;
        }
    });
}

/// 拼装本地开发 Java 服务的 JVM 参数：
/// - 统一补齐 UTF-8 编码（避免 Windows GBK 导致 YAML/Nacos 解析乱码）
/// - 自动追加本地开发极省内存参数：
///   1) TieredStopAtLevel=1 + ReservedCodeCacheSize=32m（关闭 C2 JIT 并限制 CodeCache 膨胀）
///   2) UseSerialGC + MinHeapFreeRatio=10 + MaxHeapFreeRatio=30（免去 G1 堆外开销，并在启动峰值后主动把空闲堆归还给 OS）
///   3) Xss384k（线程栈从默认 1MB 降至 384KB，6 个微服务 ~360 线程可省 ~220MB）
///   4) 关闭 JMX、收敛本地 Tomcat 默认线程池（min-spare=2, max=20）
/// - 尊重用户已显式指定的同类参数，绝不重复注入
fn compose_jvm_args(s: &LocalService) -> String {
    let mode = s.run_mode.trim();
    let mut jvm = s.jvm_args.trim().to_string();
    let push_opt = |buf: &mut String, opt: &str| {
        if !buf.is_empty() {
            buf.push(' ');
        }
        buf.push_str(opt);
    };
    if mode == "maven" || mode == "jar" {
        if !jvm.contains("file.encoding") {
            push_opt(&mut jvm, "-Dfile.encoding=UTF-8");
        }
        // 本地开发默认按 2 核虚拟化 CPU 拓扑：避免 16/24 核宿主机下 Redisson Netty(32线程)/Nacos(16线程)/ForkJoinPool 线程暴涨
        if !jvm.contains("ActiveProcessorCount") {
            push_opt(&mut jvm, "-XX:ActiveProcessorCount=2");
        }
        // 只启用 C1 编译器，减少 C2 JIT 的 CodeCache 内存占用并加快本地启动速度
        if !jvm.contains("TieredStopAtLevel") && !jvm.contains("TieredCompilation") {
            push_opt(&mut jvm, "-XX:TieredStopAtLevel=1");
        }
        if !jvm.contains("CICompilerCount") {
            push_opt(&mut jvm, "-XX:CICompilerCount=2");
        }
        if !jvm.contains("ReservedCodeCacheSize") {
            push_opt(&mut jvm, "-XX:ReservedCodeCacheSize=32m");
        }
        // 本地开发默认使用 SerialGC，免去 G1GC 的 RSet 与多条 GC 线程堆外开销（全 JDK 版本兼容）
        let has_custom_gc = [
            "UseSerialGC",
            "UseG1GC",
            "UseZGC",
            "UseParallelGC",
            "UseShenandoahGC",
            "UseConcMarkSweepGC",
        ]
        .iter()
        .any(|flag| jvm.contains(flag));
        if !has_custom_gc {
            push_opt(&mut jvm, "-XX:+UseSerialGC");
        }
        // 压低空闲 Young Gen 比例与空闲堆保留比例，启动峰值过后促使 JVM 将多余物理内存归还操作系统
        if !jvm.contains("NewRatio") {
            push_opt(&mut jvm, "-XX:NewRatio=4");
        }
        if !jvm.contains("MinHeapFreeRatio") {
            push_opt(&mut jvm, "-XX:MinHeapFreeRatio=10");
        }
        if !jvm.contains("MaxHeapFreeRatio") {
            push_opt(&mut jvm, "-XX:MaxHeapFreeRatio=30");
        }
        // 收敛每条线程栈大小（默认 1MB -> 384KB，兼顾 Spring AOP/MyBatis 栈深度与多微服务省内存）
        if !jvm.contains("-Xss") && !jvm.contains("ThreadStackSize") {
            push_opt(&mut jvm, "-Xss384k");
        }
        // 收敛 Netty 堆外内存池（Redisson/Gateway/Nacos gRPC 默认按 2*CPU 建多个 4~16MB Arena，单进程可达上百 MB）
        if !jvm.contains("io.netty.allocator.numHeapArenas") {
            push_opt(&mut jvm, "-Dio.netty.allocator.numHeapArenas=1");
        }
        if !jvm.contains("io.netty.allocator.numDirectArenas") {
            push_opt(&mut jvm, "-Dio.netty.allocator.numDirectArenas=1");
        }
        if !jvm.contains("io.netty.allocator.maxOrder") {
            push_opt(&mut jvm, "-Dio.netty.allocator.maxOrder=7");
        }
        if !jvm.contains("io.netty.allocator.useCacheForAllThreads") {
            push_opt(&mut jvm, "-Dio.netty.allocator.useCacheForAllThreads=false");
        }
        // 本地开发关闭 JMX MBean 注册并收敛 Tomcat 默认线程池（默认 min-spare=10, max=200）
        if !jvm.contains("spring.jmx.enabled") {
            push_opt(&mut jvm, "-Dspring.jmx.enabled=false");
        }
        if !jvm.contains("server.tomcat.threads.max") {
            push_opt(&mut jvm, "-Dserver.tomcat.threads.max=20");
        }
        if !jvm.contains("server.tomcat.threads.min-spare") {
            push_opt(&mut jvm, "-Dserver.tomcat.threads.min-spare=2");
        }
    }
    if s.jdwp_port > 0 && !jvm.contains("jdwp") {
        // NOTE: 默认仅绑定回环地址 127.0.0.1，避免无鉴权 JDWP 暴露到局域网导致远程代码执行
        push_opt(
            &mut jvm,
            &format!(
                "-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:{}",
                s.jdwp_port
            ),
        );
    }
    jvm
}

/// 根据服务配置拼装最终可执行的启动命令（JAR 模式自动解析通配符，兼容 Windows）
pub fn compose_run_command(s: &LocalService, work_dir: &Path) -> Result<String, String> {
    let mode = s.run_mode.trim();
    let custom_cmd = s.run_command.trim();
    let profile = s.spring_profile.trim();
    let jvm = compose_jvm_args(s);

    match mode {
        "maven" => {
            let mut cmd = if !custom_cmd.is_empty() {
                custom_cmd.to_string()
            } else if !s.module_path.trim().is_empty() {
                format!("mvn spring-boot:run -pl {}", s.module_path.trim())
            } else {
                "mvn spring-boot:run".to_string()
            };
            if !profile.is_empty() && !cmd.contains("spring-boot.run.profiles") {
                cmd.push_str(&format!(" -Dspring-boot.run.profiles={profile}"));
            }
            if !jvm.is_empty() && !cmd.contains("spring-boot.run.jvmArguments") {
                cmd.push_str(&format!(" -Dspring-boot.run.jvmArguments=\"{jvm}\""));
            }
            Ok(cmd)
        }
        "jar" => {
            if custom_cmd.starts_with("java ") || custom_cmd.starts_with("\"java\"") {
                return Ok(custom_cmd.to_string());
            }
            let raw_jar = if !custom_cmd.is_empty() {
                custom_cmd.to_string()
            } else if !s.module_path.trim().is_empty() {
                format!("{}/target/*.jar", s.module_path.trim())
            } else {
                "target/*.jar".to_string()
            };
            let resolved_jar = resolve_jar_path(work_dir, &raw_jar)?;
            let mut parts = vec!["java".to_string()];
            if !jvm.is_empty() {
                parts.push(jvm);
            }
            parts.push("-jar".into());
            parts.push(format!("\"{resolved_jar}\""));
            if !profile.is_empty() {
                parts.push(format!("--spring.profiles.active={profile}"));
            }
            Ok(parts.join(" "))
        }
        _ => Ok(custom_cmd.to_string()),
    }
}

/// 解析 JAR 路径（支持 target/*.jar 通配符，自动排除 original/sources/javadoc 包）
fn resolve_jar_path(work_dir: &Path, pattern: &str) -> Result<String, String> {
    if !pattern.contains('*') && !pattern.contains('?') {
        return Ok(pattern.to_string());
    }
    let full_pattern = if Path::new(pattern).is_absolute() {
        pattern.to_string()
    } else {
        work_dir.join(pattern).to_string_lossy().into_owned()
    };
    let mut candidates: Vec<PathBuf> = glob::glob(&full_pattern)
        .map_err(|e| format!("JAR 路径通配符无效「{pattern}」: {e}"))?
        .filter_map(Result::ok)
        .filter(|p| {
            let name = p
                .file_name()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            p.is_file()
                && name.ends_with(".jar")
                && !name.ends_with("-sources.jar")
                && !name.ends_with("-javadoc.jar")
                && !name.starts_with("original-")
        })
        .collect();
    if candidates.is_empty() {
        return Err(format!(
            "未找到匹配的 JAR 文件（{pattern}），请先点击「↻ 编译并重启」打包产物"
        ));
    }
    // 优先选择最新修改的 JAR
    candidates.sort_by_key(|p| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
    });
    Ok(candidates.pop().unwrap().to_string_lossy().into_owned())
}

/// 判断环境变量名是否属于动态库/代码注入类高危变量
fn is_blocked_env_key(key: &str) -> bool {
    let upper = key.trim().to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "LD_PRELOAD" | "LD_AUDIT" | "DYLD_INSERT_LIBRARIES" | "DYLD_FRAMEWORK_PATH"
    )
}

fn parse_env_vars(raw: &str) -> Vec<(String, String)> {
    raw.lines()
        .filter_map(|line| {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                return None;
            }
            let (k, v) = l.split_once('=')?;
            let k = k.trim();
            if k.is_empty() || is_blocked_env_key(k) {
                return None;
            }
            Some((k.to_string(), v.trim().to_string()))
        })
        .collect()
}

fn build_local_command(dir: &Path, cmd: &str, envs: &[(String, String)]) -> std::io::Result<Command> {
    #[cfg(windows)]
    let mut command = {
        let mut c = Command::new("cmd");
        c.raw_arg(format!("/C \"{cmd}\""));
        // 避免 Windows 弹出控制台黑框
        c.creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(not(windows))]
    let mut command = {
        #[cfg(target_os = "macos")]
        let mut c = {
            let project_dir = std::path::absolute(dir)?;
            let mut c = Command::new("/bin/zsh");
            c.args([
                "-ilc",
                "builtin cd -q -- \"$2\" && exec /bin/sh -c \"$1\"",
                "yunsuo-run",
                cmd,
            ])
            .arg(project_dir);
            c
        };
        #[cfg(not(target_os = "macos"))]
        let mut c = {
            let mut c = Command::new("sh");
            c.args(["-c", cmd]);
            c
        };
        c.process_group(0);
        c
    };
    command.current_dir(dir);
    for (k, v) in envs {
        command.env(k, v);
    }
    Ok(command)
}

async fn pump_local(
    reader: impl tokio::io::AsyncRead + Unpin,
    is_stderr: bool,
    cancel: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<(String, bool)>,
) -> Result<(), String> {
    use tokio::io::AsyncReadExt;
    const MAX_LOCAL_LINE_BYTES: u64 = 64 * 1024;
    let mut reader = BufReader::new(reader);
    let mut buf: Vec<u8> = Vec::new();
    loop {
        buf.clear();
        let mut limited = (&mut reader).take(MAX_LOCAL_LINE_BYTES);
        let n = tokio::select! {
            r = limited.read_until(b'\n', &mut buf) => r.map_err(|e| e.to_string())?,
            _ = tokio::time::sleep(std::time::Duration::from_millis(120)) => {
                if cancel.load(Ordering::Relaxed) { return Ok(()); }
                continue;
            }
        };
        if n == 0 {
            return Ok(());
        }
        let line = builder::decode_line(&buf);
        if !line.is_empty() {
            let _ = tx.send((line, is_stderr));
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
    }
}

/// 若用户未显式配置 MAVEN_OPTS，自动注入轻量内存上限，避免 Maven 自身占用 260MB+ 内存
fn inject_default_maven_opts(envs: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = envs.to_vec();
    let has_in_cfg = out
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("MAVEN_OPTS"));
    let has_in_sys = std::env::var("MAVEN_OPTS")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);
    if !has_in_cfg && !has_in_sys {
        out.push(("MAVEN_OPTS".to_string(), DEFAULT_MAVEN_OPTS.to_string()));
    }
    out
}

/// 将 JVM 参数字符串按空白拆分为独立参数（支持单/双引号包裹的含空格参数）
fn split_jvm_args(raw: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in raw.chars() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
            }
            Some(_) => cur.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
            }
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        args.push(cur);
    }
    args
}

struct DirectJavaLaunch {
    java_exe: PathBuf,
    work_dir: PathBuf,
    args: Vec<String>,
    main_class: String,
    jvm_summary: String,
}

enum DirectPrepError {
    Failed {
        code: Option<i32>,
        message: String,
        diag: FailureHints,
    },
    Fallback(String),
}

/// 探测本机 Java 可执行文件及其主版本号（结果全局缓存）
fn resolve_java_executable() -> Option<(PathBuf, u32)> {
    JAVA_INFO_CACHE
        .get_or_init(|| {
            #[cfg(windows)]
            const JAVA_BIN: &str = "java.exe";
            #[cfg(not(windows))]
            const JAVA_BIN: &str = "java";

            let mut candidates: Vec<PathBuf> = Vec::new();
            if let Ok(home) = std::env::var("JAVA_HOME") {
                let trimmed = home.trim().trim_matches('"');
                if !trimmed.is_empty() {
                    candidates.push(PathBuf::from(trimmed).join("bin").join(JAVA_BIN));
                }
            }
            // PATH 中的 java
            if let Some(in_path) = locate_java_in_path() {
                candidates.push(in_path);
            }
            // 扫描常见 JDK 安装目录（如 IDEA ~/.jdks）
            candidates.extend(scan_jdk_executables(JAVA_BIN));

            for exe in candidates {
                if !exe.is_file() {
                    continue;
                }
                if let Some(major) = probe_java_major_version(&exe) {
                    return Some((exe, major));
                }
            }
            None
        })
        .clone()
}

fn locate_java_in_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let out = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("where.exe")
            .arg("java")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?
    };
    #[cfg(not(windows))]
    let out = std::process::Command::new("which").arg("java").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = builder::decode_line(&out.stdout);
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(PathBuf::from)
}

fn scan_jdk_executables(java_bin: &str) -> Vec<PathBuf> {
    #[cfg(windows)]
    let roots: Vec<PathBuf> = {
        let user = std::env::var("USERPROFILE").unwrap_or_default();
        vec![
            PathBuf::from(format!(r"{user}\.jdks")),
            PathBuf::from(r"C:\Program Files\Java"),
            PathBuf::from(r"C:\Program Files\Eclipse Adoptium"),
            PathBuf::from(r"C:\Program Files\Zulu"),
            PathBuf::from(r"C:\Program Files\Microsoft"),
            PathBuf::from(r"C:\Program Files\Amazon Corretto"),
            PathBuf::from(r"D:\Java"),
        ]
    };
    #[cfg(not(windows))]
    let roots: Vec<PathBuf> = {
        let home = std::env::var("HOME").unwrap_or_default();
        vec![
            PathBuf::from(format!("{home}/.jdks")),
            PathBuf::from(format!("{home}/.sdkman/candidates/java")),
            PathBuf::from(format!("{home}/.jenv/versions")),
            PathBuf::from(format!("{home}/Library/Java/JavaVirtualMachines")),
            PathBuf::from("/Library/Java/JavaVirtualMachines"),
            PathBuf::from("/opt/homebrew/opt"),
            PathBuf::from("/usr/local/opt"),
            PathBuf::from("/usr/lib/jvm"),
        ]
    };
    let mut found = Vec::new();
    for root in roots {
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in rd.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            for cand in [
                dir.join("bin").join(java_bin),
                dir.join("Contents").join("Home").join("bin").join(java_bin),
                dir.join("libexec")
                    .join("openjdk.jdk")
                    .join("Contents")
                    .join("Home")
                    .join("bin")
                    .join(java_bin),
            ] {
                if cand.is_file() {
                    found.push(cand);
                }
            }
        }
    }
    found
}

fn probe_java_major_version(exe: &Path) -> Option<u32> {
    #[cfg(windows)]
    let out = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new(exe)
            .arg("-version")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?
    };
    #[cfg(not(windows))]
    let out = std::process::Command::new(exe)
        .arg("-version")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    parse_java_major_version(&combined)
}

/// 从 `java -version` 输出解析主版本号（1.8.0 -> 8，17.0.20 -> 17，21.0.2 -> 21）
fn parse_java_major_version(output: &str) -> Option<u32> {
    for line in output.lines() {
        if let Some(start) = line.find('"') {
            let rest = &line[start + 1..];
            if let Some(end) = rest.find('"') {
                let ver = &rest[..end];
                let mut parts = ver.split('.');
                let first = parts.next()?.parse::<u32>().ok()?;
                if first == 1 {
                    return parts.next().and_then(|s| s.parse::<u32>().ok());
                }
                return Some(first);
            }
        }
    }
    None
}

/// 从模块 pom.xml 或 src/main/java 中识别 Spring Boot 启动主类（全限定类名）
fn detect_spring_boot_main_class(mod_dir: &Path) -> Option<String> {
    // 1. 优先读取 pom.xml 中的 <start-class> 或 <mainClass>
    if let Ok(pom_raw) = std::fs::read_to_string(mod_dir.join("pom.xml")) {
        let pom = strip_xml_comments(&pom_raw);
        for tag in ["start-class", "mainClass"] {
            let open = format!("<{tag}>");
            let close = format!("</{tag}>");
            if let Some(s) = pom.find(&open) {
                let rest = &pom[s + open.len()..];
                if let Some(e) = rest.find(&close) {
                    let val = rest[..e].trim();
                    if !val.is_empty() && !val.contains("${") && val.contains('.') {
                        return Some(val.to_string());
                    }
                }
            }
        }
    }

    // 2. 扫描 src/main/java 中带 @SpringBootApplication 且含 main 方法的类
    let java_root = mod_dir.join("src").join("main").join("java");
    if !java_root.is_dir() {
        return None;
    }
    let mut candidates: Vec<(usize, String)> = Vec::new();
    let mut stack = vec![(java_root.clone(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 12 {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push((path, depth + 1));
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("java") {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            if !content.contains("@SpringBootApplication")
                && !content.contains("@EnableAutoConfiguration")
            {
                continue;
            }
            if !content.contains("static void main") {
                continue;
            }
            if let Some(fqcn) = extract_java_fqcn(&content, &path) {
                candidates.push((depth, fqcn));
            }
        }
    }
    if candidates.is_empty() {
        return None;
    }
    // 优先层级更浅、且名称以 Application / App 结尾的主类
    candidates.sort_by_key(|(depth, fqcn)| {
        let bonus = if fqcn.ends_with("Application") || fqcn.ends_with("App") {
            0usize
        } else {
            1usize
        };
        (bonus, *depth, fqcn.len())
    });
    Some(candidates.remove(0).1)
}

fn extract_java_fqcn(content: &str, file_path: &Path) -> Option<String> {
    let mut pkg: Option<String> = None;
    let mut class_name: Option<String> = None;
    for line in content.lines() {
        let t = line.trim();
        if t.starts_with("//") || t.starts_with('*') || t.starts_with("/*") {
            continue;
        }
        if pkg.is_none() {
            if let Some(rest) = t.strip_prefix("package ") {
                let p = rest.split(';').next().unwrap_or("").trim();
                if !p.is_empty() {
                    pkg = Some(p.to_string());
                }
            }
        }
        if class_name.is_none() && t.contains("class ") {
            if let Some(idx) = t.find("class ") {
                let after = t[idx + 6..].trim_start();
                let ident: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$')
                    .collect();
                if !ident.is_empty() {
                    class_name = Some(ident);
                }
            }
        }
        if pkg.is_some() && class_name.is_some() {
            break;
        }
    }
    let cls = class_name.or_else(|| {
        file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(ToString::to_string)
    })?;
    Some(match pkg {
        Some(p) => format!("{p}.{cls}"),
        None => cls,
    })
}

fn latest_mtime_in_dir(root: &Path) -> Option<SystemTime> {
    if !root.is_dir() {
        return None;
    }
    let mut latest: Option<SystemTime> = None;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(meta) = entry.metadata() {
                if let Ok(mt) = meta.modified() {
                    if latest.map(|cur| mt > cur).unwrap_or(true) {
                        latest = Some(mt);
                    }
                }
            }
        }
    }
    latest
}

fn file_mtime_stamp(path: &Path) -> String {
    match std::fs::metadata(path) {
        Ok(m) => {
            let secs = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            format!("{}:{secs}", m.len())
        }
        Err(_) => "missing".into(),
    }
}

fn compute_pom_fingerprint(work_dir: &Path, mod_dir: &Path) -> String {
    let root_pom = file_mtime_stamp(&work_dir.join("pom.xml"));
    if work_dir == mod_dir {
        root_pom
    } else {
        format!("{root_pom}|{}", file_mtime_stamp(&mod_dir.join("pom.xml")))
    }
}

/// 按需运行短生命周期 Maven（增量编译 + 缓存 runtime classpath），执行完即释放 Maven JVM 内存
#[allow(clippy::too_many_arguments)]
async fn prepare_direct_maven_artifacts(
    work_dir: &Path,
    mod_dir: &Path,
    service: &LocalService,
    clean_target: bool,
    ran_pre_build: bool,
    maven_setting: &str,
    maven_env_pairs: &[(String, String)],
    inner: &Arc<Mutex<HashMap<i64, ServiceRuntime>>>,
    app: &AppHandle,
    generation: u64,
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
) -> Result<PathBuf, DirectPrepError> {
    let target_dir = mod_dir.join("target");
    let classes_dir = target_dir.join("classes");
    let cp_file = target_dir.join(".yunsuo-classpath.txt");
    let stamp_file = target_dir.join(".yunsuo-cp.stamp");
    let compile_stamp = target_dir.join(".yunsuo-compile.stamp");

    let pom_fp = compute_pom_fingerprint(work_dir, mod_dir);
    let cached_fp = std::fs::read_to_string(&stamp_file).unwrap_or_default();
    let cp_valid = cp_file.is_file()
        && std::fs::metadata(&cp_file).map(|m| m.len() > 0).unwrap_or(false)
        && cached_fp.trim() == pom_fp;

    let needs_cp = clean_target || ran_pre_build || !cp_valid;

    let needs_compile = if ran_pre_build && classes_dir.is_dir() {
        false
    } else if clean_target || !classes_dir.is_dir() {
        true
    } else {
        let src_latest = latest_mtime_in_dir(&mod_dir.join("src").join("main"));
        let built_time = std::fs::metadata(&compile_stamp)
            .and_then(|m| m.modified())
            .ok()
            .or_else(|| latest_mtime_in_dir(&classes_dir));
        match (src_latest, built_time) {
            (Some(s), Some(b)) => s > b,
            (Some(_), None) => true,
            _ => false,
        }
    };

    if !needs_compile && !needs_cp {
        push_log(
            inner,
            app,
            service.id,
            generation,
            "▶ 检测到源码与依赖无变更，命中直启缓存（跳过 Maven，零常驻开销）".into(),
            "info",
        );
        return Ok(cp_file);
    }

    let _ = std::fs::create_dir_all(&target_dir);
    let mod_flag = if service.module_path.trim().is_empty() {
        String::new()
    } else {
        format!(" -pl {}", service.module_path.trim())
    };
    let cp_file_norm = cp_file.to_string_lossy().replace('\\', "/");

    let raw_prep_cmd = match (needs_compile, needs_cp) {
        (true, true) => format!(
            "mvn compile dependency:build-classpath{mod_flag} -DincludeScope=runtime -Dmdep.outputFile=\"{cp_file_norm}\""
        ),
        (true, false) => format!("mvn compile{mod_flag}"),
        (false, true) => format!(
            "mvn dependency:build-classpath{mod_flag} -DincludeScope=runtime -Dmdep.outputFile=\"{cp_file_norm}\""
        ),
        (false, false) => unreachable!(),
    };

    let prepared = match builder::prepare_command(&raw_prep_cmd, maven_setting) {
        Ok((c, resolved)) => {
            if let Some(p) = resolved {
                push_log(inner, app, service.id, generation, format!("▶ 使用 Maven: {p}"), "info");
            }
            c
        }
        Err(e) => return Err(DirectPrepError::Fallback(e)),
    };

    let action_desc = match (needs_compile, needs_cp) {
        (true, true) => "编译并解析依赖（完成后自动释放 Maven 进程）",
        (true, false) => "增量编译（完成后自动释放 Maven 进程）",
        (false, true) => "解析运行依赖（完成后自动释放 Maven 进程）",
        _ => "",
    };
    update_state(inner, app, service.id, generation, |s| {
        s.status = "building".into();
        s.message = Some(action_desc.into());
    });
    push_log(
        inner,
        app,
        service.id,
        generation,
        format!("▶ {action_desc}"),
        "info",
    );

    let diag_flags = Arc::new(Mutex::new(FailureHints::default()));
    let diag_for_line = diag_flags.clone();
    let res = run_process_streaming(
        work_dir,
        &prepared,
        maven_env_pairs,
        cancel,
        child_pid,
        |pid| {
            update_state(inner, app, service.id, generation, |s| {
                s.pid = Some(pid);
            });
        },
        |batch| {
            let ts = Local::now().format("%H:%M:%S").to_string();
            let mut entries = Vec::with_capacity(batch.len());
            {
                let mut diag = diag_for_line.lock().unwrap();
                for (line, is_err) in batch {
                    let clean = strip_ansi(&line);
                    let level = classify_log_level(&clean, is_err).to_string();
                    diag.inspect(&clean);
                    entries.push(LocalLogLine {
                        ts: ts.clone(),
                        text: clean,
                        level,
                    });
                }
            }
            push_log_batch(inner, app, service.id, generation, entries);
        },
    )
    .await;

    match res {
        Ok(0) => {
            if needs_compile {
                let _ = std::fs::write(&compile_stamp, "ok");
            }
            if needs_cp {
                if !cp_file.is_file() {
                    return Err(DirectPrepError::Fallback("未生成 classpath 文件".into()));
                }
                let _ = std::fs::write(&stamp_file, &pom_fp);
            }
            Ok(cp_file)
        }
        Ok(code) => {
            let diag = std::mem::take(&mut *diag_flags.lock().unwrap());
            Err(DirectPrepError::Failed {
                code: Some(code),
                message: format!("Maven 预处理失败（退出码 {code}）"),
                diag,
            })
        }
        Err(e) => {
            let diag = std::mem::take(&mut *diag_flags.lock().unwrap());
            Err(DirectPrepError::Failed {
                code: None,
                message: e,
                diag,
            })
        }
    }
}

/// 生成 @argfile 并拼装直接启动参数，避免 Windows 命令行超长限制
fn build_direct_java_launch(
    java_exe: &Path,
    mod_dir: &Path,
    cp_file: &Path,
    main_class: &str,
    service: &LocalService,
) -> Result<DirectJavaLaunch, String> {
    let target_dir = mod_dir.join("target");
    let classes_dir = target_dir.join("classes");
    let raw_cp = std::fs::read_to_string(cp_file)
        .map_err(|e| format!("读取 classpath 缓存失败: {e}"))?;
    let trimmed_cp = raw_cp.trim();

    #[cfg(windows)]
    const CP_SEP: &str = ";";
    #[cfg(not(windows))]
    const CP_SEP: &str = ":";

    // Java @argfile 中反斜杠具有转义语义，统一转为正斜杠最安全且跨平台兼容
    let classes_norm = classes_dir.to_string_lossy().replace('\\', "/");
    let cp_norm = trimmed_cp.replace('\\', "/");
    let full_cp = if cp_norm.is_empty() {
        classes_norm
    } else {
        format!("{classes_norm}{CP_SEP}{cp_norm}")
    };
    let escaped_cp = full_cp.replace('"', "\\\"");
    let argfile_path = target_dir.join(".yunsuo-run.argfile");
    std::fs::write(&argfile_path, format!("-cp\n\"{escaped_cp}\"\n"))
        .map_err(|e| format!("写入 Java argfile 失败: {e}"))?;

    let jvm_summary = compose_jvm_args(service);
    let mut args = split_jvm_args(&jvm_summary);
    args.push(format!("@{}", argfile_path.to_string_lossy()));
    args.push(main_class.to_string());
    let profile = service.spring_profile.trim();
    if !profile.is_empty() {
        args.push(format!("--spring.profiles.active={profile}"));
    }

    Ok(DirectJavaLaunch {
        java_exe: java_exe.to_path_buf(),
        work_dir: mod_dir.to_path_buf(),
        args,
        main_class: main_class.to_string(),
        jvm_summary,
    })
}

async fn run_direct_process_streaming(
    dir: &Path,
    program: &Path,
    args: &[String],
    envs: &[(String, String)],
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
    on_pid: impl FnOnce(u32),
    on_batch: impl FnMut(Vec<(String, bool)>),
) -> Result<i32, String> {
    let mut command = Command::new(program);
    command.args(args).current_dir(dir);
    #[cfg(windows)]
    {
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        command.process_group(0);
    }
    for (k, v) in envs {
        command.env(k, v);
    }
    let child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("无法启动进程「{}」: {e}", program.display()))?;

    stream_child_process(child, cancel, child_pid, on_pid, on_batch).await
}

async fn run_process_streaming(
    dir: &Path,
    cmd: &str,
    envs: &[(String, String)],
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
    on_pid: impl FnOnce(u32),
    on_batch: impl FnMut(Vec<(String, bool)>),
) -> Result<i32, String> {
    let child = build_local_command(dir, cmd, envs)
        .and_then(|mut command| {
            command
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .spawn()
        })
        .map_err(|e| format!("无法启动命令「{cmd}」: {e}"))?;

    stream_child_process(child, cancel, child_pid, on_pid, on_batch).await
}

async fn stream_child_process(
    mut child: tokio::process::Child,
    cancel: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<u32>>>,
    on_pid: impl FnOnce(u32),
    mut on_batch: impl FnMut(Vec<(String, bool)>),
) -> Result<i32, String> {

    if let Some(pid) = child.id() {
        *child_pid.lock().unwrap() = Some(pid);
        on_pid(pid);
    }
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();

    let (tx, mut rx) = mpsc::unbounded_channel::<(String, bool)>();
    let tx2 = tx.clone();
    let cancel2 = cancel.clone();
    // 60ms 时间片或满 80 行合并推送，大幅降低多微服务并发启动时的 IPC 与前端渲染开销
    let drain = async {
        let mut batch: Vec<(String, bool)> = Vec::with_capacity(64);
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(60));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                item = rx.recv() => {
                    match item {
                        Some(pair) => {
                            batch.push(pair);
                            if batch.len() >= 80 {
                                on_batch(std::mem::take(&mut batch));
                            }
                        }
                        None => {
                            if !batch.is_empty() {
                                on_batch(std::mem::take(&mut batch));
                            }
                            break;
                        }
                    }
                }
                _ = tick.tick() => {
                    if !batch.is_empty() {
                        on_batch(std::mem::take(&mut batch));
                    }
                }
            }
        }
    };
    let (r1, r2, _) = tokio::join!(
        pump_local(stdout, false, cancel.clone(), tx),
        pump_local(stderr, true, cancel2, tx2),
        drain
    );

    if cancel.load(Ordering::Relaxed) {
        if let Some(pid) = child.id() {
            kill_tree_quiet(pid);
        }
        let _ = child.wait().await;
        *child_pid.lock().unwrap() = None;
        return Err("已停止".into());
    }

    r1?;
    r2?;
    let status = child.wait().await.map_err(|e| e.to_string())?;
    *child_pid.lock().unwrap() = None;
    Ok(status.code().unwrap_or(-1))
}

/// 整理云梭主进程及其所有 WebView2 子进程的物理工作集（用于窗口隐藏到托盘时自动瘦身）。
/// 会自动排除 `excluded_root_pids` 及其后代进程树，避免影响正在运行的本地服务。
pub fn trim_app_process_tree(excluded_root_pids: &[u32]) -> usize {
    #[cfg(windows)]
    {
        use std::collections::HashSet;
        let parent_map = snapshot_process_parents_win();
        let mut excluded: HashSet<u32> = HashSet::new();
        for &root in excluded_root_pids {
            for pid in collect_descendant_pids(root, &parent_map) {
                excluded.insert(pid);
            }
        }
        let pids = collect_descendant_pids(std::process::id(), &parent_map);
        let mut count = 0usize;
        for pid in pids {
            if excluded.contains(&pid) {
                continue;
            }
            if trim_process_working_set(pid) {
                count += 1;
            }
        }
        count
    }
    #[cfg(not(windows))]
    {
        let _ = excluded_root_pids;
        0
    }
}

/// 查询指定根 PID 列表（含各自整棵子进程树）的物理内存总占用（MB）
fn query_process_tree_memory_mb(root_pids: &[u32]) -> HashMap<u32, u64> {
    if root_pids.is_empty() {
        return HashMap::new();
    }
    #[cfg(windows)]
    {
        let parent_map = snapshot_process_parents_win();
        let mut out = HashMap::new();
        for &root in root_pids {
            let tree = collect_descendant_pids(root, &parent_map);
            let total_kb: u64 = tree.into_iter().filter_map(get_process_working_set_kb_win).sum();
            if total_kb > 0 {
                out.insert(root, (total_kb + 512) / 1024);
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        // NOTE: 一次采集全量进程父子关系与 RSS，复用 collect_descendant_pids 统计整棵子进程树内存
        let Ok(out) = std::process::Command::new("ps")
            .args(["-eo", "pid=,ppid=,rss="])
            .output()
        else {
            return HashMap::new();
        };
        if !out.status.success() {
            return HashMap::new();
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut parent_map: HashMap<u32, u32> = HashMap::new();
        let mut rss_map: HashMap<u32, u64> = HashMap::new();
        for line in text.lines() {
            let mut cols = line.split_whitespace();
            if let (Some(p), Some(pp), Some(kb)) = (cols.next(), cols.next(), cols.next()) {
                if let (Ok(pid), Ok(ppid), Ok(rss_kb)) =
                    (p.parse::<u32>(), pp.parse::<u32>(), kb.parse::<u64>())
                {
                    parent_map.insert(pid, ppid);
                    rss_map.insert(pid, rss_kb);
                }
            }
        }
        let mut map = HashMap::new();
        for &root in root_pids {
            if !rss_map.contains_key(&root) {
                continue;
            }
            let tree = collect_descendant_pids(root, &parent_map);
            let total_kb: u64 = tree.into_iter().filter_map(|p| rss_map.get(&p).copied()).sum();
            if total_kb > 0 {
                map.insert(root, (total_kb + 512) / 1024);
            }
        }
        map
    }
}

/// 根据 `(pid -> parent_pid)` 映射表收集以 `root_pid` 为根的整棵进程树（含自身）
fn collect_descendant_pids(root_pid: u32, parent_map: &HashMap<u32, u32>) -> Vec<u32> {
    let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&pid, &ppid) in parent_map {
        if pid != ppid {
            children_map.entry(ppid).or_default().push(pid);
        }
    }
    let mut result = Vec::new();
    let mut stack = vec![root_pid];
    while let Some(cur) = stack.pop() {
        if result.contains(&cur) {
            continue;
        }
        result.push(cur);
        if let Some(kids) = children_map.get(&cur) {
            for &kid in kids {
                stack.push(kid);
            }
        }
    }
    result
}

/// 整理指定根进程及其所有后代子进程的物理工作集，返回成功整理的进程数
fn trim_process_tree_working_set(root_pid: u32) -> usize {
    #[cfg(windows)]
    {
        let parent_map = snapshot_process_parents_win();
        let pids = collect_descendant_pids(root_pid, &parent_map);
        let mut count = 0usize;
        for pid in pids {
            if trim_process_working_set(pid) {
                count += 1;
            }
        }
        count
    }
    #[cfg(not(windows))]
    {
        let _ = root_pid;
        0
    }
}

/// 使用 Win32 `CreateToolhelp32Snapshot` 原生枚举系统进程父子关系（零外部子进程、毫秒级）
#[cfg(windows)]
fn snapshot_process_parents_win() -> HashMap<u32, u32> {
    const TH32CS_SNAPPROCESS: u32 = 0x00000002;
    const INVALID_HANDLE_VALUE: *mut std::ffi::c_void = -1isize as *mut std::ffi::c_void;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut std::ffi::c_void;
        fn Process32FirstW(snapshot: *mut std::ffi::c_void, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: *mut std::ffi::c_void, entry: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    let mut map = HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return map;
        }
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0u16; 260],
        };
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                map.insert(entry.th32_process_id, entry.th32_parent_process_id);
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    map
}

/// 使用 Win32 `K32GetProcessMemoryInfo` 原生查询单进程 WorkingSetSize（KB），免去拉起 tasklist.exe
#[cfg(windows)]
fn get_process_working_set_kb_win(pid: u32) -> Option<u64> {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_VM_READ: u32 = 0x0010;

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit_handle: i32, process_id: u32) -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut std::ffi::c_void,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut counters = ProcessMemoryCounters {
            cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        let ok = K32GetProcessMemoryInfo(handle, &mut counters, counters.cb) != 0;
        let _ = CloseHandle(handle);
        if ok {
            Some((counters.working_set_size as u64) / 1024)
        } else {
            None
        }
    }
}

/// 通过 Windows 原生 Win32 API (`SetProcessWorkingSetSize(-1, -1)`) 整理目标进程物理工作集，
/// 将启动期一次性使用的冷内存页归还给操作系统物理内存池（不影响进程运行，热页按需毫秒级换回）
#[cfg(windows)]
fn trim_process_working_set(pid: u32) -> bool {
    const PROCESS_SET_QUOTA: u32 = 0x0100;
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit_handle: i32, process_id: u32) -> *mut std::ffi::c_void;
        fn SetProcessWorkingSetSize(
            process: *mut std::ffi::c_void,
            min_size: usize,
            max_size: usize,
        ) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    unsafe {
        let handle = OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let ok = SetProcessWorkingSetSize(handle, usize::MAX, usize::MAX) != 0;
        let _ = CloseHandle(handle);
        ok
    }
}

#[cfg(not(windows))]
fn trim_process_working_set(_pid: u32) -> bool {
    false
}

fn kill_tree_quiet(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        builder::kill_tree(pid);
    }
}

/// 去除终端 ANSI 转义序列（颜色码）
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for nc in chars.by_ref() {
                if ('@'..='~').contains(&nc) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn classify_log_level(line: &str, is_stderr: bool) -> &'static str {
    let upper = line.to_uppercase();
    if upper.contains(" ERROR ")
        || upper.contains("[ERROR]")
        || upper.starts_with("ERROR")
        || upper.contains("EXCEPTION")
        || upper.contains("CAUSED BY:")
        || upper.contains("BUILD FAILURE")
    {
        return "error";
    }
    if upper.contains(" WARN ") || upper.contains("[WARN]") || upper.contains("[WARNING]") {
        return "warn";
    }
    if line.contains("Started ") && line.contains(" seconds")
        || line.contains("BUILD SUCCESS")
        || line.contains("Tomcat started on port")
        || line.contains("Netty started on port")
    {
        return "ok";
    }
    if is_stderr {
        "stderr"
    } else {
        "stdout"
    }
}

/// 从 Spring Boot / Vite / Uvicorn 等明确启动就绪行中提取监听端口（避免误抓 Nacos/Redis 等 URL）
fn detect_started_port(line: &str) -> Option<u16> {
    for marker in [
        "Tomcat started on port(s): ",
        "Tomcat started on port ",
        "Netty started on port(s): ",
        "Netty started on port ",
        "Undertow started on port(s): ",
        "Undertow started on port ",
        "Jetty started on port(s): ",
        "Jetty started on port ",
        "Local:   http://localhost:",
        "Local:   http://127.0.0.1:",
        "Uvicorn running on http://127.0.0.1:",
        "Uvicorn running on http://0.0.0.0:",
    ] {
        if let Some(idx) = line.find(marker) {
            let rest = &line[idx + marker.len()..];
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(p) = digits.parse::<u16>() {
                if p > 0 {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn detect_app_ready(line: &str) -> bool {
    (line.contains("Started ") && line.contains(" seconds"))
        || line.contains("Local:   http://")
        || line.contains("Uvicorn running on")
}

/// 进程异常退出时的智能诊断提示，将晦涩的 Maven/Java 报错翻译成人话指引
#[derive(Default)]
struct FailureHints {
    missing_dep: bool,
    port_in_use: bool,
    conn_refused: bool,
    app_failed: bool,
    compile_error: bool,
    saw_mapper_xml_error: bool,
    saw_class_not_found: bool,
    saw_target_classes_path: bool,
}

impl FailureHints {
    fn inspect(&mut self, line: &str) {
        if line.contains("Could not resolve dependencies for project")
            || line.contains("DependencyResolutionException")
        {
            self.missing_dep = true;
        }
        if line.contains("Address already in use")
            || (line.contains("Port") && line.contains("was already in use"))
        {
            self.port_in_use = true;
        }
        if line.contains("Connection refused")
            || line.contains("Communications link failure")
            || line.contains("Unable to connect to Redis")
            || line.contains("Client not connected, current status:STARTING")
        {
            self.conn_refused = true;
        }
        if line.contains("APPLICATION FAILED TO START") {
            self.app_failed = true;
        }
        if line.contains("COMPILATION ERROR") {
            self.compile_error = true;
        }
        if line.contains("Error parsing Mapper XML")
            || line.contains("Could not resolve type alias")
        {
            self.saw_mapper_xml_error = true;
        }
        if line.contains("ClassNotFoundException")
            || line.contains("NoClassDefFoundError")
            || line.contains("NoSuchMethodError")
            || line.contains("IncompatibleClassChangeError")
        {
            self.saw_class_not_found = true;
        }
        if line.contains("target\\classes") || line.contains("target/classes") {
            self.saw_target_classes_path = true;
        }
    }

    fn is_stale_target(&self) -> bool {
        (self.saw_mapper_xml_error && self.saw_class_not_found)
            || (self.saw_target_classes_path
                && (self.saw_mapper_xml_error || self.saw_class_not_found))
    }

    fn summarize(
        &self,
        code: i32,
        has_build_cmd: bool,
        port: u16,
        stale_target: bool,
    ) -> (String, Option<String>) {
        if self.missing_dep {
            let action = if has_build_cmd {
                "请点击右上角「↻ 编译并重启」先编译安装依赖模块（-am）再启动"
            } else {
                "请先在父项目根目录执行 mvn install -DskipTests 安装公共依赖模块"
            };
            return (
                "缺少本地依赖模块".into(),
                Some(format!("检测到缺少同仓公共依赖模块（尚未安装到本地 Maven 仓库），{action}。")),
            );
        }
        if self.port_in_use {
            let port_tip = if port > 0 {
                format!("端口 {port} 已被占用，请点击右上角「释放端口」清理后再启动。")
            } else {
                "目标端口已被占用，请先结束占用进程或在配置中填写端口号以一键释放。".into()
            };
            return ("端口被占用".into(), Some(port_tip));
        }
        if stale_target {
            return (
                "疑似旧编译产物残留".into(),
                Some("检测到 target 目录可能存在旧编译产物或已删除的 Mapper/类残留，请点击右上角「清理并重启」清理 target 后重新启动。".into()),
            );
        }
        if self.compile_error {
            return (
                "代码编译错误".into(),
                Some("Java 编译未通过，请查看上方 ERROR 报错或点击「✦ 复制报错给 AI」修复。".into()),
            );
        }
        if self.conn_refused {
            return (
                "中间件连接失败".into(),
                Some("依赖的 Nacos / MySQL / Redis 等中间件连接失败，请确认对应服务已启动且网络可达。".into()),
            );
        }
        if self.app_failed {
            return (
                "Spring 启动失败".into(),
                Some("Spring 容器初始化失败，可点击「✦ 复制报错给 AI」快速定位具体原因。".into()),
            );
        }
        (format!("异常退出 (code {code})"), None)
    }
}

/// 定位 Maven 模块根目录；拒绝越界路径（如包含 `..`）防止误删工作目录外部文件
fn resolve_module_dir(work_dir: &Path, module_path: &str) -> Result<PathBuf, String> {
    let trimmed = module_path.trim().trim_matches(|c| c == '/' || c == '\\');
    if trimmed.is_empty() {
        return Ok(work_dir.to_path_buf());
    }
    let rel = Path::new(trimmed);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(format!("非法的模块路径: {module_path}"));
    }
    Ok(work_dir.join(rel))
}

/// 删除指定 Maven 模块的 target 目录，返回被删除的目录路径
fn clean_module_target(work_dir: &Path, module_path: &str) -> Result<Option<PathBuf>, String> {
    let mod_dir = resolve_module_dir(work_dir, module_path)?;
    let target_dir = mod_dir.join("target");
    if !target_dir.exists() {
        return Ok(None);
    }
    std::fs::remove_dir_all(&target_dir)
        .map_err(|e| format!("无法删除 {}: {e}", target_dir.display()))?;
    Ok(Some(target_dir))
}

/// 扫描 target/classes 中已从源码删除的孤儿资源文件（如 Mapper.xml / yml / properties），
/// 仅当 src/main/resources 与 src/main/java 中均不存在对应相对路径时才删除，避免误伤编译期产物
fn cleanup_orphan_target_resources(work_dir: &Path, module_path: &str) -> Vec<String> {
    let Ok(mod_dir) = resolve_module_dir(work_dir, module_path) else {
        return Vec::new();
    };
    let classes_dir = mod_dir.join("target").join("classes");
    if !classes_dir.is_dir() {
        return Vec::new();
    }
    let res_dir = mod_dir.join("src").join("main").join("resources");
    let java_dir = mod_dir.join("src").join("main").join("java");
    if !res_dir.is_dir() && !java_dir.is_dir() {
        return Vec::new();
    }
    let mut removed = Vec::new();
    let mut stack = vec![classes_dir.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(rel) = path.strip_prefix(&classes_dir) else {
                continue;
            };
            // 跳过 META-INF 等编译器/插件自动生成目录
            if rel
                .components()
                .next()
                .and_then(|c| c.as_os_str().to_str())
                .map(|s| s.eq_ignore_ascii_case("META-INF"))
                .unwrap_or(false)
            {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if !matches!(ext.as_str(), "xml" | "yml" | "yaml" | "properties") {
                continue;
            }
            if !res_dir.join(rel).exists() && !java_dir.join(rel).exists() {
                if std::fs::remove_file(&path).is_ok() {
                    removed.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    removed
}

/// 读取工作目录所属 Git 仓库的 HEAD 指纹（分支引用 + commit hash），纯文件读取不启动外部进程
fn read_git_head_fingerprint(work_dir: &Path) -> Option<String> {
    let mut cur = Some(work_dir);
    let mut git_dir = None;
    for _ in 0..4 {
        let dir = cur?;
        let candidate = dir.join(".git");
        if candidate.is_dir() {
            git_dir = Some(candidate);
            break;
        }
        // 兼容 git worktree：.git 为文件，内容形如 `gitdir: <path>`
        if candidate.is_file() {
            if let Ok(content) = std::fs::read_to_string(&candidate) {
                if let Some(rest) = content.trim().strip_prefix("gitdir:") {
                    let p = PathBuf::from(rest.trim());
                    let resolved = if p.is_absolute() { p } else { dir.join(p) };
                    if resolved.is_dir() {
                        git_dir = Some(resolved);
                        break;
                    }
                }
            }
        }
        cur = dir.parent();
    }
    let git_dir = git_dir?;
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(ref_path) = head.strip_prefix("ref:") {
        let ref_rel = ref_path.trim();
        if let Ok(hash) = std::fs::read_to_string(git_dir.join(ref_rel)) {
            return Some(format!("{ref_rel}:{}", hash.trim()));
        }
        // packed-refs 兜底
        if let Ok(packed) = std::fs::read_to_string(git_dir.join("packed-refs")) {
            for line in packed.lines() {
                let l = line.trim();
                if l.is_empty() || l.starts_with('#') || l.starts_with('^') {
                    continue;
                }
                if let Some((hash, name)) = l.split_once(' ') {
                    if name.trim() == ref_rel {
                        return Some(format!("{ref_rel}:{}", hash.trim()));
                    }
                }
            }
        }
        return Some(ref_rel.to_string());
    }
    Some(head.to_string())
}

/// 检测本机端口是否已被占用（同时探测 IPv4 127.0.0.1 与 IPv6 ::1，兼容 macOS 双栈绑定）
pub fn is_port_in_use(port: u16) -> bool {
    if TcpListener::bind(("127.0.0.1", port)).is_err() {
        return true;
    }
    // 若系统支持 IPv6 回环且被占用，同样视为端口占用（忽略不支持 IPv6 的 EADDRNOTAVAIL/EAFNOSUPPORT）
    if let Err(e) = TcpListener::bind(("::1", port)) {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            return true;
        }
    }
    false
}

/// 清理占用指定端口的本机进程，返回结束的 PID 数量
pub fn kill_port(port: u16) -> Result<usize, String> {
    if port == 0 {
        return Err("无效端口".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let output = std::process::Command::new("netstat")
            .args(["-ano", "-p", "tcp"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("执行 netstat 失败: {e}"))?;
        let text = builder::decode_line(&output.stdout);
        let needle = format!(":{port}");
        let self_pid = std::process::id();
        let mut pids = Vec::new();
        for line in text.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 5 && cols[1].ends_with(&needle) && cols[3].eq_ignore_ascii_case("LISTENING") {
                if let Ok(pid) = cols[4].parse::<u32>() {
                    // 排除系统空闲/内核进程（PID 0/4）以及云梭自身进程
                    if pid > 4 && pid != self_pid && !pids.contains(&pid) {
                        pids.push(pid);
                    }
                }
            }
        }
        for &pid in &pids {
            kill_tree_quiet(pid);
        }
        Ok(pids.len())
    }
    #[cfg(not(windows))]
    {
        // 仅匹配 LISTEN 状态的监听进程，避免误杀连接到该端口的浏览器或其他客户端进程
        let output = std::process::Command::new("lsof")
            .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"])
            .output()
            .map_err(|e| format!("执行 lsof 失败: {e}"))?;
        let text = String::from_utf8_lossy(&output.stdout);
        let self_pid = std::process::id();
        let mut count = 0;
        for line in text.lines() {
            if let Ok(pid) = line.trim().parse::<u32>() {
                if pid <= 1 || pid == self_pid {
                    continue;
                }
                // 先发送 SIGTERM 允许服务优雅关闭，超时后再 SIGKILL 兜底
                let pid_str = pid.to_string();
                let _ = std::process::Command::new("kill")
                    .args(["-TERM", &pid_str])
                    .status();
                let mut exited = false;
                for _ in 0..10 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    let alive = std::process::Command::new("kill")
                        .args(["-0", &pid_str])
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    if !alive {
                        exited = true;
                        break;
                    }
                }
                if !exited {
                    let _ = std::process::Command::new("kill")
                        .args(["-KILL", &pid_str])
                        .status();
                }
                count += 1;
            }
        }
        Ok(count)
    }
}

/// 扫描 Maven 多模块父目录，递归识别所有子模块及可启动的 Spring Boot 微服务
pub fn scan_maven_modules(root_dir: &str) -> Result<Vec<ScannedMavenModule>, String> {
    let root = Path::new(root_dir.trim());
    if !root.is_dir() {
        return Err(format!("目录不存在: {root_dir}"));
    }
    let root_pom = root.join("pom.xml");
    if !root_pom.is_file() {
        return Err("所选目录下未找到 pom.xml，请选择 Maven 父项目根目录".into());
    }

    let mut result = Vec::new();
    collect_maven_modules(root, root, "", 0, &mut result);

    // 如果不是多模块（父 pom 本身就是单体 Spring Boot），也把它加入候选
    if result.is_empty() {
        let name = root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "app".into());
        let (bootable, port, reason) = inspect_module_dir(root);
        result.push(ScannedMavenModule {
            name,
            module_path: String::new(),
            is_bootable: bootable,
            detected_port: port,
            reason,
        });
    } else {
        // 可启动微服务排在前面，公共依赖模块排在后面
        result.sort_by(|a, b| b.is_bootable.cmp(&a.is_bootable).then(a.module_path.cmp(&b.module_path)));
    }
    Ok(result)
}

fn collect_maven_modules(
    root: &Path,
    current_dir: &Path,
    rel_prefix: &str,
    depth: usize,
    out: &mut Vec<ScannedMavenModule>,
) {
    if depth > 2 {
        return;
    }
    let pom_path = current_dir.join("pom.xml");
    let Ok(pom_text) = std::fs::read_to_string(&pom_path) else {
        return;
    };
    let children = extract_pom_modules(&pom_text);
    for child in children {
        let child_clean = child.trim().trim_matches('/');
        if child_clean.is_empty() {
            continue;
        }
        let child_dir = current_dir.join(child_clean);
        if !child_dir.is_dir() {
            continue;
        }
        let rel = if rel_prefix.is_empty() {
            child_clean.replace('\\', "/")
        } else {
            format!("{}/{}", rel_prefix, child_clean.replace('\\', "/"))
        };
        let sub_pom = child_dir.join("pom.xml");
        if let Ok(sub_text) = std::fs::read_to_string(&sub_pom) {
            let nested = extract_pom_modules(&sub_text);
            if !nested.is_empty() && depth < 2 {
                collect_maven_modules(root, &child_dir, &rel, depth + 1, out);
                continue;
            }
        }
        let name = child_dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| rel.clone());
        let (is_bootable, detected_port, reason) = inspect_module_dir(&child_dir);
        out.push(ScannedMavenModule {
            name,
            module_path: rel,
            is_bootable,
            detected_port,
            reason,
        });
    }
}

/// 从 pom.xml 提取 <modules> 下的 <module> 列表（忽略 XML 注释）
fn extract_pom_modules(pom_text: &str) -> Vec<String> {
    let cleaned = strip_xml_comments(pom_text);
    let mut out = Vec::new();
    let mut rest = cleaned.as_str();
    while let Some(start) = rest.find("<modules>") {
        rest = &rest[start + 9..];
        let Some(end) = rest.find("</modules>") else {
            break;
        };
        let block = &rest[..end];
        let mut cursor = block;
        while let Some(m_start) = cursor.find("<module>") {
            cursor = &cursor[m_start + 8..];
            let Some(m_end) = cursor.find("</module>") else {
                break;
            };
            let val = cursor[..m_end].trim();
            if !val.is_empty() && !out.iter().any(|x| x == val) {
                out.push(val.to_string());
            }
            cursor = &cursor[m_end + 9..];
        }
        rest = &rest[end + 10..];
    }
    out
}

fn strip_xml_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn inspect_module_dir(dir: &Path) -> (bool, u16, String) {
    let pom = std::fs::read_to_string(dir.join("pom.xml")).unwrap_or_default();
    let has_boot_plugin = pom.contains("spring-boot-maven-plugin");
    let res_dir = dir.join("src").join("main").join("resources");
    let config_files = [
        "bootstrap.yml",
        "bootstrap.yaml",
        "application.yml",
        "application.yaml",
        "application-dev.yml",
        "application.properties",
    ];
    let mut has_config = false;
    let mut detected_port = 0u16;
    for name in config_files {
        let p = res_dir.join(name);
        if let Ok(content) = std::fs::read_to_string(&p) {
            has_config = true;
            if detected_port == 0 {
                if let Some(port) = extract_port_from_config(&content, name.ends_with(".properties")) {
                    detected_port = port;
                }
            }
        }
    }
    if has_boot_plugin {
        (true, detected_port, "Spring Boot 可启动".into())
    } else if has_config && (pom.contains("spring-boot-starter") || pom.contains("spring-cloud-starter")) {
        (true, detected_port, "Spring Boot 可启动".into())
    } else {
        (false, 0, "公共依赖模块".into())
    }
}

fn extract_port_from_config(content: &str, is_properties: bool) -> Option<u16> {
    if is_properties {
        for line in content.lines() {
            let l = line.trim();
            if l.starts_with('#') {
                continue;
            }
            if let Some(val) = l.strip_prefix("server.port") {
                let val = val.trim_start().strip_prefix('=')?.trim();
                if let Ok(p) = val.parse::<u16>() {
                    return Some(p);
                }
            }
        }
        return None;
    }
    // 简单解析 YAML 的 server:\n  port: 8080
    let mut in_server = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_server = trimmed == "server:";
            continue;
        }
        if in_server && trimmed.starts_with("port:") {
            let raw = trimmed["port:".len()..].split('#').next().unwrap_or("").trim();
            // 兼容 ${SERVER_PORT:8080}
            let num_str = if let Some(idx) = raw.rfind(':') {
                raw[idx + 1..].trim_end_matches('}').trim()
            } else {
                raw
            };
            if let Ok(p) = num_str.parse::<u16>() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_modules_ignores_comments() {
        let pom = r#"
        <project>
          <modules>
            <!-- <module>ignored-mod</module> -->
            <module>app-gateway</module>
            <module>app-auth</module>
          </modules>
        </project>
        "#;
        assert_eq!(extract_pom_modules(pom), vec!["app-gateway", "app-auth"]);
    }

    #[test]
    fn extract_yaml_port_supports_placeholder() {
        let yaml = "server:\n  port: ${SERVER_PORT:9201}\n";
        assert_eq!(extract_port_from_config(yaml, false), Some(9201));
    }

    #[test]
    fn detect_spring_boot_started_port() {
        assert_eq!(
            detect_started_port("Netty started on port 8080 (http)"),
            Some(8080)
        );
        assert_eq!(
            detect_started_port("Tomcat started on port(s): 9200 (http)"),
            Some(9200)
        );
        // 普通日志里的 Nacos/Redis URL 不应被误识别为当前服务端口
        assert_eq!(
            detect_started_port("Connecting to nacos http://localhost:8848/nacos"),
            None
        );
        assert_eq!(
            detect_started_port("  ➜  Local:   http://localhost:5173/"),
            Some(5173)
        );
    }

    #[test]
    fn failure_hints_detects_missing_dep() {
        let mut h = FailureHints::default();
        h.inspect("[ERROR] Failed to execute goal on project app-order: Could not resolve dependencies for project com.example:app-order:jar:1.0.0");
        let (short, tip) = h.summarize(1, true, 8006, false);
        assert_eq!(short, "缺少本地依赖模块");
        assert!(tip.unwrap().contains("编译并重启"));
    }

    #[test]
    fn failure_hints_detects_stale_target_mapper_xml() {
        let mut h = FailureHints::default();
        h.inspect(
            "Caused by: org.apache.ibatis.builder.BuilderException: Error parsing Mapper XML. The XML location is 'file [C:\\proj\\target\\classes\\mapper\\system\\ParentStudentMapper.xml]'. Cause: java.lang.ClassNotFoundException: Cannot find class: com.yjl.system.domain.dto.ParentStudentCandidateDTO",
        );
        assert!(h.is_stale_target());
        let (short, tip) = h.summarize(1, false, 9201, true);
        assert_eq!(short, "疑似旧编译产物残留");
        assert!(tip.unwrap().contains("清理并重启"));
    }

    #[test]
    fn resolve_module_dir_blocks_parent_traversal() {
        let root = Path::new("C:\\repo");
        assert!(resolve_module_dir(root, "../outside").is_err());
        assert_eq!(
            resolve_module_dir(root, "yjl-modules/yjl-system").unwrap(),
            root.join("yjl-modules/yjl-system")
        );
    }

    #[test]
    fn cleanup_orphan_resources_removes_only_deleted() {
        let base = std::env::temp_dir().join(format!(
            "deploypilot_orphan_test_{}",
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mod_dir = base.join("mod-a");
        let res_mapper = mod_dir.join("src/main/resources/mapper");
        let tgt_mapper = mod_dir.join("target/classes/mapper");
        let tgt_meta = mod_dir.join("target/classes/META-INF");
        std::fs::create_dir_all(&res_mapper).unwrap();
        std::fs::create_dir_all(&tgt_mapper).unwrap();
        std::fs::create_dir_all(&tgt_meta).unwrap();

        std::fs::write(res_mapper.join("KeepMapper.xml"), "<mapper/>").unwrap();
        std::fs::write(tgt_mapper.join("KeepMapper.xml"), "<mapper/>").unwrap();
        std::fs::write(tgt_mapper.join("StaleMapper.xml"), "<mapper/>").unwrap();
        std::fs::write(tgt_meta.join("spring.properties"), "a=1").unwrap();

        let removed = cleanup_orphan_target_resources(&base, "mod-a");
        assert_eq!(removed, vec!["mapper/StaleMapper.xml"]);
        assert!(tgt_mapper.join("KeepMapper.xml").exists());
        assert!(!tgt_mapper.join("StaleMapper.xml").exists());
        assert!(tgt_meta.join("spring.properties").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn parse_java_major_version_handles_jdk8_and_modern() {
        assert_eq!(
            parse_java_major_version("java version \"1.8.0_402\""),
            Some(8)
        );
        assert_eq!(
            parse_java_major_version("openjdk version \"17.0.20\" 2026-01-20"),
            Some(17)
        );
        assert_eq!(
            parse_java_major_version("openjdk version \"21.0.2\""),
            Some(21)
        );
    }

    #[test]
    fn split_jvm_args_preserves_quoted_values() {
        assert_eq!(
            split_jvm_args("-Xms64m -Xmx384m -Dapp.name=\"my app\" -XX:+UseSerialGC"),
            vec!["-Xms64m", "-Xmx384m", "-Dapp.name=my app", "-XX:+UseSerialGC"]
        );
    }

    #[test]
    fn compose_jvm_args_adds_low_mem_defaults_without_duplicating_gc() {
        let mut svc = LocalService {
            id: 1,
            name: "auth".into(),
            group_name: "cloud".into(),
            work_dir: ".".into(),
            module_path: "yjl-auth".into(),
            run_mode: "maven".into(),
            build_command: String::new(),
            run_command: String::new(),
            spring_profile: "local".into(),
            jvm_args: "-Xms64m -Xmx256m".into(),
            env_vars: String::new(),
            port: 9200,
            jdwp_port: 0,
            pinned: false,
            sort_order: 1,
            created_at: String::new(),
        };
        let jvm = compose_jvm_args(&svc);
        assert!(jvm.contains("-Dfile.encoding=UTF-8"));
        assert!(jvm.contains("-XX:ActiveProcessorCount=2"));
        assert!(jvm.contains("-XX:TieredStopAtLevel=1"));
        assert!(jvm.contains("-XX:CICompilerCount=2"));
        assert!(jvm.contains("-XX:ReservedCodeCacheSize=32m"));
        assert!(jvm.contains("-XX:+UseSerialGC"));
        assert!(jvm.contains("-XX:NewRatio=4"));
        assert!(jvm.contains("-XX:MinHeapFreeRatio=10"));
        assert!(jvm.contains("-XX:MaxHeapFreeRatio=30"));
        assert!(jvm.contains("-Xss384k"));
        assert!(jvm.contains("-Dio.netty.allocator.numDirectArenas=1"));
        assert!(jvm.contains("-Dio.netty.allocator.maxOrder=7"));
        assert!(jvm.contains("-Dspring.jmx.enabled=false"));
        assert!(jvm.contains("-Dserver.tomcat.threads.max=20"));

        // 用户显式指定 G1GC 与自定义栈大小时不重复注入
        svc.jvm_args = "-Xms128m -Xmx512m -XX:+UseG1GC -Xss512k".into();
        let custom_gc_jvm = compose_jvm_args(&svc);
        assert!(custom_gc_jvm.contains("-XX:+UseG1GC"));
        assert!(!custom_gc_jvm.contains("-XX:+UseSerialGC"));
        assert!(custom_gc_jvm.contains("-Xss512k"));
        assert!(!custom_gc_jvm.contains("-Xss384k"));
    }

    #[test]
    fn collect_descendant_pids_walks_full_process_tree() {
        // 模拟 cmd(100) -> npm(200) -> vite(300) -> esbuild(400)，以及无关进程 999
        let mut parents = HashMap::new();
        parents.insert(100, 1);
        parents.insert(200, 100);
        parents.insert(300, 200);
        parents.insert(400, 300);
        parents.insert(999, 1);
        let mut tree = collect_descendant_pids(100, &parents);
        tree.sort();
        assert_eq!(tree, vec![100, 200, 300, 400]);
    }

    #[test]
    fn detect_spring_boot_main_class_scans_source_and_pom() {
        let base = std::env::temp_dir().join(format!(
            "deploypilot_main_cls_test_{}",
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let src_dir = base.join("src/main/java/com/example/auth");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::write(
            src_dir.join("AuthApp.java"),
            "package com.example.auth;\n@SpringBootApplication\npublic class AuthApp {\n  public static void main(String[] args) {}\n}\n",
        )
        .unwrap();
        assert_eq!(
            detect_spring_boot_main_class(&base).as_deref(),
            Some("com.example.auth.AuthApp")
        );

        // pom.xml 显式声明 <start-class> 时优先于源码扫描
        std::fs::write(
            base.join("pom.xml"),
            "<project><properties><start-class>com.example.CustomBoot</start-class></properties></project>",
        )
        .unwrap();
        assert_eq!(
            detect_spring_boot_main_class(&base).as_deref(),
            Some("com.example.CustomBoot")
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
