//! 远程日志源校验、自动嗅探、快照拉取与 SSH 独立流式实时跟随引擎。
use crate::model::{
    DiscoveredLogSource, LogDiscoverRequest, LogSource, RemoteLogEvent, RemoteLogLine,
    RemoteLogSnapshot, Server,
};
use crate::{monitor, ssh};
use chrono::{DateTime, Local};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;

const REMOTE_LOG_EVENT: &str = "remote-log-event";
const STREAM_FLUSH_MS: u64 = 80;
const STREAM_BATCH_MAX: usize = 64;
const MAX_SINGLE_LINE_BYTES: usize = 64 * 1024;

const SUDO_PREFIX_SH: &str = "if [ \"$(id -u)\" -eq 0 ]; then SUDO=\"\"; elif command -v sudo >/dev/null 2>&1 && sudo -n true 2>/dev/null; then SUDO=\"sudo -n\"; else SUDO=\"\"; fi\n";
const MAX_GREP_SCAN_LINES: u32 = 20_000;
const MAX_JOURNAL_GREP_LINES: u32 = 5_000;

use crate::shell_util::sh_quote;

/// 校验远程日志绝对路径安全性（禁止相对路径、路径穿越 `..` 及控制字符）
pub fn validate_log_path(path: &str) -> Result<String, String> {
    let trimmed = path.trim();
    if trimmed.len() < 2 || !trimmed.starts_with('/') {
        return Err("日志路径必须是以 / 开头的绝对路径".into());
    }
    if trimmed.contains("..") || trimmed.chars().any(|c| c.is_control()) {
        return Err("日志路径包含非法字符或路径穿越（..）".into());
    }
    Ok(trimmed.to_string())
}

pub fn validate_systemd_unit(unit: &str) -> Result<String, String> {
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
    if trimmed.ends_with(".service") {
        Ok(trimmed.to_string())
    } else {
        Ok(format!("{trimmed}.service"))
    }
}

pub fn validate_docker_id(id: &str) -> Result<String, String> {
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

/// 将存储于配置的日志规格字符串解析为受控 `LogSource`
pub fn parse_log_spec(spec: &str) -> Option<LogSource> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(unit) = trimmed.strip_prefix("journalctl:") {
        return validate_systemd_unit(unit)
            .ok()
            .map(|u| LogSource::Systemd { unit: u });
    }
    if let Some(cid) = trimmed.strip_prefix("docker:") {
        return validate_docker_id(cid)
            .ok()
            .map(|id| LogSource::Docker { container_id: id });
    }
    validate_log_path(trimmed)
        .ok()
        .map(|path| LogSource::File { path })
}

/// 将 `LogSource` 序列化为可持久化到 `log_path` 字段的规格字符串
pub fn format_log_spec(source: &LogSource) -> String {
    match source {
        LogSource::File { path } => path.trim().to_string(),
        LogSource::Systemd { unit } => format!("journalctl:{}", unit.trim()),
        LogSource::Docker { container_id } => format!("docker:{}", container_id.trim()),
    }
}

pub fn source_display_label(source: &LogSource) -> String {
    match source {
        LogSource::File { path } => path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(path)
            .to_string(),
        LogSource::Systemd { unit } => format!("journalctl · {unit}"),
        LogSource::Docker { container_id } => format!("docker logs · {container_id}"),
    }
}

/// 剥离终端 ANSI 色彩与控制转义码（CSI / OSC），避免前端显示乱码
pub fn strip_ansi(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b {
            if i + 1 < bytes.len() && bytes[i + 1] == b'[' {
                // CSI 序列：\x1b[ ... <final byte 0x40..=0x7E>
                i += 2;
                while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
                continue;
            } else if i + 1 < bytes.len() && bytes[i + 1] == b']' {
                // OSC 序列：\x1b] ... (\x07 或 \x1b\\)
                i += 2;
                while i < bytes.len() {
                    if bytes[i] == 0x07 {
                        i += 1;
                        break;
                    }
                    if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                        i += 2;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
        }
        if let Some(ch) = s[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// 识别单行日志严重级别
pub fn classify_log_level(line: &str) -> &'static str {
    let upper = line.to_uppercase();
    if upper.contains("ERROR")
        || upper.contains("FATAL")
        || upper.contains("SEVERE")
        || upper.contains("[ERR]")
        || line.contains("Exception")
        || line.contains("Traceback (most recent call last)")
        || line.contains("Caused by:")
        || line.contains("panic:")
    {
        "error"
    } else if upper.contains("WARN") || upper.contains("[WRN]") {
        "warn"
    } else if upper.contains("INFO") || upper.contains("[INF]") {
        "info"
    } else {
        "stdout"
    }
}

pub(crate) fn format_log_line(raw: &str, mask_secret: Option<&str>) -> RemoteLogLine {
    let mut text = strip_ansi(raw.trim_end_matches('\r'));
    if let Some(sec) = mask_secret {
        if !sec.is_empty() && text.contains(sec) {
            text = text.replace(sec, "***");
        }
    }
    let level = classify_log_level(&text).to_string();
    RemoteLogLine { text, level }
}

fn is_too_broad_dir(dir: &str) -> bool {
    let trimmed = dir.trim_end_matches('/');
    matches!(
        trimmed,
        "" | "/var"
            | "/usr"
            | "/etc"
            | "/home"
            | "/root"
            | "/opt"
            | "/tmp"
            | "/proc"
            | "/sys"
            | "/dev"
            | "/bin"
            | "/sbin"
            | "/lib"
            | "/lib64"
            | "/run"
            | "/srv"
            | "/mnt"
            | "/media"
            | "/boot"
    )
}

/// 生成远程日志源自动嗅探只读脚本（扫描进程打开句柄 + 目标目录最新日志文件）。
/// 若既无有效进程 PID 又无有效业务目录（或目录为系统顶层宽目录），返回空串以跳过无意义的远端执行。
pub fn build_discover_script(req: &LogDiscoverRequest) -> String {
    let valid_pid = req.pid.filter(|&p| p > 1);
    let valid_base_dir = req
        .base_dir
        .as_deref()
        .and_then(|d| validate_log_path(d).ok())
        .filter(|d| !is_too_broad_dir(d));

    if valid_pid.is_none() && valid_base_dir.is_none() {
        return String::new();
    }

    let mut s = String::new();
    s.push_str("echo \"===YS_FD===\"\n");
    if let Some(pid) = valid_pid {
        s.push_str(&format!(
            "if [ -d /proc/{pid}/fd ]; then\n\
               c=0\n\
               for fd in /proc/{pid}/fd/*; do\n\
                 t=$(readlink \"$fd\" 2>/dev/null || true)\n\
                 case \"$t\" in\n\
                   *.jar|*.war|*.so|*.so.*|*.class|*.zip|*.gz|*.tgz|*.pyc|*.ttf|*.woff*|/dev/*|/proc/*|/sys/*)\n\
                     continue ;;\n\
                   /*)\n\
                     if [ -f \"$t\" ]; then\n\
                       m=$(stat -L -c '%s\t%Y' \"$t\" 2>/dev/null || printf '0\t0')\n\
                       printf '%s\t%s\n' \"$t\" \"$m\"\n\
                       c=$((c+1))\n\
                       [ \"$c\" -ge 40 ] && break\n\
                     fi ;;\n\
                 esac\n\
               done\n\
             fi\n"
        ));
    }

    s.push_str("echo \"===YS_FIND===\"\n");
    if let Some(base_dir) = valid_base_dir {
        s.push_str(&format!(
            "BASE={}\n\
             if [ -d \"$BASE\" ]; then\n\
               find \"$BASE\" -maxdepth 3 \\( -name .git -o -name node_modules -o -name .backups -o -name target -o -name dist -o -name vendor -o -name __pycache__ \\) -prune -o -type f \\( -name '*.log' -o -name '*.out' -o -name '*nohup*' \\) -print 2>/dev/null | head -n 80 | while IFS= read -r f; do\n\
                 m=$(stat -L -c '%s\t%Y' \"$f\" 2>/dev/null || printf '0\t0')\n\
                 printf '%s\t%s\n' \"$f\" \"$m\"\n\
               done\n\
             fi\n",
            sh_quote(&base_dir)
        ));
    }
    s
}

/// 解析嗅探脚本输出并按 configured → proc_fd → systemd/docker → dir_scan 优先级去重排序
pub fn parse_discover_output(raw: &str, req: &LogDiscoverRequest) -> Vec<DiscoveredLogSource> {
    let mut results = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let mut push_unique = |item: DiscoveredLogSource| {
        let key = format_log_spec(&item.source);
        if seen.insert(key) {
            results.push(item);
        }
    };

    // 1. 已配置的默认日志源最优先
    if let Some(cfg) = req.configured_log_path.as_deref() {
        if let Some(src) = parse_log_spec(cfg) {
            let label = format!("{}（已配置默认）", source_display_label(&src));
            push_unique(DiscoveredLogSource {
                source: src,
                label,
                origin: "configured".into(),
                size_bytes: None,
                modified_at: None,
            });
        }
    }

    let mut fd_entries: Vec<(String, Option<u64>, i64)> = Vec::new();
    let mut find_entries: Vec<(String, Option<u64>, i64)> = Vec::new();
    let mut section = "";
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == "===YS_FD===" || trimmed == "===YS_FIND===" {
            section = trimmed;
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let path = cols[0].trim();
        if validate_log_path(path).is_err() {
            continue;
        }
        let size = cols.get(1).and_then(|s| s.trim().parse::<u64>().ok());
        let mtime = cols
            .get(2)
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);
        if section == "===YS_FD===" {
            if is_probable_log_file(path) {
                fd_entries.push((path.to_string(), size, mtime));
            }
        } else if section == "===YS_FIND===" {
            find_entries.push((path.to_string(), size, mtime));
        }
    }

    // 2. 进程实时打开的日志文件（按修改时间倒序）
    fd_entries.sort_by(|a, b| b.2.cmp(&a.2));
    for (path, size, mtime) in fd_entries.into_iter().take(10) {
        let src = LogSource::File { path };
        let label = format!("{}（进程写入中）", source_display_label(&src));
        push_unique(DiscoveredLogSource {
            source: src,
            label,
            origin: "proc_fd".into(),
            size_bytes: size,
            modified_at: format_unix_ts(mtime),
        });
    }

    // 3. Systemd / Docker 原生日志源
    let unit_opt = req
        .systemd_unit
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .or_else(|| {
            req.restart_command
                .as_deref()
                .and_then(monitor::extract_systemd_unit_from_cmd)
        });
    if let Some(unit_raw) = unit_opt {
        if let Ok(unit) = validate_systemd_unit(&unit_raw) {
            let src = LogSource::Systemd { unit };
            let label = source_display_label(&src);
            push_unique(DiscoveredLogSource {
                source: src,
                label,
                origin: "systemd".into(),
                size_bytes: None,
                modified_at: None,
            });
        }
    }
    if let Some(cid_raw) = req.docker_id.as_deref() {
        if let Ok(container_id) = validate_docker_id(cid_raw) {
            let src = LogSource::Docker { container_id };
            let label = source_display_label(&src);
            push_unique(DiscoveredLogSource {
                source: src,
                label,
                origin: "docker".into(),
                size_bytes: None,
                modified_at: None,
            });
        }
    }

    // 4. 目录扫描最新日志文件（按修改时间倒序，最多 15 条）
    find_entries.sort_by(|a, b| b.2.cmp(&a.2));
    for (path, size, mtime) in find_entries.into_iter().take(15) {
        let src = LogSource::File { path };
        let label = source_display_label(&src);
        push_unique(DiscoveredLogSource {
            source: src,
            label,
            origin: "dir_scan".into(),
            size_bytes: size,
            modified_at: format_unix_ts(mtime),
        });
    }

    results
}

fn is_probable_log_file(path: &str) -> bool {
    let lower = path.to_lowercase();
    if lower.starts_with("/dev/")
        || lower.starts_with("/proc/")
        || lower.starts_with("/sys/")
        || lower.ends_with(".jar")
        || lower.ends_with(".war")
        || lower.ends_with(".so")
        || lower.ends_with(".class")
        || lower.ends_with(".zip")
        || lower.ends_with(".gz")
        || lower.ends_with(".tgz")
        || lower.ends_with(".pyc")
        || lower.ends_with(".db")
        || lower.ends_with(".sqlite")
        || lower.contains(" (deleted)")
    {
        return false;
    }
    lower.ends_with(".log")
        || lower.ends_with(".out")
        || lower.contains("/logs/")
        || lower.contains("/log/")
        || lower.contains("nohup")
}

/// 生成安全快照拉取脚本（带大文件扫描行数上限保护与 `grep -iF --` 固定字符串转义）
pub fn build_fetch_script(
    source: &LogSource,
    tail_lines: u32,
    grep: Option<&str>,
) -> Result<String, String> {
    let n = tail_lines.clamp(50, 5000);
    let kw = grep
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.chars().any(|c| c.is_control()) {
                return Err("过滤关键词不能包含换行或控制字符".to_string());
            }
            Ok(s)
        })
        .transpose()?;

    match source {
        LogSource::File { path } => {
            let safe_path = validate_log_path(path)?;
            let q_path = sh_quote(&safe_path);
            let body_cmd = match kw {
                Some(k) => format!(
                    "(tail -n {MAX_GREP_SCAN_LINES} -- \"$F\" 2>&1 | grep -iF -- {} | tail -n {n}) || true",
                    sh_quote(k)
                ),
                None => format!("tail -n {n} -- \"$F\" 2>&1"),
            };
            Ok(format!(
                "F={q_path}\n\
                 if [ ! -e \"$F\" ]; then echo \"YS_LOG_NOT_FOUND\"; exit 2; fi\n\
                 if [ ! -f \"$F\" ]; then echo \"YS_LOG_NOT_FILE\"; exit 4; fi\n\
                 if [ ! -r \"$F\" ]; then echo \"YS_LOG_NO_PERM\"; exit 3; fi\n\
                 echo \"===YS_LOG_META===\"\n\
                 stat -L -c '%s|%Y' \"$F\" 2>/dev/null || printf '%s|0\\n' \"$(wc -c < \"$F\" 2>/dev/null | tr -d ' ')\"\n\
                 echo \"===YS_LOG_BODY===\"\n\
                 {body_cmd}\n"
            ))
        }
        LogSource::Systemd { unit } => {
            let safe_unit = validate_systemd_unit(unit)?;
            let q_unit = sh_quote(&safe_unit);
            match kw {
                Some(k) => {
                    let q_kw = sh_quote(k);
                    Ok(format!(
                        "{SUDO_PREFIX_SH}\
                         if ! command -v journalctl >/dev/null 2>&1; then echo \"服务器未安装 journalctl\"; exit 127; fi\n\
                         $SUDO journalctl -u {q_unit} -n 0 --no-pager >/dev/null || exit $?\n\
                         TMP_RC=$(mktemp /tmp/.ys_log_rc.XXXXXX 2>/dev/null || echo \"\")\n\
                         echo \"===YS_LOG_BODY===\"\n\
                         ( $SUDO journalctl -u {q_unit} -n {MAX_JOURNAL_GREP_LINES} --no-pager -o short-iso 2>&1; [ -n \"$TMP_RC\" ] && echo $? > \"$TMP_RC\" ) | grep -iF -- {q_kw} | tail -n {n}\n\
                         RC=$([ -n \"$TMP_RC\" ] && cat \"$TMP_RC\" 2>/dev/null || echo 0)\n\
                         [ -n \"$TMP_RC\" ] && rm -f \"$TMP_RC\"\n\
                         [ \"$RC\" -ne 0 ] && exit \"$RC\"\n\
                         exit 0\n"
                    ))
                }
                None => Ok(format!(
                    "{SUDO_PREFIX_SH}\
                     if ! command -v journalctl >/dev/null 2>&1; then echo \"服务器未安装 journalctl\"; exit 127; fi\n\
                     echo \"===YS_LOG_BODY===\"\n\
                     $SUDO journalctl -u {q_unit} -n {n} --no-pager -o short-iso 2>&1\n"
                )),
            }
        }
        LogSource::Docker { container_id } => {
            let safe_id = validate_docker_id(container_id)?;
            let q_id = sh_quote(&safe_id);
            match kw {
                Some(k) => {
                    let q_kw = sh_quote(k);
                    Ok(format!(
                        "{SUDO_PREFIX_SH}\
                         if ! command -v docker >/dev/null 2>&1; then echo \"服务器未安装 docker\"; exit 127; fi\n\
                         $SUDO docker inspect {q_id} >/dev/null || exit $?\n\
                         TMP_RC=$(mktemp /tmp/.ys_log_rc.XXXXXX 2>/dev/null || echo \"\")\n\
                         echo \"===YS_LOG_BODY===\"\n\
                         ( $SUDO docker logs --tail {MAX_JOURNAL_GREP_LINES} {q_id} 2>&1; [ -n \"$TMP_RC\" ] && echo $? > \"$TMP_RC\" ) | grep -iF -- {q_kw} | tail -n {n}\n\
                         RC=$([ -n \"$TMP_RC\" ] && cat \"$TMP_RC\" 2>/dev/null || echo 0)\n\
                         [ -n \"$TMP_RC\" ] && rm -f \"$TMP_RC\"\n\
                         [ \"$RC\" -ne 0 ] && exit \"$RC\"\n\
                         exit 0\n"
                    ))
                }
                None => Ok(format!(
                    "{SUDO_PREFIX_SH}\
                     if ! command -v docker >/dev/null 2>&1; then echo \"服务器未安装 docker\"; exit 127; fi\n\
                     $SUDO docker inspect {q_id} >/dev/null || exit $?\n\
                     echo \"===YS_LOG_BODY===\"\n\
                     $SUDO docker logs --tail {n} {q_id} 2>&1\n"
                )),
            }
        }
    }
}

#[derive(PartialEq, Eq)]
enum FetchSection {
    Preamble,
    Meta,
    Body,
}

fn mask_text(text: &str, mask_secret: Option<&str>) -> String {
    match mask_secret {
        Some(sec) if !sec.is_empty() && text.contains(sec) => text.replace(sec, "***"),
        _ => text.to_string(),
    }
}

/// 解析快照脚本输出，严格按节头状态机区分哨兵与正文（防止日志正文污染），
/// 识别文件缺失/权限错误并执行 ANSI 剥离、脱敏与分级。
pub fn parse_fetch_output(
    source: &LogSource,
    raw: &str,
    code: i32,
    mask_secret: Option<&str>,
) -> Result<RemoteLogSnapshot, String> {
    let mut file_size_bytes: Option<u64> = None;
    let mut modified_at: Option<String> = None;
    let mut body_lines: Vec<RemoteLogLine> = Vec::new();
    let mut preamble_lines: Vec<&str> = Vec::new();
    let mut section = FetchSection::Preamble;

    for line in raw.lines() {
        if section == FetchSection::Body {
            // 进入正文节后无条件视为日志文本，不再响应任何哨兵或节头
            body_lines.push(format_log_line(line, mask_secret));
            continue;
        }
        let trimmed = line.trim();
        if section == FetchSection::Preamble {
            match trimmed {
                "YS_LOG_NOT_FOUND" => {
                    return Err(format!("日志文件不存在: {}", format_log_spec(source)));
                }
                "YS_LOG_NOT_FILE" => {
                    return Err(format!("目标路径不是常规日志文件: {}", format_log_spec(source)));
                }
                "YS_LOG_NO_PERM" => {
                    return Err(format!(
                        "没有读取该日志文件的权限: {}（请使用有读权限的 SSH 账号或配置权限）",
                        format_log_spec(source)
                    ));
                }
                _ => {}
            }
        }
        if trimmed == "===YS_LOG_META===" {
            section = FetchSection::Meta;
            continue;
        }
        if trimmed == "===YS_LOG_BODY===" {
            section = FetchSection::Body;
            continue;
        }
        if section == FetchSection::Meta && !trimmed.is_empty() {
            if let Some((sz, ts)) = trimmed.split_once('|') {
                file_size_bytes = sz.trim().parse::<u64>().ok();
                if let Ok(sec) = ts.trim().parse::<i64>() {
                    modified_at = format_unix_ts(sec);
                }
            }
        } else if section == FetchSection::Preamble && !trimmed.is_empty() {
            preamble_lines.push(trimmed);
        }
    }

    if code != 0 {
        let raw_err = if !preamble_lines.is_empty() {
            preamble_lines.join(" ")
        } else {
            body_lines
                .iter()
                .rev()
                .take(5)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let cleaned = mask_text(&strip_ansi(raw_err.trim()), mask_secret);
        let msg: String = cleaned.chars().take(240).collect();
        if msg.is_empty() {
            return Err(format!("读取日志失败（退出码 {code}）"));
        }
        return Err(format!("读取日志失败（退出码 {code}）: {msg}"));
    }

    let truncated = body_lines.len() >= 5000;
    Ok(RemoteLogSnapshot {
        source: source.clone(),
        source_label: source_display_label(source),
        lines: body_lines,
        file_size_bytes,
        modified_at,
        truncated,
    })
}

fn format_unix_ts(secs: i64) -> Option<String> {
    if secs <= 0 {
        return None;
    }
    DateTime::from_timestamp(secs, 0).map(|dt| {
        dt.with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    })
}

/* ==================== 增量 UTF-8 行解码器与 SSH 独立实时流 ==================== */

/// 安全处理跨网络 chunk 拆分的 UTF-8 多字节字符、CRLF、ANSI 色彩码与凭据脱敏
pub struct IncrementalLineDecoder {
    pending_bytes: Vec<u8>,
    line_buf: String,
    mask_secret: Option<String>,
}

impl IncrementalLineDecoder {
    pub fn new(mask_secret: Option<String>) -> Self {
        Self {
            pending_bytes: Vec::new(),
            line_buf: String::new(),
            mask_secret,
        }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<RemoteLogLine> {
        self.pending_bytes.extend_from_slice(bytes);
        loop {
            match std::str::from_utf8(&self.pending_bytes) {
                Ok(valid) => {
                    self.line_buf.push_str(valid);
                    self.pending_bytes.clear();
                    break;
                }
                Err(err) => {
                    let valid_up_to = err.valid_up_to();
                    if valid_up_to > 0 {
                        if let Ok(prefix) = std::str::from_utf8(&self.pending_bytes[..valid_up_to]) {
                            self.line_buf.push_str(prefix);
                        }
                    }
                    match err.error_len() {
                        Some(bad_len) => {
                            self.line_buf.push('\u{FFFD}');
                            self.pending_bytes.drain(..valid_up_to + bad_len);
                        }
                        None => {
                            // 末尾是不完整的多字节 UTF-8 序列，留待下一 chunk 拼接
                            self.pending_bytes.drain(..valid_up_to);
                            break;
                        }
                    }
                }
            }
        }

        let mut out = Vec::new();
        while let Some(pos) = self.line_buf.find('\n') {
            let line = self.line_buf[..pos].to_string();
            self.line_buf.drain(..=pos);
            out.push(format_log_line(&line, self.mask_secret.as_deref()));
        }
        // 防极端无换行二进制/压缩行导致单行缓冲无限增长
        if self.line_buf.len() > MAX_SINGLE_LINE_BYTES {
            let chunk = std::mem::take(&mut self.line_buf);
            out.push(format_log_line(&chunk, self.mask_secret.as_deref()));
        }
        out
    }

    pub fn finish(&mut self) -> Option<RemoteLogLine> {
        if !self.pending_bytes.is_empty() {
            let lossy = String::from_utf8_lossy(&self.pending_bytes);
            self.line_buf.push_str(&lossy);
            self.pending_bytes.clear();
        }
        if self.line_buf.is_empty() {
            return None;
        }
        let tail = std::mem::take(&mut self.line_buf);
        Some(format_log_line(&tail, self.mask_secret.as_deref()))
    }
}

/// 构造 SSH 实时跟随命令（搭配 PTY 与 exec，断开即触发远端 SIGHUP 避免残留僵尸进程）
pub fn build_stream_script(source: &LogSource, tail_lines: u32) -> Result<String, String> {
    let n = tail_lines.clamp(50, 3000);
    match source {
        LogSource::File { path } => {
            let safe_path = validate_log_path(path)?;
            let q_path = sh_quote(&safe_path);
            // NOTE: 支持免密 sudo 读 root 日志，并在 BusyBox 等精简环境不支持 tail -F 时自动回退 tail -f
            Ok(format!(
                "{SUDO_PREFIX_SH}\
                 F={q_path}\n\
                 if ! $SUDO test -e \"$F\" 2>/dev/null && [ ! -e \"$F\" ]; then echo \"日志文件不存在: $F\"; exit 2; fi\n\
                 if ! $SUDO test -f \"$F\" 2>/dev/null && [ ! -f \"$F\" ]; then echo \"目标路径不是常规日志文件: $F\"; exit 4; fi\n\
                 if [ ! -r \"$F\" ] && [ -z \"$SUDO\" ]; then echo \"没有读取权限: $F\"; exit 3; fi\n\
                 if tail -n 0 -F -- /dev/null >/dev/null 2>&1 </dev/null; then\n\
                   exec $SUDO tail -n {n} -F -- {q_path}\n\
                 else\n\
                   exec $SUDO tail -n {n} -f -- {q_path}\n\
                 fi\n"
            ))
        }
        LogSource::Systemd { unit } => {
            let safe_unit = validate_systemd_unit(unit)?;
            Ok(format!(
                "{SUDO_PREFIX_SH}\
                 if ! command -v journalctl >/dev/null 2>&1; then echo \"服务器未安装 journalctl\"; exit 1; fi\n\
                 exec $SUDO journalctl -u {} -n {n} -f --no-pager -o short-iso\n",
                sh_quote(&safe_unit)
            ))
        }
        LogSource::Docker { container_id } => {
            let safe_id = validate_docker_id(container_id)?;
            Ok(format!(
                "{SUDO_PREFIX_SH}\
                 if ! command -v docker >/dev/null 2>&1; then echo \"服务器未安装 docker\"; exit 1; fi\n\
                 exec $SUDO docker logs --tail {n} -f {}\n",
                sh_quote(&safe_id)
            ))
        }
    }
}

/// 跟踪 SSH 实时流退出状态，精确区分用户取消、正常退出、远端非零退出与网络意外断连
#[derive(Default)]
pub(crate) struct StreamExitTracker {
    exit_code: Option<u32>,
    exit_signal: Option<String>,
}

impl StreamExitTracker {
    pub(crate) fn on_exit_status(&mut self, code: u32) {
        self.exit_code = Some(code);
    }

    pub(crate) fn on_exit_signal(&mut self, signal: &str) {
        self.exit_signal = Some(signal.to_string());
    }

    pub(crate) fn finalize(&self, cancelled: bool) -> (String, Option<String>) {
        if cancelled {
            return ("ended".into(), None);
        }
        if let Some(code) = self.exit_code {
            return match code {
                0 => ("ended".into(), None),
                2 => ("error".into(), Some("日志文件不存在，实时流已停止".into())),
                3 => ("error".into(), Some("没有读取该日志文件的权限，实时流已停止".into())),
                4 => ("error".into(), Some("目标路径不是常规日志文件，实时流已停止".into())),
                c => ("error".into(), Some(format!("远端日志流异常退出（退出码 {c}）"))),
            };
        }
        if let Some(sig) = &self.exit_signal {
            return (
                "error".into(),
                Some(format!("远端日志流被信号终止（{sig}）")),
            );
        }
        (
            "error".into(),
            Some("远端日志流连接意外断开".into()),
        )
    }
}

/// 管理所有活跃的 SSH 独立实时日志流，确保关抽屉、切源与退出应用时彻底断开清理
pub struct RemoteLogManager {
    next_id: AtomicU64,
    streams: Mutex<HashMap<String, oneshot::Sender<()>>>,
}

impl Default for RemoteLogManager {
    fn default() -> Self {
        Self::new()
    }
}

impl RemoteLogManager {
    pub fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            streams: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn register_cancel(&self, stream_id: String, tx: oneshot::Sender<()>) {
        self.streams.lock().unwrap().insert(stream_id, tx);
    }

    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.streams.lock().unwrap().len()
    }

    pub fn stop_stream(&self, stream_id: &str) {
        if let Some(tx) = self.streams.lock().unwrap().remove(stream_id) {
            let _ = tx.send(());
        }
    }

    /// 停止指定服务器下的所有活跃实时日志流（用于编辑或删除服务器配置时释放旧连接）
    pub fn stop_by_server(&self, server_id: i64) {
        let prefix = format!("rlog-{server_id}-");
        let senders: Vec<oneshot::Sender<()>> = {
            let mut map = self.streams.lock().unwrap();
            let keys: Vec<String> = map
                .keys()
                .filter(|k| k.starts_with(&prefix))
                .cloned()
                .collect();
            keys.into_iter().filter_map(|k| map.remove(&k)).collect()
        };
        for tx in senders {
            let _ = tx.send(());
        }
    }

    pub fn stop_all(&self) {
        let all: Vec<oneshot::Sender<()>> = {
            let mut map = self.streams.lock().unwrap();
            map.drain().map(|(_, tx)| tx).collect()
        };
        for tx in all {
            let _ = tx.send(());
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start_stream(
        self: &Arc<Self>,
        app: AppHandle,
        server: Server,
        secret: Option<String>,
        source: LogSource,
        tail_lines: u32,
        mask_secret: Option<String>,
    ) -> Result<String, String> {
        if server.server_type == "bt" {
            return Err("宝塔 API 模式暂不支持长连接实时流，请使用快照刷新或自动轮询".into());
        }
        let script = build_stream_script(&source, tail_lines)?;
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
            .map_err(|e| format!("打开 SSH 通道失败: {e}"))?;
        // 分配 dumb PTY：断开连接时远端内核向进程组自动发 SIGHUP 回收 tail/journalctl
        channel
            .request_pty(false, "dumb", 240, 50, 0, 0, &[])
            .await
            .map_err(|e| format!("申请 SSH PTY 失败: {e}"))?;
        channel
            .exec(true, script.as_str())
            .await
            .map_err(|e| format!("启动远端日志流失败: {e}"))?;

        let seq = self.next_id.fetch_add(1, Ordering::Relaxed);
        let stream_id = format!("rlog-{}-{seq}", server.id);
        let (tx, mut rx) = oneshot::channel::<()>();
        self.register_cancel(stream_id.clone(), tx);

        let manager = Arc::clone(self);
        let sid = stream_id.clone();
        let _ = app.emit(
            REMOTE_LOG_EVENT,
            RemoteLogEvent::State {
                stream_id: sid.clone(),
                status: "connected".into(),
                message: None,
            },
        );

        tokio::spawn(async move {
            let mut decoder = IncrementalLineDecoder::new(mask_secret);
            let mut batch: Vec<RemoteLogLine> = Vec::new();
            let mut tick = tokio::time::interval(Duration::from_millis(STREAM_FLUSH_MS));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut tracker = StreamExitTracker::default();
            let mut cancelled = false;

            loop {
                tokio::select! {
                    _ = &mut rx => {
                        cancelled = true;
                        break;
                    }
                    _ = tick.tick() => {
                        if !batch.is_empty() {
                            let send_lines = std::mem::take(&mut batch);
                            let _ = app.emit(
                                REMOTE_LOG_EVENT,
                                RemoteLogEvent::Batch { stream_id: sid.clone(), lines: send_lines },
                            );
                        }
                    }
                    msg = channel.wait() => {
                        match msg {
                            Some(russh::ChannelMsg::Data { data })
                            | Some(russh::ChannelMsg::ExtendedData { data, ext: 1 }) => {
                                batch.extend(decoder.push(&data));
                                if batch.len() >= STREAM_BATCH_MAX {
                                    let send_lines = std::mem::take(&mut batch);
                                    let _ = app.emit(
                                        REMOTE_LOG_EVENT,
                                        RemoteLogEvent::Batch { stream_id: sid.clone(), lines: send_lines },
                                    );
                                }
                            }
                            Some(russh::ChannelMsg::ExitStatus { exit_status }) => {
                                tracker.on_exit_status(exit_status);
                            }
                            Some(russh::ChannelMsg::ExitSignal { signal_name, .. }) => {
                                tracker.on_exit_signal(&format!("{signal_name:?}"));
                            }
                            // 仅在 Close 或通道关闭(None)时退出；Eof 后还可能到达 ExitStatus / ExitSignal
                            Some(russh::ChannelMsg::Eof) => {}
                            Some(russh::ChannelMsg::Close) | None => {
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }

            if let Some(tail) = decoder.finish() {
                batch.push(tail);
            }
            if !batch.is_empty() {
                let _ = app.emit(
                    REMOTE_LOG_EVENT,
                    RemoteLogEvent::Batch {
                        stream_id: sid.clone(),
                        lines: batch,
                    },
                );
            }

            let _ = channel.eof().await;
            let _ = channel.close().await;
            let _ = session
                .disconnect(russh::Disconnect::ByApplication, "log_stream_closed", "")
                .await;
            manager.streams.lock().unwrap().remove(&sid);
            let (end_status, end_message) = tracker.finalize(cancelled);
            let _ = app.emit(
                REMOTE_LOG_EVENT,
                RemoteLogEvent::State {
                    stream_id: sid,
                    status: end_status,
                    message: end_message,
                },
            );
        });

        Ok(stream_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_spec_validation_and_injection_blocking() {
        assert_eq!(
            parse_log_spec("/opt/order/logs/app.log"),
            Some(LogSource::File {
                path: "/opt/order/logs/app.log".into()
            })
        );
        assert_eq!(
            parse_log_spec("journalctl:order-service"),
            Some(LogSource::Systemd {
                unit: "order-service.service".into()
            })
        );
        assert_eq!(
            parse_log_spec("docker:redis-prod"),
            Some(LogSource::Docker {
                container_id: "redis-prod".into()
            })
        );
        assert_eq!(
            format_log_spec(&LogSource::Systemd {
                unit: "nginx.service".into()
            }),
            "journalctl:nginx.service"
        );
        assert_eq!(
            format_log_spec(&LogSource::Docker {
                container_id: "abc123".into()
            }),
            "docker:abc123"
        );

        // 非法路径与注入必须拦截
        assert!(validate_log_path("relative/app.log").is_err());
        assert!(validate_log_path("/opt/../etc/shadow").is_err());
        assert!(validate_log_path("/var/log/a\nb.log").is_err());
        assert!(parse_log_spec("journalctl:nginx; rm -rf /").is_none());
        assert!(parse_log_spec("journalctl:-f").is_none());
        assert!(parse_log_spec("docker:--all").is_none());
    }

    #[test]
    fn build_fetch_script_protects_large_files_and_escapes_grep() {
        let f_src = LogSource::File {
            path: "/opt/app/logs/app.log".into(),
        };
        let s = build_fetch_script(&f_src, 300, Some("NullPointer")).unwrap();
        assert!(s.contains("YS_LOG_NOT_FOUND"));
        assert!(s.contains("YS_LOG_NO_PERM"));
        assert!(s.contains("tail -n 20000 --"));
        assert!(s.contains("grep -iF -- 'NullPointer'"));
        assert!(s.contains("|| true"));

        let sd = build_fetch_script(
            &LogSource::Systemd {
                unit: "order-service".into(),
            },
            200,
            None,
        )
        .unwrap();
        assert!(sd.contains("journalctl -u 'order-service.service'"));

        let dk = build_fetch_script(
            &LogSource::Docker {
                container_id: "redis-1".into(),
            },
            100,
            Some("timeout"),
        )
        .unwrap();
        assert!(dk.contains("docker logs --tail 5000 'redis-1'"));
        assert!(dk.contains("grep -iF -- 'timeout'"));

        assert!(build_fetch_script(
            &LogSource::Systemd {
                unit: "-u".into(),
            },
            100,
            None
        )
        .is_err());
    }

    #[test]
    fn ansi_stripping_level_classification_and_fetch_errors() {
        assert_eq!(
            strip_ansi("\x1b[32m2026-12-11 INFO\x1b[0m hello"),
            "2026-12-11 INFO hello"
        );
        assert_eq!(classify_log_level("2026-12-11 ERROR o.s.b.SpringApplication"), "error");
        assert_eq!(classify_log_level("Caused by: java.sql.SQLException: denied"), "error");
        assert_eq!(classify_log_level("Traceback (most recent call last):"), "error");
        assert_eq!(classify_log_level("2026-12-11 WARN  deprecated api"), "warn");
        assert_eq!(classify_log_level("2026-12-11 INFO  Started App"), "info");
        assert_eq!(classify_log_level("plain line"), "stdout");

        let f = LogSource::File {
            path: "/opt/app/app.log".into(),
        };
        let err_missing = parse_fetch_output(&f, "YS_LOG_NOT_FOUND\n", 2, None).unwrap_err();
        assert!(err_missing.contains("不存在"));
        let err_perm = parse_fetch_output(&f, "YS_LOG_NO_PERM\n", 3, None).unwrap_err();
        assert!(err_perm.contains("权限"));

        let raw = "===YS_LOG_META===\n1048576|1765420000\n===YS_LOG_BODY===\n\x1b[31mERROR\x1b[0m pw=topsecret\nINFO ok\n";
        let snap = parse_fetch_output(&f, raw, 0, Some("topsecret")).unwrap();
        assert_eq!(snap.file_size_bytes, Some(1048576));
        assert!(snap.modified_at.is_some());
        assert_eq!(snap.lines.len(), 2);
        assert_eq!(snap.lines[0].text, "ERROR pw=***");
        assert_eq!(snap.lines[0].level, "error");
        assert_eq!(snap.lines[1].level, "info");
    }

    #[test]
    fn parse_discover_output_filters_non_logs_dedupes_and_orders() {
        let req = LogDiscoverRequest {
            base_dir: Some("/opt/order".into()),
            pid: Some(202),
            systemd_unit: None,
            docker_id: None,
            restart_command: Some("sudo systemctl restart order-service".into()),
            configured_log_path: Some("/opt/order/logs/custom.log".into()),
        };
        let raw = r#"
===YS_FD===
/dev/null	0	0
/opt/order/app.jar	52428800	1765420000
/opt/order/logs/app.log	102400	1765420100
===YS_FIND===
/opt/order/logs/app.log	102400	1765420100
/opt/order/nohup.out	4096	1765419000
"#;
        let list = parse_discover_output(raw, &req);
        assert_eq!(list[0].origin, "configured");
        assert_eq!(
            list[0].source,
            LogSource::File {
                path: "/opt/order/logs/custom.log".into()
            }
        );
        assert_eq!(list[1].origin, "proc_fd");
        assert_eq!(
            list[1].source,
            LogSource::File {
                path: "/opt/order/logs/app.log".into()
            }
        );
        assert_eq!(list[2].origin, "systemd");
        assert_eq!(
            list[2].source,
            LogSource::Systemd {
                unit: "order-service.service".into()
            }
        );
        // app.log 已去重，只剩 nohup.out 在 dir_scan 中
        assert_eq!(list.len(), 4);
        assert_eq!(list[3].origin, "dir_scan");
        assert_eq!(
            list[3].source,
            LogSource::File {
                path: "/opt/order/nohup.out".into()
            }
        );
    }

    #[test]
    fn incremental_decoder_handles_split_utf8_crlf_ansi_and_mask() {
        let mut dec = IncrementalLineDecoder::new(Some("mysecret".into()));
        let full = "\x1b[31mERROR\x1b[0m 数据库连接失败 pw=mysecret\r\nWARN 慢查询警告\n尾部无换行";
        let raw = full.as_bytes();
        // 故意在多字节中文 UTF-8 字符中间按 5 字节切分，验证不会出现解码乱码
        let mut lines = Vec::new();
        for chunk in raw.chunks(5) {
            lines.extend(dec.push(chunk));
        }
        if let Some(tail) = dec.finish() {
            lines.push(tail);
        }
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "ERROR 数据库连接失败 pw=***");
        assert_eq!(lines[0].level, "error");
        assert_eq!(lines[1].text, "WARN 慢查询警告");
        assert_eq!(lines[1].level, "warn");
        assert_eq!(lines[2].text, "尾部无换行");
    }

    #[test]
    fn build_stream_script_uses_follow_flags_and_manager_stops_cleanly() {
        let f_s = build_stream_script(
            &LogSource::File {
                path: "/opt/app/app.log".into(),
            },
            200,
        )
        .unwrap();
        assert!(f_s.contains("tail -n 200 -F -- '/opt/app/app.log'"));

        let sd_s = build_stream_script(
            &LogSource::Systemd {
                unit: "nginx".into(),
            },
            100,
        )
        .unwrap();
        assert!(sd_s.contains("journalctl -u 'nginx.service' -n 100 -f --no-pager"));

        let dk_s = build_stream_script(
            &LogSource::Docker {
                container_id: "redis-1".into(),
            },
            150,
        )
        .unwrap();
        assert!(dk_s.contains("docker logs --tail 150 -f 'redis-1'"));

        let mgr = RemoteLogManager::new();
        let (tx1, mut rx1) = tokio::sync::oneshot::channel();
        let (tx2, mut rx2) = tokio::sync::oneshot::channel();
        mgr.register_cancel("s1".into(), tx1);
        mgr.register_cancel("s2".into(), tx2);
        assert_eq!(mgr.active_count(), 2);
        mgr.stop_stream("s1");
        assert!(rx1.try_recv().is_ok());
        assert_eq!(mgr.active_count(), 1);
        mgr.stop_all();
        assert!(rx2.try_recv().is_ok());
        assert_eq!(mgr.active_count(), 0);
    }

    #[test]
    fn fetch_sentinel_not_polluted_by_body_and_reports_nonzero_systemd_docker_errors() {
        let f = LogSource::File {
            path: "/opt/app/app.log".into(),
        };
        // 日志正文中包含哨兵字符串与节头文本时，绝不可误判为缺失/无权限或切回 meta 状态
        let raw_with_sentinel_in_body = "===YS_LOG_META===\n2048|1765420000\n===YS_LOG_BODY===\n\
            INFO testing YS_LOG_NOT_FOUND in log body\n\
            YS_LOG_NO_PERM\n\
            ===YS_LOG_META===\n\
            INFO line after fake meta header\n";
        let snap = parse_fetch_output(&f, raw_with_sentinel_in_body, 0, None).unwrap();
        assert_eq!(snap.file_size_bytes, Some(2048));
        assert_eq!(snap.lines.len(), 4);
        assert_eq!(snap.lines[1].text, "YS_LOG_NO_PERM");
        assert_eq!(snap.lines[2].text, "===YS_LOG_META===");
        assert_eq!(snap.lines[3].text, "INFO line after fake meta header");

        // Docker/Systemd 已打印 BODY 节头但命令返回非零退出码时，必须返回 Err 并脱敏凭据
        let dk = LogSource::Docker {
            container_id: "missing-box".into(),
        };
        let raw_err = "===YS_LOG_BODY===\nError response from daemon: No such container: missing-box token=superpw\n";
        let err = parse_fetch_output(&dk, raw_err, 1, Some("superpw")).unwrap_err();
        assert!(err.contains("退出码 1"));
        assert!(err.contains("No such container"));
        assert!(!err.contains("superpw"));
        assert!(err.contains("***"));

        // Docker 带 grep 时先探测容器或传递上游退出码，文件使用 stat -L 兼容软链接
        let f_script = build_fetch_script(&f, 100, None).unwrap();
        assert!(f_script.contains("stat -L -c"));
        let dk_script = build_fetch_script(&dk, 100, Some("ERROR")).unwrap();
        assert!(dk_script.contains("docker inspect"));
        assert!(!dk_script.contains(") || true"));
    }

    #[test]
    fn stream_exit_tracker_distinguishes_normal_exit_error_and_disconnect() {
        let mut t_ok = StreamExitTracker::default();
        t_ok.on_exit_status(0);
        assert_eq!(t_ok.finalize(false), ("ended".to_string(), None));

        let mut t_missing = StreamExitTracker::default();
        t_missing.on_exit_status(2);
        let (st, msg) = t_missing.finalize(false);
        assert_eq!(st, "error");
        assert!(msg.unwrap().contains("不存在"));

        let mut t_perm = StreamExitTracker::default();
        t_perm.on_exit_status(3);
        let (st, msg) = t_perm.finalize(false);
        assert_eq!(st, "error");
        assert!(msg.unwrap().contains("权限"));

        let mut t_not_file = StreamExitTracker::default();
        t_not_file.on_exit_status(4);
        let (st, msg) = t_not_file.finalize(false);
        assert_eq!(st, "error");
        assert!(msg.unwrap().contains("常规"));

        let t_disc = StreamExitTracker::default();
        let (st, msg) = t_disc.finalize(false);
        assert_eq!(st, "error");
        assert!(msg.unwrap().contains("意外断开"));

        let mut t_sig = StreamExitTracker::default();
        t_sig.on_exit_signal("KILL");
        let (st, msg) = t_sig.finalize(false);
        assert_eq!(st, "error");
        assert!(msg.unwrap().contains("KILL"));

        // 用户主动取消始终归为 ended
        let t_cancel = StreamExitTracker::default();
        assert_eq!(t_cancel.finalize(true), ("ended".to_string(), None));

        // 流式脚本包含常规文件 -f 校验
        let f_s = build_stream_script(
            &LogSource::File {
                path: "/opt/app/app.log".into(),
            },
            200,
        )
        .unwrap();
        assert!(f_s.contains("[ ! -f \"$F\" ]"));

        // 按 server_id 精确停止该服务器下的活跃流
        let mgr = RemoteLogManager::new();
        let (tx1, mut rx1) = tokio::sync::oneshot::channel();
        let (tx2, mut rx2) = tokio::sync::oneshot::channel();
        mgr.register_cancel("rlog-10-1".into(), tx1);
        mgr.register_cancel("rlog-20-2".into(), tx2);
        mgr.stop_by_server(10);
        assert!(rx1.try_recv().is_ok());
        assert!(rx2.try_recv().is_err());
        assert_eq!(mgr.active_count(), 1);
    }

    #[test]
    fn discover_script_skips_empty_or_broad_dir_and_prunes_heavy_dirs() {
        // 仅 systemd/docker 且无 pid/base_dir 时，不产生无意义远端脚本
        let req_sd = LogDiscoverRequest {
            base_dir: None,
            pid: None,
            systemd_unit: Some("nginx.service".into()),
            docker_id: None,
            restart_command: None,
            configured_log_path: None,
        };
        assert!(build_discover_script(&req_sd).trim().is_empty());

        // 顶层宽系统目录不应触发 find
        let req_broad = LogDiscoverRequest {
            base_dir: Some("/var".into()),
            pid: None,
            systemd_unit: None,
            docker_id: None,
            restart_command: None,
            configured_log_path: None,
        };
        assert!(build_discover_script(&req_broad).trim().is_empty());

        // 正常业务目录应带 prune、stat -L 与 fd 二进制预过滤
        let req_app = LogDiscoverRequest {
            base_dir: Some("/opt/apps/order".into()),
            pid: Some(1234),
            systemd_unit: None,
            docker_id: None,
            restart_command: None,
            configured_log_path: None,
        };
        let s = build_discover_script(&req_app);
        assert!(s.contains("stat -L -c"));
        assert!(s.contains("node_modules"));
        assert!(s.contains("-prune"));
        assert!(s.contains("*.jar|*.war|*.so"));
    }
}
