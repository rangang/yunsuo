#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use deploypilot_lib::{commands, monitor, remote_log, remote_term, runner, store};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};

struct QuitFlag(Arc<AtomicBool>);

fn main() {
    tauri::Builder::default()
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
                deploy: Arc::new(Mutex::new(None)),
                runner,
                ssh_pool: Arc::new(monitor::SshPool::new()),
                remote_logs: Arc::new(remote_log::RemoteLogManager::new()),
                remote_terms: Arc::new(remote_term::RemoteTermManager::new()),
                log_dir,
            });
            app.manage(QuitFlag(Arc::new(AtomicBool::new(false))));

            // 系统托盘：显示主界面 / 退出
            let show = MenuItem::with_id(app, "show", "显示主界面", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "退出云梭", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &quit])?;
            TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("云梭 — 一键打包部署")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "quit" => {
                        app.state::<commands::AppState>().runner.stop_all(None);
                        app.state::<QuitFlag>().0.store(true, Ordering::Relaxed);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                })
                .build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let force_quit = app.state::<QuitFlag>().0.load(Ordering::Relaxed);
                let to_tray = app
                    .state::<commands::AppState>()
                    .db
                    .lock()
                    .map(|db| store::get_setting(&db, "close_to_tray", "1") == "1")
                    .unwrap_or(true);
                if !force_quit && to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                    // 隐藏到托盘后主动整理云梭与 WebView2 进程树物理内存
                    tauri::async_runtime::spawn_blocking(|| {
                        let _ = runner::trim_app_process_tree();
                    });
                } else {
                    app.state::<commands::AppState>().runner.stop_all(None);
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
            commands::probe_server_node,
            commands::get_server_snapshot,
            commands::execute_server_action,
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
            // 兜底：无论 Windows 关闭还是 macOS Cmd+Q / Dock 退出，均回收所有本地服务进程树、日志流与缓存 SSH 连接
            if let tauri::RunEvent::Exit = event {
                let state = app.state::<commands::AppState>();
                state.runner.stop_all(None);
                state.remote_logs.stop_all();
                state.remote_terms.stop_all();
                let pool = state.ssh_pool.clone();
                tauri::async_runtime::spawn(async move {
                    pool.close_all().await;
                });
            }
        });
}