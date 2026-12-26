//! 系统桌面通知模块：
//! - Windows：基于 WinRT 原生 ToastNotification（自定义 AUMID「云梭」名称与图标、圆形状态徽标、
//!   三层富文本排版、原生提示音、按项目分组防刷屏、点击通知唤醒窗口并跳转项目、原生操作按钮）。
//! - macOS / Linux：基于 tauri-plugin-notification 发送结构化系统通知。

use serde::Serialize;
#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use tauri::Emitter;
use tauri::{AppHandle, Manager, UserAttentionType};

pub const APP_USER_MODEL_ID: &str = "com.deploypilot.app";
pub const NOTIFICATION_ACTION_EVENT: &str = "notification-action";

#[derive(Clone, Serialize)]
pub struct NotificationActionEvent {
    pub action: String,
    pub project_id: Option<i64>,
}

pub struct DesktopNotifyPayload {
    pub project_id: Option<i64>,
    pub project_name: String,
    pub kind: String,
    pub env_name: String,
    pub ok: bool,
    pub failed_step: Option<String>,
    pub message: String,
    pub duration_ms: u64,
    pub output_path: Option<String>,
    /// 提示音风格："default" | "gentle" | "silent"
    pub sound_mode: String,
    pub is_test: bool,
}

/// 将毫秒耗时格式化为人类可读的中文耗时文本
pub fn format_duration_cn(duration_ms: u64) -> String {
    if duration_ms < 1000 {
        let sec = (duration_ms as f64 / 1000.0).max(0.1);
        return format!("{sec:.1} 秒");
    }
    let total_secs = duration_ms / 1000;
    if total_secs < 60 {
        return format!("{total_secs} 秒");
    }
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    if secs == 0 {
        format!("{mins} 分")
    } else {
        format!("{mins} 分 {secs} 秒")
    }
}

/// 将流水线阶段标识映射为中文阶段名称
pub fn step_label_cn(step: &str) -> &'static str {
    match step {
        "prepare" => "环境准备",
        "build" => "构建产物",
        "package" => "打包归档",
        "connect" => "连接服务器",
        "upload" => "上传制品",
        "deploy" => "远端发布",
        "verify" => "健康检查",
        "rollback" => "执行回滚",
        _ => "执行任务",
    }
}

/// 按字符数安全截断通知正文，避免超长报错导致系统通知显示异常
pub fn truncate_summary(text: &str, max_chars: usize) -> String {
    let clean = text.trim().replace(['\r', '\n'], " ");
    let count = clean.chars().count();
    if count <= max_chars {
        clean
    } else {
        let mut s: String = clean.chars().take(max_chars).collect();
        s.push('…');
        s
    }
}

/// 判断主窗口当前是否可见且处于前台聚焦态
pub fn is_main_window_focused(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .map(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false))
        .unwrap_or(false)
}

/// 当主窗口不在前台时，触发任务栏高亮/闪烁提醒
pub fn flash_taskbar_if_needed(app: &AppHandle, is_error: bool) {
    if let Some(w) = app.get_webview_window("main") {
        let focused = w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false);
        if !focused {
            let kind = if is_error {
                UserAttentionType::Critical
            } else {
                UserAttentionType::Informational
            };
            let _ = w.request_user_attention(Some(kind));
        }
    }
}

/// 唤醒并置顶聚焦主窗口
#[cfg(windows)]
fn focus_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// 在系统文件管理器中定位并选中指定文件/目录
#[cfg(windows)]
fn reveal_local_path(path: &str) {
    let p = PathBuf::from(path);
    #[cfg(target_os = "windows")]
    {
        if p.is_file() {
            let _ = std::process::Command::new("explorer")
                .arg(format!("/select,{}", p.display()))
                .spawn();
        } else if p.exists() {
            let _ = std::process::Command::new("explorer").arg(&p).spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").args(["-R", path]).spawn();
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let target = p.parent().unwrap_or(&p);
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
}

/// 应用启动时初始化系统通知环境（Windows 注册 AUMID、释放应用与状态徽章图标）
pub fn init(app: &AppHandle) {
    #[cfg(target_os = "windows")]
    {
        if let Ok(dir) = app.path().app_data_dir() {
            let icon_dir = dir.join("notify-icons");
            if let Ok((logo_path, _, _)) = ensure_notify_icons(&icon_dir) {
                register_windows_aumid(&logo_path);
            }
        }
        unsafe {
            let wide: Vec<u16> = APP_USER_MODEL_ID.encode_utf16().chain(Some(0)).collect();
            let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(
                windows::core::PCWSTR(wide.as_ptr()),
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
    }
}

/// 发送结构化系统桌面通知
pub fn send_desktop_notification(app: &AppHandle, payload: DesktopNotifyPayload) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        send_windows_toast(app, payload)
    }

    #[cfg(not(target_os = "windows"))]
    {
        use tauri_plugin_notification::NotificationExt;
        let action = action_label(&payload.kind);
        let badge = if payload.ok { "✓" } else { "✕" };
        let env_suffix = if payload.kind != "package" && !payload.env_name.trim().is_empty() {
            format!(" · {}", payload.env_name.trim())
        } else {
            String::new()
        };
        let title = format!(
            "{badge} {}{env_suffix} {action}{}",
            payload.project_name,
            if payload.ok { "成功" } else { "失败" }
        );
        let dur = format_duration_cn(payload.duration_ms);
        let summary = truncate_summary(&payload.message, 120);
        let body = if let Some(step) = payload.failed_step.as_deref() {
            format!("失败阶段：{} · 耗时 {dur}\n{summary}", step_label_cn(step))
        } else {
            format!("耗时 {dur} · {summary}")
        };
        app.notification()
            .builder()
            .title(title)
            .body(body)
            .show()
            .map_err(|e| format!("发送系统桌面通知失败: {e}"))
    }
}

fn action_label(kind: &str) -> &'static str {
    match kind {
        "rollback" => "回滚",
        "package" => "打包",
        _ => "部署",
    }
}

#[cfg(target_os = "windows")]
fn register_windows_aumid(logo_path: &Path) {
    let key_path = format!("Software\\Classes\\AppUserModelId\\{APP_USER_MODEL_ID}");
    if let Ok(key) = windows_registry::CURRENT_USER.create(&key_path) {
        let _ = key.set_string("DisplayName", "云梭");
        let _ = key.set_string("IconUri", &logo_path.to_string_lossy());
        let _ = key.set_string("IconBackgroundColor", "0");
    }
}

#[cfg(target_os = "windows")]
fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(target_os = "windows")]
fn file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    format!("file:///{raw}")
}

#[cfg(target_os = "windows")]
fn send_windows_toast(app: &AppHandle, payload: DesktopNotifyPayload) -> Result<(), String> {
    use windows::core::{HSTRING, Interface};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};

    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("获取应用数据目录失败: {e}"))?;
    let icon_dir = data_dir.join("notify-icons");
    let (logo_path, ok_icon_path, err_icon_path) = ensure_notify_icons(&icon_dir)?;
    register_windows_aumid(&logo_path);

    let action = action_label(&payload.kind);
    let test_suffix = if payload.is_test { "（测试）" } else { "" };
    let title = format!(
        "{} {action}{}{test_suffix}",
        payload.project_name,
        if payload.ok { "成功" } else { "失败" }
    );

    let summary = truncate_summary(&payload.message, 120);
    let body_line = if let Some(step) = payload.failed_step.as_deref() {
        format!("失败阶段：{} · {summary}", step_label_cn(step))
    } else {
        summary
    };

    let dur = format_duration_cn(payload.duration_ms);
    let attribution = if payload.kind == "package" {
        format!("本地打包 · 耗时 {dur}")
    } else if !payload.env_name.trim().is_empty() {
        format!("{} 环境 · 耗时 {dur}", payload.env_name.trim())
    } else {
        format!("耗时 {dur}")
    };

    let status_icon = if payload.ok { &ok_icon_path } else { &err_icon_path };
    let duration_attr = if payload.ok { "short" } else { "long" };
    let launch_arg = match payload.project_id {
        Some(pid) => format!("open_project:{pid}"),
        None => "focus".to_string(),
    };

    // Windows 请勿打扰或通知抑制状态下 Toast <audio> 会被静音，
    // 因此 Toast XML 显式静音，改由应用进程直接播放对应的系统原生通知音效，避免双响且确保可靠出声。
    let audio_xml = r#"<audio silent="true" />"#;

    let mut actions_xml = String::new();
    if payload.ok && payload.kind == "package" {
        if let Some(out_path) = payload.output_path.as_deref().filter(|s| !s.trim().is_empty()) {
            actions_xml.push_str(&format!(
                r#"<action content="打开所在目录" arguments="{}" activationType="foreground" />"#,
                escape_xml(&format!("reveal:{out_path}"))
            ));
        }
    }
    if let Some(pid) = payload.project_id {
        let btn_text = if payload.ok { "查看项目" } else { "查看日志" };
        actions_xml.push_str(&format!(
            r#"<action content="{btn_text}" arguments="open_project:{pid}" activationType="foreground" />"#
        ));
    } else if payload.is_test {
        actions_xml.push_str(
            r#"<action content="回到云梭" arguments="focus" activationType="foreground" />"#,
        );
    }

    let actions_block = if actions_xml.is_empty() {
        String::new()
    } else {
        format!("<actions>{actions_xml}</actions>")
    };

    let xml_str = format!(
        r#"<toast launch="{launch}" duration="{duration}">
  <visual>
    <binding template="ToastGeneric">
      <image placement="appLogoOverride" hint-crop="circle" src="{icon}" />
      <text>{title}</text>
      <text>{body}</text>
      <text placement="attribution">{attribution}</text>
    </binding>
  </visual>
  {audio}
  {actions}
</toast>"#,
        launch = escape_xml(&launch_arg),
        duration = duration_attr,
        icon = escape_xml(&file_uri(status_icon)),
        title = escape_xml(&title),
        body = escape_xml(&body_line),
        attribution = escape_xml(&attribution),
        audio = audio_xml,
        actions = actions_block,
    );

    let doc = XmlDocument::new().map_err(|e| format!("创建 Toast XML 失败: {e}"))?;
    doc.LoadXml(&HSTRING::from(&xml_str))
        .map_err(|e| format!("解析 Toast XML 失败: {e}"))?;

    let toast = ToastNotification::CreateToastNotification(&doc)
        .map_err(|e| format!("创建 ToastNotification 失败: {e}"))?;

    // 按项目设置 Tag 与 Group，同一项目连续部署自动替换旧通知，避免通知中心刷屏
    let tag = if payload.is_test {
        if payload.ok { "test-ok".to_string() } else { "test-err".to_string() }
    } else if let Some(pid) = payload.project_id {
        format!("proj-{pid}")
    } else {
        "general".to_string()
    };
    let _ = toast.SetTag(&HSTRING::from(&tag));
    let _ = toast.SetGroup(&HSTRING::from("yunsuo-deploy"));

    // 注册点击通知 / 点击操作按钮时的回调
    let app_handle = app.clone();
    let handler = TypedEventHandler::new(move |_sender, args: windows::core::Ref<windows::core::IInspectable>| {
        let arg_str = args
            .as_ref()
            .and_then(|insp| insp.cast::<ToastActivatedEventArgs>().ok())
            .and_then(|a| a.Arguments().ok())
            .map(|h| h.to_string())
            .unwrap_or_default();

        if let Some(path) = arg_str.strip_prefix("reveal:") {
            reveal_local_path(path);
        } else if let Some(pid_str) = arg_str.strip_prefix("open_project:") {
            focus_main_window(&app_handle);
            if let Ok(pid) = pid_str.parse::<i64>() {
                let _ = app_handle.emit(
                    NOTIFICATION_ACTION_EVENT,
                    NotificationActionEvent {
                        action: "open_project".to_string(),
                        project_id: Some(pid),
                    },
                );
            }
        } else {
            focus_main_window(&app_handle);
        }
        Ok(())
    });
    let _ = toast.Activated(&handler);

    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_USER_MODEL_ID))
        .map_err(|e| format!("创建系统通知发送器失败: {e}"))?;
    notifier
        .Show(&toast)
        .map_err(|e| format!("显示系统桌面通知失败: {e}"))?;
    play_windows_notify_sound(&payload.sound_mode, payload.ok);
    Ok(())
}

/// 异步播放云梭内置合成通知提示音（不依赖系统声音方案与「请勿打扰」模式）
#[cfg(target_os = "windows")]
fn play_windows_notify_sound(sound_mode: &str, ok: bool) {
    let wav = match sound_mode {
        "silent" => return,
        "gentle" => synthesize_chime_wav(ChimeKind::Gentle),
        _ if ok => synthesize_chime_wav(ChimeKind::Success),
        _ => synthesize_chime_wav(ChimeKind::Error),
    };

    // NOTE: 在独立线程同步调用 PlaySoundW(SND_MEMORY)，保证音频缓冲区在播放期间始终有效且不阻塞主线程
    std::thread::spawn(move || {
        #[link(name = "winmm")]
        extern "system" {
            fn PlaySoundW(
                psz_sound: *const u8,
                hmod: *mut core::ffi::c_void,
                fdw_sound: u32,
            ) -> i32;
        }
        const SND_NODEFAULT: u32 = 0x0002;
        const SND_MEMORY: u32 = 0x0004;

        unsafe {
            let _ = PlaySoundW(wav.as_ptr(), std::ptr::null_mut(), SND_MEMORY | SND_NODEFAULT);
        }
    });
}

#[cfg(target_os = "windows")]
enum ChimeKind {
    Success,
    Error,
    Gentle,
}

/// 纯 Rust 实时合成 16-bit PCM 单声道 WAV 提示音（带泛音与指数衰减包络，避免生硬蜂鸣）
#[cfg(target_os = "windows")]
fn synthesize_chime_wav(kind: ChimeKind) -> Vec<u8> {
    const SAMPLE_RATE: u32 = 44_100;

    // 每个音符：(起始秒, 频率Hz, 持续秒, 音量)
    let (total_secs, notes): (f32, &[(f32, f32, f32, f32)]) = match kind {
        // 清脆上行纯四度双音（G5 -> C6）
        ChimeKind::Success => (0.50, &[(0.0, 783.99, 0.28, 0.42), (0.095, 1046.50, 0.40, 0.46)]),
        // 醒目但不刺耳的下行双音（E5 -> C5）
        ChimeKind::Error => (0.62, &[(0.0, 659.25, 0.26, 0.44), (0.14, 523.25, 0.46, 0.44)]),
        // 轻柔单个钟琴音（A5）
        ChimeKind::Gentle => (0.44, &[(0.0, 880.00, 0.42, 0.30)]),
    };

    let sample_count = (total_secs * SAMPLE_RATE as f32) as usize;
    let data_bytes = (sample_count * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    // 标准 44 字节 RIFF/WAVE 头（PCM 16-bit Mono）
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    let tau = std::f32::consts::TAU;
    for i in 0..sample_count {
        let t = i as f32 / SAMPLE_RATE as f32;
        let mut sample = 0.0_f32;

        for &(start, freq, dur, amp) in notes {
            let local = t - start;
            if local < 0.0 || local > dur {
                continue;
            }
            // 平滑起音（8ms）+ 自然指数衰减 + 尾部平滑收音（20ms），防止爆音/咔哒声
            let attack = if local < 0.008 {
                0.5 * (1.0 - (std::f32::consts::PI * local / 0.008).cos())
            } else {
                1.0
            };
            let release = if local > dur - 0.02 {
                let r = ((dur - local) / 0.02).clamp(0.0, 1.0);
                0.5 * (1.0 - (std::f32::consts::PI * r).cos())
            } else {
                1.0
            };
            let decay = (-local * 6.5).exp();
            let env = attack * release * decay;

            // 基频 + 柔和二次/三次泛音，听感接近玻璃木琴/钟琴
            let wave = (tau * freq * local).sin()
                + 0.18 * (tau * freq * 2.0 * local).sin() * (-local * 9.0).exp()
                + 0.06 * (tau * freq * 3.0 * local).sin() * (-local * 12.0).exp();
            sample += wave * amp * env;
        }

        // 软限幅防削波
        let pcm = (sample.tanh() * 28_000.0).round().clamp(-32_768.0, 32_767.0) as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }

    wav
}

/// 释放云梭应用图标，并生成高分辨率抗锯齿的成功/失败状态圆形徽章 PNG
#[cfg(target_os = "windows")]
fn ensure_notify_icons(dir: &Path) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建通知图标目录失败: {e}"))?;

    const APP_ICON_BYTES: &[u8] = include_bytes!("../icons/128x128.png");
    let logo_path = dir.join("app-logo.png");
    let need_write_logo = std::fs::metadata(&logo_path)
        .map(|m| m.len() != APP_ICON_BYTES.len() as u64)
        .unwrap_or(true);
    if need_write_logo {
        std::fs::write(&logo_path, APP_ICON_BYTES)
            .map_err(|e| format!("写入应用图标失败: {e}"))?;
    }

    let ok_path = dir.join("status-success-v1.png");
    if !ok_path.exists() {
        let bytes = render_status_badge_png(true);
        std::fs::write(&ok_path, bytes).map_err(|e| format!("写入成功状态图标失败: {e}"))?;
    }

    let err_path = dir.join("status-error-v1.png");
    if !err_path.exists() {
        let bytes = render_status_badge_png(false);
        std::fs::write(&err_path, bytes).map_err(|e| format!("写入失败状态图标失败: {e}"))?;
    }

    Ok((logo_path, ok_path, err_path))
}

/// 点到线段的最短距离（用于抗锯齿矢量图形绘制）
#[cfg(target_os = "windows")]
fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 0.0 {
        (wx * vx + wy * vy) / len_sq
    } else {
        0.0
    }
    .clamp(0.0, 1.0);
    let cx = ax + t * vx;
    let cy = ay + t * vy;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

/// 纯 Rust 4x4 超采样抗锯齿生成 128x128 状态圆形徽章 PNG（翡翠绿对勾 / 玫瑰红叉号）
#[cfg(target_os = "windows")]
fn render_status_badge_png(is_success: bool) -> Vec<u8> {
    const SIZE: usize = 128;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let center = (SIZE as f32) * 0.5;
    let radius = 58.0_f32;
    let stroke_half = 6.2_f32;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut r_acc = 0.0_f32;
            let mut g_acc = 0.0_f32;
            let mut b_acc = 0.0_f32;
            let mut a_acc = 0.0_f32;

            // 4x4 超采样消除锯齿
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) * 0.25;
                    let py = y as f32 + (sy as f32 + 0.5) * 0.25;
                    let dx = px - center;
                    let dy = py - center;
                    let d = (dx * dx + dy * dy).sqrt();
                    if d > radius {
                        continue;
                    }

                    // 柔和纵向渐变底色
                    let t = (py / SIZE as f32).clamp(0.0, 1.0);
                    let (mut r, mut g, mut b) = if is_success {
                        (
                            16.0 + (5.0 - 16.0) * t,
                            185.0 + (150.0 - 185.0) * t,
                            129.0 + (105.0 - 129.0) * t,
                        )
                    } else {
                        (
                            244.0 + (225.0 - 244.0) * t,
                            63.0 + (29.0 - 63.0) * t,
                            94.0 + (72.0 - 94.0) * t,
                        )
                    };

                    // 内部符号（白色圆头线段）
                    let sym_dist = if is_success {
                        let d1 = dist_to_segment(px, py, 37.0, 66.0, 56.0, 85.0);
                        let d2 = dist_to_segment(px, py, 56.0, 85.0, 92.0, 46.0);
                        d1.min(d2)
                    } else {
                        let d1 = dist_to_segment(px, py, 44.0, 44.0, 84.0, 84.0);
                        let d2 = dist_to_segment(px, py, 84.0, 44.0, 44.0, 84.0);
                        d1.min(d2)
                    };

                    if sym_dist <= stroke_half {
                        r = 255.0;
                        g = 255.0;
                        b = 255.0;
                    }

                    r_acc += r;
                    g_acc += g;
                    b_acc += b;
                    a_acc += 255.0;
                }
            }

            let idx = (y * SIZE + x) * 4;
            if a_acc > 0.0 {
                rgba[idx] = (r_acc / (a_acc / 255.0)).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (g_acc / (a_acc / 255.0)).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (b_acc / (a_acc / 255.0)).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = (a_acc / 16.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    encode_rgba_png(SIZE as u32, SIZE as u32, &rgba)
}

/// 零依赖极简 PNG 编码器（RGBA8 + zlib stored 块），仅用于生成一次性缓存图标
#[cfg(target_os = "windows")]
fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    fn adler32(data: &[u8]) -> u32 {
        let mut a: u32 = 1;
        let mut b: u32 = 0;
        for &byte in data {
            a = (a + byte as u32) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }

    fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let stride = (width as usize) * 4;
    let mut raw = Vec::with_capacity((stride + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw.push(0); // filter type 0 (None)
        raw.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }

    // zlib 容器（stored blocks，无需压缩库）
    let mut zlib = Vec::with_capacity(raw.len() + 32);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0;
    while offset < raw.len() {
        let remain = raw.len() - offset;
        let chunk_len = remain.min(65535);
        let is_last = offset + chunk_len >= raw.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        let len16 = chunk_len as u16;
        zlib.extend_from_slice(&len16.to_le_bytes());
        zlib.extend_from_slice(&(!len16).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + chunk_len]);
        offset += chunk_len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // RGBA
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    png
}
