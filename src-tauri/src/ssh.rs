//! SSH 连接测试（russh，纯 Rust 实现）。
use crate::model::TestResult;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static KNOWN_HOSTS_LOCK: Mutex<()> = Mutex::new(());

pub enum Auth<'a> {
    Password(&'a str),
    Key {
        path: &'a str,
        passphrase: Option<&'a str>,
    },
}

pub struct TestHandler {
    host_key_id: String,
    mismatch_reason: Arc<Mutex<Option<String>>>,
}

impl TestHandler {
    fn new(host: &str, port: u16, mismatch_reason: Arc<Mutex<Option<String>>>) -> Self {
        Self {
            host_key_id: format!("[{}]:{}", host.trim().to_lowercase(), port),
            mismatch_reason,
        }
    }
}

/// 返回云梭本地 known_hosts 文件路径（与 data.db 同目录）
fn known_hosts_path() -> std::path::PathBuf {
    crate::default_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("known_hosts")
}

/// 基于 TOFU（首次信任并持久化）校验 SSH 主机公钥算法与指纹，防范 MITM 与算法更换绕过
fn verify_or_record_host_key_at(
    path: &Path,
    host_key_id: &str,
    key_type: &str,
    fingerprint: &str,
) -> Result<(), String> {
    let _guard = KNOWN_HOSTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(content) = std::fs::read_to_string(path) {
        for line in content.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3 && parts[0] == host_key_id {
                if parts[1] == key_type && parts[2] == fingerprint {
                    return Ok(());
                }
                return Err(format!(
                    "SSH 主机密钥不匹配（可能存在中间人攻击、算法变更或服务器已重装）！\n目标: {host_key_id}\n已记录: {} {}\n当前: {key_type} {fingerprint}\n如确认服务器已合法重建，请删除 {} 中对应记录后重试。",
                    parts[1],
                    parts[2],
                    path.display()
                ));
            }
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建 known_hosts 目录失败: {e}"))?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("打开 known_hosts 失败: {e}"))?;
    use std::io::Write;
    writeln!(f, "{host_key_id} {key_type} {fingerprint}")
        .map_err(|e| format!("写入 known_hosts 失败: {e}"))?;
    Ok(())
}

fn verify_or_record_host_key(host_key_id: &str, key_type: &str, fingerprint: &str) -> Result<(), String> {
    verify_or_record_host_key_at(&known_hosts_path(), host_key_id, key_type, fingerprint)
}

/// 展开私钥路径中的 `~/` 前缀（适配 macOS / Linux 常见写法）
fn expand_tilde_path(raw: &str) -> std::path::PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
            return std::path::PathBuf::from(home).join(rest);
        }
    }
    std::path::PathBuf::from(trimmed)
}

#[async_trait::async_trait]
impl russh::client::Handler for TestHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &russh_keys::key::PublicKey,
    ) -> Result<bool, Self::Error> {
        let key_type = server_public_key.name();
        let fingerprint = server_public_key.fingerprint();
        match verify_or_record_host_key(&self.host_key_id, key_type, &fingerprint) {
            Ok(()) => Ok(true),
            Err(reason) => {
                if let Ok(mut guard) = self.mismatch_reason.lock() {
                    *guard = Some(reason);
                }
                Ok(false)
            }
        }
    }
}

pub fn build_auth<'a>(
    auth_type: &'a str,
    key_path: Option<&'a str>,
    secret: Option<&'a str>,
) -> Result<Auth<'a>, String> {
    match auth_type {
        "password" => match secret {
            Some(s) if !s.is_empty() => Ok(Auth::Password(s)),
            _ => Err("缺少密码：请先在服务器配置中填写并保存密码".into()),
        },
        "key" => match key_path {
            Some(p) if !p.is_empty() => Ok(Auth::Key {
                path: p,
                passphrase: secret.filter(|s| !s.is_empty()),
            }),
            _ => Err("缺少私钥文件路径".into()),
        },
        other => Err(format!("未知认证方式: {other}")),
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// 建立 SSH 会话并完成认证（连接测试与部署流水线共用）。
pub async fn connect_and_auth(
    host: &str,
    port: u16,
    username: &str,
    auth: Auth<'_>,
) -> Result<russh::client::Handle<TestHandler>, BoxError> {
    // NOTE: 显式开启 TCP_NODELAY 并增大通道流控窗口，避免 Nagle/Delayed ACK 与小窗口拖慢大文件上传
    let stream = tokio::net::TcpStream::connect((host, port)).await?;
    let _ = stream.set_nodelay(true);
    let config = Arc::new(russh::client::Config {
        window_size: 16 * 1024 * 1024,
        maximum_packet_size: 32768,
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        ..russh::client::Config::default()
    });
    let mismatch_reason = Arc::new(Mutex::new(None));
    let mut session = russh::client::connect_stream(
        config,
        stream,
        TestHandler::new(host, port, Arc::clone(&mismatch_reason)),
    )
    .await
    .map_err(|e| -> BoxError {
        if let Ok(guard) = mismatch_reason.lock() {
            if let Some(reason) = guard.as_ref() {
                return reason.clone().into();
            }
        }
        if matches!(e, russh::Error::UnknownKey) {
            return format!(
                "SSH 主机密钥指纹校验失败（目标 [{host}]:{port}），可能存在中间人攻击或服务器已重装；如确认合法，请清理 {} 中的旧指纹记录后重试",
                known_hosts_path().display()
            )
            .into();
        }
        Box::new(e)
    })?;
    let authed = match auth {
        Auth::Password(pw) => session.authenticate_password(username, pw).await?,
        Auth::Key { path, passphrase } => {
            let expanded = expand_tilde_path(path);
            let key = russh_keys::load_secret_key(&expanded, passphrase)?;
            session
                .authenticate_publickey(username, Arc::new(key))
                .await?
        }
    };
    if !authed {
        return Err("认证失败：用户名、密码或私钥不正确".into());
    }
    Ok(session)
}

async fn run(host: &str, port: u16, username: &str, auth: Auth<'_>) -> Result<Option<String>, BoxError> {
    let session = connect_and_auth(host, port, username, auth).await?;

    // 附带获取系统信息（失败不影响连接测试结果）
    let mut os_info = None;
    if let Ok(mut channel) = session.channel_open_session().await {
        if channel.exec(true, "uname -sr").await.is_ok() {
            let mut buf: Vec<u8> = Vec::new();
            while let Some(msg) = channel.wait().await {
                match msg {
                    russh::ChannelMsg::Data { data } => buf.extend_from_slice(&data),
                    russh::ChannelMsg::Eof | russh::ChannelMsg::Close => break,
                    _ => {}
                }
            }
            let s = String::from_utf8_lossy(&buf).trim().to_string();
            if !s.is_empty() {
                os_info = Some(s);
            }
        }
    }

    let _ = session
        .disconnect(russh::Disconnect::ByApplication, "test complete", "")
        .await;
    Ok(os_info)
}

/// 远程执行脚本，收集输出与退出码（部署/回滚/健康检查共用）。
/// 通过 `sh -s` 从 stdin 传入脚本内容，避免脚本文本暴露在远端 `sh -c` 命令行中，
/// 从而防止用户重启命令里的 `pkill -f <服务名>` 误杀当前部署进程。
pub async fn exec_script(
    session: &russh::client::Handle<TestHandler>,
    script: &str,
    timeout_secs: u64,
) -> Result<(i32, String), BoxError> {
    let fut = async {
        let mut channel = session.channel_open_session().await?;
        channel.exec(true, "sh -s").await?;
        if !script.is_empty() {
            channel.data(script.as_bytes()).await?;
            if !script.ends_with('\n') {
                channel.data(&b"\n"[..]).await?;
            }
        }
        channel.eof().await?;

        let mut out: Vec<u8> = Vec::new();
        let mut code: i32 = -1;
        let mut exit_signal: Option<String> = None;
        while let Some(msg) = channel.wait().await {
            match msg {
                russh::ChannelMsg::Data { data } => out.extend_from_slice(&data),
                russh::ChannelMsg::ExtendedData { data, ext: 1 } => out.extend_from_slice(&data),
                russh::ChannelMsg::ExitStatus { exit_status } => code = exit_status as i32,
                russh::ChannelMsg::ExitSignal {
                    signal_name,
                    error_message,
                    ..
                } => {
                    let msg = error_message.trim();
                    exit_signal = Some(if msg.is_empty() {
                        format!("{signal_name:?}")
                    } else {
                        format!("{signal_name:?} ({msg})")
                    });
                }
                russh::ChannelMsg::Close => break,
                _ => {}
            }
        }
        let mut output = String::from_utf8_lossy(&out).into_owned();
        if code == -1 {
            if !output.is_empty() && !output.ends_with('\n') {
                output.push('\n');
            }
            if let Some(sig) = exit_signal {
                output.push_str(&format!("[ssh] 远程脚本被信号终止: {sig}\n"));
            } else {
                output.push_str("[ssh] SSH 通道未返回退出码即关闭（连接可能中途断开）\n");
            }
        }
        Ok::<_, BoxError>((code, output))
    };
    match tokio::time::timeout(Duration::from_secs(timeout_secs), fut).await {
        Ok(r) => r,
        Err(_) => Err(format!("远程脚本执行超时（{timeout_secs} 秒）").into()),
    }
}

pub async fn test_connection(host: &str, port: u16, username: &str, auth: Auth<'_>) -> TestResult {
    let start = Instant::now();
    match tokio::time::timeout(Duration::from_secs(15), run(host, port, username, auth)).await {
        Ok(Ok(os_info)) => TestResult {
            ok: true,
            latency_ms: start.elapsed().as_millis() as u64,
            os_info,
            message: "连接成功".into(),
        },
        Ok(Err(e)) => TestResult {
            ok: false,
            latency_ms: start.elapsed().as_millis() as u64,
            os_info: None,
            message: format!("{e}"),
        },
        Err(_) => TestResult {
            ok: false,
            latency_ms: start.elapsed().as_millis() as u64,
            os_info: None,
            message: "连接超时（15 秒）：请检查主机地址、端口与网络".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hosts_rejects_fingerprint_or_algorithm_change() {
        let dir = std::env::temp_dir().join(format!(
            "ys_known_hosts_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let path = dir.join("known_hosts");

        assert!(verify_or_record_host_key_at(&path, "[10.0.0.1]:22", "ssh-ed25519", "SHA256:aaa").is_ok());
        assert!(verify_or_record_host_key_at(&path, "[10.0.0.1]:22", "ssh-ed25519", "SHA256:aaa").is_ok());
        // 相同算法但指纹变更必须拦截
        assert!(verify_or_record_host_key_at(&path, "[10.0.0.1]:22", "ssh-ed25519", "SHA256:bbb").is_err());
        // 相同主机但更换密钥算法也必须拦截（防算法降级/更换绕过）
        let alg_err = verify_or_record_host_key_at(&path, "[10.0.0.1]:22", "ssh-rsa", "SHA256:ccc").unwrap_err();
        assert!(alg_err.contains("ssh-ed25519") && alg_err.contains("ssh-rsa"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}