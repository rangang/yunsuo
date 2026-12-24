//! 服务器运行状态复合只读探针、智能进程分类与受控运维动作引擎。
use crate::model::{
    DeployProfile, DiskMount, DockerContainer, LinkedProjectStatus, PortBinding, Project,
    RemoteProcess, RemoteService, RemoteServiceStatus, Server, ServerActionRequest,
    ServerNodeMetrics, ServerSnapshot, SystemSummary, SystemdService, TcpSummary,
};
use crate::{bt, ssh};
use std::collections::{BTreeSet, HashMap, HashSet};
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

const SUDO_PREFIX_SH: &str = "if [ \"$(id -u)\" -eq 0 ]; then SUDO=\"\"; elif command -v sudo >/dev/null 2>&1 && sudo -n true 2>/dev/null; then SUDO=\"sudo -n\"; else SUDO=\"\"; fi\n";

use crate::shell_util::sh_quote;

fn validate_systemd_unit(unit: &str) -> Result<String, String> {
    let trimmed = unit.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'))
    {
        return Err("systemd 服务名包含非法字符（不能以 - 开头，仅允许 ASCII 字母、数字及 . _ - @）".into());
    }
    Ok(normalize_unit(trimmed))
}

fn is_protected_systemd_unit(unit: &str) -> bool {
    matches!(
        unit.to_lowercase().as_str(),
        "ssh.service" | "sshd.service" | "bt.service" | "bt-panel.service"
    )
}

fn validate_docker_id(id: &str) -> Result<String, String> {
    let trimmed = id.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err("Docker 容器标识包含非法字符（不能以 - 开头）".into());
    }
    Ok(trimmed.to_string())
}

fn validate_safe_abs_dir(path: &str) -> Result<String, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() || !trimmed.starts_with('/') {
        return Err("目录路径必须是以 / 开头的绝对路径".into());
    }
    // NOTE: 拒绝 shell 元字符与路径穿越，避免任何拼接上下文出现命令注入
    if trimmed.chars().any(|c| {
        c.is_control()
            || matches!(c, '$' | '`' | '"' | '\'' | '\\' | ';' | '|' | '&' | '<' | '>')
    }) || trimmed.split('/').any(|seg| seg == "..")
    {
        return Err("目录路径包含非法控制字符、Shell 元字符或路径穿越（..）".into());
    }
    Ok(trimmed.to_string())
}

/// 校验受控运维动作并生成安全的远端执行脚本，返回 `(操作摘要, shell 脚本)`
pub fn build_action_script(
    action: &ServerActionRequest,
    remote_service: Option<&RemoteService>,
    linked_profile: Option<&DeployProfile>,
) -> Result<(String, String), String> {
    match action {
        ServerActionRequest::Systemd { unit, op } => {
            let safe_unit = validate_systemd_unit(unit)?;
            if op == "stop" && is_protected_systemd_unit(&safe_unit) {
                return Err(format!("禁止停止关键远程访问服务（{safe_unit}），防止服务器失联"));
            }
            let op_label = match op.as_str() {
                "start" => "启动",
                "stop" => "停止",
                "restart" => "重启",
                "reload" => "重载",
                _ => return Err(format!("不支持的 systemd 操作: {op}")),
            };
            let script = format!(
                "{SUDO_PREFIX_SH}$SUDO systemctl {op} {} 2>&1\n",
                sh_quote(&safe_unit)
            );
            Ok((format!("{op_label}服务 {safe_unit}"), script))
        }
        ServerActionRequest::NginxReload => {
            let script = format!(
                "{SUDO_PREFIX_SH}\
                 $SUDO nginx -t 2>&1 || exit $?\n\
                 if command -v systemctl >/dev/null 2>&1 && systemctl is-active --quiet nginx 2>/dev/null; then\n\
                   $SUDO systemctl reload nginx 2>&1\n\
                 else\n\
                   $SUDO nginx -s reload 2>&1\n\
                 fi\n"
            );
            Ok(("校验并重载 Nginx 配置".into(), script))
        }
        ServerActionRequest::ProcessSignal { pid, signal } => {
            if *pid <= 1 {
                return Err("禁止终止系统关键进程（PID <= 1）".into());
            }
            let (sig_num, sig_label) = match signal.as_str() {
                "term" => ("15", "优雅停止 (SIGTERM)"),
                "kill" => ("9", "强制终止 (SIGKILL)"),
                _ => return Err(format!("不支持的进程信号: {signal}")),
            };
            // NOTE: 远端二次核验进程名，覆盖 OpenSSH 9.8+ sshd-session 与宝塔 task.py，防服务器失联
            let script = format!(
                "{SUDO_PREFIX_SH}\
                 PID={pid}\n\
                 if [ \"$PID\" -eq \"$$\" ] || [ \"$PID\" -eq \"$PPID\" ]; then echo \"PROTECTED_PROCESS\"; exit 1; fi\n\
                 if [ ! -d \"/proc/$PID\" ]; then echo \"进程 PID=$PID 不存在或已退出\"; exit 1; fi\n\
                 P_COMM=$(tr '[:upper:]' '[:lower:]' < \"/proc/$PID/comm\" 2>/dev/null | tr -d '\\n' || true)\n\
                 P_CMD=$(tr '\\0' ' ' < \"/proc/$PID/cmdline\" 2>/dev/null | tr '[:upper:]' '[:lower:]' || true)\n\
                 case \"$P_COMM\" in\n\
                   sshd*|systemd|init|bt-panel|bt-task) echo \"PROTECTED_PROCESS: $P_COMM\"; exit 1 ;;\n\
                 esac\n\
                 case \"$P_CMD\" in\n\
                   */sshd*|*sshd-session*|*bt-panel*|*bt-task*|*panel/task.py*) echo \"PROTECTED_PROCESS: $P_CMD\"; exit 1 ;;\n\
                 esac\n\
                 $SUDO kill -{sig_num} \"$PID\" 2>&1\n"
            );
            Ok((format!("{sig_label} PID {pid}"), script))
        }
        ServerActionRequest::RemoteServiceOp { service_id, op } => {
            let svc = remote_service
                .ok_or_else(|| format!("未找到固定服务 (id={service_id})"))?;
            let op_label = match op.as_str() {
                "start" => "启动",
                "stop" => "停止",
                "restart" => "重启",
                _ => return Err(format!("不支持的服务操作: {op}")),
            };

            let start_cmd = svc.start_command.trim();
            let stop_cmd = svc.stop_command.trim();
            let restart_cmd = svc.restart_command.trim();
            let work_dir = svc.work_dir.trim();
            let cd_prefix = if work_dir.is_empty() {
                String::new()
            } else {
                format!("cd {} || exit 1\n", sh_quote(work_dir))
            };

            let body = match op.as_str() {
                "start" if !start_cmd.is_empty() => format!("{cd_prefix}{start_cmd}\n"),
                "stop" if !stop_cmd.is_empty() => format!("{cd_prefix}{stop_cmd}\n"),
                "restart" if !restart_cmd.is_empty() => format!("{cd_prefix}{restart_cmd}\n"),
                "restart" if !stop_cmd.is_empty() && !start_cmd.is_empty() => {
                    format!("{cd_prefix}{stop_cmd}\nsleep 1\n{start_cmd}\n")
                }
                _ if svc.match_type == "systemd" && !svc.match_value.trim().is_empty() => {
                    let safe_unit = validate_systemd_unit(&svc.match_value)?;
                    if op == "stop" && is_protected_systemd_unit(&safe_unit) {
                        return Err(format!("禁止停止关键远程访问服务（{safe_unit}），防止服务器失联"));
                    }
                    format!(
                        "{SUDO_PREFIX_SH}$SUDO systemctl {op} {} 2>&1\n",
                        sh_quote(&safe_unit)
                    )
                }
                _ => {
                    return Err(format!(
                        "服务「{}」未配置{op_label}命令，请点击「编辑」补充对应命令",
                        svc.name
                    ));
                }
            };
            Ok((format!("{op_label}「{}」", svc.name), body))
        }
        ServerActionRequest::ProjectRestart {
            project_id,
            env_name,
        } => {
            let prof = linked_profile.ok_or_else(|| {
                format!("未找到项目 #{project_id} 在环境「{env_name}」下的部署配置")
            })?;
            let cmd = prof.restart_command.trim();
            if cmd.is_empty() {
                return Err("该项目在此环境下未配置重启命令，请先在项目「部署配置」中填写".into());
            }
            Ok((format!("重启项目 #{project_id}（{env_name}）"), format!("{cmd}\n")))
        }
        ServerActionRequest::Docker { container_id, op } => {
            let safe_id = validate_docker_id(container_id)?;
            let op_label = match op.as_str() {
                "start" => "启动",
                "stop" => "停止",
                "restart" => "重启",
                _ => return Err(format!("不支持的容器操作: {op}")),
            };
            let script = format!(
                "{SUDO_PREFIX_SH}$SUDO docker {op} {} 2>&1\n",
                sh_quote(&safe_id)
            );
            Ok((format!("{op_label}容器 {safe_id}"), script))
        }
        ServerActionRequest::ScanLargeDirs { path } => {
            let safe_dir = validate_safe_abs_dir(path)?;
            let q = sh_quote(&safe_dir);
            let script = format!(
                "{SUDO_PREFIX_SH}\
                 printf '[目录空间占用 Top 12 · %s]\\n' {q}\n\
                 ($SUDO du -xh -d 2 {q} 2>/dev/null || du -xh -d 2 {q} 2>/dev/null || $SUDO du -sh {q}/* 2>/dev/null) | sort -hr | head -n 12\n\
                 echo \"\"\n\
                 printf '[大文件 (>50MB) Top 10 · %s]\\n' {q}\n\
                 FOUND=$($SUDO find {q} -xdev -type f -size +50M -exec ls -lh {{}} + 2>/dev/null | awk '{{print $5, $9}}' | sort -hr | head -n 10)\n\
                 if [ -n \"$FOUND\" ]; then echo \"$FOUND\"; else echo \"未发现超过 50MB 的单文件\"; fi\n"
            );
            Ok((format!("扫描磁盘大目录 ({safe_dir})"), script))
        }
        ServerActionRequest::CleanDeployBackups { remote_dir, keep } => {
            let safe_dir = validate_safe_abs_dir(remote_dir)?;
            let normalized = safe_dir.trim_end_matches('/');
            if normalized.is_empty()
                || matches!(
                    normalized,
                    "/root" | "/home" | "/etc" | "/usr" | "/var" | "/opt" | "/www" | "/tmp"
                )
            {
                return Err("目标部署目录不能为系统顶层目录".into());
            }
            // NOTE: 与 scripts.rs 保持一致，实际部署备份目录为 $APP_DIR/.backups
            let backups_dir = format!("{normalized}/.backups");
            let q_backups = sh_quote(&backups_dir);
            let keep_plus_one = keep.saturating_add(1);
            let script = format!(
                "BDIR={q_backups}\n\
                 if [ ! -d \"$BDIR\" ]; then\n\
                   echo \"未发现备份目录 $BDIR，无需清理\"\n\
                   exit 0\n\
                 fi\n\
                 BEFORE=$(du -sh \"$BDIR\" 2>/dev/null | awk '{{print $1}}')\n\
                 OLD_LIST=$(ls -1r \"$BDIR\" 2>/dev/null | tail -n +{keep_plus_one})\n\
                 if [ -z \"$OLD_LIST\" ]; then\n\
                   echo \"当前备份数未超过保留上限（保留最新 {keep} 份，占用 ${{BEFORE:-0}}），无需清理\"\n\
                   exit 0\n\
                 fi\n\
                 CNT=0\n\
                 printf '%s\\n' \"$OLD_LIST\" | while IFS= read -r item; do\n\
                   [ -n \"$item\" ] || continue\n\
                   rm -rf \"$BDIR/$item\" && CNT=$((CNT+1))\n\
                 done\n\
                 AFTER=$(du -sh \"$BDIR\" 2>/dev/null | awk '{{print $1}}')\n\
                 echo \"已清理历史备份（保留最新 {keep} 份），备份目录占用: ${{BEFORE:-0}} -> ${{AFTER:-0}}\"\n"
            );
            Ok((format!("清理部署旧备份 ({backups_dir})"), script))
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ParsedProbe {
    pub system: SystemSummary,
    pub processes: Vec<RemoteProcess>,
    pub systemd_services: Vec<SystemdService>,
    pub has_systemd: bool,
    pub docker_containers: Vec<DockerContainer>,
    pub has_docker: bool,
    pub listening_ports: Vec<PortBinding>,
    pub total_listening_ports: usize,
}

/// 生成单次轻量节点探测脚本（仅采集真实系统资源，供侧边栏服务器节点列表快速采样）
pub fn build_node_probe_script() -> String {
    r#"echo "===YS_SYS==="
echo "HOSTNAME=$(hostname 2>/dev/null || uname -n 2>/dev/null || true)"
OS_VAL=""
if [ -r /etc/os-release ]; then
  OS_VAL=$(grep -m1 '^PRETTY_NAME=' /etc/os-release 2>/dev/null | cut -d= -f2- | tr -d '"')
fi
if [ -z "$OS_VAL" ]; then OS_VAL=$(uname -srm 2>/dev/null || true); fi
echo "OS=$OS_VAL"
echo "UPTIME=$(awk '{print $1}' /proc/uptime 2>/dev/null || true)"
echo "LOAD=$(awk '{print $1, $2, $3}' /proc/loadavg 2>/dev/null || true)"
echo "CORES=$(nproc 2>/dev/null || grep -c '^processor' /proc/cpuinfo 2>/dev/null || true)"
echo "CPU1=$(head -n 1 /proc/stat 2>/dev/null || true)"
(sleep 0.2 2>/dev/null || sleep 1) && echo "CPU2=$(head -n 1 /proc/stat 2>/dev/null || true)" || true
echo "MEM_TOTAL=$(awk '/^MemTotal:/{print $2}' /proc/meminfo 2>/dev/null || true)"
echo "MEM_AVAIL=$(awk '/^MemAvailable:/{print $2}' /proc/meminfo 2>/dev/null || true)"
echo "MEM_FALLBACK=$(awk '/^(MemFree|Buffers|Cached):/{s+=$2} END{print s+0}' /proc/meminfo 2>/dev/null || true)"
echo "DISK=$(df -Pk / 2>/dev/null | tail -n 1 || true)"
"#
    .to_string()
}

/// 解析轻量节点探针输出，严格拒绝无标记的异常响应，缺失指标以 None 表示而非伪造默认值
pub fn parse_node_probe(
    server_id: i64,
    raw: &str,
    sampled_at: String,
    latency_ms: u64,
) -> Result<ServerNodeMetrics, String> {
    let mut in_sys = false;
    let mut kv: HashMap<&str, &str> = HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == "===YS_SYS===" {
            in_sys = true;
            continue;
        }
        if !in_sys || trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("===YS_") {
            break;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            kv.insert(k.trim(), v.trim());
        }
    }
    if !in_sys {
        let snippet: String = raw.trim().chars().take(160).collect();
        return Err(if snippet.is_empty() {
            "服务器未返回有效系统探针数据".into()
        } else {
            format!("服务器返回非预期输出: {snippet}")
        });
    }

    let hostname = kv.get("HOSTNAME").copied().unwrap_or("").to_string();
    let os_name = kv.get("OS").copied().unwrap_or("").to_string();
    let uptime_secs = kv
        .get("UPTIME")
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<f64>().ok())
        .map(|v| v.max(0.0) as u64);
    let load_1m = kv
        .get("LOAD")
        .and_then(|s| s.split_whitespace().next())
        .and_then(|p| p.parse::<f64>().ok());
    let cpu_cores = kv
        .get("CORES")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&c| c > 0);
    let cpu_percent = match (kv.get("CPU1"), kv.get("CPU2")) {
        (Some(c1), Some(c2)) => compute_cpu_percent(c1, c2),
        _ => None,
    };

    let mem_total_kb = kv
        .get("MEM_TOTAL")
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&v| v > 0);
    let (mem_total_mb, mem_used_mb, mem_percent) = match mem_total_kb {
        Some(total_kb) => {
            let avail_kb = kv
                .get("MEM_AVAIL")
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse::<u64>().ok())
                .or_else(|| kv.get("MEM_FALLBACK").and_then(|s| s.parse::<u64>().ok()))
                .unwrap_or(0)
                .min(total_kb);
            let used_kb = total_kb.saturating_sub(avail_kb);
            (
                Some(total_kb / 1024),
                Some(used_kb / 1024),
                Some(round1((used_kb as f64 / total_kb as f64) * 100.0)),
            )
        }
        None => (None, None, None),
    };

    let (disk_percent, disk_avail_gb) = kv
        .get("DISK")
        .and_then(|line| {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 6 {
                return None;
            }
            let avail_kb = parts[3].parse::<u64>().unwrap_or(0);
            let (_, total_gb, _, pct) = parse_df_line(line);
            if total_gb > 0.0 {
                Some((Some(pct), Some(round1(avail_kb as f64 / 1_048_576.0))))
            } else {
                None
            }
        })
        .unwrap_or((None, None));

    Ok(ServerNodeMetrics {
        server_id,
        online: true,
        latency_ms,
        sampled_at,
        hostname,
        os_name,
        cpu_cores,
        cpu_percent,
        mem_total_mb,
        mem_used_mb,
        mem_percent,
        disk_percent,
        disk_avail_gb,
        load_1m,
        uptime_secs,
        error: None,
    })
}

/// 生成单次复合只读探针脚本（POSIX /bin/sh 兼容，零 jq/python 硬依赖）
pub fn build_probe_script() -> String {
    r#"if [ "$(id -u)" -eq 0 ]; then SUDO=""; elif command -v sudo >/dev/null 2>&1 && sudo -n true 2>/dev/null; then SUDO="sudo -n"; else SUDO=""; fi
echo "===YS_SYS==="
echo "HOSTNAME=$(hostname 2>/dev/null || uname -n 2>/dev/null || true)"
OS_VAL=""
if [ -r /etc/os-release ]; then
  OS_VAL=$(grep -m1 '^PRETTY_NAME=' /etc/os-release 2>/dev/null | cut -d= -f2- | tr -d '"')
fi
if [ -z "$OS_VAL" ]; then OS_VAL=$(uname -srm 2>/dev/null || true); fi
echo "OS=$OS_VAL"
UP1=$(awk '{print $1}' /proc/uptime 2>/dev/null || true)
echo "UPTIME=$UP1"
echo "LOAD=$(awk '{print $1, $2, $3}' /proc/loadavg 2>/dev/null || true)"
echo "CORES=$(nproc 2>/dev/null || grep -c '^processor' /proc/cpuinfo 2>/dev/null || echo 1)"
echo "CPU1=$(head -n 1 /proc/stat 2>/dev/null || true)"
echo "NET1=$(awk 'NR>2 && $1 !~ /^lo:/ {rx+=$2; tx+=$10} END{printf "%.0f %.0f", rx+0, tx+0}' /proc/net/dev 2>/dev/null || true)"
(sleep 0.2 2>/dev/null || sleep 1) && {
  echo "CPU2=$(head -n 1 /proc/stat 2>/dev/null || true)"
  echo "NET2=$(awk 'NR>2 && $1 !~ /^lo:/ {rx+=$2; tx+=$10} END{printf "%.0f %.0f", rx+0, tx+0}' /proc/net/dev 2>/dev/null || true)"
  echo "UP2=$(awk '{print $1}' /proc/uptime 2>/dev/null || true)"
} || true
echo "MEM_TOTAL=$(awk '/^MemTotal:/{print $2}' /proc/meminfo 2>/dev/null || true)"
echo "MEM_AVAIL=$(awk '/^MemAvailable:/{print $2}' /proc/meminfo 2>/dev/null || true)"
echo "MEM_FALLBACK=$(awk '/^(MemFree|Buffers|Cached):/{s+=$2} END{print s+0}' /proc/meminfo 2>/dev/null || true)"
echo "SWAP_TOTAL=$(awk '/^SwapTotal:/{print $2}' /proc/meminfo 2>/dev/null || true)"
echo "SWAP_FREE=$(awk '/^SwapFree:/{print $2}' /proc/meminfo 2>/dev/null || true)"
echo "TCP_STATES=$(awk 'FNR>1{c[$4]++} END{printf "%d %d %d %d", c["01"]+0, c["06"]+0, c["08"]+0, c["0A"]+0}' /proc/net/tcp /proc/net/tcp6 2>/dev/null || true)"
echo "DISK=$(df -Pk / 2>/dev/null | tail -n 1 || true)"

echo "===YS_DISKS==="
df -PTk 2>/dev/null || df -Pk 2>/dev/null || true

echo "===YS_PORTS==="
if command -v ss >/dev/null 2>&1; then
  $SUDO ss -tlnp 2>/dev/null || ss -tlnp 2>/dev/null || ss -tln 2>/dev/null || true
elif command -v netstat >/dev/null 2>&1; then
  $SUDO netstat -tlnp 2>/dev/null || netstat -tlnp 2>/dev/null || netstat -tln 2>/dev/null || true
fi

echo "===YS_PROCS==="
if ps -eo pid=,ppid=,user:24=,pcpu=,pmem=,rss=,etimes=,comm=,args= --sort=-rss >/dev/null 2>&1; then
  ps -eo pid=,ppid=,user:24=,pcpu=,pmem=,rss=,etimes=,comm=,args= --sort=-rss 2>/dev/null || true
else
  ps -eo pid=,ppid=,user=,pcpu=,pmem=,rss=,comm=,args= 2>/dev/null || true
fi

echo "===YS_PROC_META==="
PIDS=$(ps -eo pid=,rss=,comm= --sort=-rss 2>/dev/null | awk '$2>0{print $1}' | head -n 80)
if [ -z "$PIDS" ]; then
  PIDS=$(ps -eo rss=,pid= 2>/dev/null | sort -rn | awk '$1>0{print $2}' | head -n 80)
fi
for p in $PIDS; do
  CWD=$(readlink "/proc/$p/cwd" 2>/dev/null | tr '\t\r\n' '   ' || true)
  UNIT=""
  if [ -r "/proc/$p/cgroup" ]; then
    UNIT=$(grep -oE '[^/[:space:]]+\.service' "/proc/$p/cgroup" 2>/dev/null | head -n 1 || true)
  fi
  if [ -n "$CWD" ] || [ -n "$UNIT" ]; then
    printf '%s\t%s\t%s\n' "$p" "$CWD" "$UNIT"
  fi
done

echo "===YS_SYSTEMD==="
if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
  echo "HAS_SYSTEMD=1"
  systemctl list-units --type=service --state=loaded --no-pager --no-legend --plain 2>/dev/null | head -n 1000 || true
fi

echo "===YS_DOCKER==="
if command -v docker >/dev/null 2>&1; then
  echo "HAS_DOCKER=1"
  $SUDO docker ps -a --format '{{.ID}}	{{.Names}}	{{.Image}}	{{.Status}}	{{.Ports}}' 2>/dev/null || docker ps -a --format '{{.ID}}	{{.Names}}	{{.Image}}	{{.Status}}	{{.Ports}}' 2>/dev/null || true
fi
"#
    .to_string()
}

/// 离线解析复合探针文本为结构化快照数据
pub fn parse_probe(raw: &str) -> ParsedProbe {
    let mut sections: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut current: Option<&str> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        match trimmed {
            "===YS_SYS===" | "===YS_DISKS===" | "===YS_PORTS===" | "===YS_PROCS==="
            | "===YS_PROC_META===" | "===YS_SYSTEMD===" | "===YS_DOCKER===" => {
                current = Some(trimmed);
            }
            _ => {
                if let Some(sec) = current {
                    if !trimmed.is_empty() {
                        sections.entry(sec).or_default().push(line);
                    }
                }
            }
        }
    }

    let mut system = parse_sys(sections.get("===YS_SYS===").map(Vec::as_slice).unwrap_or(&[]));
    let disks = parse_disks(
        sections
            .get("===YS_DISKS===")
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    );
    if !disks.is_empty() {
        system.disks = disks;
    } else if system.disk_total_gb > 0.0 {
        system.disks = vec![DiskMount {
            filesystem: String::new(),
            mount: system.disk_mount.clone(),
            total_gb: system.disk_total_gb,
            used_gb: system.disk_used_gb,
            avail_gb: round1((system.disk_total_gb - system.disk_used_gb).max(0.0)),
            percent: system.disk_percent,
        }];
    }

    let (pid_ports, raw_port_entries, total_listening_ports) =
        parse_ports(sections.get("===YS_PORTS===").map(Vec::as_slice).unwrap_or(&[]));
    let proc_meta = parse_proc_meta(
        sections
            .get("===YS_PROC_META===")
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    );
    let processes = parse_procs(
        sections.get("===YS_PROCS===").map(Vec::as_slice).unwrap_or(&[]),
        &pid_ports,
        &proc_meta,
    );
    let listening_ports = assemble_port_bindings(&raw_port_entries, &processes);
    let (has_systemd, systemd_services) = parse_systemd(
        sections
            .get("===YS_SYSTEMD===")
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    );
    let (has_docker, docker_containers) = parse_docker(
        sections
            .get("===YS_DOCKER===")
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    );

    ParsedProbe {
        system,
        processes,
        systemd_services,
        has_systemd,
        docker_containers,
        has_docker,
        listening_ports,
        total_listening_ports,
    }
}

/// 将探针结果与数据库中的固定服务、云梭关联项目聚合为最终快照
pub fn assemble_snapshot(
    server: &Server,
    sampled_at: String,
    latency_ms: u64,
    probe: ParsedProbe,
    remote_services: Vec<RemoteService>,
    linked_profiles: Vec<(DeployProfile, Project)>,
) -> ServerSnapshot {
    let is_prod_server = linked_profiles.iter().any(|(p, _)| p.is_prod);

    let remote_service_statuses = remote_services
        .into_iter()
        .map(|svc| match_remote_service(svc, &probe.processes, &probe.systemd_services))
        .collect();

    let linked_project_statuses = linked_profiles
        .into_iter()
        .map(|(profile, project)| {
            match_linked_project(profile, project, &probe.processes, &probe.systemd_services)
        })
        .collect();

    let active_business_procs = probe.processes.iter().filter(|p| !p.is_system).count();

    ServerSnapshot {
        server_id: server.id,
        server_name: server.name.clone(),
        server_type: server.server_type.clone(),
        is_prod_server,
        sampled_at,
        latency_ms,
        system: probe.system,
        processes: probe.processes,
        systemd_services: probe.systemd_services,
        has_systemd: probe.has_systemd,
        docker_containers: probe.docker_containers,
        has_docker: probe.has_docker,
        remote_services: remote_service_statuses,
        linked_projects: linked_project_statuses,
        listening_ports: probe.listening_ports,
        total_listening_ports: probe.total_listening_ports,
        active_business_procs,
    }
}

fn parse_sys(lines: &[&str]) -> SystemSummary {
    let mut kv: HashMap<&str, &str> = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.trim().split_once('=') {
            kv.insert(k.trim(), v.trim());
        }
    }

    let hostname = kv.get("HOSTNAME").copied().unwrap_or("").to_string();
    let os_name = kv.get("OS").copied().unwrap_or("").to_string();
    let uptime_secs = kv
        .get("UPTIME")
        .and_then(|s| s.parse::<f64>().ok())
        .map(|v| v.max(0.0) as u64)
        .unwrap_or(0);

    let mut load_avg = [0.0f64; 3];
    if let Some(load_str) = kv.get("LOAD") {
        for (i, part) in load_str.split_whitespace().take(3).enumerate() {
            if let Ok(v) = part.parse::<f64>() {
                load_avg[i] = v;
            }
        }
    }

    let cpu_cores = kv
        .get("CORES")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&c| c > 0)
        .unwrap_or(1);

    let cpu_percent = match (kv.get("CPU1"), kv.get("CPU2")) {
        (Some(c1), Some(c2)) => compute_cpu_percent(c1, c2),
        _ => None,
    };

    let mem_total_kb = kv
        .get("MEM_TOTAL")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let mem_avail_kb = kv
        .get("MEM_AVAIL")
        .filter(|s| !s.is_empty())
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| {
            kv.get("MEM_FALLBACK")
                .and_then(|s| s.parse::<u64>().ok())
        })
        .unwrap_or(0)
        .min(mem_total_kb);
    let mem_used_kb = mem_total_kb.saturating_sub(mem_avail_kb);
    let mem_total_mb = mem_total_kb / 1024;
    let mem_used_mb = mem_used_kb / 1024;
    let mem_percent = if mem_total_kb > 0 {
        round1((mem_used_kb as f64 / mem_total_kb as f64) * 100.0)
    } else {
        0.0
    };

    let swap_total_kb = kv
        .get("SWAP_TOTAL")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let swap_free_kb = kv
        .get("SWAP_FREE")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
        .min(swap_total_kb);
    let swap_used_kb = swap_total_kb.saturating_sub(swap_free_kb);
    let swap_total_mb = swap_total_kb / 1024;
    let swap_used_mb = swap_used_kb / 1024;
    let swap_percent = if swap_total_kb > 0 {
        round1((swap_used_kb as f64 / swap_total_kb as f64) * 100.0)
    } else {
        0.0
    };

    let (net_rx_kbps, net_tx_kbps) = compute_net_kbps(
        kv.get("NET1").copied(),
        kv.get("NET2").copied(),
        kv.get("UPTIME").copied(),
        kv.get("UP2").copied(),
    );

    let mut tcp = TcpSummary::default();
    if let Some(ts) = kv.get("TCP_STATES") {
        let nums: Vec<u32> = ts
            .split_whitespace()
            .filter_map(|p| p.parse::<u32>().ok())
            .collect();
        if nums.len() >= 4 {
            tcp.established = nums[0];
            tcp.time_wait = nums[1];
            tcp.close_wait = nums[2];
            tcp.listen = nums[3];
        }
    }

    let (disk_mount, disk_total_gb, disk_used_gb, disk_percent) = kv
        .get("DISK")
        .map(|s| parse_df_line(s))
        .unwrap_or_else(|| ("/".into(), 0.0, 0.0, 0.0));

    SystemSummary {
        hostname,
        os_name,
        uptime_secs,
        load_avg,
        cpu_cores,
        cpu_percent,
        mem_total_mb,
        mem_used_mb,
        mem_percent,
        swap_total_mb,
        swap_used_mb,
        swap_percent,
        net_rx_kbps,
        net_tx_kbps,
        tcp,
        disk_mount,
        disk_total_gb,
        disk_used_gb,
        disk_percent,
        disks: Vec::new(),
    }
}

fn compute_net_kbps(
    net1: Option<&str>,
    net2: Option<&str>,
    up1: Option<&str>,
    up2: Option<&str>,
) -> (Option<f64>, Option<f64>) {
    let parse_pair = |s: &str| -> Option<(u64, u64)> {
        let mut it = s.split_whitespace();
        let rx = it.next()?.parse::<f64>().ok()? as u64;
        let tx = it.next()?.parse::<f64>().ok()? as u64;
        Some((rx, tx))
    };
    let (Some(n1), Some(n2)) = (net1.and_then(parse_pair), net2.and_then(parse_pair)) else {
        return (None, None);
    };
    let dt = match (
        up1.and_then(|s| s.parse::<f64>().ok()),
        up2.and_then(|s| s.parse::<f64>().ok()),
    ) {
        (Some(t1), Some(t2)) if t2 > t1 + 0.02 => t2 - t1,
        _ => 0.2,
    };
    let drx = n2.0.saturating_sub(n1.0) as f64;
    let dtx = n2.1.saturating_sub(n1.1) as f64;
    (
        Some(round1(drx / 1024.0 / dt)),
        Some(round1(dtx / 1024.0 / dt)),
    )
}

fn parse_disks(lines: &[&str]) -> Vec<DiskMount> {
    const IGNORED_FS: &[&str] = &[
        "tmpfs",
        "devtmpfs",
        "overlay",
        "squashfs",
        "proc",
        "sysfs",
        "devpts",
        "cgroup",
        "cgroup2",
        "pstore",
        "efivarfs",
        "bpf",
        "autofs",
        "mqueue",
        "hugetlbfs",
        "debugfs",
        "tracefs",
        "securityfs",
        "configfs",
        "fusectl",
        "nsfs",
        "ramfs",
        "binfmt_misc",
        "rpc_pipefs",
        "iso9660",
    ];
    let mut raw_list: Vec<DiskMount> = Vec::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("Filesystem") {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() < 6 {
            continue;
        }
        let filesystem = parts[0];
        // 判断是 df -PTk（7列：第2列为 fstype）还是 df -Pk（6列）
        let (fs_type, idx_total) = if parts.len() >= 7 && parts[2].chars().all(|c| c.is_ascii_digit()) {
            (parts[1].to_lowercase(), 2usize)
        } else {
            (String::new(), 1usize)
        };
        if parts.len() < idx_total + 5 {
            continue;
        }
        if !fs_type.is_empty() && IGNORED_FS.contains(&fs_type.as_str()) {
            continue;
        }
        let lower_dev = filesystem.to_lowercase();
        if IGNORED_FS.contains(&lower_dev.as_str()) || lower_dev == "none" || lower_dev == "udev" {
            continue;
        }
        let total_kb = parts[idx_total].parse::<u64>().unwrap_or(0);
        if total_kb < 65_536 {
            // 过滤小于 64MB 的微型伪分区
            continue;
        }
        let used_kb = parts[idx_total + 1].parse::<u64>().unwrap_or(0);
        let avail_kb = parts[idx_total + 2].parse::<u64>().unwrap_or(0);
        let pct = parts[idx_total + 3]
            .trim_end_matches('%')
            .parse::<f64>()
            .unwrap_or_else(|_| (used_kb as f64 / total_kb as f64) * 100.0);
        let mount = parts[idx_total + 4..].join(" ");
        if mount.starts_with("/snap/")
            || mount.starts_with("/run/")
            || mount.starts_with("/sys/")
            || mount.starts_with("/proc/")
            || mount == "/dev"
            || mount.starts_with("/dev/")
            || mount.contains("/docker/overlay2")
            || mount.contains("/kubelet/pods")
        {
            continue;
        }
        raw_list.push(DiskMount {
            filesystem: filesystem.to_string(),
            mount,
            total_gb: round1(total_kb as f64 / 1_048_576.0),
            used_gb: round1(used_kb as f64 / 1_048_576.0),
            avail_gb: round1(avail_kb as f64 / 1_048_576.0),
            percent: round1(pct.clamp(0.0, 100.0)),
        });
    }

    // 同一块块设备存在 bind mount 时保留路径最短的主挂载点
    raw_list.sort_by(|a, b| a.mount.len().cmp(&b.mount.len()).then_with(|| a.mount.cmp(&b.mount)));
    let mut seen_dev: HashSet<String> = HashSet::new();
    let mut seen_mount: HashSet<String> = HashSet::new();
    let mut deduped = Vec::new();
    for d in raw_list {
        if !seen_mount.insert(d.mount.clone()) {
            continue;
        }
        if d.filesystem.starts_with("/dev/") && !seen_dev.insert(d.filesystem.clone()) {
            continue;
        }
        deduped.push(d);
    }

    // 排序：根分区 `/` 第一，其余按容量或使用率排序方便排障
    deduped.sort_by(|a, b| {
        (a.mount != "/")
            .cmp(&(b.mount != "/"))
            .then_with(|| b.percent.partial_cmp(&a.percent).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| a.mount.cmp(&b.mount))
    });
    deduped
}

fn compute_cpu_percent(c1: &str, c2: &str) -> Option<f64> {
    let parse_stat = |s: &str| -> Option<(u64, u64)> {
        let mut it = s.split_whitespace();
        let tag = it.next()?;
        if !tag.starts_with("cpu") {
            return None;
        }
        let nums: Vec<u64> = it.filter_map(|p| p.parse::<u64>().ok()).collect();
        if nums.len() < 4 {
            return None;
        }
        let idle = nums[3].saturating_add(*nums.get(4).unwrap_or(&0));
        let total: u64 = nums.iter().copied().sum();
        Some((total, idle))
    };
    let (t1, i1) = parse_stat(c1)?;
    let (t2, i2) = parse_stat(c2)?;
    let dt = t2.saturating_sub(t1);
    if dt == 0 {
        return None;
    }
    let di = i2.saturating_sub(i1).min(dt);
    let busy = dt.saturating_sub(di);
    Some(round1(((busy as f64) / (dt as f64) * 100.0).clamp(0.0, 100.0)))
}

fn parse_df_line(line: &str) -> (String, f64, f64, f64) {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 6 {
        return ("/".into(), 0.0, 0.0, 0.0);
    }
    let total_kb = parts[1].parse::<u64>().unwrap_or(0);
    let used_kb = parts[2].parse::<u64>().unwrap_or(0);
    let pct = parts[4]
        .trim_end_matches('%')
        .parse::<f64>()
        .unwrap_or_else(|_| {
            if total_kb > 0 {
                (used_kb as f64 / total_kb as f64) * 100.0
            } else {
                0.0
            }
        });
    let mount = parts[5].to_string();
    (
        mount,
        round1(total_kb as f64 / 1_048_576.0),
        round1(used_kb as f64 / 1_048_576.0),
        round1(pct),
    )
}

#[derive(Debug, Clone)]
struct RawPortEntry {
    proto: String,
    listen_addr: String,
    port: u16,
    pid: Option<u32>,
    prog_hint: String,
}

fn parse_ports(lines: &[&str]) -> (HashMap<u32, Vec<u16>>, Vec<RawPortEntry>, usize) {
    let mut map: HashMap<u32, BTreeSet<u16>> = HashMap::new();
    let mut all_ports: HashSet<u16> = HashSet::new();
    let mut entries: Vec<RawPortEntry> = Vec::new();

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("State")
            || trimmed.starts_with("Proto")
            || trimmed.starts_with("Active")
        {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }

        // 区分 ss -tlnp 与 netstat -tlnp
        if cols[0] == "LISTEN" || cols[0] == "UNCONN" {
            let proto = if cols[0] == "UNCONN" { "udp" } else { "tcp" };
            if let Some(port) = extract_port_from_addr(cols[3]) {
                all_ports.insert(port);
                let pids = extract_ss_pids(trimmed);
                let prog_hint = extract_ss_prog_name(trimmed).unwrap_or_default();
                if pids.is_empty() {
                    entries.push(RawPortEntry {
                        proto: proto.into(),
                        listen_addr: cols[3].to_string(),
                        port,
                        pid: None,
                        prog_hint,
                    });
                } else {
                    for pid in pids {
                        map.entry(pid).or_default().insert(port);
                        entries.push(RawPortEntry {
                            proto: proto.into(),
                            listen_addr: cols[3].to_string(),
                            port,
                            pid: Some(pid),
                            prog_hint: prog_hint.clone(),
                        });
                    }
                }
            }
        } else if cols[0].starts_with("tcp") || cols[0].starts_with("udp") {
            let proto = if cols[0].starts_with("udp") { "udp" } else { "tcp" };
            if let Some(port) = extract_port_from_addr(cols[3]) {
                all_ports.insert(port);
                let mut found_pid: Option<u32> = None;
                let mut found_prog = String::new();
                // 兼容 netstat 第 7 列含空格的进程名（如 `101/nginx: master`）
                for tok in cols.iter().skip(5) {
                    if let Some((pid_str, prog)) = tok.split_once('/') {
                        if !prog.is_empty() && pid_str.chars().all(|c| c.is_ascii_digit()) {
                            if let Ok(pid) = pid_str.parse::<u32>() {
                                map.entry(pid).or_default().insert(port);
                                found_pid = Some(pid);
                                found_prog = prog.trim_end_matches(':').to_string();
                                break;
                            }
                        }
                    }
                }
                entries.push(RawPortEntry {
                    proto: proto.into(),
                    listen_addr: cols[3].to_string(),
                    port,
                    pid: found_pid,
                    prog_hint: found_prog,
                });
            }
        }
    }

    let out = map
        .into_iter()
        .map(|(pid, set)| (pid, set.into_iter().collect()))
        .collect();
    (out, entries, all_ports.len())
}

fn extract_ss_prog_name(line: &str) -> Option<String> {
    let idx = line.find("users:((\"")?;
    let after = &line[idx + 9..];
    let end = after.find('"')?;
    Some(after[..end].to_string())
}

fn assemble_port_bindings(
    raw_entries: &[RawPortEntry],
    processes: &[RemoteProcess],
) -> Vec<PortBinding> {
    let by_pid: HashMap<u32, &RemoteProcess> = processes.iter().map(|p| (p.pid, p)).collect();
    // 对折叠进 Nginx master 的子进程，端口也能通过 port 反查到对应进程
    let mut by_port: HashMap<u16, &RemoteProcess> = HashMap::new();
    for p in processes {
        for &pt in &p.ports {
            by_port.entry(pt).or_insert(p);
        }
    }

    let mut seen: HashSet<(u16, String, Option<u32>)> = HashSet::new();
    let mut bindings = Vec::new();

    for e in raw_entries {
        let proc_match = e
            .pid
            .and_then(|pid| by_pid.get(&pid).copied())
            .or_else(|| by_port.get(&e.port).copied());
        let effective_pid = proc_match.map(|p| p.pid).or(e.pid);
        let key = (e.port, e.proto.clone(), effective_pid);
        if !seen.insert(key) {
            continue;
        }

        if let Some(p) = proc_match {
            bindings.push(PortBinding {
                proto: e.proto.clone(),
                listen_addr: e.listen_addr.clone(),
                port: e.port,
                pid: Some(p.pid),
                process_name: p.display_name.clone(),
                category: p.category.clone(),
                user: p.user.clone(),
                cwd: p.cwd.clone(),
                args: p.args.clone(),
                systemd_unit: p.systemd_unit.clone(),
                protected: p.protected,
            });
        } else {
            bindings.push(PortBinding {
                proto: e.proto.clone(),
                listen_addr: e.listen_addr.clone(),
                port: e.port,
                pid: e.pid,
                process_name: if e.prog_hint.is_empty() {
                    "未知进程（权限受限）".into()
                } else {
                    e.prog_hint.clone()
                },
                category: "other".into(),
                user: "-".into(),
                cwd: String::new(),
                args: String::new(),
                systemd_unit: None,
                protected: e.port == 22,
            });
        }
    }

    bindings.sort_by(|a, b| a.port.cmp(&b.port).then_with(|| a.proto.cmp(&b.proto)));
    bindings
}

fn extract_port_from_addr(addr: &str) -> Option<u16> {
    let (_, port_str) = addr.rsplit_once(':')?;
    port_str.parse::<u16>().ok()
}

fn extract_ss_pids(line: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    let mut rest = line;
    while let Some(idx) = rest.find("pid=") {
        let after = &rest[idx + 4..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(pid) = digits.parse::<u32>() {
            pids.push(pid);
        }
        rest = after;
    }
    pids
}

fn parse_proc_meta(lines: &[&str]) -> HashMap<u32, (String, Option<String>)> {
    let mut map = HashMap::new();
    for line in lines {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.is_empty() {
            continue;
        }
        if let Ok(pid) = parts[0].trim().parse::<u32>() {
            let cwd = parts.get(1).copied().unwrap_or("").trim().to_string();
            let unit = parts
                .get(2)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            map.insert(pid, (cwd, unit));
        }
    }
    map
}

fn parse_procs(
    lines: &[&str],
    pid_ports: &HashMap<u32, Vec<u16>>,
    proc_meta: &HashMap<u32, (String, Option<String>)>,
) -> Vec<RemoteProcess> {
    let mut raw_procs = Vec::new();
    for line in lines {
        if let Some(p) = parse_ps_line(line, pid_ports, proc_meta) {
            raw_procs.push(p);
        }
    }

    // Nginx worker 折叠至对应 master 进程
    let mut master_indices: HashMap<u32, usize> = HashMap::new();
    for (i, p) in raw_procs.iter().enumerate() {
        if p.category == "nginx" && p.args.to_lowercase().contains("master process") {
            master_indices.insert(p.pid, i);
        }
    }

    let mut folded_indices: HashSet<usize> = HashSet::new();
    for i in 0..raw_procs.len() {
        let p = &raw_procs[i];
        let lower_args = p.args.to_lowercase();
        let is_nginx_child = p.category == "nginx"
            && (lower_args.contains("worker process")
                || lower_args.contains("cache manager")
                || lower_args.contains("cache loader"));
        if is_nginx_child {
            if let Some(&master_idx) = master_indices.get(&p.ppid) {
                let cpu = p.cpu_percent;
                let mem = p.mem_percent;
                let rss = p.rss_kb;
                let child_ports = p.ports.clone();
                let master = &mut raw_procs[master_idx];
                master.worker_count += 1;
                master.cpu_percent = round1(master.cpu_percent + cpu);
                master.mem_percent = round1(master.mem_percent + mem);
                master.rss_kb = master.rss_kb.saturating_add(rss);
                let mut merged: BTreeSet<u16> = master.ports.iter().copied().collect();
                merged.extend(child_ports);
                master.ports = merged.into_iter().collect();
                folded_indices.insert(i);
            }
        }
    }

    let mut result: Vec<RemoteProcess> = raw_procs
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !folded_indices.contains(i))
        .map(|(_, p)| p)
        .collect();

    // 业务进程在前（监听端口优先 + 内存降序），系统进程在后
    result.sort_by(|a, b| {
        a.is_system
            .cmp(&b.is_system)
            .then_with(|| b.ports.is_empty().cmp(&a.ports.is_empty()))
            .then_with(|| b.rss_kb.cmp(&a.rss_kb))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    result
}

fn parse_ps_line(
    line: &str,
    pid_ports: &HashMap<u32, Vec<u16>>,
    proc_meta: &HashMap<u32, (String, Option<String>)>,
) -> Option<RemoteProcess> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.contains("===YS_") {
        return None;
    }

    // 依次切出前 6 个固定空白列：pid, ppid, user, pcpu, pmem, rss
    let (pid_s, rest) = split_next_token(trimmed)?;
    let (ppid_s, rest) = split_next_token(rest)?;
    let (user, rest) = split_next_token(rest)?;
    let (pcpu_s, rest) = split_next_token(rest)?;
    let (pmem_s, rest) = split_next_token(rest)?;
    let (rss_s, rest) = split_next_token(rest)?;

    let pid = pid_s.parse::<u32>().ok()?;
    let ppid = ppid_s.parse::<u32>().ok()?;
    let cpu_percent = round1(pcpu_s.parse::<f64>().unwrap_or(0.0));
    let mem_percent = round1(pmem_s.parse::<f64>().unwrap_or(0.0));
    let rss_kb = rss_s.parse::<u64>().unwrap_or(0);

    // 兼容带 etimes（第 7 列为纯数字）与不带 etimes 两种 ps 输出
    let (col7, rest7) = split_next_token(rest)?;
    let (uptime_secs, comm, args) = if col7.chars().all(|c| c.is_ascii_digit()) {
        let (c, a) = split_next_token(rest7)?;
        (col7.parse::<u64>().ok(), c, a.trim())
    } else {
        (None, col7, rest7.trim())
    };

    // 过滤内核线程与探针自身子命令
    if (args.starts_with('[') && args.ends_with(']'))
        || (comm.starts_with('[') && comm.ends_with(']'))
        || args.contains("ps -eo pid=")
        || args.contains("ss -tlnp")
    {
        return None;
    }

    let (cwd, systemd_unit) = proc_meta
        .get(&pid)
        .cloned()
        .unwrap_or_else(|| (String::new(), None));
    let ports = pid_ports.get(&pid).cloned().unwrap_or_default();
    let (is_system, protected) = detect_system_and_protected(pid, comm, args);
    let (category, display_name) = classify_process(comm, args, &cwd);

    Some(RemoteProcess {
        pid,
        ppid,
        user: user.to_string(),
        category,
        display_name,
        comm: comm.to_string(),
        args: args.to_string(),
        cpu_percent,
        mem_percent,
        rss_kb,
        uptime_secs,
        ports,
        cwd,
        systemd_unit,
        worker_count: 0,
        is_system,
        protected,
    })
}

fn split_next_token(s: &str) -> Option<(&str, &str)> {
    let trimmed = s.trim_start();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.find(char::is_whitespace) {
        Some(idx) => Some((&trimmed[..idx], &trimmed[idx..])),
        None => Some((trimmed, "")),
    }
}

fn detect_system_and_protected(pid: u32, comm: &str, args: &str) -> (bool, bool) {
    let lc = comm.to_lowercase();
    let la = args.to_lowercase();
    let protected = pid <= 1
        || lc.starts_with("sshd")
        || matches!(lc.as_str(), "systemd" | "init" | "bt-panel" | "bt-task")
        || la.contains("/sshd")
        || la.contains("sshd-session")
        || la.contains("bt-panel")
        || la.contains("bt-task")
        || la.contains("panel/task.py");

    let is_system = protected
        || lc.starts_with("systemd-")
        || matches!(
            lc.as_str(),
            "dbus-daemon"
                | "dbus-broker"
                | "rsyslogd"
                | "crond"
                | "cron"
                | "agetty"
                | "getty"
                | "udevd"
                | "irqbalance"
                | "polkitd"
                | "chronyd"
                | "ntpd"
                | "acpid"
                | "atd"
                | "auditd"
                | "lvmetad"
                | "multipathd"
                | "snapd"
                | "networkmanager"
                | "dhclient"
                | "tuned"
                | "containerd-shim"
        );
    (is_system, protected)
}

fn classify_process(comm: &str, args: &str, cwd: &str) -> (String, String) {
    let lc = comm.to_lowercase();
    let la = args.to_lowercase();

    // 1. Nginx（严格匹配进程名、首词可执行文件 basename 或官方进程标题，避免日志查看/配置路径误判）
    let first_bin = args
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_end_matches(':')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_lowercase();
    if lc == "nginx"
        || first_bin == "nginx"
        || la.contains("nginx: master process")
        || la.contains("nginx: worker process")
        || la.contains("nginx: cache ")
    {
        return ("nginx".into(), "Nginx".into());
    }

    // 2. Nacos（优先于普通 Java 匹配）
    if la.contains("nacos-server")
        || la.contains("com.alibaba.nacos")
        || la.contains("nacos.home")
    {
        return ("nacos".into(), "Nacos".into());
    }

    // 3. Java
    if lc == "java" || la.contains(".jar") || la.contains("catalina") || la.contains("org.springframework") {
        let name = extract_java_name(args).unwrap_or_else(|| "Java 进程".into());
        return ("java".into(), name);
    }

    // 4. Python
    if lc.starts_with("python")
        || lc == "uvicorn"
        || lc == "gunicorn"
        || lc == "celery"
        || la.contains("uvicorn")
        || la.contains("gunicorn")
        || la.contains("celery")
        || la.contains("manage.py")
        || la.contains(".py")
    {
        let name = extract_python_name(args).unwrap_or_else(|| comm.to_string());
        return ("python".into(), name);
    }

    // 5. Node / 前端服务
    if matches!(lc.as_str(), "node" | "nodejs" | "npm" | "pnpm" | "yarn" | "bun" | "deno" | "pm2")
        || la.contains("vite")
        || la.contains("next-server")
        || la.contains("nuxt")
        || la.contains("pm2")
    {
        let name = extract_node_name(comm, args, cwd);
        return ("node".into(), name);
    }

    // 6. 数据库与中间件
    if let Some(db_name) = match_database_name(&lc, &la) {
        return ("database".into(), db_name.into());
    }

    // 7. 其他业务进程
    ("other".into(), comm.to_string())
}

fn extract_java_name(args: &str) -> Option<String> {
    let tokens: Vec<&str> = args.split_whitespace().collect();
    for tok in &tokens {
        if let Some(v) = tok.strip_prefix("-Dspring.application.name=") {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    for w in tokens.windows(2) {
        if w[0] == "-jar" {
            let file = w[1].rsplit('/').next().unwrap_or(w[1]);
            if !file.is_empty() {
                return Some(file.to_string());
            }
        }
    }
    for tok in &tokens {
        if tok.to_lowercase().ends_with(".jar") {
            let file = tok.rsplit('/').next().unwrap_or(tok);
            if !file.is_empty() {
                return Some(file.to_string());
            }
        }
    }
    for tok in &tokens {
        if let Some(v) = tok.strip_prefix("-Dcatalina.base=") {
            let base = v.trim_end_matches('/').rsplit('/').next().unwrap_or("Tomcat");
            return Some(format!("Tomcat ({base})"));
        }
    }
    None
}

fn extract_python_name(args: &str) -> Option<String> {
    let tokens: Vec<&str> = args.split_whitespace().collect();
    for (i, tok) in tokens.iter().enumerate() {
        let base = tok.rsplit('/').next().unwrap_or(tok).to_lowercase();
        if matches!(base.as_str(), "uvicorn" | "gunicorn" | "celery") {
            if let Some(next) = tokens.get(i + 1) {
                if !next.starts_with('-') {
                    return Some(format!("{base} {next}"));
                }
            }
            return Some(base);
        }
    }
    for tok in &tokens {
        if tok.to_lowercase().ends_with(".py") {
            let file = tok.rsplit('/').next().unwrap_or(tok);
            if !file.is_empty() {
                return Some(file.to_string());
            }
        }
    }
    None
}

fn extract_node_name(comm: &str, args: &str, cwd: &str) -> String {
    let la = args.to_lowercase();
    if la.contains("pm2") {
        return "PM2".into();
    }
    if la.contains("next-server") {
        return "Next.js".into();
    }
    if la.contains("vite") {
        let dir = cwd.trim_end_matches('/').rsplit('/').next().unwrap_or("");
        return if dir.is_empty() {
            "Vite".into()
        } else {
            format!("Vite ({dir})")
        };
    }
    for tok in args.split_whitespace().skip(1) {
        let lt = tok.to_lowercase();
        if lt.ends_with(".js") || lt.ends_with(".mjs") || lt.ends_with(".cjs") || lt.ends_with(".ts") {
            let file = tok.rsplit('/').next().unwrap_or(tok);
            if !file.is_empty() {
                return file.to_string();
            }
        }
    }
    let dir = cwd.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if !dir.is_empty() {
        return format!("{comm} ({dir})");
    }
    comm.to_string()
}

fn match_database_name(lc: &str, la: &str) -> Option<&'static str> {
    if lc.contains("mysqld") || lc.contains("mariadbd") {
        Some("MySQL")
    } else if lc == "postgres" || lc == "postmaster" {
        Some("PostgreSQL")
    } else if lc.contains("redis") || la.contains("redis-server") {
        Some("Redis")
    } else if lc == "mongod" || lc == "mongos" {
        Some("MongoDB")
    } else if la.contains("rabbitmq") || lc == "beam.smp" && la.contains("rabbit") {
        Some("RabbitMQ")
    } else if la.contains("kafka.kafka") {
        Some("Kafka")
    } else if la.contains("elasticsearch") {
        Some("Elasticsearch")
    } else if lc == "minio" || la.contains("/minio") {
        Some("MinIO")
    } else if lc == "etcd" {
        Some("etcd")
    } else if la.contains("zookeeper") {
        Some("ZooKeeper")
    } else if lc.contains("clickhouse") {
        Some("ClickHouse")
    } else {
        None
    }
}

fn parse_systemd(lines: &[&str]) -> (bool, Vec<SystemdService>) {
    let mut has_systemd = false;
    let mut services = Vec::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed == "HAS_SYSTEMD=1" {
            has_systemd = true;
            continue;
        }
        let (unit, rest) = match split_next_token(trimmed) {
            Some(x) => x,
            None => continue,
        };
        if !unit.ends_with(".service") {
            continue;
        }
        let (load_state, rest) = match split_next_token(rest) {
            Some(x) => x,
            None => continue,
        };
        let (active_state, rest) = match split_next_token(rest) {
            Some(x) => x,
            None => continue,
        };
        let (sub_state, desc) = match split_next_token(rest) {
            Some(x) => x,
            None => continue,
        };
        let lower = unit.to_lowercase();
        let is_system = lower.starts_with("systemd-")
            || lower.starts_with("getty@")
            || lower.starts_with("serial-getty@")
            || lower.starts_with("user@")
            || lower.starts_with("dbus")
            || matches!(
                lower.as_str(),
                "ssh.service"
                    | "sshd.service"
                    | "cron.service"
                    | "crond.service"
                    | "rsyslog.service"
                    | "polkit.service"
                    | "udev.service"
                    | "irqbalance.service"
                    | "chrony.service"
                    | "chronyd.service"
                    | "networkmanager.service"
            );
        let category = classify_systemd_unit(&lower).to_string();
        services.push(SystemdService {
            unit: unit.to_string(),
            load_state: load_state.to_string(),
            active_state: active_state.to_string(),
            sub_state: sub_state.to_string(),
            description: desc.trim().to_string(),
            category,
            is_system,
        });
    }
    // 业务服务优先，运行中优先
    services.sort_by(|a, b| {
        a.is_system
            .cmp(&b.is_system)
            .then_with(|| (b.active_state == "active").cmp(&(a.active_state == "active")))
            .then_with(|| a.unit.cmp(&b.unit))
    });
    (has_systemd, services)
}

fn classify_systemd_unit(lower_unit: &str) -> &'static str {
    if lower_unit.contains("nginx") {
        "nginx"
    } else if lower_unit.contains("nacos") {
        "nacos"
    } else if lower_unit.contains("mysql")
        || lower_unit.contains("mariadb")
        || lower_unit.contains("redis")
        || lower_unit.contains("postgres")
        || lower_unit.contains("mongo")
        || lower_unit.contains("rabbit")
        || lower_unit.contains("kafka")
        || lower_unit.contains("elastic")
        || lower_unit.contains("minio")
    {
        "database"
    } else if lower_unit.contains("java") || lower_unit.contains("tomcat") || lower_unit.contains("spring") {
        "java"
    } else if lower_unit.contains("python") || lower_unit.contains("uvicorn") || lower_unit.contains("gunicorn") {
        "python"
    } else if lower_unit.contains("node") || lower_unit.contains("pm2") {
        "node"
    } else {
        "other"
    }
}

fn parse_docker(lines: &[&str]) -> (bool, Vec<DockerContainer>) {
    let mut has_docker = false;
    let mut list = Vec::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed == "HAS_DOCKER=1" {
            has_docker = true;
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        let status = cols[3].trim().to_string();
        let running = status.starts_with("Up");
        list.push(DockerContainer {
            id: cols[0].trim().to_string(),
            name: cols[1].trim().to_string(),
            image: cols[2].trim().to_string(),
            status,
            running,
            ports: cols.get(4).copied().unwrap_or("").trim().to_string(),
        });
    }
    (has_docker, list)
}

fn normalize_unit(unit: &str) -> String {
    let trimmed = unit.trim();
    if trimmed.ends_with(".service") {
        trimmed.to_string()
    } else {
        format!("{trimmed}.service")
    }
}

fn match_remote_service(
    service: RemoteService,
    processes: &[RemoteProcess],
    systemd_services: &[SystemdService],
) -> RemoteServiceStatus {
    let mv = service.match_value.trim();
    let mut matched_procs: Vec<&RemoteProcess> = Vec::new();
    let mut matched_unit: Option<String> = None;
    let mut status = "stopped".to_string();

    if service.match_type == "systemd" && !mv.is_empty() {
        let target_unit = normalize_unit(mv);
        let lower_target = target_unit.to_lowercase();
        if let Some(u) = systemd_services
            .iter()
            .find(|s| s.unit.to_lowercase() == lower_target)
        {
            matched_unit = Some(u.unit.clone());
            status = if u.active_state == "active" {
                "running".into()
            } else if u.active_state == "failed" {
                "failed".into()
            } else {
                "stopped".into()
            };
        }
        matched_procs = processes
            .iter()
            .filter(|p| {
                p.systemd_unit
                    .as_deref()
                    .map(|u| u.to_lowercase() == lower_target)
                    .unwrap_or(false)
            })
            .collect();
        if status == "stopped" && !matched_procs.is_empty() {
            status = "running".into();
        }
    } else if service.match_type == "port" {
        if let Ok(port) = mv.parse::<u16>() {
            matched_procs = processes.iter().filter(|p| p.ports.contains(&port)).collect();
            if !matched_procs.is_empty() {
                status = "running".into();
            }
        }
    } else if !mv.is_empty() {
        let kw = mv.to_lowercase();
        matched_procs = processes
            .iter()
            .filter(|p| {
                !p.is_system
                    && (p.args.to_lowercase().contains(&kw)
                        || p.display_name.to_lowercase().contains(&kw)
                        || p.comm.to_lowercase().contains(&kw))
            })
            .collect();
        if !matched_procs.is_empty() {
            status = "running".into();
        }
    }

    let pids: Vec<u32> = matched_procs.iter().map(|p| p.pid).collect();
    let mut ports_set = BTreeSet::new();
    let mut cpu = 0.0f64;
    let mut rss = 0u64;
    for p in &matched_procs {
        ports_set.extend(p.ports.iter().copied());
        cpu += p.cpu_percent;
        rss = rss.saturating_add(p.rss_kb);
        if matched_unit.is_none() {
            matched_unit = p.systemd_unit.clone();
        }
    }

    RemoteServiceStatus {
        service,
        status,
        pids,
        ports: ports_set.into_iter().collect(),
        cpu_percent: round1(cpu),
        rss_kb: rss,
        matched_unit,
    }
}

fn match_linked_project(
    profile: DeployProfile,
    project: Project,
    processes: &[RemoteProcess],
    systemd_services: &[SystemdService],
) -> LinkedProjectStatus {
    let deploy_mode = project.effective_deploy_mode().to_string();
    if deploy_mode == "extract" {
        let nginx = processes.iter().find(|p| p.category == "nginx");
        let (status, pids, ports, detail) = match nginx {
            Some(n) => (
                "nginx_running".to_string(),
                vec![n.pid],
                n.ports.clone(),
                format!(
                    "静态站点由 Nginx 托管 · {}/{}",
                    profile.remote_dir.trim_end_matches('/'),
                    profile.site_dir
                ),
            ),
            None => (
                "unknown".to_string(),
                Vec::new(),
                Vec::new(),
                format!(
                    "静态站点 · {}/{}（未检测到运行中的 Nginx）",
                    profile.remote_dir.trim_end_matches('/'),
                    profile.site_dir
                ),
            ),
        };
        return LinkedProjectStatus {
            project_id: project.id,
            project_name: project.name,
            project_type: project.kind,
            deploy_mode,
            env_name: profile.env_name,
            remote_dir: profile.remote_dir,
            site_dir: profile.site_dir,
            jar_name: profile.jar_name,
            restart_command: profile.restart_command,
            log_path: profile.log_path,
            is_prod: profile.is_prod,
            status,
            pids,
            ports,
            detail,
        };
    }

    // 单文件服务项目：优先按 remote_dir + jar_name / jar_name / restart_command 中的 systemd 单元匹配
    let mut matched: Vec<&RemoteProcess> = Vec::new();
    let jar = profile.jar_name.trim().to_lowercase();
    let dir = profile.remote_dir.trim_end_matches('/').to_lowercase();

    for p in processes.iter().filter(|p| !p.is_system) {
        let la = p.args.to_lowercase();
        let lcwd = p.cwd.trim_end_matches('/').to_lowercase();
        let hit_jar = !jar.is_empty() && (la.contains(&jar) || p.display_name.to_lowercase() == jar);
        let hit_dir = !dir.is_empty() && (la.contains(&dir) || lcwd == dir);
        if hit_jar || hit_dir {
            matched.push(p);
        }
    }

    let mut status = if !matched.is_empty() {
        "running".to_string()
    } else {
        "stopped".to_string()
    };

    // 若重启命令中显式指向某 systemd 服务，交叉参考其状态
    if status == "stopped" {
        if let Some(unit) = extract_systemd_unit_from_cmd(&profile.restart_command) {
            let target = normalize_unit(&unit).to_lowercase();
            if let Some(s) = systemd_services.iter().find(|x| x.unit.to_lowercase() == target) {
                if s.active_state == "active" {
                    status = "running".into();
                } else if s.active_state == "failed" {
                    status = "failed".into();
                }
            }
        }
    }

    let pids: Vec<u32> = matched.iter().map(|p| p.pid).collect();
    let mut ports_set = BTreeSet::new();
    for p in &matched {
        ports_set.extend(p.ports.iter().copied());
    }
    let detail = if !matched.is_empty() {
        format!(
            "匹配进程 {} 个（PID: {}）",
            matched.len(),
            pids.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
        )
    } else if status == "running" {
        "systemd 服务运行中".into()
    } else {
        "未检测到运行中的匹配进程".into()
    };

    LinkedProjectStatus {
        project_id: project.id,
        project_name: project.name,
        project_type: project.kind,
        deploy_mode,
        env_name: profile.env_name,
        remote_dir: profile.remote_dir,
        site_dir: profile.site_dir,
        jar_name: profile.jar_name,
        restart_command: profile.restart_command,
        log_path: profile.log_path,
        is_prod: profile.is_prod,
        status,
        pids,
        ports: ports_set.into_iter().collect(),
        detail,
    }
}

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

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_server() -> Server {
        Server {
            id: 1,
            name: "测试服".into(),
            host: "10.0.0.2".into(),
            port: 22,
            username: "root".into(),
            auth_type: "password".into(),
            key_path: None,
            has_credential: true,
            created_at: "".into(),
            server_type: "ssh".into(),
            panel_url: None,
            tls_insecure: false,
            pinned: false,
            sort_order: 0,
        }
    }

    #[test]
    fn parse_probe_handles_fallbacks_nginx_collapse_and_classification() {
        let raw = r#"
===YS_SYS===
HOSTNAME=prod-app-01
OS=Ubuntu 22.04.4 LTS
UPTIME=86420.55
LOAD=0.45 0.32 0.28
CORES=4
CPU1=cpu  1000 0 200 8800 0 0 0 0 0 0
CPU2=cpu  1250 0 250 9500 0 0 0 0 0 0
MEM_TOTAL=8192000
MEM_AVAIL=
MEM_FALLBACK=2048000
DISK=/dev/vda1 104857600 41943040 62914560 40% /
===YS_PORTS===
LISTEN 0 511 0.0.0.0:80 0.0.0.0:* users:(("nginx",pid=101,fd=6),("nginx",pid=102,fd=6))
LISTEN 0 511 [::]:443 [::]:* users:(("nginx",pid=101,fd=7))
LISTEN 0 128 *:8848 *:* users:(("java",pid=201,fd=12))
LISTEN 0 128 0.0.0.0:8080 0.0.0.0:* users:(("java",pid=202,fd=15))
LISTEN 0 128 127.0.0.1:8000 0.0.0.0:* users:(("python3",pid=301,fd=9))
LISTEN 0 128 0.0.0.0:5173 0.0.0.0:* users:(("node",pid=401,fd=11))
LISTEN 0 128 0.0.0.0:3306 0.0.0.0:* users:(("mysqld",pid=501,fd=20))
LISTEN 0 128 0.0.0.0:9090 0.0.0.0:* users:(("frps",pid=601,fd=5))
===YS_PROCS===
   1    0 root      0.0  0.1   12000  86420 systemd         /sbin/init
  50    2 root      0.0  0.0       0  86400 kworker/0:1     [kworker/0:1]
  80    1 root      0.0  0.1    8000  86400 sshd            sshd: /usr/sbin/sshd -D
 101    1 root      0.1  0.2   10000  50000 nginx           nginx: master process /usr/sbin/nginx -g daemon on;
 102  101 www-data  0.4  0.3   15000  50000 nginx           nginx: worker process
 103  101 www-data  0.6  0.3   15000  50000 nginx           nginx: worker process
 201    1 root      2.5 10.0  800000  40000 java            /usr/bin/java -Dnacos.home=/opt/nacos -jar /opt/nacos/target/nacos-server.jar
 202    1 root      1.8  8.0  600000  12000 java            /usr/bin/java -Xmx512m -jar /opt/apps/order-service.jar --spring.profiles.active=prod
 301    1 root      0.8  1.5  120000   3600 python3         /usr/bin/python3 -m uvicorn main:app --host 0.0.0.0 --port 8000
 401    1 root      0.3  1.0   90000   1800 node            node /opt/web/node_modules/.bin/vite --port 5173
 501    1 mysql     1.2  5.0  400000  86000 mysqld          /usr/sbin/mysqld
 601    1 root      0.2  0.5   32000  10000 frps            /usr/local/bin/frps -c /etc/frp/frps.toml
===YS_PROC_META===
101	/etc/nginx	nginx.service
202	/opt/apps	order-service.service
301	/opt/py-api	
===YS_SYSTEMD===
HAS_SYSTEMD=1
nginx.service loaded active running A high performance web server
order-service.service loaded active running Order Service
mysql.service loaded active running MySQL Community Server
systemd-journald.service loaded active running Journal Service
===YS_DOCKER===
HAS_DOCKER=1
a1b2c3d4e5f6	redis-prod	redis:7-alpine	Up 3 days	0.0.0.0:6379->6379/tcp
"#;
        let parsed = parse_probe(raw);
        assert_eq!(parsed.system.hostname, "prod-app-01");
        assert_eq!(parsed.system.cpu_cores, 4);
        assert!((parsed.system.cpu_percent.unwrap() - 30.0).abs() < 0.2);
        assert_eq!(parsed.system.mem_total_mb, 8000);
        assert_eq!(parsed.system.mem_used_mb, 6000);
        assert!((parsed.system.disk_percent - 40.0).abs() < 0.1);
        assert!(parsed.has_systemd);
        assert!(parsed.has_docker);
        assert_eq!(parsed.docker_containers.len(), 1);
        assert!(parsed.docker_containers[0].running);

        // 内核线程被过滤
        assert!(!parsed.processes.iter().any(|p| p.pid == 50));

        // Nginx master 折叠 2 个 worker，累加 RSS 并聚合 80/443 端口
        let nginx_procs: Vec<&RemoteProcess> = parsed
            .processes
            .iter()
            .filter(|p| p.category == "nginx")
            .collect();
        assert_eq!(nginx_procs.len(), 1);
        assert_eq!(nginx_procs[0].pid, 101);
        assert_eq!(nginx_procs[0].worker_count, 2);
        assert_eq!(nginx_procs[0].rss_kb, 40000);
        assert_eq!(nginx_procs[0].ports, vec![80, 443]);
        assert_eq!(nginx_procs[0].systemd_unit.as_deref(), Some("nginx.service"));

        // Nacos 优先于 Java
        let nacos = parsed.processes.iter().find(|p| p.pid == 201).unwrap();
        assert_eq!(nacos.category, "nacos");
        assert_eq!(nacos.display_name, "Nacos");
        assert_eq!(nacos.ports, vec![8848]);

        // Spring Boot 提取 jar 文件名和 systemd 归属
        let order = parsed.processes.iter().find(|p| p.pid == 202).unwrap();
        assert_eq!(order.category, "java");
        assert_eq!(order.display_name, "order-service.jar");
        assert_eq!(order.cwd, "/opt/apps");
        assert_eq!(order.systemd_unit.as_deref(), Some("order-service.service"));

        // Python / Node / Database / Other
        let py = parsed.processes.iter().find(|p| p.pid == 301).unwrap();
        assert_eq!(py.category, "python");
        assert!(py.display_name.contains("uvicorn"));

        let node = parsed.processes.iter().find(|p| p.pid == 401).unwrap();
        assert_eq!(node.category, "node");

        let mysql = parsed.processes.iter().find(|p| p.pid == 501).unwrap();
        assert_eq!(mysql.category, "database");
        assert_eq!(mysql.display_name, "MySQL");

        let frps = parsed.processes.iter().find(|p| p.pid == 601).unwrap();
        assert_eq!(frps.category, "other");
        assert_eq!(frps.ports, vec![9090]);

        // sshd 与 PID 1 必须标记为受保护系统进程
        let sshd = parsed.processes.iter().find(|p| p.pid == 80).unwrap();
        assert!(sshd.is_system && sshd.protected);

        // 降级场景：仅 netstat、无 systemd、无 docker
        let fallback_raw = r#"
===YS_SYS===
HOSTNAME=alpine-box
OS=Alpine Linux
===YS_PORTS===
tcp        0      0 0.0.0.0:9000            0.0.0.0:*               LISTEN      777/python3
===YS_PROCS===
 777    1 root      0.5  1.0   50000   100 python3         python3 app.py
===YS_PROC_META===
===YS_SYSTEMD===
===YS_DOCKER===
"#;
        let fb = parse_probe(fallback_raw);
        assert!(!fb.has_systemd);
        assert!(!fb.has_docker);
        let p777 = fb.processes.iter().find(|p| p.pid == 777).unwrap();
        assert_eq!(p777.ports, vec![9000]);
        assert_eq!(p777.display_name, "app.py");
    }

    #[test]
    fn assemble_snapshot_matches_remote_services_and_linked_projects() {
        let probe = parse_probe(
            r#"
===YS_SYS===
HOSTNAME=srv1
===YS_PORTS===
LISTEN 0 128 0.0.0.0:80 0.0.0.0:* users:(("nginx",pid=101,fd=6))
LISTEN 0 128 0.0.0.0:8848 0.0.0.0:* users:(("java",pid=201,fd=7))
LISTEN 0 128 0.0.0.0:8080 0.0.0.0:* users:(("java",pid=202,fd=8))
===YS_PROCS===
 101    1 root      0.1  0.2   10000  1000 nginx           nginx: master process /usr/sbin/nginx
 201    1 root      1.0  5.0  400000  1000 java            java -jar /opt/nacos/nacos-server.jar
 202    1 root      1.2  4.0  300000  1000 java            java -jar /opt/order/order.jar
===YS_PROC_META===
101	/etc/nginx	nginx.service
===YS_SYSTEMD===
HAS_SYSTEMD=1
nginx.service loaded active running Nginx
===YS_DOCKER===
"#,
        );
        let remote_services = vec![
            RemoteService {
                id: 1,
                server_id: 1,
                name: "Nginx".into(),
                category: "nginx".into(),
                match_type: "systemd".into(),
                match_value: "nginx".into(),
                start_command: "".into(),
                stop_command: "".into(),
                restart_command: "".into(),
                log_path: "/var/log/nginx/error.log".into(),
                work_dir: "".into(),
                sort_order: 1,
                created_at: "".into(),
            },
            RemoteService {
                id: 2,
                server_id: 1,
                name: "Nacos".into(),
                category: "nacos".into(),
                match_type: "port".into(),
                match_value: "8848".into(),
                start_command: "sh /opt/nacos/bin/startup.sh -m standalone".into(),
                stop_command: "".into(),
                restart_command: "".into(),
                log_path: "".into(),
                work_dir: "/opt/nacos".into(),
                sort_order: 2,
                created_at: "".into(),
            },
            RemoteService {
                id: 3,
                server_id: 1,
                name: "离线服务".into(),
                category: "python".into(),
                match_type: "keyword".into(),
                match_value: "worker.py".into(),
                start_command: "python3 worker.py".into(),
                stop_command: "".into(),
                restart_command: "".into(),
                log_path: "".into(),
                work_dir: "".into(),
                sort_order: 3,
                created_at: "".into(),
            },
        ];
        let linked = vec![
            (
                DeployProfile {
                    project_id: 10,
                    server_id: 1,
                    env_name: "prod".into(),
                    remote_dir: "/opt/order".into(),
                    site_dir: "current".into(),
                    jar_name: "order.jar".into(),
                    restart_command: "systemctl restart order".into(),
                    health_check_url: "".into(),
                    backup_keep: 3,
                    is_prod: true,
                    strip_root: true,
                    log_path: "".into(),
                },
                Project {
                    id: 10,
                    name: "order-service".into(),
                    kind: "java".into(),
                    source_type: "source".into(),
                    deploy_mode: "file".into(),
                    local_path: "".into(),
                    build_command: "".into(),
                    artifact_path: "".into(),
                    pre_build_command: None,
                    created_at: "".into(),
                    pinned: false,
                    sort_order: 0,
                },
            ),
            (
                DeployProfile {
                    project_id: 11,
                    server_id: 1,
                    env_name: "default".into(),
                    remote_dir: "/var/www/web".into(),
                    site_dir: "current".into(),
                    jar_name: "".into(),
                    restart_command: "systemctl reload nginx".into(),
                    health_check_url: "".into(),
                    backup_keep: 3,
                    is_prod: false,
                    strip_root: true,
                    log_path: "".into(),
                },
                Project {
                    id: 11,
                    name: "portal-web".into(),
                    kind: "frontend".into(),
                    source_type: "source".into(),
                    deploy_mode: "extract".into(),
                    local_path: "".into(),
                    build_command: "".into(),
                    artifact_path: "".into(),
                    pre_build_command: None,
                    created_at: "".into(),
                    pinned: false,
                    sort_order: 0,
                },
            ),
        ];

        let snap = assemble_snapshot(&mk_server(), "12:00:00".into(), 55, probe, remote_services, linked);
        assert!(snap.is_prod_server);
        assert_eq!(snap.remote_services[0].status, "running");
        assert_eq!(snap.remote_services[0].pids, vec![101]);
        assert_eq!(snap.remote_services[1].status, "running");
        assert_eq!(snap.remote_services[1].pids, vec![201]);
        assert_eq!(snap.remote_services[2].status, "stopped");
        assert_eq!(snap.linked_projects[0].status, "running");
        assert_eq!(snap.linked_projects[0].pids, vec![202]);
        assert_eq!(snap.linked_projects[1].status, "nginx_running");
    }

    #[test]
    fn action_script_protects_critical_processes_and_blocks_injection() {
        use crate::model::ServerActionRequest;

        assert!(build_action_script(
            &ServerActionRequest::Systemd {
                unit: "nginx; rm -rf /".into(),
                op: "restart".into(),
            },
            None,
            None
        )
        .is_err());
        assert!(build_action_script(
            &ServerActionRequest::Systemd {
                unit: "../etc".into(),
                op: "start".into(),
            },
            None,
            None
        )
        .is_err());
        assert!(build_action_script(
            &ServerActionRequest::Systemd {
                unit: "nginx.service".into(),
                op: "exec".into(),
            },
            None,
            None
        )
        .is_err());
        assert!(build_action_script(
            &ServerActionRequest::Docker {
                container_id: "abc && id".into(),
                op: "restart".into(),
            },
            None,
            None
        )
        .is_err());
        assert!(build_action_script(
            &ServerActionRequest::ProcessSignal {
                pid: 1,
                signal: "kill".into(),
            },
            None,
            None
        )
        .is_err());
        assert!(build_action_script(
            &ServerActionRequest::ProcessSignal {
                pid: 0,
                signal: "term".into(),
            },
            None,
            None
        )
        .is_err());
        assert!(build_action_script(
            &ServerActionRequest::ProcessSignal {
                pid: 1234,
                signal: "hup".into(),
            },
            None,
            None
        )
        .is_err());

        let (_, kill_script) = build_action_script(
            &ServerActionRequest::ProcessSignal {
                pid: 1234,
                signal: "kill".into(),
            },
            None,
            None,
        )
        .unwrap();
        assert!(kill_script.contains("PROTECTED_PROCESS"));
        assert!(kill_script.contains("sshd"));
        assert!(kill_script.contains("bt-panel") || kill_script.contains("BT-Panel"));
        assert!(kill_script.contains("/proc/$PID/comm"));
        assert!(kill_script.contains("kill -9"));

        let (_, nginx_script) =
            build_action_script(&ServerActionRequest::NginxReload, None, None).unwrap();
        let test_idx = nginx_script.find("nginx -t").unwrap();
        let reload_idx = nginx_script.find("reload").unwrap();
        assert!(test_idx < reload_idx);
    }

    #[test]
    fn remote_service_action_fallbacks_and_restart_chain() {
        use crate::model::ServerActionRequest;

        let systemd_svc = RemoteService {
            id: 1,
            server_id: 1,
            name: "Nginx".into(),
            category: "nginx".into(),
            match_type: "systemd".into(),
            match_value: "nginx.service".into(),
            start_command: "".into(),
            stop_command: "".into(),
            restart_command: "".into(),
            log_path: "".into(),
            work_dir: "".into(),
            sort_order: 0,
            created_at: "".into(),
        };
        let (_, s) = build_action_script(
            &ServerActionRequest::RemoteServiceOp {
                service_id: 1,
                op: "restart".into(),
            },
            Some(&systemd_svc),
            None,
        )
        .unwrap();
        assert!(s.contains("systemctl restart 'nginx.service'"));

        let chain_svc = RemoteService {
            id: 2,
            server_id: 1,
            name: "Nacos".into(),
            category: "nacos".into(),
            match_type: "port".into(),
            match_value: "8848".into(),
            start_command: "sh /opt/nacos/bin/startup.sh -m standalone".into(),
            stop_command: "sh /opt/nacos/bin/shutdown.sh".into(),
            restart_command: "".into(),
            log_path: "".into(),
            work_dir: "".into(),
            sort_order: 0,
            created_at: "".into(),
        };
        let (_, chain) = build_action_script(
            &ServerActionRequest::RemoteServiceOp {
                service_id: 2,
                op: "restart".into(),
            },
            Some(&chain_svc),
            None,
        )
        .unwrap();
        assert!(chain.contains("shutdown.sh"));
        assert!(chain.contains("startup.sh"));

        let empty_svc = RemoteService {
            start_command: "".into(),
            stop_command: "".into(),
            ..chain_svc
        };
        assert!(build_action_script(
            &ServerActionRequest::RemoteServiceOp {
                service_id: 2,
                op: "start".into(),
            },
            Some(&empty_svc),
            None,
        )
        .is_err());
    }

    #[tokio::test]
    async fn ssh_pool_slot_isolation_and_invalidate() {
        let pool = SshPool::new();
        let slot1 = pool.slot_for(1);
        let slot2 = pool.slot_for(2);
        assert!(!std::sync::Arc::ptr_eq(&slot1, &slot2));
        let slot1_again = pool.slot_for(1);
        assert!(std::sync::Arc::ptr_eq(&slot1, &slot1_again));
        pool.invalidate(1).await;
        let slot1_new = pool.slot_for(1);
        assert!(!std::sync::Arc::ptr_eq(&slot1, &slot1_new));
    }

    #[tokio::test]
    async fn ssh_pool_invalidate_does_not_block_on_busy_slot() {
        let pool = SshPool::new();
        let busy_slot = pool.slot_for(99);
        let _held_guard = busy_slot.lock().await;

        // 即使旧槽位正卡在网络请求锁内，invalidate 也必须立即返回，不阻塞编辑/删除服务器
        let res = tokio::time::timeout(Duration::from_millis(200), pool.invalidate(99)).await;
        assert!(res.is_ok(), "invalidate blocked on busy slot");

        let fresh_slot = pool.slot_for(99);
        assert!(!std::sync::Arc::ptr_eq(&busy_slot, &fresh_slot));
        assert!(fresh_slot.try_lock().is_ok());
    }

    #[test]
    fn protect_openssh98_systemd_ssh_and_block_leading_dash_options() {
        use crate::model::ServerActionRequest;

        let (sys1, prot1) = detect_system_and_protected(500, "sshd-session", "sshd-session: root@pts/0");
        assert!(sys1 && prot1);
        let (sys2, prot2) =
            detect_system_and_protected(501, "python3", "/www/server/panel/pyenv/bin/python /www/server/panel/task.py");
        assert!(sys2 && prot2);

        let (_, kill_script) = build_action_script(
            &ServerActionRequest::ProcessSignal {
                pid: 1234,
                signal: "kill".into(),
            },
            None,
            None,
        )
        .unwrap();
        assert!(kill_script.contains("sshd*"));
        assert!(kill_script.contains("panel/task.py"));

        // 禁止通过 systemd 停止 ssh/sshd 服务导致失联
        assert!(build_action_script(
            &ServerActionRequest::Systemd {
                unit: "sshd.service".into(),
                op: "stop".into(),
            },
            None,
            None
        )
        .is_err());
        assert!(build_action_script(
            &ServerActionRequest::Systemd {
                unit: "ssh".into(),
                op: "stop".into(),
            },
            None,
            None
        )
        .is_err());

        // 拒绝以 '-' 开头防止参数/选项注入
        assert!(build_action_script(
            &ServerActionRequest::Systemd {
                unit: "-f".into(),
                op: "restart".into(),
            },
            None,
            None
        )
        .is_err());
        assert!(build_action_script(
            &ServerActionRequest::Docker {
                container_id: "--all".into(),
                op: "stop".into(),
            },
            None,
            None
        )
        .is_err());
    }

    #[test]
    fn parse_netstat_with_spaces_and_strict_nginx_classification() {
        let raw = r#"
===YS_SYS===
HOSTNAME=legacy-box
===YS_PORTS===
tcp        0      0 0.0.0.0:80              0.0.0.0:*               LISTEN      101/nginx: master
tcp6       0      0 :::443                  :::*                    LISTEN      101/nginx: master
===YS_PROCS===
 101    1 root      0.1  0.2   10000   100 nginx           nginx: master process /usr/sbin/nginx
 201    1 root      0.1  0.1    2000   100 tail            tail -f /var/log/nginx/error.log
 202    1 root      1.0  3.0  300000   100 java            java -Dnginx.conf=/etc/nginx/nginx.conf -jar /opt/demo/demo.jar
 203    1 root      0.5  1.0   80000   100 node            node /opt/nginx-ui/server.js
===YS_PROC_META===
===YS_SYSTEMD===
===YS_DOCKER===
"#;
        let parsed = parse_probe(raw);
        let nginx = parsed.processes.iter().find(|p| p.pid == 101).unwrap();
        assert_eq!(nginx.category, "nginx");
        assert_eq!(nginx.ports, vec![80, 443]);

        let tail = parsed.processes.iter().find(|p| p.pid == 201).unwrap();
        assert_eq!(tail.category, "other");

        let java = parsed.processes.iter().find(|p| p.pid == 202).unwrap();
        assert_eq!(java.category, "java");

        let node = parsed.processes.iter().find(|p| p.pid == 203).unwrap();
        assert_eq!(node.category, "node");
    }

    #[test]
    fn probe_script_checks_systemd_runtime_and_sorts_fallback_meta() {
        let script = build_probe_script();
        assert!(script.contains("[ -d /run/systemd/system ]"));
        assert!(script.contains("--state=loaded"));
        assert!(!script.contains("head -n 300"));
        assert!(script.contains("sort -rn"));
    }

    #[test]
    fn parse_node_probe_extracts_real_metrics_and_rejects_invalid_output() {
        let raw = r#"
===YS_SYS===
HOSTNAME=prod-app-01
OS=Ubuntu 24.04.1 LTS
UPTIME=123456.78
LOAD=0.42 0.35 0.28
CORES=8
CPU1=cpu  1000 0 200 8800 0 0 0 0
CPU2=cpu  1100 0 250 9650 0 0 0 0
MEM_TOTAL=16384000
MEM_AVAIL=8192000
MEM_FALLBACK=4096000
DISK=/dev/vda1 104857600 41943040 62914560 40% /
"#;
        let m = parse_node_probe(7, raw, "15:30:00".into(), 48).unwrap();
        assert_eq!(m.server_id, 7);
        assert!(m.online);
        assert_eq!(m.hostname, "prod-app-01");
        assert_eq!(m.os_name, "Ubuntu 24.04.1 LTS");
        assert_eq!(m.cpu_cores, Some(8));
        assert_eq!(m.cpu_percent, Some(15.0));
        assert_eq!(m.mem_total_mb, Some(16000));
        assert_eq!(m.mem_used_mb, Some(8000));
        assert_eq!(m.mem_percent, Some(50.0));
        assert_eq!(m.disk_percent, Some(40.0));
        assert_eq!(m.disk_avail_gb, Some(60.0));
        assert_eq!(m.load_1m, Some(0.42));
        assert_eq!(m.uptime_secs, Some(123456));
        assert!(m.error.is_none());

        // 缺少探针标记必须报错，不得静默返回假默认值
        assert!(parse_node_probe(7, "permission denied", "15:30:01".into(), 12).is_err());

        // 部分字段缺失时返回 None，不伪造 1 核或 0%
        let partial = "===YS_SYS===\nHOSTNAME=minimal-box\n";
        let p = parse_node_probe(8, partial, "15:30:02".into(), 20).unwrap();
        assert_eq!(p.hostname, "minimal-box");
        assert_eq!(p.cpu_cores, None);
        assert_eq!(p.cpu_percent, None);
        assert_eq!(p.mem_percent, None);
        assert_eq!(p.disk_percent, None);
    }

    #[test]
    fn parse_probe_extracts_multi_disks_net_io_tcp_states_and_port_bindings() {
        let raw = r#"
===YS_SYS===
HOSTNAME=ops-node-01
OS=Debian GNU/Linux 12
UPTIME=1000.00
UP2=1000.50
LOAD=0.50 0.40 0.30
CORES=4
MEM_TOTAL=8192000
MEM_AVAIL=4096000
SWAP_TOTAL=2048000
SWAP_FREE=1536000
NET1=1024000 512000
NET2=1536000 614400
TCP_STATES=42 18 3 7
DISK=/dev/vda1 52428800 20971520 31457280 40% /
===YS_DISKS===
Filesystem     Type     1024-blocks      Used Available Capacity Mounted on
tmpfs          tmpfs        4096000         0   4096000       0% /dev/shm
/dev/vda1      ext4        52428800  20971520  31457280      40% /
/dev/vdb1      xfs        209715200 178257920  31457280      85% /data
overlay        overlay    209715200 178257920  31457280      85% /var/lib/docker/overlay2/abc/merged
===YS_PORTS===
LISTEN 0 128 0.0.0.0:8080 0.0.0.0:* users:(("java",pid=302,fd=12))
LISTEN 0 128 [::]:8080 [::]:* users:(("java",pid=302,fd=12))
===YS_PROCS===
  302     1 deploy    2.5 10.0  820000  3600 java            java -jar /data/app/order.jar
===YS_PROC_META===
302	/data/app	order.service
===YS_SYSTEMD===
===YS_DOCKER===
"#;
        let parsed = parse_probe(raw);
        assert_eq!(parsed.system.disks.len(), 2);
        assert_eq!(parsed.system.disks[0].mount, "/");
        assert_eq!(parsed.system.disks[1].mount, "/data");
        assert_eq!(parsed.system.disks[1].percent, 85.0);
        assert_eq!(parsed.system.swap_total_mb, 2000);
        assert_eq!(parsed.system.swap_used_mb, 500);
        assert_eq!(parsed.system.net_rx_kbps, Some(1000.0));
        assert_eq!(parsed.system.net_tx_kbps, Some(200.0));
        assert_eq!(parsed.system.tcp.established, 42);
        assert_eq!(parsed.system.tcp.time_wait, 18);
        assert_eq!(parsed.system.tcp.close_wait, 3);
        assert_eq!(parsed.listening_ports.len(), 1);
        assert_eq!(parsed.listening_ports[0].port, 8080);
        assert_eq!(parsed.listening_ports[0].process_name, "order.jar");
        assert_eq!(parsed.listening_ports[0].cwd, "/data/app");

        // 校验磁盘扫描与备份清理动作的安全防护
        assert!(build_action_script(
            &ServerActionRequest::ScanLargeDirs {
                path: "/data/../etc".into()
            },
            None,
            None
        )
        .is_err());
        assert!(build_action_script(
            &ServerActionRequest::CleanDeployBackups {
                remote_dir: "/".into(),
                keep: 2
            },
            None,
            None
        )
        .is_err());
        assert!(build_action_script(
            &ServerActionRequest::CleanDeployBackups {
                remote_dir: "/data/app".into(),
                keep: 2
            },
            None,
            None
        )
        .is_ok());
    }
}
