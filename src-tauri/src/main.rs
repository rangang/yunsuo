#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use deploypilot_lib::{commands, monitor, remote_log, remote_term, runner, store};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
#[cfg(not(target_os = "macos"))]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
use tauri::{Manager, WindowEvent};

struct QuitFlag(Arc<AtomicBool>);

/// 恢复并聚焦主窗口（兼容从最小化或系统托盘隐藏状态唤起）
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn main() {
    // NOTE: macOS GUI 启动时在创建任何后台线程前同步登录 Shell PATH / JAVA_HOME 等环境
    deploypilot_lib::init_shell_env();

    tauri::Builder::default()
        // NOTE: 单实例插件必须最先注册，确保重复启动时第一时间拦截退出并唤起已有窗口，避免重复初始化数据库与系统托盘
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let log_dir = dir.join("logs");
            std::fs::create_dir_all(&log_dir)?;
            let conn = rusqlite::Connection::open(dir.join("data.db"))?;
            store::init(&conn)?;
            deploypilot_lib::notify::init(app.handle());
            let runner = Arc::new(runner::ServiceManager::new());
            runner.start_auto_memory_trim_loop();
            app.manage(commands::AppState {
                db: Arc::new(Mutex::new(conn)),
                deploy: Arc::new(Mutex::new(std::collections::HashMap::new())),
                runner,
                ssh_pool: Arc::new(monitor::SshPool::new()),
                remote_logs: Arc::new(remote_log::RemoteLogManager::new()),
                remote_terms: Arc::new(remote_term::RemoteTermManager::new()),
                log_dir,
            });
            app.manage(QuitFlag(Arc::new(AtomicBool::new(false))));

            // NOTE: macOS WKWebView 的 Cmd+C / Cmd+V / Cmd+X / Cmd+A / Cmd+Z 依赖原生 Edit 菜单派发
            #[cfg(target_os = "macos")]
            {
                use tauri::menu::{PredefinedMenuItem, Submenu};
                let app_sub = Submenu::with_items(
                    app,
                    "云梭",
                    true,
                    &[
                        &PredefinedMenuItem::about(app, Some("关于云梭"), None)?,
                        &PredefinedMenuItem::separator(app)?,
                        &PredefinedMenuItem::hide(app, Some("隐藏云梭"))?,
                        &PredefinedMenuItem::hide_others(app, Some("隐藏其他"))?,
                        &PredefinedMenuItem::show_all(app, Some("全部显示"))?,
                        &PredefinedMenuItem::separator(app)?,
                        &PredefinedMenuItem::quit(app, Some("退出云梭"))?,
                    ],
                )?;
                let edit_sub = Submenu::with_items(
                    app,
                    "编辑",
                    true,
                    &[
                        &PredefinedMenuItem::undo(app, Some("撤销"))?,
                        &PredefinedMenuItem::redo(app, Some("重做"))?,
                        &PredefinedMenuItem::separator(app)?,
                        &PredefinedMenuItem::cut(app, Some("剪切"))?,
                        &PredefinedMenuItem::copy(app, Some("复制"))?,
                        &PredefinedMenuItem::paste(app, Some("粘贴"))?,
                        &PredefinedMenuItem::select_all(app, Some("全选"))?,
                    ],
                )?;
                let window_sub = Submenu::with_items(
                    app,
                    "窗口",
                    true,
                    &[
                        &PredefinedMenuItem::minimize(app, Some("最小化"))?,
                        &PredefinedMenuItem::close_window(app, Some("关闭窗口"))?,
                        &PredefinedMenuItem::fullscreen(app, Some("切换全屏"))?,
                    ],
                )?;
                let app_menu = Menu::with_items(app, &[&app_sub, &edit_sub, &window_sub])?;
                app.set_menu(app_menu)?;
            }

            // 系统托盘：显示主界面 / 退出
            let show = MenuItem::with_id(app, "show", "显示主界面", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出云梭", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            let mut tray_builder = TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("云梭 — 一键打包部署")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "quit" => {
                        app.state::<commands::AppState>().runner.stop_all(None);
                        app.state::<QuitFlag>().0.store(true, Ordering::Relaxed);
                        app.exit(0);
                    }
                    _ => {}
                });
            // macOS 菜单栏默认左键弹出托盘菜单，不额外抢焦点；Windows/Linux 左键单击直接唤起主窗口
            #[cfg(not(target_os = "macos"))]
            {
                tray_builder = tray_builder.on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                });
            }
            tray_builder.build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let force_quit = app.state::<QuitFlag>().0.load(Ordering::Relaxed);
                let app_state = app.state::<commands::AppState>();
                let to_tray = app_state
                    .db
                    .lock()
                    .map(|db| store::get_setting(&db, "close_to_tray", "1") == "1")
                    .unwrap_or(true);
                // 部署/打包/回滚进行中时，即使设置了“退出应用”，也始终最小化到托盘继续执行
                let has_active_deploy = app_state
                    .deploy
                    .lock()
                    .map(|m| !m.is_empty())
                    .unwrap_or(false);
                if !force_quit && (to_tray || has_active_deploy) {
                    api.prevent_close();
                    let _ = window.hide();
                    // 隐藏到托盘后仅整理云梭与 WebView2 进程树物理内存，跳过本地服务子进程
                    let excluded_pids = app_state.runner.active_root_pids();
                    tauri::async_runtime::spawn_blocking(move || {
                        let _ = runner::trim_app_process_tree(&excluded_pids);
                    });
                } else {
                    app_state.runner.stop_all(None);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_servers,
            commands::save_server,
            commands::delete_server,
            commands::toggle_server_pin,
            commands::reorder_servers,
            commands::test_server,
            commands::test_server_draft,
            commands::list_projects,
            commands::save_project,
            commands::clone_project,
            commands::delete_project,
            commands::toggle_project_pin,
            commands::reorder_projects,
            commands::detect_project,
            commands::suggest_deploy_profile,
            commands::inspect_package,
            commands::get_profile,
            commands::save_profile,
            commands::list_environments,
            commands::list_profiles_by_project,
            commands::get_setting,
            commands::set_setting,
            commands::send_test_notification,
            commands::save_text_file,
            commands::read_text_file,
            commands::open_log_dir,
            commands::reveal_path,
            commands::cleanup_old_logs,
            commands::start_deploy,
            commands::start_package,
            commands::cancel_deploy,
            commands::rollback,
            commands::list_history,
            commands::list_history_page,
            commands::list_project_deploy_statuses,
            commands::get_history_log,
            commands::list_local_services,
            commands::save_local_service,
            commands::batch_save_local_services,
            commands::delete_local_service,
            commands::toggle_local_service_pin,
            commands::reorder_local_services,
            commands::scan_maven_modules,
            commands::list_local_states,
            commands::get_local_memory_usage,
            commands::get_local_logs,
            commands::clear_local_logs,
            commands::start_local_service,
            commands::stop_local_service,
            commands::stop_all_local_services,
            commands::kill_local_port,
            commands::open_local_url,
            commands::list_remote_services,
            commands::save_remote_service,
            commands::delete_remote_service,
            commands::discover_remote_logs,
            commands::fetch_remote_log,
            commands::start_remote_log_stream,
            commands::stop_remote_log_stream,
            commands::start_remote_term,
            commands::write_remote_term,
            commands::resize_remote_term,
            commands::stop_remote_term,
            commands::exec_bt_term_command,
        ])
        .build(tauri::generate_context!())
        .expect("error while building DeployPilot")
        .run(|app, event| {
            // macOS 点击 Dock 图标时重新唤起被隐藏的主窗口
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen {
                has_visible_windows,
                ..
            } = event
            {
                if !has_visible_windows {
                    show_main_window(app);
                }
            }

            // 兜底：无论 Windows 关闭还是 macOS Cmd+Q / Dock 退出，均回收所有本地服务进程树、日志流与缓存 SSH 连接
            if let tauri::RunEvent::Exit = event {
                let state = app.state::<commands::AppState>();
                state.runner.stop_all(None);
                state.remote_logs.stop_all();
                state.remote_terms.stop_all();
                let pool = state.ssh_pool.clone();
                // 带短超时阻塞等待 SSH 连接池优雅断开，避免进程直接退出遗留远端连接
                tauri::async_runtime::block_on(async move {
                    let _ = tokio::time::timeout(
                        std::time::Duration::from_millis(1500),
                        pool.close_all(),
                    )
                    .await;
                });
            }
        });
}