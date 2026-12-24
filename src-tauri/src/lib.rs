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
pub mod shell_util;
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

/// 在 macOS 从 Finder / Dock 启动 `.app` 时，进程默认 PATH 极简（仅 `/usr/bin:/bin:/usr/sbin:/sbin`），
/// 在单线程启动阶段从用户默认登录 Shell 抓取 PATH / JAVA_HOME / MAVEN_HOME 等关键变量，
/// 确保环境体检、构建与本地服务运行均能找到 Homebrew / nvm / sdkman / jenv 工具链。
pub fn init_shell_env() {
    #[cfg(target_os = "macos")]
    {
        use std::process::{Command, Stdio};

        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "/bin/zsh".to_string());

        let mut merged_path = std::env::var("PATH").unwrap_or_default();

        if let Ok(out) = Command::new(&shell)
            .args(["-l", "-c", "printenv"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    if let Some((k, v)) = line.split_once('=') {
                        match k {
                            "PATH" if !v.trim().is_empty() => {
                                merged_path = v.trim().to_string();
                            }
                            "JAVA_HOME" | "MAVEN_HOME" | "M2_HOME" | "GRADLE_HOME" | "NVM_DIR"
                            | "SDKMAN_DIR" | "VOLTA_HOME" | "FNM_DIR"
                                if !v.trim().is_empty() =>
                            {
                                std::env::set_var(k, v.trim());
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        // 兜底补齐 Apple Silicon / Intel Homebrew 与常见用户 bin 目录
        let home = std::env::var("HOME").unwrap_or_default();
        let extra = [
            "/opt/homebrew/bin".to_string(),
            "/opt/homebrew/sbin".to_string(),
            "/usr/local/bin".to_string(),
            format!("{home}/.volta/bin"),
            format!("{home}/.local/bin"),
        ];
        let mut parts: Vec<String> = merged_path
            .split(':')
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        for dir in extra {
            if !dir.starts_with('/') {
                continue;
            }
            if !parts.iter().any(|p| p == &dir) && std::path::Path::new(&dir).is_dir() {
                parts.push(dir);
            }
        }
        if !parts.is_empty() {
            std::env::set_var("PATH", parts.join(":"));
        }
    }
}
