//! 远程日志源校验、自动嗅探、快照拉取与 SSH 独立流式实时跟随引擎。
use crate::model::{
    DiscoveredLogSource, LogDiscoverRequest, LogSource, RemoteLogLine, RemoteLogSnapshot,
};
use crate::monitor;
use chrono::{DateTime, Local};
use std::collections::HashSet;

const SUDO_PREFIX_SH: &str = "if [ \"$(id -u)\" -eq 0 ]; then SUDO=\"\"; elif command -v sudo >/dev/null 2>&1 && sudo -n true 2>/dev/null; then SUDO=\"sudo -n\"; else SUDO=\"\"; fi\n";
const MAX_GREP_SCAN_LINES: u32 = 20_000;
const MAX_JOURNAL_GREP_LINES: u32 = 5_000;

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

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

/// 生成远程日志源自动嗅探只读脚本（扫描进程打开句柄 + 目标目录最新日志文件）
pub fn build_discover_script(req: &LogDiscoverRequest) -> String {
    let mut s = String::new();
    s.push_str("echo \"===YS_FD===\"\n");
    if let Some(pid) = req.pid.filter(|&p| p > 1) {
        s.push_str(&format!(
            "if [ -d /proc/{pid}/fd ]; then\n\
               for fd in /proc/{pid}/fd/*; do\n\
                 t=$(readlink \"$fd\" 2>/dev/null || true)\n\
                 case \"$t\" in\n\
                   /*)\n\
                     if [ -f \"$t\" ]; then\n\
                       m=$(stat -c '%s\t%Y' \"$t\" 2>/dev/null || printf '0\t0')\n\
                       printf '%s\t%s\n' \"$t\" \"$m\"\n\
                     fi ;;\n\
                 esac\n\
               done\n\
             fi\n"
        ));
    }

    s.push_str("echo \"===YS_FIND===\"\n");
    if let Some(base_dir) = req
        .base_dir
        .as_deref()
        .and_then(|d| validate_log_path(d).ok())
    {
        s.push_str(&format!(
            "BASE={}\n\
             if [ -d \"$BASE\" ]; then\n\
               find \"$BASE\" -maxdepth 3 -type f \\( -name '*.log' -o -name '*.out' -o -name '*nohup*' \\) 2>/dev/null | while IFS= read -r f; do\n\
                 m=$(stat -c '%s\t%Y' \"$f\" 2>/dev/null || printf '0\t0')\n\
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
                 if [ ! -f \"$F\" ]; then echo \"YS_LOG_NOT_FILE\"; exit 2; fi\n\
                 if [ ! -r \"$F\" ]; then echo \"YS_LOG_NO_PERM\"; exit 3; fi\n\
                 echo \"===YS_LOG_META===\"\n\
                 stat -c '%s|%Y' \"$F\" 2>/dev/null || printf '%s|0\\n' \"$(wc -c < \"$F\" 2>/dev/null | tr -d ' ')\"\n\
                 echo \"===YS_LOG_BODY===\"\n\
                 {body_cmd}\n"
            ))
        }
        LogSource::Systemd { unit } => {
            let safe_unit = validate_systemd_unit(unit)?;
            let q_unit = sh_quote(&safe_unit);
            let body_cmd = match kw {
                Some(k) => format!(
                    "($SUDO journalctl -u {q_unit} -n {MAX_JOURNAL_GREP_LINES} --no-pager -o short-iso 2>&1 | grep -iF -- {} | tail -n {n}) || true",
                    sh_quote(k)
                ),
                None => format!(
                    "$SUDO journalctl -u {q_unit} -n {n} --no-pager -o short-iso 2>&1"
                ),
            };
            Ok(format!(
                "{SUDO_PREFIX_SH}\
                 if ! command -v journalctl >/dev/null 2>&1; then echo \"服务器未安装 journalctl\"; exit 1; fi\n\
                 echo \"===YS_LOG_BODY===\"\n\
                 {body_cmd}\n"
            ))
        }
        LogSource::Docker { container_id } => {
            let safe_id = validate_docker_id(container_id)?;
            let q_id = sh_quote(&safe_id);
            let body_cmd = match kw {
                Some(k) => format!(
                    "($SUDO docker logs --tail {MAX_JOURNAL_GREP_LINES} {q_id} 2>&1 | grep -iF -- {} | tail -n {n}) || true",
                    sh_quote(k)
                ),
                None => format!("$SUDO docker logs --tail {n} {q_id} 2>&1"),
            };
            Ok(format!(
                "{SUDO_PREFIX_SH}\
                 if ! command -v docker >/dev/null 2>&1; then echo \"服务器未安装 docker\"; exit 1; fi\n\
                 echo \"===YS_LOG_BODY===\"\n\
                 {body_cmd}\n"
            ))
        }
    }
}

/// 解析快照脚本输出，识别文件缺失/权限错误并执行 ANSI 剥离、脱敏与分级
pub fn parse_fetch_output(
    source: &LogSource,
    raw: &str,
    code: i32,
    mask_secret: Option<&str>,
) -> Result<RemoteLogSnapshot, String> {
    if raw.contains("YS_LOG_NOT_FOUND") {
        return Err(format!("日志文件不存在: {}", format_log_spec(source)));
    }
    if raw.contains("YS_LOG_NOT_FILE") {
        return Err(format!("目标路径不是常规日志文件: {}", format_log_spec(source)));
    }
    if raw.contains("YS_LOG_NO_PERM") {
        return Err(format!(
            "没有读取该日志文件的权限: {}（请使用有读权限的 SSH 账号或配置权限）",
            format_log_spec(source)
        ));
    }

    let mut file_size_bytes: Option<u64> = None;
    let mut modified_at: Option<String> = None;
    let mut body_lines: Vec<RemoteLogLine> = Vec::new();
    let mut section = "";

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == "===YS_LOG_META===" || trimmed == "===YS_LOG_BODY===" {
            section = trimmed;
            continue;
        }
        if section == "===YS_LOG_META===" && !trimmed.is_empty() {
            if let Some((sz, ts)) = trimmed.split_once('|') {
                file_size_bytes = sz.trim().parse::<u64>().ok();
                if let Ok(sec) = ts.trim().parse::<i64>() {
                    modified_at = format_unix_ts(sec);
                }
            }
        } else if section == "===YS_LOG_BODY===" {
            body_lines.push(format_log_line(line, mask_secret));
        }
    }

    if code != 0 && section != "===YS_LOG_BODY===" {
        let msg: String = strip_ansi(raw.trim()).chars().take(240).collect();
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
}
