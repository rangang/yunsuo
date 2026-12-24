//! 项目深度探测与本机环境自适应引擎。
//! 面向不熟悉前后端构建细节的用户：自动解析项目配置文件（package.json / pom.xml / build.gradle 等），
//! 并结合当前操作系统与本机已安装工具链，自动生成可直接执行的构建命令、产物路径与环境体检报告。

use crate::builder;
use crate::model::{
    DetectBuildOption, DetectResult, EnvCheckItem, RemoteDeployCandidate, Server,
    SuggestProfileRequest, SuggestedProfileResult,
};
use crate::runner;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// 获取当前操作系统友好名称
fn current_os_name() -> String {
    if cfg!(target_os = "windows") {
        "Windows".into()
    } else if cfg!(target_os = "macos") {
        "macOS".into()
    } else {
        "Linux".into()
    }
}

/// 静默执行探测命令并返回首行有效输出（stdout 优先，其次 stderr，适配 java -version）
fn probe_command_first_line(bin: &str, args: &[&str]) -> Option<String> {
    #[cfg(windows)]
    let output = {
        use std::os::windows::process::CommandExt;
        // Windows 下 npm/pnpm/yarn/gradle 常为 .cmd 脚本，经 cmd /C 才能可靠调用
        let mut cmd = Command::new("cmd");
        let mut full_args = vec!["/C", bin];
        full_args.extend_from_slice(args);
        cmd.args(&full_args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?
    };
    #[cfg(not(windows))]
    let output = {
        Command::new(bin)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .ok()?
    };

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(line) = stdout.lines().map(str::trim).find(|l| !l.is_empty()) {
        return Some(line.to_string());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(ToString::to_string)
}

/// 直接执行指定绝对路径可执行文件并读取首行输出（用于探测 JAVA_HOME 或扫描到的 JDK）
fn probe_executable_first_line(exe: &Path, args: &[&str]) -> Option<String> {
    if !exe.is_file() {
        return None;
    }
    #[cfg(windows)]
    let output = {
        use std::os::windows::process::CommandExt;
        Command::new(exe)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?
    };
    #[cfg(not(windows))]
    let output = {
        Command::new(exe)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .ok()?
    };

    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(line) = stdout.lines().map(str::trim).find(|l| !l.is_empty()) {
        return Some(line.to_string());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(ToString::to_string)
}

#[cfg(windows)]
const JAVA_BIN: &str = "java.exe";
#[cfg(not(windows))]
const JAVA_BIN: &str = "java";

/// 扫描常见 JDK 安装目录（IDEA .jdks / Program Files / macOS JVM / Linux jvm）
fn scan_local_jdk() -> Option<(PathBuf, String)> {
    #[cfg(windows)]
    let roots: Vec<PathBuf> = {
        let user = std::env::var("USERPROFILE").unwrap_or_default();
        vec![
            PathBuf::from(format!(r"{user}\.jdks")),
            PathBuf::from(r"C:\Program Files\Java"),
            PathBuf::from(r"C:\Program Files\Eclipse Adoptium"),
            PathBuf::from(r"C:\Program Files\Zulu"),
            PathBuf::from(r"C:\Program Files\Microsoft"),
            PathBuf::from(r"C:\Program Files\Amazon Corretto"),
            PathBuf::from(r"C:\Program Files\BellSoft"),
            PathBuf::from(r"D:\Java"),
            PathBuf::from(r"D:\software"),
            PathBuf::from(r"D:\soft"),
        ]
    };
    #[cfg(not(windows))]
    let roots: Vec<PathBuf> = {
        let home = std::env::var("HOME").unwrap_or_default();
        vec![
            PathBuf::from(format!("{home}/.jdks")),
            PathBuf::from(format!("{home}/.sdkman/candidates/java")),
            PathBuf::from(format!("{home}/.jenv/versions")),
            PathBuf::from(format!("{home}/Library/Java/JavaVirtualMachines")),
            PathBuf::from("/Library/Java/JavaVirtualMachines"),
            PathBuf::from("/opt/homebrew/opt"),
            PathBuf::from("/usr/local/opt"),
            PathBuf::from("/usr/lib/jvm"),
            PathBuf::from("/opt/java"),
        ]
    };

    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            // 常规目录：<jdk>/bin/java[.exe]；macOS Bundle：<jdk>/Contents/Home/bin/java；Homebrew：<formula>/libexec/openjdk.jdk/Contents/Home/bin/java
            let candidates = [
                dir.join("bin").join(JAVA_BIN),
                dir.join("Contents").join("Home").join("bin").join(JAVA_BIN),
                dir.join("libexec")
                    .join("openjdk.jdk")
                    .join("Contents")
                    .join("Home")
                    .join("bin")
                    .join(JAVA_BIN),
            ];
            for exe in candidates {
                if let Some(ver) = probe_executable_first_line(&exe, &["-version"]) {
                    return Some((dir, compact_version(&ver)));
                }
            }
        }
    }
    None
}

/// 综合探测本机 Java (JDK)：PATH → JAVA_HOME → 常见安装目录
fn check_java_env(env_checks: &mut Vec<EnvCheckItem>, warnings: &mut Vec<String>) {
    // 1. 优先查 PATH
    if let Some(ver) = probe_command_first_line("java", &["-version"]) {
        env_checks.push(EnvCheckItem {
            name: "Java".into(),
            status: "ok".into(),
            message: compact_version(&ver),
        });
        return;
    }

    // 2. 查 JAVA_HOME（Maven / Gradle 实际构建会直接读取 JAVA_HOME，无需一定在 PATH 中）
    if let Ok(java_home) = std::env::var("JAVA_HOME") {
        let trimmed = java_home.trim().trim_matches('"');
        if !trimmed.is_empty() {
            let exe = Path::new(trimmed).join("bin").join(JAVA_BIN);
            if let Some(ver) = probe_executable_first_line(&exe, &["-version"]) {
                env_checks.push(EnvCheckItem {
                    name: "Java".into(),
                    status: "ok".into(),
                    message: format!("{}（来自 JAVA_HOME）", compact_version(&ver)),
                });
                return;
            }
        }
    }

    // 3. 扫描本机常见 JDK 目录（如 IDEA 自动下载的 ~/.jdks）
    if let Some((jdk_dir, ver)) = scan_local_jdk() {
        env_checks.push(EnvCheckItem {
            name: "Java".into(),
            status: "warn".into(),
            message: format!("{ver}（未配置 JAVA_HOME）"),
        });
        warnings.push(format!(
            "在本机发现 JDK {ver}（{}），但未配置 JAVA_HOME 或 PATH，构建前建议配置 JAVA_HOME",
            jdk_dir.to_string_lossy()
        ));
        return;
    }

    env_checks.push(EnvCheckItem {
        name: "Java".into(),
        status: "missing".into(),
        message: "未检测到 JDK".into(),
    });
    warnings.push("本机未检测到 Java (JDK)，构建 Java 项目前请先安装 JDK 并配置 JAVA_HOME".into());
}

/// 从版本输出行提取精简版本号（用于 UI 展示）
fn compact_version(raw: &str) -> String {
    let trimmed = raw.trim();
    // 适配 java -version: `openjdk version "17.0.10" 2024-01-16`
    if let Some(start) = trimmed.find('"') {
        if let Some(end) = trimmed[start + 1..].find('"') {
            return format!("v{}", &trimmed[start + 1..start + 1 + end]);
        }
    }
    // 适配 Apache Maven 3.9.6 (...)
    if let Some(rest) = trimmed.strip_prefix("Apache Maven ") {
        if let Some(ver) = rest.split_whitespace().next() {
            return format!("v{ver}");
        }
    }
    // 适配 Gradle 8.5
    if let Some(rest) = trimmed.strip_prefix("Gradle ") {
        if let Some(ver) = rest.split_whitespace().next() {
            return format!("v{ver}");
        }
    }
    // 常规版本号（如 v20.11.1 或 9.15.0）
    let token = trimmed.split_whitespace().next().unwrap_or(trimmed);
    if token.starts_with('v') || token.starts_with('V') {
        token.to_string()
    } else if token.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("v{token}")
    } else {
        trimmed.chars().take(36).collect()
    }
}

/// 入口：根据本地路径与设置中的 Maven 路径执行项目深度探测
pub fn detect_project(path: &str, maven_setting: &str) -> DetectResult {
    let trimmed = path.trim();
    let p = Path::new(trimmed);
    let dir_name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty());

    if trimmed.is_empty() || !p.is_dir() {
        return DetectResult {
            kind: None,
            build_command: None,
            artifact_path: None,
            name: dir_name,
            suggested_source_type: "source".into(),
            framework: None,
            os_name: current_os_name(),
            build_options: Vec::new(),
            pre_build_command: None,
            needs_install: false,
            env_checks: Vec::new(),
            warnings: if trimmed.is_empty() {
                Vec::new()
            } else {
                vec!["所选目录不存在或无法访问，请检查路径".into()]
            },
            summary: None,
        };
    }

    if p.join("package.json").is_file() {
        return detect_frontend(p, dir_name);
    }
    if p.join("pom.xml").is_file() {
        return detect_maven(p, trimmed, dir_name, maven_setting);
    }
    if p.join("build.gradle").is_file() || p.join("build.gradle.kts").is_file() {
        return detect_gradle(p, dir_name);
    }
    if p.join("index.html").is_file() {
        return detect_static_html(dir_name);
    }

    // 根目录未识别到特征文件：扫描一层子目录给用户友好提示（常见于前后端放在同一个父目录下）
    let sub_hints = scan_child_project_dirs(p);
    let mut warnings = Vec::new();
    if !sub_hints.is_empty() {
        warnings.push(format!(
            "当前目录未发现项目配置文件，但在子目录中发现了项目：{}。建议直接选择对应子目录。",
            sub_hints.join("、")
        ));
    }

    DetectResult {
        kind: None,
        build_command: None,
        artifact_path: None,
        name: dir_name,
        suggested_source_type: "source".into(),
        framework: None,
        os_name: current_os_name(),
        build_options: Vec::new(),
        pre_build_command: None,
        needs_install: false,
        env_checks: Vec::new(),
        warnings,
        summary: None,
    }
}

/* =========================== 前端项目探测 =========================== */

fn detect_frontend(dir: &Path, dir_name: Option<String>) -> DetectResult {
    let os_name = current_os_name();
    let pkg_raw = std::fs::read_to_string(dir.join("package.json")).unwrap_or_default();
    let pkg: Value = serde_json::from_str(&pkg_raw).unwrap_or(Value::Null);

    // 项目名优先目录名，目录名缺失时回退 package.json name
    let pkg_name = pkg
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.split('/').next_back().unwrap_or(s).trim().to_string())
        .filter(|s| !s.is_empty());
    let name = dir_name.or(pkg_name);

    // 1. 识别前端框架与默认产物目录
    let (framework, default_artifact) = detect_frontend_framework(dir, &pkg);

    // 2. 识别项目首选包管理器
    let preferred_pm = detect_preferred_pm(dir, &pkg);

    // 3. 检测本机 Node.js 与包管理器环境，自动适配实际可用命令
    let mut env_checks = Vec::new();
    let mut warnings = Vec::new();

    match probe_command_first_line("node", &["-v"]) {
        Some(ver) => env_checks.push(EnvCheckItem {
            name: "Node.js".into(),
            status: "ok".into(),
            message: compact_version(&ver),
        }),
        None => {
            env_checks.push(EnvCheckItem {
                name: "Node.js".into(),
                status: "missing".into(),
                message: "未检测到 Node.js".into(),
            });
            warnings.push("本机未检测到 Node.js，构建前端项目前请先安装 Node.js（推荐 LTS 版本）".into());
        }
    }

    let active_pm = resolve_frontend_pm(preferred_pm, &mut env_checks, &mut warnings);

    // 4. 检测 node_modules 是否存在
    let has_node_modules = dir.join("node_modules").is_dir();
    let needs_install = !has_node_modules;
    let pre_build_command = if needs_install {
        env_checks.push(EnvCheckItem {
            name: "项目依赖".into(),
            status: "warn".into(),
            message: "缺少 node_modules，建议构建前安装依赖".into(),
        });
        Some(format!("{active_pm} install"))
    } else {
        env_checks.push(EnvCheckItem {
            name: "项目依赖".into(),
            status: "ok".into(),
            message: "已安装 node_modules".into(),
        });
        None
    };

    // 5. 提取 package.json 中的全部构建脚本，按优先级排序并生成通俗中文标签
    let mut build_options = extract_frontend_build_options(&pkg, &active_pm, &default_artifact);
    if build_options.is_empty() {
        build_options.push(DetectBuildOption {
            label: "默认构建 (build)".into(),
            build_command: format_pm_run(&active_pm, "build"),
            artifact_path: default_artifact.clone(),
            suggested_name: None,
            detail: Some("未在 package.json 中找到 build 脚本，已填充默认命令".into()),
        });
        warnings.push("package.json 中未找到 build 脚本，请展开高级设置确认构建命令".into());
    }

    let primary = &build_options[0];
    let summary = format!(
        "已识别为 {framework} 前端项目，已按当前 {os_name} 环境（{active_pm}）自动适配"
    );

    DetectResult {
        kind: Some("frontend".into()),
        build_command: Some(primary.build_command.clone()),
        artifact_path: Some(primary.artifact_path.clone()),
        name,
        suggested_source_type: "source".into(),
        framework: Some(framework),
        os_name,
        build_options,
        pre_build_command,
        needs_install,
        env_checks,
        warnings,
        summary: Some(summary),
    }
}

fn has_dep(pkg: &Value, dep_name: &str) -> bool {
    for section in ["dependencies", "devDependencies"] {
        if pkg
            .get(section)
            .and_then(|v| v.as_object())
            .is_some_and(|map| map.contains_key(dep_name))
        {
            return true;
        }
    }
    false
}

fn detect_frontend_framework(dir: &Path, pkg: &Value) -> (String, String) {
    // 优先检查配置文件中显式声明的输出目录
    let custom_out_dir = extract_vite_out_dir(dir)
        .or_else(|| extract_vue_cli_output_dir(dir))
        .or_else(|| extract_angular_output_dir(dir));

    let (framework, fallback_dir) = if has_dep(pkg, "nuxt") || has_dep(pkg, "nuxt3") {
        ("Nuxt", ".output/public")
    } else if has_dep(pkg, "next") {
        // 检查 next.config.* 是否静态导出
        let is_export = ["next.config.js", "next.config.mjs", "next.config.ts"]
            .iter()
            .filter_map(|f| std::fs::read_to_string(dir.join(f)).ok())
            .any(|text| text.contains("export"));
        if is_export {
            ("Next.js (静态导出)", "out")
        } else {
            ("Next.js", ".next")
        }
    } else if has_dep(pkg, "@dcloudio/uni-app") || has_dep(pkg, "@dcloudio/vite-plugin-uni") {
        ("uni-app (H5)", "dist/build/h5")
    } else if has_dep(pkg, "@angular/core") {
        ("Angular", "dist")
    } else if has_dep(pkg, "vite") && has_dep(pkg, "vue") {
        ("Vue + Vite", "dist")
    } else if has_dep(pkg, "vite") && has_dep(pkg, "react") {
        ("React + Vite", "dist")
    } else if has_dep(pkg, "vite") {
        ("Vite", "dist")
    } else if has_dep(pkg, "@vue/cli-service") {
        ("Vue CLI", "dist")
    } else if has_dep(pkg, "react-scripts") {
        ("Create React App", "build")
    } else if has_dep(pkg, "vue") {
        ("Vue", "dist")
    } else if has_dep(pkg, "react") {
        ("React", "dist")
    } else {
        ("前端项目", "dist")
    };

    let artifact_dir = custom_out_dir.unwrap_or_else(|| fallback_dir.to_string());
    (framework.to_string(), artifact_dir)
}

/// 从 vite.config.* 中粗略提取 build.outDir 配置（如 outDir: 'build'）
fn extract_vite_out_dir(dir: &Path) -> Option<String> {
    for fname in ["vite.config.ts", "vite.config.js", "vite.config.mjs", "vite.config.mts"] {
        let Ok(content) = std::fs::read_to_string(dir.join(fname)) else {
            continue;
        };
        if let Some(val) = extract_js_string_prop(&content, "outDir") {
            return Some(val);
        }
    }
    None
}

/// 从 vue.config.* 中提取 outputDir 配置
fn extract_vue_cli_output_dir(dir: &Path) -> Option<String> {
    for fname in ["vue.config.js", "vue.config.cjs", "vue.config.mjs"] {
        let Ok(content) = std::fs::read_to_string(dir.join(fname)) else {
            continue;
        };
        if let Some(val) = extract_js_string_prop(&content, "outputDir") {
            return Some(val);
        }
    }
    None
}

/// 从 angular.json 中提取首个项目的 outputPath
fn extract_angular_output_dir(dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(dir.join("angular.json")).ok()?;
    let json: Value = serde_json::from_str(&raw).ok()?;
    let projects = json.get("projects")?.as_object()?;
    for (_, proj) in projects {
        if let Some(out) = proj
            .pointer("/architect/build/options/outputPath")
            .and_then(|v| v.as_str())
        {
            let clean = out.trim().trim_matches('/');
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

/// 从 JS/TS 配置文件中提取 `propName: 'value'` 或 `propName: "value"` 的字面量值
fn extract_js_string_prop(content: &str, prop_name: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with('*') {
            continue;
        }
        let Some(pos) = trimmed.find(prop_name) else {
            continue;
        };
        let rest = trimmed[pos + prop_name.len()..].trim_start();
        let Some(after_colon) = rest.strip_prefix(':') else {
            continue;
        };
        let after_colon = after_colon.trim_start();
        let quote = after_colon.chars().next()?;
        if quote != '\'' && quote != '"' {
            continue;
        }
        let inner = &after_colon[1..];
        let end = inner.find(quote)?;
        let val = inner[..end].trim().trim_start_matches("./").trim_matches('/');
        // 忽略含模板变量或路径穿越的动态值
        if !val.is_empty() && !val.contains("${") && !val.contains("..") {
            return Some(val.to_string());
        }
    }
    None
}

fn detect_preferred_pm(dir: &Path, pkg: &Value) -> &'static str {
    if dir.join("pnpm-lock.yaml").is_file() {
        return "pnpm";
    }
    if dir.join("yarn.lock").is_file() {
        return "yarn";
    }
    if dir.join("bun.lockb").is_file() || dir.join("bun.lock").is_file() {
        return "bun";
    }
    if dir.join("package-lock.json").is_file() {
        return "npm";
    }
    if let Some(pm_field) = pkg.get("packageManager").and_then(|v| v.as_str()) {
        let lower = pm_field.to_ascii_lowercase();
        if lower.starts_with("pnpm") {
            return "pnpm";
        }
        if lower.starts_with("yarn") {
            return "yarn";
        }
        if lower.starts_with("bun") {
            return "bun";
        }
    }
    "npm"
}

fn resolve_frontend_pm(
    preferred: &'static str,
    env_checks: &mut Vec<EnvCheckItem>,
    warnings: &mut Vec<String>,
) -> String {
    if let Some(ver) = probe_command_first_line(preferred, &["-v"]) {
        env_checks.push(EnvCheckItem {
            name: preferred.to_string(),
            status: "ok".into(),
            message: format!("{}（已自动匹配项目锁文件）", compact_version(&ver)),
        });
        return preferred.to_string();
    }

    // 首选包管理器未安装时，若不是 npm 则尝试降级到本机已安装的 npm
    if preferred != "npm" {
        if let Some(npm_ver) = probe_command_first_line("npm", &["-v"]) {
            env_checks.push(EnvCheckItem {
                name: preferred.to_string(),
                status: "warn".into(),
                message: format!("未安装 {preferred}，已自动改用本机 npm {}", compact_version(&npm_ver)),
            });
            warnings.push(format!(
                "检测到项目使用 {preferred}，但当前电脑未安装 {preferred}，已自动适配为 npm（如构建异常可先安装 {preferred}）"
            ));
            return "npm".to_string();
        }
    }

    env_checks.push(EnvCheckItem {
        name: preferred.to_string(),
        status: "missing".into(),
        message: format!("未检测到 {preferred}"),
    });
    warnings.push(format!("当前电脑未检测到 {preferred}，构建前请先完成环境安装"));
    preferred.to_string()
}

fn format_pm_run(pm: &str, script_name: &str) -> String {
    if pm == "yarn" {
        format!("yarn {script_name}")
    } else {
        format!("{pm} run {script_name}")
    }
}

fn script_priority(name: &str) -> i32 {
    let lower = name.to_ascii_lowercase();
    if lower == "build:prod" || lower == "build:production" {
        return 10;
    }
    if lower == "build" {
        return 20;
    }
    if lower == "build:h5" || lower == "build:web" {
        return 25;
    }
    if lower == "build:stage" || lower == "build:staging" || lower == "build:pre" {
        return 30;
    }
    if lower == "build:test" || lower == "build:sit" || lower == "build:uat" {
        return 40;
    }
    if lower == "build:dev" {
        return 50;
    }
    if lower.contains("watch") || lower.contains("analyze") || lower.contains("report") {
        return 90;
    }
    60
}

fn script_friendly_label(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "build" => "默认构建 (build)".into(),
        "build:prod" | "build:production" => format!("生产环境构建 ({name})"),
        "build:stage" | "build:staging" | "build:pre" => format!("预发布构建 ({name})"),
        "build:test" | "build:sit" | "build:uat" => format!("测试环境构建 ({name})"),
        "build:dev" => format!("开发环境构建 ({name})"),
        "build:h5" => format!("H5 网页构建 ({name})"),
        "generate" => "静态站点生成 (generate)".into(),
        _ => format!("构建脚本 ({name})"),
    }
}

fn is_build_script(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "build"
        || lower.starts_with("build:")
        || lower.starts_with("build-")
        || lower.starts_with("build_")
        || lower == "generate"
}

fn extract_frontend_build_options(
    pkg: &Value,
    active_pm: &str,
    default_artifact: &str,
) -> Vec<DetectBuildOption> {
    let Some(scripts) = pkg.get("scripts").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let mut matched: Vec<(&String, &str)> = scripts
        .iter()
        .filter_map(|(k, v)| {
            if is_build_script(k) {
                Some((k, v.as_str().unwrap_or("")))
            } else {
                None
            }
        })
        .collect();

    matched.sort_by(|a, b| {
        script_priority(a.0)
            .cmp(&script_priority(b.0))
            .then_with(|| a.0.cmp(b.0))
    });

    matched
        .into_iter()
        .map(|(script_name, raw_cmd)| DetectBuildOption {
            label: script_friendly_label(script_name),
            build_command: format_pm_run(active_pm, script_name),
            artifact_path: default_artifact.to_string(),
            suggested_name: None,
            detail: if raw_cmd.is_empty() {
                None
            } else {
                Some(raw_cmd.to_string())
            },
        })
        .collect()
}

/* =========================== Java Maven 探测 =========================== */

fn detect_maven(
    dir: &Path,
    dir_str: &str,
    dir_name: Option<String>,
    maven_setting: &str,
) -> DetectResult {
    let os_name = current_os_name();
    let mut env_checks = Vec::new();
    let mut warnings = Vec::new();

    // 1. 检测本机 Java（支持 PATH、JAVA_HOME 与常见 JDK 目录）
    check_java_env(&mut env_checks, &mut warnings);

    // 2. 优先检测项目自带 Maven Wrapper，跨平台适配命令前缀
    let has_mvnw = if cfg!(windows) {
        dir.join("mvnw.cmd").is_file()
    } else {
        dir.join("mvnw").is_file()
    };
    let mvn_bin = if has_mvnw {
        let bin = if cfg!(windows) { "mvnw.cmd" } else { "./mvnw" };
        env_checks.push(EnvCheckItem {
            name: "Maven Wrapper".into(),
            status: "ok".into(),
            message: format!("已自动选用项目自带 {bin}"),
        });
        bin.to_string()
    } else {
        match builder::resolve_maven(maven_setting) {
            Ok(None) => {
                let ver = probe_command_first_line("mvn", &["-v"])
                    .map(|v| compact_version(&v))
                    .unwrap_or_else(|| "PATH 可用".into());
                env_checks.push(EnvCheckItem {
                    name: "Maven".into(),
                    status: "ok".into(),
                    message: ver,
                });
            }
            Ok(Some(resolved_path)) => {
                let is_idea = resolved_path.to_ascii_lowercase().contains("jetbrains")
                    || resolved_path.to_ascii_lowercase().contains("intellij");
                env_checks.push(EnvCheckItem {
                    name: "Maven".into(),
                    status: "ok".into(),
                    message: if is_idea {
                        "已自动适配 IDEA 内置 Maven".into()
                    } else {
                        "已自动定位本机 Maven".into()
                    },
                });
            }
            Err(_) => {
                env_checks.push(EnvCheckItem {
                    name: "Maven".into(),
                    status: "missing".into(),
                    message: "未找到 Maven".into(),
                });
                warnings.push(
                    "未检测到本机 Maven，请安装 Maven 或在「设置 → 部署默认值」中指定 Maven 路径".into(),
                );
            }
        }
        "mvn".to_string()
    };

    // 3. 复用 runner::scan_maven_modules 识别单体或多模块项目
    let scanned = runner::scan_maven_modules(dir_str).unwrap_or_default();
    let is_multi_module = scanned.len() > 1
        || scanned
            .first()
            .is_some_and(|m| !m.module_path.trim().is_empty());

    let mut build_options = Vec::new();
    let framework: String;

    if is_multi_module {
        framework = "Spring Boot (Maven 多模块)".into();
        for m in &scanned {
            let mod_dir = dir.join(&m.module_path);
            let ext = detect_pom_packaging(&mod_dir.join("pom.xml"));
            let label = if m.is_bootable {
                format!("{}（可启动服务）", m.name)
            } else {
                format!("{}（子模块）", m.name)
            };
            let cmd = format!("{mvn_bin} -DskipTests -pl {} -am package", m.module_path);
            let artifact = format!("{}/target/*.{ext}", m.module_path);
            build_options.push(DetectBuildOption {
                label,
                build_command: cmd,
                artifact_path: artifact,
                suggested_name: Some(m.name.clone()),
                detail: Some(m.reason.clone()),
            });
        }
    } else {
        let ext = detect_pom_packaging(&dir.join("pom.xml"));
        let is_boot = scanned.first().is_some_and(|m| m.is_bootable);
        framework = if is_boot {
            "Spring Boot (Maven)".into()
        } else {
            "Java (Maven)".into()
        };
        build_options.push(DetectBuildOption {
            label: format!("默认打包 ({})", ext.to_uppercase()),
            build_command: format!("{mvn_bin} -DskipTests package"),
            artifact_path: format!("target/*.{ext}"),
            suggested_name: dir_name.clone(),
            detail: None,
        });
    }

    let primary = &build_options[0];
    let suggested_project_name = if is_multi_module {
        primary.suggested_name.clone().or(dir_name)
    } else {
        dir_name
    };
    let summary = if is_multi_module {
        format!(
            "已识别为 {framework}，扫描到 {} 个模块，已默认选中「{}」",
            build_options.len(),
            primary.suggested_name.as_deref().unwrap_or(&primary.label)
        )
    } else {
        format!("已识别为 {framework}，已按当前 {os_name} 环境自动填写构建参数")
    };

    DetectResult {
        kind: Some("java".into()),
        build_command: Some(primary.build_command.clone()),
        artifact_path: Some(primary.artifact_path.clone()),
        name: suggested_project_name,
        suggested_source_type: "source".into(),
        framework: Some(framework),
        os_name,
        build_options,
        pre_build_command: None,
        needs_install: false,
        env_checks,
        warnings,
        summary: Some(summary),
    }
}

/// 解析 pom.xml 中的 <packaging>，返回 "war" 或 "jar"
fn detect_pom_packaging(pom_path: &Path) -> &'static str {
    let Ok(text) = std::fs::read_to_string(pom_path) else {
        return "jar";
    };
    let lower = text.to_ascii_lowercase();
    if lower.contains("<packaging>war</packaging>") {
        "war"
    } else {
        "jar"
    }
}

/* =========================== Java Gradle 探测 =========================== */

fn detect_gradle(dir: &Path, dir_name: Option<String>) -> DetectResult {
    let os_name = current_os_name();
    let mut env_checks = Vec::new();
    let mut warnings = Vec::new();

    check_java_env(&mut env_checks, &mut warnings);

    let has_gradlew = if cfg!(windows) {
        dir.join("gradlew.bat").is_file()
    } else {
        dir.join("gradlew").is_file()
    };
    let gradle_bin = if has_gradlew {
        let bin = if cfg!(windows) { "gradlew.bat" } else { "./gradlew" };
        env_checks.push(EnvCheckItem {
            name: "Gradle Wrapper".into(),
            status: "ok".into(),
            message: format!("已自动选用项目自带 {bin}"),
        });
        bin.to_string()
    } else {
        match probe_command_first_line("gradle", &["-v"]) {
            Some(ver) => env_checks.push(EnvCheckItem {
                name: "Gradle".into(),
                status: "ok".into(),
                message: compact_version(&ver),
            }),
            None => {
                env_checks.push(EnvCheckItem {
                    name: "Gradle".into(),
                    status: "missing".into(),
                    message: "未检测到 Gradle".into(),
                });
                warnings.push("本机未检测到 Gradle，且项目未包含 gradlew 脚本".into());
            }
        }
        "gradle".to_string()
    };

    let gradle_text = std::fs::read_to_string(dir.join("build.gradle"))
        .or_else(|_| std::fs::read_to_string(dir.join("build.gradle.kts")))
        .unwrap_or_default();
    let ext = if gradle_text.contains("id 'war'")
        || gradle_text.contains("id(\"war\")")
        || gradle_text.contains("plugin: 'war'")
    {
        "war"
    } else {
        "jar"
    };

    let cmd = format!("{gradle_bin} build -x test");
    let artifact = format!("build/libs/*.{ext}");
    let build_options = vec![DetectBuildOption {
        label: format!("Gradle 构建 ({})", ext.to_uppercase()),
        build_command: cmd.clone(),
        artifact_path: artifact.clone(),
        suggested_name: dir_name.clone(),
        detail: None,
    }];

    DetectResult {
        kind: Some("java".into()),
        build_command: Some(cmd),
        artifact_path: Some(artifact),
        name: dir_name,
        suggested_source_type: "source".into(),
        framework: Some("Java (Gradle)".into()),
        os_name: os_name.clone(),
        build_options,
        pre_build_command: None,
        needs_install: false,
        env_checks,
        warnings,
        summary: Some(format!("已识别为 Java (Gradle) 项目，已按当前 {os_name} 环境自动适配")),
    }
}

/* =========================== 纯静态 HTML 探测 =========================== */

fn detect_static_html(dir_name: Option<String>) -> DetectResult {
    DetectResult {
        kind: Some("frontend".into()),
        build_command: None,
        artifact_path: None,
        name: dir_name,
        suggested_source_type: "package".into(),
        framework: Some("纯静态网页目录 (HTML)".into()),
        os_name: current_os_name(),
        build_options: Vec::new(),
        pre_build_command: None,
        needs_install: false,
        env_checks: vec![EnvCheckItem {
            name: "静态资源".into(),
            status: "ok".into(),
            message: "已检测到 index.html，无需执行构建命令".into(),
        }],
        warnings: vec!["该目录已是纯静态网页或打包产物，建议直接切换为「成品包直传」模式部署".into()],
        summary: Some("检测到纯静态网页目录（含 index.html），无需构建，可直接以成品包直传部署".into()),
    }
}

/// 扫描一层子目录，提示可能包含真实项目的文件夹名（最多返回 4 个）
fn scan_child_project_dirs(dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "node_modules" || name == "target" {
            continue;
        }
        if path.join("package.json").is_file()
            || path.join("pom.xml").is_file()
            || path.join("build.gradle").is_file()
            || path.join("build.gradle.kts").is_file()
        {
            found.push(name);
            if found.len() >= 4 {
                break;
            }
        }
    }
    found.sort();
    found
}

/* =========================== 远程服务器部署配置智能推荐 =========================== */

/// 将项目名称清洗为仅含 ASCII 字母、数字与 `-` `_` 的安全目录/服务标识
pub fn sanitize_slug(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "app".into()
    } else {
        trimmed.chars().take(48).collect()
    }
}

/// 构造只读远程全量扫描脚本：采集环境、所有运行中 Java 进程、systemd 服务、Nginx/宝塔站点与常见部署目录
pub fn build_remote_probe_script(_slug: &str, _is_java: bool) -> String {
    r#"echo "===ENV==="
echo "HAS_BT=$([ -d /www/wwwroot ] && echo 1 || echo 0)"
echo "HAS_NGINX=$(command -v nginx >/dev/null 2>&1 && echo 1 || echo 0)"
echo "IS_ROOT=$([ "$(id -u 2>/dev/null)" = "0" ] && echo 1 || echo 0)"

echo "===JAVA_PROCS==="
ps -eww -o pid=,args= 2>/dev/null | awk '$2 ~ /(^|\/)java$/ && ($0 ~ /\.jar/ || $0 ~ /\.war/)' | head -n 50 | while IFS= read -r line; do
  PID=$(echo "$line" | awk '{print $1}')
  ARGS=$(echo "$line" | sed 's/^[[:space:]]*[0-9][0-9]*[[:space:]]*//')
  CWD=$(readlink -f "/proc/$PID/cwd" 2>/dev/null || echo "")
  printf "%s|%s|%s\n" "$PID" "$CWD" "$ARGS"
done

echo "===SYSTEMD==="
systemctl list-unit-files --type=service --no-legend 2>/dev/null | awk '{print $1}' | grep -vE '^(systemd|dbus|ssh|sshd|cron|crond|rsyslog|network|NetworkManager|firewalld|ufw|auditd|getty|serial-getty|polkit|snapd|cloud-|irqbalance|tuned|vmtoolsd|qemu|docker|containerd|multipathd|lvm2|mdmonitor|atd|postfix|chronyd|ntpd|acpid|avahi|bluetooth|cups|ModemManager|udisks2|upower|wpa_supplicant|accounts-daemon|unattended-upgrades|packagekit|thermald|apport)' | head -n 120

echo "===NGINX_SITES==="
for conf in /www/server/panel/vhost/nginx/*.conf /etc/nginx/conf.d/*.conf /etc/nginx/sites-enabled/* /usr/local/nginx/conf/vhost/*.conf; do
  [ -f "$conf" ] || continue
  awk -v f="$conf" '
    /^[[:space:]]*#/ { next }
    /server_name[[:space:]]+/ {
      line=$0; sub(/.*server_name[[:space:]]+/, "", line); sub(/;.*/, "", line);
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", line);
      if (line != "" && sname == "") sname = line;
    }
    /[[:space:]]root[[:space:]]+\// {
      line=$0; sub(/.*root[[:space:]]+/, "", line); sub(/;.*/, "", line);
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", line);
      if (line != "" && rdir == "") rdir = line;
    }
    END {
      if (rdir != "") printf "%s|%s|%s\n", f, sname, rdir;
    }
  ' "$conf" 2>/dev/null
done | head -n 50

echo "===DIRS==="
for base in /home /data /www/wwwroot /www/server/java /opt /var/www /srv; do
  [ -d "$base" ] || continue
  for d in "$base"/*; do
    [ -d "$d" ] || continue
    bn=$(basename "$d")
    case "$bn" in
      default|html|containerd|rh|bt|panel|mysql|nginx|php|redis|pure-ftpd|phpmyadmin|lost+found) continue ;;
    esac
    RS=""
    for s in restart.sh start.sh deploy.sh run.sh; do
      if [ -f "$d/$s" ]; then RS="$d/$s"; break; fi
    done
    LOGF=""
    if [ -d "$d/logs" ]; then
      LOGF=$(ls -t "$d/logs"/*.log 2>/dev/null | head -n 1)
    elif [ -f "$d/nohup.out" ]; then
      LOGF="$d/nohup.out"
    fi
    JARS=""
    for jf in "$d"/*.jar "$d"/*.war; do
      [ -f "$jf" ] || continue
      jbn=$(basename "$jf")
      if [ -z "$JARS" ]; then JARS="$jbn"; else JARS="$JARS,$jbn"; fi
    done
    HAS_LOGS_DIR=$([ -d "$d/logs" ] && echo 1 || echo 0)
    LOG_WRITABLE=1
    if [ -d "$d/logs" ]; then
      if [ ! -w "$d/logs" ]; then
        LOG_WRITABLE=0
      else
        for lf in "$d/logs"/*.log; do
          [ -e "$lf" ] || continue
          if [ ! -w "$lf" ]; then LOG_WRITABLE=0; break; fi
        done
      fi
    elif [ ! -w "$d" ]; then
      LOG_WRITABLE=0
    fi
    printf "%s|%s|%s|%s|%s|%s\n" "$d" "$RS" "$JARS" "$LOGF" "$HAS_LOGS_DIR" "$LOG_WRITABLE"
  done
done | head -n 100"#
        .to_string()
}

struct ScannedDirInfo {
    dir: String,
    restart_script: String,
    jars_csv: String,
    log_file: String,
    has_logs_dir: bool,
    log_writable: bool,
}

struct ParsedRemoteScan {
    env: HashMap<String, String>,
    java_procs: Vec<(String, String, String)>, // (pid, cwd, args)
    systemd_units: Vec<String>,
    nginx_sites: Vec<(String, String, String)>, // (conf, server_name, root_dir)
    dirs: Vec<ScannedDirInfo>,
}

fn parse_remote_scan(output: &str) -> ParsedRemoteScan {
    let mut scan = ParsedRemoteScan {
        env: HashMap::new(),
        java_procs: Vec::new(),
        systemd_units: Vec::new(),
        nginx_sites: Vec::new(),
        dirs: Vec::new(),
    };
    let mut section = "";
    for raw_line in output.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("===") && line.ends_with("===") {
            section = line;
            continue;
        }
        match section {
            "===ENV===" => {
                if let Some((k, v)) = line.split_once('=') {
                    scan.env.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
            "===JAVA_PROCS===" => {
                let parts: Vec<&str> = line.splitn(3, '|').collect();
                if parts.len() == 3 {
                    scan.java_procs.push((
                        parts[0].trim().to_string(),
                        parts[1].trim().to_string(),
                        parts[2].trim().to_string(),
                    ));
                }
            }
            "===SYSTEMD===" => {
                let unit = line.trim_end_matches(".service").trim();
                if !unit.is_empty() {
                    scan.systemd_units.push(unit.to_string());
                }
            }
            "===NGINX_SITES===" => {
                let parts: Vec<&str> = line.splitn(3, '|').collect();
                if parts.len() == 3 {
                    let root = parts[2].trim().trim_end_matches('/');
                    if root.starts_with('/') {
                        scan.nginx_sites.push((
                            parts[0].trim().to_string(),
                            parts[1].trim().to_string(),
                            root.to_string(),
                        ));
                    }
                }
            }
            "===DIRS===" => {
                let parts: Vec<&str> = line.splitn(6, '|').collect();
                if parts.len() >= 4 && parts[0].trim().starts_with('/') {
                    let has_logs_dir = parts.get(4).is_some_and(|v| v.trim() == "1");
                    let log_writable = parts.get(5).map_or(true, |v| v.trim() != "0");
                    scan.dirs.push(ScannedDirInfo {
                        dir: parts[0].trim().trim_end_matches('/').to_string(),
                        restart_script: parts[1].trim().to_string(),
                        jars_csv: parts[2].trim().to_string(),
                        log_file: parts[3].trim().to_string(),
                        has_logs_dir,
                        log_writable,
                    });
                }
            }
            _ => {}
        }
    }
    scan
}

/// 从 java 命令行与进程工作目录中解析出真实的 (remote_dir, jar_name)
fn resolve_java_proc_path(cwd: &str, args: &str) -> Option<(String, String)> {
    let tokens: Vec<&str> = args.split_whitespace().collect();
    let jar_token = tokens
        .iter()
        .find(|t| {
            let clean = t.trim_matches(|c| c == '"' || c == '\'');
            let lower = clean.to_ascii_lowercase();
            (lower.ends_with(".jar") || lower.ends_with(".war"))
                && !lower.starts_with("-javaagent")
                && !clean.contains('*')
                && !clean.contains('$')
        })?
        .trim_matches(|c| c == '"' || c == '\'');

    let full_path = if jar_token.starts_with('/') {
        jar_token.to_string()
    } else if !cwd.is_empty() && cwd.starts_with('/') {
        let rel = jar_token.trim_start_matches("./");
        format!("{}/{}", cwd.trim_end_matches('/'), rel)
    } else {
        return None;
    };

    let (dir, file) = full_path.rsplit_once('/')?;
    if file.is_empty() || file.contains('*') || file.contains('$') {
        return None;
    }
    let dir_clean = if dir.is_empty() { "/" } else { dir };
    Some((dir_clean.to_string(), file.to_string()))
}

/// 拆解 Nginx root 路径为 (remote_dir, site_dir)，避免在 /www/wwwroot/site/dist 下再多套一层 current
fn split_nginx_root(root: &str) -> (String, String) {
    let clean = root.trim().trim_end_matches('/');
    if let Some((parent, leaf)) = clean.rsplit_once('/') {
        let leaf_lower = leaf.to_ascii_lowercase();
        if !parent.is_empty()
            && parent != "/www/wwwroot"
            && parent != "/var/www"
            && matches!(
                leaf_lower.as_str(),
                "current" | "dist" | "build" | "public" | "out" | "web" | "html" | "h5"
            )
        {
            return (parent.to_string(), leaf.to_string());
        }
    }
    (clean.to_string(), "current".to_string())
}

/// 计算候选项与当前项目名的模糊匹配分数
fn compute_match_score(slug: &str, keywords: &[String], text: &str) -> i32 {
    let lower = text.to_ascii_lowercase();
    let mut score = 0;
    if !slug.is_empty() && slug != "app" && lower.contains(slug) {
        score += 100;
    }
    for kw in keywords {
        if kw.len() >= 2 && lower.contains(kw.as_str()) {
            score += 35;
        }
    }
    score
}

fn split_keywords(slug: &str) -> Vec<String> {
    slug.split(|c| c == '-' || c == '_')
        .filter(|s| s.len() >= 2 && *s != "app" && *s != "service" && *s != "server")
        .map(ToString::to_string)
        .collect()
}

/// 尝试为某个候选目录/jar 匹配最合适的 systemd 服务
fn find_matching_systemd(units: &[String], hints: &[&str]) -> Option<String> {
    for hint in hints {
        let clean = sanitize_slug(hint);
        if clean.is_empty() || clean == "app" {
            continue;
        }
        if let Some(u) = units.iter().find(|u| u.to_ascii_lowercase() == clean) {
            return Some(u.clone());
        }
        if let Some(u) = units.iter().find(|u| u.to_ascii_lowercase().contains(&clean)) {
            return Some(u.clone());
        }
    }
    None
}

/// 为多微服务共存目录生成安全的「仅重启当前单个 JAR」命令，避免无参执行 start.sh 误重启同目录其他服务
fn build_single_jar_restart_command(dir: &str, jar_name: &str, jar_stem: &str) -> String {
    let safe_stem = sanitize_slug(jar_stem);
    format!(
        "cd '{dir}' && (pkill -f '{jar_name}' || true); sleep 2; mkdir -p logs pids; CONF=''; [ -f 'yml/{safe_stem}.yml' ] && CONF=\"--spring.config.additional-location=file:{dir}/yml/{safe_stem}.yml\"; nohup java -jar '{dir}/{jar_name}' $CONF >> '{dir}/logs/{safe_stem}.log' 2>&1 < /dev/null & echo $! > '{dir}/pids/{safe_stem}.pid'"
    )
}

/// 根据服务器信息、项目特征及远程全量扫描输出，生成推荐配置与真实服务器候选列表
pub fn build_suggested_profile(
    server: &Server,
    req: &SuggestProfileRequest,
    backup_keep: i64,
    remote_output: Option<&str>,
    probe_error: Option<&str>,
) -> SuggestedProfileResult {
    let slug = sanitize_slug(&req.project_name);
    let keywords = split_keywords(&slug);
    let is_bt = server.server_type == "bt";
    let is_java = req.kind == "java";
    let deploy_mode = match req.deploy_mode.as_str() {
        "extract" => "extract",
        "file" => "file",
        _ => {
            if req.kind == "frontend" {
                "extract"
            } else {
                "file"
            }
        }
    };

    // NOTE: 生产环境标记默认不开启，需由用户按需手动开启
    let is_prod = false;

    let probed_remote = remote_output.is_some();
    let scan = remote_output.map(parse_remote_scan);

    let has_bt_dir = is_bt
        || scan
            .as_ref()
            .and_then(|s| s.env.get("HAS_BT"))
            .is_some_and(|v| v == "1");
    let has_nginx = scan
        .as_ref()
        .and_then(|s| s.env.get("HAS_NGINX"))
        .is_some_and(|v| v == "1");
    let is_root = is_bt
        || server.username.eq_ignore_ascii_case("root")
        || scan
            .as_ref()
            .and_then(|s| s.env.get("IS_ROOT"))
            .is_some_and(|v| v == "1");
    let sudo_prefix = if is_root { "" } else { "sudo " };

    let mut candidates: Vec<RemoteDeployCandidate> = Vec::new();
    let mut seen_keys: HashSet<String> = HashSet::new();

    let mut unwritable_dirs: HashSet<String> = HashSet::new();

    if let Some(ref sc) = scan {
        // 索引目录元信息（重启脚本、是否多 jar、日志目录与写权限）
        let dir_meta: HashMap<&str, &ScannedDirInfo> = sc
            .dirs
            .iter()
            .map(|d| (d.dir.as_str(), d))
            .collect();
        for d in &sc.dirs {
            if !d.log_writable {
                unwritable_dirs.insert(d.dir.clone());
            }
        }

        if deploy_mode == "file" {
            // 1. 优先加入所有运行中的 Java 进程（还原相对路径后的真实目录 + jar 名）
            for (_pid, cwd, args) in &sc.java_procs {
                let Some((dir, jar_name)) = resolve_java_proc_path(cwd, args) else {
                    continue;
                };
                let key = format!("{dir}|{jar_name}");
                if !seen_keys.insert(key) {
                    continue;
                }
                let jar_stem = jar_name
                    .trim_end_matches(".jar")
                    .trim_end_matches(".war");
                let dir_leaf = dir.rsplit('/').next().unwrap_or("");
                let unit = find_matching_systemd(&sc.systemd_units, &[jar_stem, dir_leaf, &slug]);
                let meta = dir_meta.get(dir.as_str()).copied();
                let rs = meta.map(|m| m.restart_script.as_str()).unwrap_or("");
                let logf = meta.map(|m| m.log_file.as_str()).unwrap_or("");
                let has_logs_dir = meta.is_some_and(|m| m.has_logs_dir);
                let multi_jar_dir = meta.is_some_and(|m| m.jars_csv.contains(','));

                let restart_command = if let Some(ref u) = unit {
                    format!("{sudo_prefix}systemctl restart {u}")
                } else if multi_jar_dir {
                    build_single_jar_restart_command(&dir, &jar_name, jar_stem)
                } else if !rs.is_empty() {
                    format!("bash {rs}")
                } else {
                    String::new()
                };
                let log_path = if has_logs_dir {
                    format!("{dir}/logs/{jar_stem}.log")
                } else if !logf.is_empty() {
                    logf.to_string()
                } else if let Some(ref u) = unit {
                    format!("journalctl:{u}")
                } else {
                    String::new()
                };

                let match_score = compute_match_score(&slug, &keywords, &format!("{dir}/{jar_name}")) + 30;
                candidates.push(RemoteDeployCandidate {
                    label: format!("{jar_name}（运行中服务）"),
                    source: "运行中服务".into(),
                    score: match_score,
                    remote_dir: dir.clone(),
                    site_dir: "current".into(),
                    jar_name: jar_name.clone(),
                    restart_command,
                    log_path,
                    detail: format!("{dir}/{jar_name}"),
                });
            }

            // 2. 加入服务器上已有的后端/通用目录（支持单目录放多个微服务 jar，如 /home/java/*.jar）
            for info in &sc.dirs {
                let dir = &info.dir;
                let rs = &info.restart_script;
                let logf = &info.log_file;
                let real_jars: Vec<&str> = info
                    .jars_csv
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.contains('*') && !s.contains('$'))
                    .collect();
                let is_multi_jar = real_jars.len() > 1;

                if !real_jars.is_empty() {
                    // 目录内存在真实 jar/war 文件：为每个 jar 独立生成精确候选，按真实文件名与目录名打分
                    for jar_name in real_jars {
                        let key = format!("{dir}|{jar_name}");
                        if !seen_keys.insert(key) {
                            continue;
                        }
                        let jar_stem = jar_name
                            .trim_end_matches(".jar")
                            .trim_end_matches(".war");
                        let dir_leaf = dir.rsplit('/').next().unwrap_or(dir);
                        let unit = find_matching_systemd(&sc.systemd_units, &[jar_stem, dir_leaf]);
                        let restart_command = if let Some(ref u) = unit {
                            format!("{sudo_prefix}systemctl restart {u}")
                        } else if is_multi_jar {
                            // 多微服务共存目录：仅重启当前单个 jar，避免误重启同目录其他服务
                            build_single_jar_restart_command(dir, jar_name, jar_stem)
                        } else if !rs.is_empty() {
                            format!("bash {rs}")
                        } else {
                            String::new()
                        };
                        let log_path = if info.has_logs_dir {
                            format!("{dir}/logs/{jar_stem}.log")
                        } else if !logf.is_empty() {
                            logf.clone()
                        } else if let Some(ref u) = unit {
                            format!("journalctl:{u}")
                        } else {
                            String::new()
                        };
                        let match_score =
                            compute_match_score(&slug, &keywords, &format!("{dir}/{jar_name}")) + 20;
                        candidates.push(RemoteDeployCandidate {
                            label: format!("{jar_name}（服务器已有包）"),
                            source: "服务器已有包".into(),
                            score: match_score,
                            remote_dir: dir.clone(),
                            site_dir: "current".into(),
                            jar_name: jar_name.to_string(),
                            restart_command,
                            log_path,
                            detail: format!("{dir}/{jar_name}"),
                        });
                    }
                    continue;
                }

                // 不含 jar 的纯目录：仅纳入常见业务目录，且打分严格只用真实目录路径（绝不用默认 jar_name 凑分）
                let dir_leaf = dir.rsplit('/').next().unwrap_or(dir);
                let leaf_lower = dir_leaf.to_ascii_lowercase();
                // 常见基础设施中间件目录，除非当前项目本身就是它，否则不作为业务项目候选
                if matches!(
                    leaf_lower.as_str(),
                    "nacos" | "zookeeper" | "kafka" | "rabbitmq" | "elasticsearch" | "minio" | "sentinel" | "seata"
                ) && !slug.contains(&leaf_lower)
                {
                    continue;
                }
                let is_backend_dir = dir.starts_with("/opt/")
                    || dir.starts_with("/www/server/java/")
                    || dir.starts_with("/srv/")
                    || dir.starts_with("/data/");
                if !is_backend_dir {
                    continue;
                }
                let jar_name = default_jar_name(is_java, &req.source_type, &slug);
                let key = format!("{dir}|{jar_name}");
                if !seen_keys.insert(key) {
                    continue;
                }
                let unit = find_matching_systemd(&sc.systemd_units, &[dir_leaf]);
                let restart_command = if let Some(ref u) = unit {
                    format!("{sudo_prefix}systemctl restart {u}")
                } else if !rs.is_empty() {
                    format!("bash {rs}")
                } else {
                    String::new()
                };
                let log_path = if !logf.is_empty() {
                    logf.clone()
                } else if let Some(ref u) = unit {
                    format!("journalctl:{u}")
                } else {
                    String::new()
                };
                let match_score = compute_match_score(&slug, &keywords, dir);
                candidates.push(RemoteDeployCandidate {
                    label: format!("{dir_leaf}（服务器目录）"),
                    source: "服务器目录".into(),
                    score: match_score,
                    remote_dir: dir.clone(),
                    site_dir: "current".into(),
                    jar_name,
                    restart_command,
                    log_path,
                    detail: dir.clone(),
                });
            }
        } else {
            // 前端 / 解压覆盖模式
            let default_reload = if !is_bt && has_nginx {
                format!("{sudo_prefix}systemctl reload nginx")
            } else {
                String::new()
            };

            // 1. 优先加入 Nginx / 宝塔配置中的真实站点
            for (conf, server_name, root_dir) in &sc.nginx_sites {
                let (remote_dir, site_dir) = split_nginx_root(root_dir);
                let key = format!("{remote_dir}|{site_dir}");
                if !seen_keys.insert(key) {
                    continue;
                }
                let display_name = if !server_name.is_empty() && server_name != "_" && server_name != "localhost" {
                    server_name.split_whitespace().next().unwrap_or(server_name).to_string()
                } else {
                    remote_dir.rsplit('/').next().unwrap_or(conf).to_string()
                };
                let match_score = compute_match_score(
                    &slug,
                    &keywords,
                    &format!("{server_name} {remote_dir} {conf}"),
                ) + 25;
                candidates.push(RemoteDeployCandidate {
                    label: format!("{display_name}（Nginx 站点）"),
                    source: "Nginx 站点".into(),
                    score: match_score,
                    remote_dir: remote_dir.clone(),
                    site_dir: site_dir.clone(),
                    jar_name: String::new(),
                    restart_command: default_reload.clone(),
                    log_path: String::new(),
                    detail: format!("{remote_dir}/{site_dir}"),
                });
            }

            // 2. 加入 /www/wwwroot 与 /var/www 下的已有目录
            for info in &sc.dirs {
                let dir = &info.dir;
                if !dir.starts_with("/www/wwwroot/") && !dir.starts_with("/var/www/") {
                    continue;
                }
                let key = format!("{dir}|current");
                if !seen_keys.insert(key) {
                    continue;
                }
                let dir_leaf = dir.rsplit('/').next().unwrap_or(dir);
                let match_score = compute_match_score(&slug, &keywords, dir) + 10;
                candidates.push(RemoteDeployCandidate {
                    label: format!("{dir_leaf}（服务器目录）"),
                    source: "服务器目录".into(),
                    score: match_score,
                    remote_dir: dir.clone(),
                    site_dir: "current".into(),
                    jar_name: String::new(),
                    restart_command: default_reload.clone(),
                    log_path: String::new(),
                    detail: dir.clone(),
                });
            }
        }
    }

    // 按匹配度降序排序，最多保留前 25 个真实候选
    candidates.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.remote_dir.cmp(&b.remote_dir)));
    candidates.truncate(25);

    // 构造兜底的「新建默认目录」候选
    let fallback_remote_dir = if deploy_mode == "file" {
        default_file_dir(has_bt_dir, is_java, &slug)
    } else if has_bt_dir {
        format!("/www/wwwroot/{slug}")
    } else {
        format!("/var/www/{slug}")
    };
    let fallback_jar_name = if deploy_mode == "file" {
        default_jar_name(is_java, &req.source_type, &slug)
    } else {
        String::new()
    };
    let fallback_restart = if deploy_mode == "extract" && !is_bt && has_nginx {
        format!("{sudo_prefix}systemctl reload nginx")
    } else {
        String::new()
    };
    let fallback_candidate = RemoteDeployCandidate {
        label: format!("新建默认目录（{fallback_remote_dir}）"),
        source: "新建默认目录".into(),
        score: 0,
        remote_dir: fallback_remote_dir.clone(),
        site_dir: "current".into(),
        jar_name: fallback_jar_name.clone(),
        restart_command: fallback_restart.clone(),
        log_path: String::new(),
        detail: fallback_remote_dir.clone(),
    };

    // 如果最高分真实候选与当前项目名有明确关联（>= 60），默认选中它；否则默认放首位或让用户从列表点选
    let best_matched = candidates.first().filter(|c| c.score >= 60).cloned();
    let matched_existing = best_matched.is_some();

    let chosen = best_matched.unwrap_or_else(|| fallback_candidate.clone());
    // 把「新建默认目录」放到候选列表末尾（若未与已有目录重复）
    if !candidates.iter().any(|c| c.remote_dir == fallback_candidate.remote_dir) {
        candidates.push(fallback_candidate);
    }

    let mut notes = Vec::new();
    if let Some(err) = probe_error {
        notes.push(format!("远程探测未连通（已自动降级为常规推荐配置）：{err}"));
    } else if matched_existing {
        notes.push(format!(
            "已自动匹配「{}」，如实际目录不同可在上方下拉列表中直接点选服务器其他位置",
            chosen.label
        ));
    } else if candidates.len() > 1 {
        notes.push(format!(
            "在服务器上扫描到 {} 个真实部署位置，但名称与当前项目不同，请在上方下拉列表中直接点选目标位置",
            candidates.len() - 1
        ));
    }

    if unwritable_dirs.contains(&chosen.remote_dir) {
        let user = if server.username.trim().is_empty() {
            "当前用户"
        } else {
            server.username.trim()
        };
        notes.push(format!(
            "权限预警：{user} 对 {}/logs 中部分文件无写入权限，可能导致启动失败，建议在服务器执行：sudo chown -R {user}:{user} {}/logs {}/pids",
            chosen.remote_dir, chosen.remote_dir, chosen.remote_dir
        ));
    }

    let server_kind_label = if is_bt { "宝塔面板" } else { "SSH 服务器" };
    let summary = if matched_existing {
        format!("已从「{}」识别到匹配的部署位置，也可在下方下拉切换", server.name)
    } else if probed_remote && candidates.len() > 1 {
        format!(
            "已扫描「{}」（{server_kind_label}）上的真实站点与服务，请直接点选目标位置",
            server.name
        )
    } else if probed_remote {
        format!(
            "已连通「{}」（{server_kind_label}），已按服务器环境自动生成部署配置",
            server.name
        )
    } else {
        format!(
            "已按「{}」（{server_kind_label}）规范自动生成默认部署配置",
            server.name
        )
    };

    SuggestedProfileResult {
        remote_dir: chosen.remote_dir,
        site_dir: chosen.site_dir,
        jar_name: chosen.jar_name,
        restart_command: chosen.restart_command,
        health_check_url: String::new(),
        backup_keep: backup_keep.clamp(1, 20),
        is_prod,
        strip_root: true,
        log_path: chosen.log_path,
        probed_remote,
        matched_existing,
        summary,
        notes,
        candidates,
    }
}

fn default_file_dir(has_bt_dir: bool, is_java: bool, slug: &str) -> String {
    if has_bt_dir && is_java {
        format!("/www/server/java/{slug}")
    } else {
        format!("/opt/{slug}")
    }
}

fn default_jar_name(is_java: bool, source_type: &str, slug: &str) -> String {
    if is_java && source_type != "package" {
        format!("{slug}.jar")
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_js_string_prop() {
        let vite_cfg = r#"
export default defineConfig({
  build: {
    // outDir: 'ignored'
    outDir: 'build/web',
  }
})
"#;
        assert_eq!(
            extract_js_string_prop(vite_cfg, "outDir"),
            Some("build/web".to_string())
        );
    }

    #[test]
    fn test_extract_frontend_build_options_priority() {
        let pkg: Value = serde_json::from_str(
            r#"{
                "scripts": {
                    "dev": "vite",
                    "build:stage": "vite build --mode staging",
                    "build": "vite build",
                    "build:prod": "vite build --mode production",
                    "lint": "eslint ."
                }
            }"#,
        )
        .unwrap();
        let opts = extract_frontend_build_options(&pkg, "pnpm", "dist");
        assert_eq!(opts.len(), 3);
        assert_eq!(opts[0].build_command, "pnpm run build:prod");
        assert_eq!(opts[1].build_command, "pnpm run build");
        assert_eq!(opts[2].build_command, "pnpm run build:stage");
    }

    #[test]
    fn test_compact_version() {
        assert_eq!(compact_version("v20.11.1"), "v20.11.1");
        assert_eq!(compact_version("9.15.0"), "v9.15.0");
        assert_eq!(
            compact_version(r#"openjdk version "17.0.10" 2024-01-16"#),
            "v17.0.10"
        );
        assert_eq!(
            compact_version("Apache Maven 3.9.6 (bc0240f3c744dd6b6ec2920b3cd08dcc295161ae)"),
            "v3.9.6"
        );
    }

    #[test]
    fn test_sanitize_slug() {
        assert_eq!(sanitize_slug("yjl-auth"), "yjl-auth");
        assert_eq!(sanitize_slug("我的项目 Order API"), "order-api");
        assert_eq!(sanitize_slug("中文名称"), "app");
    }

    #[test]
    fn test_build_suggested_profile_running_java() {
        let server = Server {
            id: 1,
            name: "生产服务器".into(),
            host: "10.0.0.1".into(),
            port: 22,
            username: "root".into(),
            auth_type: "key".into(),
            key_path: None,
            has_credential: true,
            created_at: String::new(),
            server_type: "ssh".into(),
            panel_url: None,
            tls_insecure: false,
            pinned: false,
            sort_order: 0,
        };
        let req = SuggestProfileRequest {
            server_id: 1,
            project_name: "yjl-auth".into(),
            kind: "java".into(),
            deploy_mode: "file".into(),
            source_type: "source".into(),
        };
        let remote_out = r#"===ENV===
HAS_BT=0
HAS_NGINX=1
IS_ROOT=1
===JAVA_PROCS===
1234|/opt/yjl|java -Xms512m -jar yjl-auth.jar --spring.profiles.active=prod
5678|/opt/other|java -jar /opt/other/order-center.jar
===SYSTEMD===
yjl-auth.service
===NGINX_SITES===
===DIRS===
/opt/yjl|/opt/yjl/restart.sh|/opt/yjl/yjl-auth.jar|/opt/yjl/logs/app.log
"#;
        let res = build_suggested_profile(&server, &req, 3, Some(remote_out), None);
        assert!(res.probed_remote);
        assert!(res.matched_existing);
        assert!(!res.is_prod);
        assert_eq!(res.remote_dir, "/opt/yjl");
        assert_eq!(res.jar_name, "yjl-auth.jar");
        assert_eq!(res.restart_command, "systemctl restart yjl-auth");
        assert_eq!(res.log_path, "/opt/yjl/logs/app.log");
        assert!(res.candidates.len() >= 2);
        assert_eq!(res.candidates[0].remote_dir, "/opt/yjl");
    }

    #[test]
    fn test_split_nginx_root() {
        assert_eq!(
            split_nginx_root("/www/wwwroot/school-web/dist"),
            ("/www/wwwroot/school-web".into(), "dist".into())
        );
        assert_eq!(
            split_nginx_root("/www/wwwroot/school-web"),
            ("/www/wwwroot/school-web".into(), "current".into())
        );
    }

    #[test]
    fn test_multi_jar_same_dir_and_ignore_nacos() {
        let server = Server {
            id: 1,
            name: "本地服务器".into(),
            host: "192.168.1.10".into(),
            port: 22,
            username: "yjl".into(),
            auth_type: "password".into(),
            key_path: None,
            has_credential: true,
            created_at: String::new(),
            server_type: "ssh".into(),
            panel_url: None,
            tls_insecure: false,
            pinned: false,
            sort_order: 0,
        };
        let req = SuggestProfileRequest {
            server_id: 1,
            project_name: "yjl-gateway".into(),
            kind: "java".into(),
            deploy_mode: "file".into(),
            source_type: "source".into(),
        };
        let remote_out = r#"===ENV===
HAS_BT=0
HAS_NGINX=1
IS_ROOT=0
===JAVA_PROCS===
999|/home/yjl|bash -c ls -t "$d"/*.jar
1001|/opt/nacos|java -jar /opt/nacos/target/nacos-server.jar
===SYSTEMD===
===NGINX_SITES===
===DIRS===
/opt/nacos||||0|1
/home/java|/home/java/start.sh|yjl-auth.jar,yjl-gateway.jar,yjl-system.jar|/home/java/logs/yjl-auth.log|1|0
"#;
        let res = build_suggested_profile(&server, &req, 3, Some(remote_out), None);
        assert!(res.matched_existing);
        assert_eq!(res.remote_dir, "/home/java");
        assert_eq!(res.jar_name, "yjl-gateway.jar");
        // 多微服务同目录应生成仅重启当前单个服务的命令，不误重启其他服务
        assert!(res.restart_command.contains("yjl-gateway.jar"));
        assert!(res.restart_command.contains("yml/yjl-gateway.yml"));
        assert_eq!(res.log_path, "/home/java/logs/yjl-gateway.log");
        // 检测到日志目录不可写时应给出权限修复提示
        assert!(res.notes.iter().any(|n| n.contains("chown -R yjl:yjl")));
        // 确保不会混入非法通配符 *.jar，也不会错误选中 /opt/nacos
        assert!(!res.candidates.iter().any(|c| c.jar_name.contains('*')));
        assert!(!res.candidates.iter().any(|c| c.remote_dir == "/opt/nacos"));
    }

    #[test]
    fn test_build_suggested_profile_bt_frontend_offline() {
        let server = Server {
            id: 2,
            name: "测试宝塔".into(),
            host: "10.0.0.2".into(),
            port: 0,
            username: String::new(),
            auth_type: "apikey".into(),
            key_path: None,
            has_credential: true,
            created_at: String::new(),
            server_type: "bt".into(),
            panel_url: Some("https://10.0.0.2:8888".into()),
            tls_insecure: true,
            pinned: false,
            sort_order: 0,
        };
        let req = SuggestProfileRequest {
            server_id: 2,
            project_name: "portal-web".into(),
            kind: "frontend".into(),
            deploy_mode: "extract".into(),
            source_type: "source".into(),
        };
        let res = build_suggested_profile(&server, &req, 5, None, Some("timeout"));
        assert!(!res.probed_remote);
        assert!(!res.is_prod);
        assert_eq!(res.remote_dir, "/www/wwwroot/portal-web");
        assert_eq!(res.site_dir, "current");
        assert_eq!(res.restart_command, "");
        assert_eq!(res.backup_keep, 5);
    }
}
