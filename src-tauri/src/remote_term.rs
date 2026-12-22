//! 内置交互式 SSH 终端引擎（PTY 双向流、窗口尺寸同步与宝塔命令控制台兼容）。
use crate::model::{RemoteTermEvent, Server};
use crate::ssh;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::mpsc;

const REMOTE_TERM_EVENT: &str = "remote-term-event";

enum TermCmd {
    Write(Vec<u8>),
    Resize { cols: u32, rows: u32 },
    Close,
}

#[derive(Debug, Clone, Serialize)]
pub struct BtTermExecResult {
    pub exit_code: i32,
    pub output: String,
    pub cwd: String,
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// 校验可选初始进入目录（仅允许合法的绝对路径）
fn sanitize_initial_dir(dir: Option<&str>) -> Option<String> {
    let trimmed = dir?.trim();
    if trimmed.is_empty()
        || !trimmed.starts_with('/')
        || trimmed.chars().any(|c| c.is_control())
        || trimmed.split('/').any(|seg| seg == "..")
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// 跨 TCP/SSH 分片的无损 UTF-8 流式解码器，避免多字节中文或终端边框字符被拆包成乱码
#[derive(Default)]
pub(crate) struct Utf8StreamDecoder {
    buf: Vec<u8>,
}

impl Utf8StreamDecoder {
    pub(crate) fn push(&mut self, chunk: &[u8]) -> String {
        if chunk.is_empty() {
            return String::new();
        }
        self.buf.extend_from_slice(chunk);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.buf) {
                Ok(valid) => {
                    out.push_str(valid);
                    self.buf.clear();
                    break;
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        // SAFETY: valid_up_to 之前已被 from_utf8 证明为有效 UTF-8
                        let valid_slice = unsafe { std::str::from_utf8_unchecked(&self.buf[..valid_up_to]) };
                        out.push_str(valid_slice);
                        self.buf.drain(..valid_up_to);
                    }
                    match err.error_len() {
                        None => {
                            // 尾部 1~3 字节为未收全的多字节序列，保留等待下一个数据包
                            break;
                        }
                        Some(bad_len) => {
                            out.push('\u{FFFD}');
                            self.buf.drain(..bad_len);
                        }
                    }
                }
            }
        }
        out
    }

    pub(crate) fn finish(&mut self) -> String {
        if self.buf.is_empty() {
            return String::new();
        }
        let s = String::from_utf8_lossy(&self.buf).into_owned();
        self.buf.clear();
        s
    }
}

/// 构造宝塔 API 模式下模拟终端单次命令脚本（保留并回传工作目录变更）
pub fn build_bt_term_script(cwd: &str, command: &str) -> String {
    let safe_cwd = sanitize_initial_dir(Some(cwd)).unwrap_or_else(|| "/".into());
    format!(
        "cd {} 2>/dev/null || cd /\n{}\n__YS_EC=$?\necho \"\"\necho \"===YS_BT_PWD===\"\npwd\nexit $__YS_EC\n",
        sh_quote(&safe_cwd),
        command
    )
}

/// 解析宝塔单次终端命令输出，分离业务输出与最新 pwd
pub fn parse_bt_term_output(code: i32, raw: &str, fallback_cwd: &str) -> BtTermExecResult {
    if let Some((body, tail)) = raw.rsplit_once("===YS_BT_PWD===") {
        let next_cwd = tail
            .lines()
            .map(str::trim)
            .find(|l| l.starts_with('/'))
            .unwrap_or(fallback_cwd)
            .to_string();
        BtTermExecResult {
            exit_code: code,
            output: body.trim_end_matches(['\r', '\n']).to_string(),
            cwd: next_cwd,
        }
    } else {
        BtTermExecResult {
            exit_code: code,
            output: raw.to_string(),
            cwd: fallback_cwd.to_string(),
        }
    }
}

/// 管理所有活跃的交互式 SSH 终端会话
pub struct RemoteTermManager {
    next_id: AtomicU64,
    sessions: Mutex<HashMap<String, mpsc::UnboundedSender<TermCmd>>>,
}

impl Default for RemoteTermManager {
    fn default() -> Self {
        Self::new()
    }
}

impl RemoteTermManager {
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub fn write_input(&self, session_id: &str, data: &str) -> Result<(), String> {
        let tx = self
            .sessions
            .lock()
            .unwrap()
            .get(session_id)
            .cloned()
            .ok_or_else(|| "终端会话已断开，请点击重连".to_string())?;
        tx.send(TermCmd::Write(data.as_bytes().to_vec()))
            .map_err(|_| "终端会话已关闭".to_string())
    }

    pub fn resize(&self, session_id: &str, cols: u32, rows: u32) -> Result<(), String> {
        let tx = self
            .sessions
            .lock()
            .unwrap()
            .get(session_id)
            .cloned()
            .ok_or_else(|| "终端会话不存在或已关闭".to_string())?;
        let _ = tx.send(TermCmd::Resize {
            cols: cols.clamp(20, 500),
            rows: rows.clamp(5, 200),
        });
        Ok(())
    }

    pub fn stop_session(&self, session_id: &str) {
        if let Some(tx) = self.sessions.lock().unwrap().remove(session_id) {
            let _ = tx.send(TermCmd::Close);
        }
    }

    pub fn stop_by_server(&self, server_id: i64) {
        let prefix = format!("rterm-{server_id}-");
        let senders: Vec<mpsc::UnboundedSender<TermCmd>> = {
            let mut map = self.sessions.lock().unwrap();
            let keys: Vec<String> = map
                .keys()
                .filter(|k| k.starts_with(&prefix))
                .cloned()
                .collect();
            keys.into_iter().filter_map(|k| map.remove(&k)).collect()
        };
        for tx in senders {
            let _ = tx.send(TermCmd::Close);
        }
    }

    pub fn stop_all(&self) {
        let all: Vec<mpsc::UnboundedSender<TermCmd>> = {
            let mut map = self.sessions.lock().unwrap();
            map.drain().map(|(_, tx)| tx).collect()
        };
        for tx in all {
            let _ = tx.send(TermCmd::Close);
        }
    }

    pub async fn start_session(
        self: &Arc<Self>,
        app: AppHandle,
        server: Server,
        secret: Option<String>,
        cols: u32,
        rows: u32,
        initial_dir: Option<String>,
    ) -> Result<String, String> {
        if server.server_type == "bt" {
            return Err("宝塔 API 模式无 SSH 交互通道，请使用内置宝塔命令控制台".into());
        }
        let auth = ssh::build_auth(
            &server.auth_type,
            server.key_path.as_deref(),
            secret.as_deref(),
        )?;
        let session = tokio::time::timeout(
            Duration::from_secs(15),
            ssh::connect_and_auth(&server.host, server.port, &server.username, auth),
        )
        .await
        .map_err(|_| "SSH 连接超时（15 秒）".to_string())
        .and_then(|r| r.map_err(|e| format!("SSH 连接失败: {e}")))?;

        let mut channel = session
            .channel_open_session()
            .await
            .map_err(|e| format!("打开 SSH 会话通道失败: {e}"))?;

        let safe_cols = cols.clamp(20, 500);
        let safe_rows = rows.clamp(5, 200);
        channel
            .request_pty(false, "xterm-256color", safe_cols, safe_rows, 0, 0, &[])
            .await
            .map_err(|e| format!("申请交互式 PTY 失败: {e}"))?;
        channel
            .request_shell(true)
            .await
            .map_err(|e| format!("启动远程 Shell 失败: {e}"))?;

        let seq = self.next_id.fetch_add(1, Ordering::Relaxed);
        let session_id = format!("rterm-{}-{seq}", server.id);
        let (tx, mut rx) = mpsc::unbounded_channel::<TermCmd>();
        self.sessions.lock().unwrap().insert(session_id.clone(), tx);

        let manager = Arc::clone(self);
        let sid_clone = session_id.clone();
        let target_dir = sanitize_initial_dir(initial_dir.as_deref());

        tokio::spawn(async move {
            let _ = app.emit(
                REMOTE_TERM_EVENT,
                RemoteTermEvent::State {
                    session_id: sid_clone.clone(),
                    status: "connected".into(),
                    message: None,
                },
            );

            if let Some(dir) = target_dir {
                let cd_cmd = format!("cd {} 2>/dev/null\n", sh_quote(&dir));
                let _ = channel.data(cd_cmd.as_bytes()).await;
            }

            let mut decoder = Utf8StreamDecoder::default();
            let mut closed_by_user = false;
            let mut end_reason: Option<String> = None;

            loop {
                tokio::select! {
                    cmd = rx.recv() => {
                        match cmd {
                            Some(TermCmd::Write(bytes)) => {
                                if let Err(e) = channel.data(&bytes[..]).await {
                                    end_reason = Some(format!("写入远程终端失败: {e}"));
                                    break;
                                }
                            }
                            Some(TermCmd::Resize { cols, rows }) => {
                                let _ = channel.window_change(cols, rows, 0, 0).await;
                            }
                            Some(TermCmd::Close) | None => {
                                closed_by_user = true;
                                break;
                            }
                        }
                    }
                    msg = channel.wait() => {
                        match msg {
                            Some(russh::ChannelMsg::Data { data })
                            | Some(russh::ChannelMsg::ExtendedData { data, .. }) => {
                                let text = decoder.push(&data);
                                if !text.is_empty() {
                                    let _ = app.emit(
                                        REMOTE_TERM_EVENT,
                                        RemoteTermEvent::Output {
                                            session_id: sid_clone.clone(),
                                            data: text,
                                        },
                                    );
                                }
                            }
                            Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                                if exit_status != 0 {
                                    end_reason = Some(format!("Shell 已退出（退出码 {exit_status}）"));
                                }
                            }
                            Some(russh::ChannelMsg::Close) | None => {
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }

            let tail = decoder.finish();
            if !tail.is_empty() {
                let _ = app.emit(
                    REMOTE_TERM_EVENT,
                    RemoteTermEvent::Output {
                        session_id: sid_clone.clone(),
                        data: tail,
                    },
                );
            }

            manager.sessions.lock().unwrap().remove(&sid_clone);
            let _ = channel.eof().await;
            let _ = channel.close().await;
            let _ = session
                .disconnect(russh::Disconnect::ByApplication, "term closed", "")
                .await;

            if !closed_by_user {
                let _ = app.emit(
                    REMOTE_TERM_EVENT,
                    RemoteTermEvent::State {
                        session_id: sid_clone,
                        status: "ended".into(),
                        message: end_reason.or_else(|| Some("远程 Shell 会话已结束".into())),
                    },
                );
            }
        });

        Ok(session_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_stream_decoder_handles_split_multibyte_chars() {
        let mut dec = Utf8StreamDecoder::default();
        // "云梭" UTF-8: E4 BA 91 E6 A2 AD
        let bytes = "云梭终端".as_bytes();
        let part1 = &bytes[..2]; // 不完整的 "云"
        let part2 = &bytes[2..5]; // 补完 "云" + 不完整的 "梭"
        let part3 = &bytes[5..]; // 补完 "梭终端"

        assert_eq!(dec.push(part1), "");
        assert_eq!(dec.push(part2), "云");
        assert_eq!(dec.push(part3), "梭终端");
        assert_eq!(dec.finish(), "");
    }

    #[test]
    fn bt_term_script_and_output_preserve_cwd() {
        let script = build_bt_term_script("/www/wwwroot", "ls -la");
        assert!(script.contains("cd '/www/wwwroot'"));
        let out = "total 8\ndrwxr-xr-x 2 root root 4096 Dec 22 .\n===YS_BT_PWD===\n/www/wwwroot/app\n";
        let res = parse_bt_term_output(0, out, "/www/wwwroot");
        assert_eq!(res.cwd, "/www/wwwroot/app");
        assert!(res.output.contains("total 8"));
        assert!(!res.output.contains("YS_BT_PWD"));
    }
}
