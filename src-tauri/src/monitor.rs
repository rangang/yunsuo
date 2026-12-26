//! 轻量 SSH 会话复用池与统一双通道远程脚本执行（供远程日志、宝塔终端及自动配置复用）。
use crate::model::Server;
use crate::{bt, ssh};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tokio::sync::Mutex as AsyncMutex;

const SSH_IDLE_TTL_SECS: u64 = 300;
const SSH_CONNECT_TIMEOUT_SECS: u64 = 15;

struct PooledSession {
    handle: russh::client::Handle<ssh::TestHandler>,
    last_used: Instant,
}

/// 按 `server_id` 隔离的轻量 SSH 会话复用池（同时为同台服务器的操作提供串行互斥）
pub struct SshPool {
    slots: StdMutex<HashMap<i64, Arc<AsyncMutex<Option<PooledSession>>>>>,
}

impl Default for SshPool {
    fn default() -> Self {
        Self::new()
    }
}

impl SshPool {
    pub fn new() -> Self {
        Self {
            slots: StdMutex::new(HashMap::new()),
        }
    }

    fn slot_for(&self, server_id: i64) -> Arc<AsyncMutex<Option<PooledSession>>> {
        let mut map = self.slots.lock().unwrap();
        map.entry(server_id)
            .or_insert_with(|| Arc::new(AsyncMutex::new(None)))
            .clone()
    }

    /// 驱逐并后台断开指定服务器的缓存会话（不阻塞编辑/删除服务器操作）
    pub async fn invalidate(&self, server_id: i64) {
        let removed = {
            let mut map = self.slots.lock().unwrap();
            map.remove(&server_id)
        };
        if let Some(slot) = removed {
            tokio::spawn(async move {
                let mut guard = slot.lock().await;
                if let Some(sess) = guard.take() {
                    let _ = sess
                        .handle
                        .disconnect(russh::Disconnect::ByApplication, "invalidated", "")
                        .await;
                }
            });
        }
    }

    /// 断开并清空所有缓存会话（应用退出时调用）
    pub async fn close_all(&self) {
        let all: Vec<Arc<AsyncMutex<Option<PooledSession>>>> = {
            let mut map = self.slots.lock().unwrap();
            map.drain().map(|(_, v)| v).collect()
        };
        for slot in all {
            let mut guard = slot.lock().await;
            if let Some(sess) = guard.take() {
                let _ = sess
                    .handle
                    .disconnect(russh::Disconnect::ByApplication, "app_exit", "")
                    .await;
            }
        }
    }

    pub async fn exec(
        &self,
        server: &Server,
        secret: Option<&str>,
        script: &str,
        timeout_secs: u64,
        retry_on_disconnect: bool,
    ) -> Result<(i32, String), String> {
        let slot = self.slot_for(server.id);
        let mut guard = slot.lock().await;

        // 若已有未过期且未关闭的会话，优先复用
        if let Some(sess) = guard.as_mut() {
            let expired = sess.last_used.elapsed().as_secs() >= SSH_IDLE_TTL_SECS;
            let closed = sess.handle.is_closed();
            if !expired && !closed {
                match ssh::exec_script(&sess.handle, script, timeout_secs).await {
                    Ok(res) => {
                        sess.last_used = Instant::now();
                        return Ok(res);
                    }
                    Err(e) => {
                        // 清理坏连接；仅只读场景透明重连重试，避免副作用动作重复执行
                        let old = guard.take();
                        if let Some(s) = old {
                            let _ = s
                                .handle
                                .disconnect(russh::Disconnect::ByApplication, "reset", "")
                                .await;
                        }
                        if !retry_on_disconnect {
                            return Err(format!("SSH 执行失败: {e}"));
                        }
                    }
                }
            } else if let Some(old) = guard.take() {
                let _ = old
                    .handle
                    .disconnect(russh::Disconnect::ByApplication, "expired", "")
                    .await;
            }
        }

        // 建立新会话并执行
        let auth = ssh::build_auth(&server.auth_type, server.key_path.as_deref(), secret)?;
        let handle = tokio::time::timeout(
            Duration::from_secs(SSH_CONNECT_TIMEOUT_SECS),
            ssh::connect_and_auth(&server.host, server.port, &server.username, auth),
        )
        .await
        .map_err(|_| format!("SSH 连接超时（{SSH_CONNECT_TIMEOUT_SECS} 秒）"))
        .and_then(|r| r.map_err(|e| format!("SSH 连接失败: {e}")))?;

        match ssh::exec_script(&handle, script, timeout_secs).await {
            Ok(res) => {
                *guard = Some(PooledSession {
                    handle,
                    last_used: Instant::now(),
                });
                Ok(res)
            }
            Err(e) => {
                let _ = handle
                    .disconnect(russh::Disconnect::ByApplication, "error", "")
                    .await;
                Err(format!("SSH 执行失败: {e}"))
            }
        }
    }
}

/// 统一双通道远程脚本执行（SSH 经会话池复用；宝塔按服务器串行经计划任务通道执行）
pub async fn exec_on_server(
    pool: &SshPool,
    server: &Server,
    secret: Option<&str>,
    script: &str,
    timeout_secs: u64,
    retry_on_disconnect: bool,
) -> Result<(i32, String), String> {
    if server.server_type == "bt" {
        let slot = pool.slot_for(server.id);
        let _guard = slot.lock().await;
        let url = server
            .panel_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or("宝塔服务器未配置面板地址")?;
        let sk = secret
            .filter(|s| !s.is_empty())
            .ok_or("未保存宝塔 API 密钥，请编辑服务器填写")?;
        let client = bt::BtClient::new(url, sk, server.tls_insecure)?;
        let cancel = AtomicBool::new(false);
        let outcome = client.exec_script(script, timeout_secs, &cancel).await?;
        Ok((outcome.code, outcome.output))
    } else {
        pool.exec(server, secret, script, timeout_secs, retry_on_disconnect)
            .await
    }
}

/// 从重启命令中提取 systemd 服务名（供远程日志源自动推断使用）
pub(crate) fn extract_systemd_unit_from_cmd(cmd: &str) -> Option<String> {
    let tokens: Vec<&str> = cmd.split_whitespace().collect();
    for (i, tok) in tokens.iter().enumerate() {
        if *tok == "systemctl" {
            let op = tokens.get(i + 1).copied().unwrap_or("");
            if matches!(op, "restart" | "start" | "reload" | "reload-or-restart") {
                if let Some(unit) = tokens.get(i + 2) {
                    if !unit.starts_with('-') {
                        return Some((*unit).to_string());
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_systemd_unit_from_restart_cmd() {
        assert_eq!(
            extract_systemd_unit_from_cmd("sudo systemctl restart myapp.service"),
            Some("myapp.service".to_string())
        );
        assert_eq!(extract_systemd_unit_from_cmd("bash restart.sh"), None);
    }
}
