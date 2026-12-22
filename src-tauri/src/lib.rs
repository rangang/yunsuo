//! 云梭（YunSuo）共享核心库：同时供 Tauri 桌面端与 `yunsuo-cli`（CLI / MCP Server）复用。

pub mod bt;
pub mod builder;
pub mod commands;
pub mod detect;
pub mod mcp;
pub mod model;
pub mod monitor;
pub mod notify;
pub mod package;
pub mod pipeline;
pub mod remote_log;
pub mod remote_term;
pub mod runner;
pub mod scripts;
pub mod ssh;
pub mod store;
pub mod vault;

use std::path::PathBuf;

/// 计算与 Tauri `app.path().app_data_dir()` 一致的数据目录，确保桌面端与 CLI/MCP 共享同一份 SQLite 数据库与日志。
/// 支持通过环境变量 `YUNSUO_DATA_DIR` 覆盖，便于测试或隔离多套配置。
pub fn default_data_dir() -> Result<PathBuf, String> {
    if let Ok(custom) = std::env::var("YUNSUO_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    const IDENTIFIER: &str = "com.deploypilot.app";

    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return Ok(PathBuf::from(appdata).join(IDENTIFIER));
        }
        Err("无法定位 APPDATA 目录，请设置 YUNSUO_DATA_DIR 环境变量".into())
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join(IDENTIFIER));
        }
        Err("无法定位 HOME 目录，请设置 YUNSUO_DATA_DIR 环境变量".into())
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return Ok(PathBuf::from(xdg).join(IDENTIFIER));
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return Ok(PathBuf::from(home)
                .join(".local")
                .join("share")
                .join(IDENTIFIER));
        }
        Err("无法定位数据目录，请设置 YUNSUO_DATA_DIR 环境变量".into())
    }
}
