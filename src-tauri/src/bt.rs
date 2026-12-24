//! 宝塔面板 HTTP API 客户端。
//! 认证：request_token = md5(request_time + md5(api_sk))，见 docs.bt.cn/api。

use crate::model::{ServerNodeMetrics, TestResult};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub struct BtClient {
    base: String,
    sk: String,
    http: reqwest::Client,
}

pub struct ExecOutcome {
    pub code: i32,
    pub output: String,
    pub cleanup_warning: Option<String>,
}

/// 取 panel_url 的 origin 作为 API 基址（安全入口路径只拦页面登录，API 走根路由）
pub fn normalize_base(panel_url: &str) -> Result<String, String> {
    let u = reqwest::Url::parse(panel_url.trim())
        .map_err(|_| "面板地址无效，请填写完整 URL（如 https://1.2.3.4:8888）".to_string())?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return Err("面板地址必须以 http:// 或 https:// 开头".into());
    }
    let host = u.host_str().ok_or("面板地址缺少主机名")?;
    Ok(match u.port() {
        Some(p) => format!("{}://{}:{}", u.scheme(), host, p),
        None => format!("{}://{}", u.scheme(), host),
    })
}

pub fn sign(sk: &str, time: i64) -> String {
    let sk_md5 = format!("{:x}", md5::compute(sk));
    format!("{:x}", md5::compute(format!("{time}{sk_md5}")))
}

pub fn friendly(msg: &str) -> String {
    if msg.contains("白名单") || msg.contains("IP") {
        format!("{msg}（请到 面板设置 → API 接口，将本机公网 IP 加入白名单）")
    } else if msg.contains("密钥") || msg.contains("token") || msg.contains("签名") || msg.contains("时间") {
        format!("{msg}（请检查 API 密钥，且本机时间与服务器误差小于 60 秒）")
    } else {
        msg.to_string()
    }
}

fn net_err(e: reqwest::Error) -> String {
    let s = e.to_string();
    if s.contains("certificate") {
        format!("TLS 证书校验失败：如面板使用自签证书，请在服务器配置勾选「允许自签证书」（{s}）")
    } else if e.is_connect() {
        format!("无法连接面板：请检查面板地址、端口与防火墙（{s}）")
    } else if e.is_timeout() {
        "面板请求超时".into()
    } else {
        format!("面板请求失败: {s}")
    }
}

impl BtClient {
    pub fn new(panel_url: &str, api_sk: &str, tls_insecure: bool) -> Result<Self, String> {
        // NOTE: 禁用系统代理（.no_proxy()），避免开发机开启代理软件时无法直连内网宝塔面板
        let http = reqwest::Client::builder()
            .no_proxy()
            .danger_accept_invalid_certs(tls_insecure)
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { base: normalize_base(panel_url)?, sk: api_sk.to_string(), http })
    }

    async fn call(&self, module: &str, params: Vec<(&str, String)>) -> Result<serde_json::Value, String> {
        let time = chrono::Utc::now().timestamp();
        let mut form: Vec<(String, String)> =
            params.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        form.push(("request_time".into(), time.to_string()));
        form.push(("request_token".into(), sign(&self.sk, time)));
        let resp = self.http
            .post(format!("{}/{}", self.base, module))
            .form(&form)
            .send().await.map_err(net_err)?;
        let text = resp.text().await.map_err(net_err)?;
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
            let head: String = text.chars().take(120).collect();
            format!("面板返回非 JSON（地址错误或 API 接口未开启？）: {head}")
        })?;
        if v["status"].as_bool() == Some(false) {
            return Err(friendly(v["msg"].as_str().unwrap_or("未知错误")));
        }
        Ok(v)
    }

    pub async fn test_connection(&self) -> TestResult {
        let start = Instant::now();
        match self.call("system", vec![("action", "GetSystemTotal".into())]).await {
            Ok(v) => {
                let version = v["version"].as_str().unwrap_or("未知版本");
                let system = v["system"].as_str().unwrap_or("");
                TestResult {
                    ok: true,
                    latency_ms: start.elapsed().as_millis() as u64,
                    os_info: Some(format!("宝塔 {version} · {system}")),
                    message: "连接成功".into(),
                }
            }
            Err(e) => TestResult {
                ok: false,
                latency_ms: start.elapsed().as_millis() as u64,
                os_info: None,
                message: e,
            },
        }
    }

    /// 轻量探测宝塔服务器真实节点状态与资源占用（直接走面板系统 API，不创建临时计划任务）
    pub async fn probe_node_metrics(&self, server_id: i64) -> ServerNodeMetrics {
        let start = Instant::now();
        let sampled_at = chrono::Local::now().format("%H:%M:%S").to_string();
        match self.call("system", vec![("action", "GetSystemTotal".into())]).await {
            Ok(v) => {
                let latency_ms = start.elapsed().as_millis() as u64;
                let os_name = v["system"].as_str().unwrap_or("").trim().to_string();
                let cpu_cores = json_as_u64(&v["cpuNum"]).filter(|&c| c > 0).map(|c| c as u32);
                let cpu_percent = json_as_f64(&v["cpuRealUsed"]).map(|x| round1(x.clamp(0.0, 100.0)));
                let mem_total_mb = json_as_u64(&v["memTotal"]).filter(|&m| m > 0);
                let mem_used_mb = json_as_u64(&v["memRealUsed"])
                    .or_else(|| json_as_u64(&v["memUsed"]));
                let mem_percent = match (mem_total_mb, mem_used_mb) {
                    (Some(total), Some(used)) if total > 0 => {
                        Some(round1(((used as f64) / (total as f64) * 100.0).clamp(0.0, 100.0)))
                    }
                    _ => None,
                };

                // 附带查询根分区真实磁盘占用与剩余空间（失败不影响在线状态）
                let (disk_percent, disk_avail_gb) = self
                    .call("system", vec![("action", "GetDiskInfo".into())])
                    .await
                    .ok()
                    .and_then(|d| parse_bt_root_disk(&d))
                    .unwrap_or((None, None));

                ServerNodeMetrics {
                    server_id,
                    online: true,
                    latency_ms,
                    sampled_at,
                    hostname: String::new(),
                    os_name,
                    cpu_cores,
                    cpu_percent,
                    mem_total_mb,
                    mem_used_mb,
                    mem_percent,
                    disk_percent,
                    disk_avail_gb,
                    load_1m: None,
                    uptime_secs: None,
                    error: None,
                }
            }
            Err(e) => ServerNodeMetrics {
                server_id,
                online: false,
                latency_ms: start.elapsed().as_millis() as u64,
                sampled_at,
                hostname: String::new(),
                os_name: String::new(),
                cpu_cores: None,
                cpu_percent: None,
                mem_total_mb: None,
                mem_used_mb: None,
                mem_percent: None,
                disk_percent: None,
                disk_avail_gb: None,
                load_1m: None,
                uptime_secs: None,
                error: Some(e),
            },
        }
    }

    /// 经计划任务执行 shell：AddCrontab → StartTask → 轮询 GetLogs → DelCrontab（必删）
    pub async fn exec_script(
        &self,
        script: &str,
        timeout_secs: u64,
        cancel: &AtomicBool,
    ) -> Result<ExecOutcome, String> {
        let ts = chrono::Local::now().format("%Y%m%d_%H%M%S%.3f");
        // NOTE: 使用每次执行唯一的 nonce 哨兵，防止业务日志恰好包含 YUNSUO_EXIT=0 伪造成功
        let nonce = format!("{:x}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0));
        // NOTE: 使用 day-n (where1=365) 替代 minute-n (30)，即便客户端断网或崩溃未能及时 DelCrontab，也不会每 30 分钟重复触发线上重启
        let add = self.call("crontab", vec![
            ("action", "AddCrontab".into()),
            ("name", format!("yunsuo-{ts}")),
            ("type", "day-n".into()),
            ("where1", "365".into()),
            ("hour", "3".into()),
            ("minute", "59".into()),
            ("sType", "toShell".into()),
            ("sBody", wrap_script_with_nonce(script, &nonce)),
        ]).await?;
        let id = match add["id"].as_i64() {
            Some(id) => id,
            None => return Err(format!("面板未返回计划任务 id，任务 yunsuo-{ts} 可能已创建，请到面板计划任务手动删除")),
        };
        let run = self.run_task(id, timeout_secs, cancel, &nonce).await;
        let cleanup_warning = match self.call("crontab", vec![
            ("action", "DelCrontab".into()),
            ("id", id.to_string()),
        ]).await {
            Ok(_) => None,
            Err(e) => Some(format!("计划任务删除失败（id={id}）：{e}，可到面板计划任务手动删除")),
        };
        let (code, output) = match run {
            Ok(r) => r,
            Err(e) => return Err(match cleanup_warning {
                Some(w) => format!("{e}\n{w}"),
                None => e,
            }),
        };
        Ok(ExecOutcome { code, output, cleanup_warning })
    }

    async fn run_task(
        &self,
        id: i64,
        timeout_secs: u64,
        cancel: &AtomicBool,
        nonce: &str,
    ) -> Result<(i32, String), String> {
        let run = self.call("crontab", vec![
            ("action", "StartTask".into()),
            ("id", id.to_string()),
        ]).await?;
        let mut last_raw = format!("触发响应: {}", run["msg"].as_str().unwrap_or(""));
        let deadline = Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消".into());
            }
            if Instant::now() >= deadline {
                let tail: String = last_raw.chars().skip(last_raw.chars().count().saturating_sub(200)).collect();
                return Err(format!("远程执行超时（{timeout_secs} 秒），可能面板计划任务服务未运行。诊断: {tail}"));
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            let v = match self.call("crontab", vec![
                ("action", "GetLogs".into()),
                ("id", id.to_string()),
            ]).await {
                Ok(v) => v,
                // 任务刚触发、日志尚未生成时中文宝塔返回「日志为空」，英文 aaPanel 返回含 empty/no log，属未就绪而非失败
                Err(e)
                    if e.contains("日志为空")
                        || e.to_lowercase().contains("empty")
                        || e.to_lowercase().contains("no log") =>
                {
                    last_raw = e;
                    continue;
                }
                Err(e) => return Err(e),
            };
            let msg = v["msg"].as_str().unwrap_or("");
            last_raw = msg.to_string();
            if let Some(r) = parse_exit_with_nonce(msg, nonce) {
                return Ok(r);
            }
        }
    }

    /// 单次 UploadFile（multipart：path + zunfile）。大文件分块编排见 pipeline 的 BtTransport。
    pub async fn upload_file(&self, data: &[u8], remote_dir: &str, name: &str) -> Result<(), String> {
        let time = chrono::Utc::now().timestamp();
        let part = reqwest::multipart::Part::bytes(data.to_vec())
            .file_name(name.to_string())
            .mime_str("application/octet-stream")
            .map_err(|e| e.to_string())?;
        let form = reqwest::multipart::Form::new()
            .text("action", "UploadFile")
            .text("path", remote_dir.to_string())
            .text("request_time", time.to_string())
            .text("request_token", sign(&self.sk, time))
            .part("zunfile", part);
        let resp = self.http
            .post(format!("{}/files", self.base))
            .multipart(form)
            .timeout(Duration::from_secs(600))
            .send().await.map_err(net_err)?;
        let status = resp.status();
        let text = resp.text().await.map_err(net_err)?;
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
            let head: String = text.chars().take(120).collect();
            format!("面板上传返回非 JSON (HTTP {status}): {head}")
        })?;
        if v["status"].as_bool() == Some(false) {
            return Err(friendly(v["msg"].as_str().unwrap_or("上传失败")));
        }
        Ok(())
    }
}

/// 带随机 nonce 的包装脚本，防止业务输出伪造哨兵
pub fn wrap_script_with_nonce(script: &str, nonce: &str) -> String {
    format!(
        "echo YUNSUO_BEGIN_{nonce}\n(\n{}\n)\necho \"YUNSUO_EXIT_{nonce}=$?\"\n",
        script.trim_end()
    )
}

pub fn parse_exit_with_nonce(log: &str, nonce: &str) -> Option<(i32, String)> {
    let begin_mark = format!("YUNSUO_BEGIN_{nonce}");
    let exit_prefix = format!("YUNSUO_EXIT_{nonce}=");
    let mut inside = false;
    let mut lines: Vec<&str> = Vec::new();
    for line in log.lines() {
        let t = line.trim();
        if !inside {
            if t == begin_mark {
                inside = true;
            }
            continue;
        }
        if let Some(code_str) = t.strip_prefix(&exit_prefix) {
            if let Ok(code) = code_str.trim().parse::<i32>() {
                return Some((code, lines.join("\n")));
            }
        }
        lines.push(line);
    }
    None
}

/// 子 shell 隔离原脚本的 set -e / exit；首尾标记用于从面板日志中截取脚本输出与退出码
pub fn wrap_script(script: &str) -> String {
    format!("echo YUNSUO_BEGIN\n(\n{}\n)\necho \"YUNSUO_EXIT=$?\"\n", script.trim_end())
}

pub fn parse_exit(log: &str) -> Option<(i32, String)> {
    let mut inside = false;
    let mut lines: Vec<&str> = Vec::new();
    for line in log.lines() {
        let t = line.trim();
        if !inside {
            if t == "YUNSUO_BEGIN" {
                inside = true;
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix("YUNSUO_EXIT=") {
            let code: i32 = rest.trim().parse().ok()?;
            return Some((code, lines.join("\n")));
        }
        lines.push(line);
    }
    None
}

fn json_as_f64(v: &serde_json::Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_i64().map(|n| n as f64))
        .or_else(|| v.as_u64().map(|n| n as f64))
        .or_else(|| v.as_str().and_then(|s| s.trim().trim_end_matches('%').parse::<f64>().ok()))
}

fn json_as_u64(v: &serde_json::Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_i64().filter(|&n| n >= 0).map(|n| n as u64))
        .or_else(|| v.as_f64().filter(|&n| n >= 0.0).map(|n| n as u64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()).filter(|&n| n >= 0.0).map(|n| n as u64))
}

fn parse_bt_size_gb(raw: &str) -> Option<f64> {
    let s = raw.trim().to_uppercase();
    if let Some(num) = s.strip_suffix("TB").or_else(|| s.strip_suffix('T')) {
        return num.trim().parse::<f64>().ok().map(|v| round1(v * 1024.0));
    }
    if let Some(num) = s.strip_suffix("GB").or_else(|| s.strip_suffix('G')) {
        return num.trim().parse::<f64>().ok().map(round1);
    }
    if let Some(num) = s.strip_suffix("MB").or_else(|| s.strip_suffix('M')) {
        return num.trim().parse::<f64>().ok().map(|v| round1(v / 1024.0));
    }
    if let Some(num) = s.strip_suffix("KB").or_else(|| s.strip_suffix('K')) {
        return num.trim().parse::<f64>().ok().map(|v| round1(v / 1_048_576.0));
    }
    s.parse::<f64>().ok().map(round1)
}

fn parse_bt_root_disk(v: &serde_json::Value) -> Option<(Option<f64>, Option<f64>)> {
    let arr = v.as_array()?;
    let target = arr
        .iter()
        .find(|item| item["path"].as_str() == Some("/"))
        .or_else(|| arr.first())?;
    let pct = target["size"]
        .get(3)
        .and_then(json_as_f64)
        .map(|x| round1(x.clamp(0.0, 100.0)));
    let avail_gb = target["size"]
        .get(2)
        .and_then(|x| x.as_str())
        .and_then(parse_bt_size_gb);
    Some((pct, avail_gb))
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub use crate::shell_util::sh_quote;

pub fn part_name(upload_name: &str, index: u64) -> String {
    format!("{upload_name}.part{:04}", index + 1)
}

pub fn merge_script(base: &str, name: &str, parts: &[String]) -> String {
    let list = parts.iter().map(|p| sh_quote(p)).collect::<Vec<_>>().join(" ");
    format!(
        "cd {} && cat {} > {} && rm -f {} && wc -c < {}",
        sh_quote(base), list, sh_quote(name), list, sh_quote(name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_known_vector() {
        assert_eq!(sign("abc", 1700000000), "54579377c7f605679096c9e16d049010");
        assert_eq!(sign("", 0), "7aac62340a45d98746c7013bf7043be9");
    }

    #[test]
    fn normalize_bases() {
        assert_eq!(normalize_base("https://1.2.3.4:8888/").unwrap(), "https://1.2.3.4:8888");
        assert_eq!(normalize_base("https://1.2.3.4:8888/abc123").unwrap(), "https://1.2.3.4:8888");
        assert_eq!(normalize_base("http://panel.example.com").unwrap(), "http://panel.example.com");
        assert!(normalize_base("ftp://x").is_err());
        assert!(normalize_base("1.2.3.4:8888").is_err());
    }

    #[test]
    fn friendly_hints() {
        assert!(friendly("您的IP不在白名单中").contains("白名单"));
        assert!(friendly("签名校验失败").contains("60 秒"));
        assert_eq!(friendly("站点不存在"), "站点不存在");
    }

    #[test]
    fn wrap_contains_markers() {
        let w = wrap_script("echo hi");
        assert!(w.starts_with("echo YUNSUO_BEGIN\n(\n"));
        assert!(w.ends_with(")\necho \"YUNSUO_EXIT=$?\"\n"));
    }

    #[test]
    fn parse_exit_normal() {
        let text = "★[2026-11-25 12:00:00]\nYUNSUO_BEGIN\nhello\nDEPLOY_OK\nYUNSUO_EXIT=0\n----footer";
        let (code, out) = parse_exit(text).unwrap();
        assert_eq!(code, 0);
        assert_eq!(out, "hello\nDEPLOY_OK");
    }

    #[test]
    fn parse_exit_failure_code() {
        let text = "YUNSUO_BEGIN\nboom\nYUNSUO_EXIT=3";
        let (code, out) = parse_exit(text).unwrap();
        assert_eq!(code, 3);
        assert_eq!(out, "boom");
    }

    #[test]
    fn parse_exit_missing_marker() {
        assert!(parse_exit("still running").is_none());
        assert!(parse_exit("YUNSUO_BEGIN\npartial").is_none());
    }

    #[test]
    fn parse_exit_ignores_noise_before_begin() {
        let text = "YUNSUO_EXIT=9\nYUNSUO_BEGIN\nok\nYUNSUO_EXIT=0";
        let (code, out) = parse_exit(text).unwrap();
        assert_eq!(code, 0);
        assert_eq!(out, "ok");
    }

    #[test]
    fn part_names() {
        assert_eq!(part_name("app.jar", 0), "app.jar.part0001");
        assert_eq!(part_name("app.jar", 12), "app.jar.part0013");
    }

    #[test]
    fn merge_script_quotes() {
        let s = merge_script(
            "/opt/my app/.deploy_tmp/t1",
            "app.jar",
            &["app.jar.part0001".into(), "app.jar.part0002".into()],
        );
        assert!(s.starts_with("cd '/opt/my app/.deploy_tmp/t1' && cat 'app.jar.part0001' 'app.jar.part0002' > 'app.jar'"));
        assert!(s.contains("rm -f 'app.jar.part0001' 'app.jar.part0002'"));
        assert!(s.ends_with("wc -c < 'app.jar'"));
    }

    #[test]
    fn quote_escapes_single_quote() {
        assert_eq!(sh_quote("a'b"), "'a'\\''b'");
    }
}
