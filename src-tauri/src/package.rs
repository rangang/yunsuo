//! 成品包探测、形态校验与上传产物准备。
use crate::model::{DeployOptions, DeployProfile, PackageInspectResult, Project};
use chrono::{DateTime, Local};
use std::path::{Path, PathBuf};

/// 目录大小统计的最大条目数上限，防止误选包含 node_modules 的超大目录拖慢桌面端
const MAX_WALK_ENTRIES: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    TarGz,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreparedDeployKind {
    Extract { archive_kind: ArchiveKind },
    File { target_name: String },
}

#[derive(Debug, Clone)]
pub struct PreparedArtifact {
    pub local_file: PathBuf,
    pub upload_name: String,
    pub display_name: String,
    pub size_bytes: u64,
    pub deploy_kind: PreparedDeployKind,
}

/// 「仅打包」导出的本地成品包信息
#[derive(Debug, Clone)]
pub struct ExportedArtifact {
    pub output_path: PathBuf,
    pub file_name: String,
    pub display_name: String,
    pub size_bytes: u64,
}

/// 校验远程文件名安全性（仅允许 ASCII 字母、数字与 `. _ -`，禁止路径穿越与空白字符）
pub fn validate_safe_filename(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains("..")
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
    {
        return Err(
            "文件名只能包含 ASCII 字母、数字和 . _ -，不能包含空格、斜杠或 ..（如 app.jar）"
                .into(),
        );
    }
    Ok(())
}

/// 探测本地文件或目录，返回展示元信息以及推荐的项目分类与部署模式
pub fn inspect_package(path: &str) -> Result<PackageInspectResult, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("成品包路径不能为空".into());
    }
    let p = Path::new(trimmed);
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| trimmed.to_string());

    let exists = p.exists();
    let is_dir = exists && p.is_dir();
    let (size_bytes, modified_at) = if exists {
        let meta = std::fs::metadata(p).map_err(|e| format!("读取路径元信息失败: {e}"))?;
        let modified = meta.modified().ok().map(|t| {
            let dt: DateTime<Local> = DateTime::from(t);
            dt.format("%Y-%m-%d %H:%M:%S").to_string()
        });
        let size = if is_dir {
            dir_size_bounded(p, MAX_WALK_ENTRIES)
        } else {
            meta.len()
        };
        (size, modified)
    } else {
        (0, None)
    };

    let (suggested_type, suggested_deploy_mode, format_label, suggested_project_name) =
        classify_package(&name, is_dir);

    Ok(PackageInspectResult {
        path: trimmed.to_string(),
        name,
        exists,
        is_dir,
        size_bytes,
        modified_at,
        suggested_project_name,
        suggested_type: suggested_type.into(),
        suggested_deploy_mode: suggested_deploy_mode.into(),
        format_label: format_label.into(),
    })
}

/// 前置准备校验：核验本地源码目录或成品包路径存在性，并返回是否以「成品包直传模式」运行
pub fn validate_prepare(project: &Project, options: &DeployOptions) -> Result<bool, String> {
    let override_path = options
        .package_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let direct_package = project.is_package_source() || override_path.is_some();

    if direct_package {
        let pkg_path = override_path.unwrap_or_else(|| project.artifact_path.trim());
        if pkg_path.is_empty() {
            return Err("请先选择要部署的成品包文件或目录".into());
        }
        if !Path::new(pkg_path).exists() {
            return Err(format!("成品包路径不存在: {pkg_path}"));
        }
        Ok(true)
    } else {
        if !Path::new(&project.local_path).is_dir() {
            return Err(format!("项目路径不存在: {}", project.local_path));
        }
        Ok(false)
    }
}

/// 按项目部署模式定位、校验并准备最终待上传的本地产物文件
pub fn prepare_artifact(
    project: &Project,
    profile: &DeployProfile,
    options: &DeployOptions,
    tmp_dir: &Path,
) -> Result<PreparedArtifact, String> {
    let override_path = options
        .package_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let direct_package = project.is_package_source() || override_path.is_some();
    let effective_mode = project.effective_deploy_mode();

    if effective_mode == "extract" {
        prepare_extract_artifact(project, override_path, direct_package, tmp_dir)
    } else {
        prepare_file_artifact(project, profile, override_path, direct_package)
    }
}

/// 校验源码模式下的相对产物路径，禁止绝对路径或 `..` 路径穿越出项目目录
fn validate_source_artifact_rel(artifact_rel: &str) -> Result<(), String> {
    let trimmed = artifact_rel.trim();
    if trimmed.is_empty() {
        return Err("产物路径未配置，请在「编辑项目」中填写产物路径".into());
    }
    let rel = Path::new(trimmed);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::Prefix(_)))
    {
        return Err("源码模式下的产物路径必须为项目目录内的相对路径，禁止使用绝对路径或 ..".into());
    }
    Ok(())
}

fn resolve_source_extract_path(project: &Project) -> Result<PathBuf, String> {
    let artifact_rel = project.artifact_path.trim();
    validate_source_artifact_rel(artifact_rel)?;
    let local_dir = PathBuf::from(&project.local_path);
    let direct = local_dir.join(artifact_rel);
    if direct.exists() {
        Ok(direct)
    } else {
        let pattern = direct.to_string_lossy().replace('\\', "/");
        find_latest_glob(&pattern, |p| {
            p.is_dir() || detect_archive_kind(p).is_some()
        })?
        .ok_or_else(|| format!("产物目录或压缩包不存在: {}（构建是否成功？）", direct.display()))
    }
}

fn resolve_source_file_path(project: &Project) -> Result<PathBuf, String> {
    let artifact_rel = project.artifact_path.trim();
    validate_source_artifact_rel(artifact_rel)?;
    let local_dir = PathBuf::from(&project.local_path);
    let direct = local_dir.join(artifact_rel);
    if direct.is_file() {
        Ok(direct)
    } else {
        let pattern = direct.to_string_lossy().replace('\\', "/");
        find_latest_glob(&pattern, |p| {
            let n = p
                .file_name()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            p.is_file()
                && !n.contains("sources")
                && !n.contains("javadoc")
                && !n.starts_with("original")
                && !n.ends_with(".plain.jar")
        })?
        .ok_or_else(|| format!("未找到产物文件（模式: {pattern}）"))
    }
}

/// 清理项目名中不适合作为本地文件名的字符，保证跨平台安全落盘
fn sanitize_export_prefix(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == ' ');
    if trimmed.is_empty() {
        "package".into()
    } else {
        trimmed.to_string()
    }
}

/// 按基础名和目标扩展名拼接最终文件名，若用户已自带相同扩展名则不重复拼接
fn build_export_filename(base: &str, ext: Option<&str>, extra_suffixes: &[&str]) -> String {
    let lower = base.to_lowercase();
    if let Some(e) = ext {
        let dot_ext = format!(".{}", e.to_lowercase());
        if lower.ends_with(&dot_ext)
            || extra_suffixes
                .iter()
                .any(|s| lower.ends_with(&s.to_lowercase()))
        {
            return base.to_string();
        }
        format!("{base}.{e}")
    } else {
        base.to_string()
    }
}

/// 将源码构建产物打包或复制到指定本地目录，供离线/无源码环境直接部署
/// 默认以项目（服务模块）名作为包名，支持通过 `custom_name` 自定义包名
pub fn export_artifact(
    project: &Project,
    output_dir: &Path,
    custom_name: Option<&str>,
) -> Result<ExportedArtifact, String> {
    if project.is_package_source() {
        return Err("成品包项目本身已是成品包，无需再次打包".into());
    }
    std::fs::create_dir_all(output_dir).map_err(|e| format!("无法创建输出目录: {e}"))?;
    let raw_name = custom_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&project.name);
    let base_name = sanitize_export_prefix(raw_name);

    if project.effective_deploy_mode() == "extract" {
        let source_path = resolve_source_extract_path(project)?;
        let display_name = source_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| source_path.display().to_string());

        if source_path.is_dir() {
            let file_name = build_export_filename(&base_name, Some("zip"), &[]);
            let output_path = output_dir.join(&file_name);
            let size_bytes = zip_dir(&source_path, &output_path)?;
            return Ok(ExportedArtifact {
                output_path,
                file_name,
                display_name,
                size_bytes,
            });
        }

        let (ext, extras): (&str, &[&str]) = match detect_archive_kind(&source_path) {
            Some(ArchiveKind::Zip) => ("zip", &[]),
            Some(ArchiveKind::TarGz) => ("tar.gz", &[".tgz"]),
            None => {
                return Err(
                    "解压部署模式仅支持文件夹、.zip、.tar.gz / .tgz；若需原样导出单文件，请在项目设置中切换为「单文件替换」模式"
                        .into(),
                )
            }
        };
        let file_name = build_export_filename(&base_name, Some(ext), extras);
        let output_path = output_dir.join(&file_name);
        let size_bytes = std::fs::copy(&source_path, &output_path)
            .map_err(|e| format!("复制成品包失败: {e}"))?;
        Ok(ExportedArtifact {
            output_path,
            file_name,
            display_name,
            size_bytes,
        })
    } else {
        let source_file = resolve_source_file_path(project)?;
        let display_name = source_file
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .ok_or_else(|| "无法解析产物文件名".to_string())?;
        let ext = source_file
            .extension()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty());
        let file_name = build_export_filename(&base_name, ext.as_deref(), &[]);
        let output_path = output_dir.join(&file_name);
        let size_bytes = std::fs::copy(&source_file, &output_path)
            .map_err(|e| format!("复制产物文件失败: {e}"))?;
        Ok(ExportedArtifact {
            output_path,
            file_name,
            display_name,
            size_bytes,
        })
    }
}

fn prepare_extract_artifact(
    project: &Project,
    override_path: Option<&str>,
    direct_package: bool,
    tmp_dir: &Path,
) -> Result<PreparedArtifact, String> {
    let source_path = if direct_package {
        let raw = override_path.unwrap_or_else(|| project.artifact_path.trim());
        if raw.is_empty() {
            return Err("请先选择要部署的成品包文件或目录".into());
        }
        let p = PathBuf::from(raw);
        if !p.exists() {
            return Err(format!("成品包路径不存在: {raw}"));
        }
        p
    } else {
        resolve_source_extract_path(project)?
    };

    let display_name = source_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| source_path.display().to_string());

    if source_path.is_dir() {
        let zip_path = tmp_dir.join("bundle.zip");
        let size_bytes = zip_dir(&source_path, &zip_path)?;
        return Ok(PreparedArtifact {
            local_file: zip_path,
            upload_name: "bundle.zip".into(),
            display_name,
            size_bytes,
            deploy_kind: PreparedDeployKind::Extract {
                archive_kind: ArchiveKind::Zip,
            },
        });
    }

    match detect_archive_kind(&source_path) {
        Some(ArchiveKind::Zip) => {
            let size_bytes = std::fs::metadata(&source_path)
                .map_err(|e| e.to_string())?
                .len();
            Ok(PreparedArtifact {
                local_file: source_path,
                upload_name: "bundle.zip".into(),
                display_name,
                size_bytes,
                deploy_kind: PreparedDeployKind::Extract {
                    archive_kind: ArchiveKind::Zip,
                },
            })
        }
        Some(ArchiveKind::TarGz) => {
            let size_bytes = std::fs::metadata(&source_path)
                .map_err(|e| e.to_string())?
                .len();
            Ok(PreparedArtifact {
                local_file: source_path,
                upload_name: "bundle.tar.gz".into(),
                display_name,
                size_bytes,
                deploy_kind: PreparedDeployKind::Extract {
                    archive_kind: ArchiveKind::TarGz,
                },
            })
        }
        None => Err(
            "解压部署模式仅支持文件夹、.zip、.tar.gz / .tgz；若需原样部署单文件，请在项目设置中切换为「单文件替换」模式"
                .into(),
        ),
    }
}

fn prepare_file_artifact(
    project: &Project,
    profile: &DeployProfile,
    override_path: Option<&str>,
    direct_package: bool,
) -> Result<PreparedArtifact, String> {
    let source_file = if direct_package {
        let raw = override_path.unwrap_or_else(|| project.artifact_path.trim());
        if raw.is_empty() {
            return Err("请先选择要部署的成品包文件".into());
        }
        let p = PathBuf::from(raw);
        if !p.exists() {
            return Err(format!("成品包路径不存在: {raw}"));
        }
        if p.is_dir() {
            return Err(
                "单文件替换模式不支持部署文件夹，请改选单个文件或在项目设置中切换为「解压覆盖目录」模式"
                    .into(),
            );
        }
        p
    } else {
        resolve_source_file_path(project)?
    };

    let display_name = source_file
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .ok_or_else(|| "无法解析成品包文件名".to_string())?;

    let configured_name = profile.jar_name.trim();
    let target_name = if !configured_name.is_empty() {
        validate_safe_filename(configured_name)?;
        configured_name.to_string()
    } else {
        if validate_safe_filename(&display_name).is_err() {
            return Err(
                "本地文件名包含空格或非 ASCII 字符，请在「部署配置 → 远程目标文件名」中指定安全英文文件名（如 app.jar）"
                    .into(),
            );
        }
        display_name.clone()
    };

    let size_bytes = std::fs::metadata(&source_file)
        .map_err(|e| e.to_string())?
        .len();

    Ok(PreparedArtifact {
        local_file: source_file,
        upload_name: target_name.clone(),
        display_name,
        size_bytes,
        deploy_kind: PreparedDeployKind::File { target_name },
    })
}

fn detect_archive_kind(path: &Path) -> Option<ArchiveKind> {
    let lower = path
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if lower.ends_with(".zip") {
        Some(ArchiveKind::Zip)
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Some(ArchiveKind::TarGz)
    } else {
        None
    }
}

fn find_latest_glob<F>(pattern: &str, predicate: F) -> Result<Option<PathBuf>, String>
where
    F: Fn(&Path) -> bool,
{
    let mut candidates: Vec<PathBuf> = glob::glob(pattern)
        .map_err(|e| format!("产物路径模式无效: {e}"))?
        .filter_map(|r| r.ok())
        .filter(|p| predicate(p))
        .collect();
    candidates.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    Ok(candidates.pop())
}

fn classify_package(name: &str, is_dir: bool) -> (&'static str, &'static str, &'static str, String) {
    if is_dir {
        return ("frontend", "extract", "目录", name.to_string());
    }
    let lower = name.to_lowercase();
    let strip_suffix_ci = |suffix_len: usize| -> String {
        let keep = name.len().saturating_sub(suffix_len);
        let stem = name.get(..keep).unwrap_or(name).trim_end_matches('.');
        if stem.is_empty() {
            name.to_string()
        } else {
            stem.to_string()
        }
    };
    if lower.ends_with(".tar.gz") {
        ("frontend", "extract", "TAR.GZ 压缩包", strip_suffix_ci(7))
    } else if lower.ends_with(".tgz") {
        ("frontend", "extract", "TAR.GZ 压缩包", strip_suffix_ci(4))
    } else if lower.ends_with(".zip") {
        ("frontend", "extract", "ZIP 压缩包", strip_suffix_ci(4))
    } else if lower.ends_with(".jar") {
        ("java", "file", "JAR 包", strip_suffix_ci(4))
    } else if lower.ends_with(".war") {
        ("java", "file", "WAR 包", strip_suffix_ci(4))
    } else {
        let stem = Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| name.to_string());
        ("package", "file", "单文件", stem)
    }
}

fn dir_size_bounded(root: &Path, max_entries: usize) -> u64 {
    let mut total = 0u64;
    let mut visited = 0usize;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > max_entries {
                return total;
            }
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// 递归压缩目录（阻塞任务，供 `spawn_blocking` 调用）
pub fn zip_dir(src: &Path, dest: &Path) -> Result<u64, String> {
    let file = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut zw = zip::ZipWriter::new(file);
    let opts: zip::write::SimpleFileOptions =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let ft = entry.file_type().map_err(|e| e.to_string())?;
            // NOTE: 跳过符号链接，防止循环引用死循环或将目录外的敏感文件打入制品包
            if ft.is_symlink() {
                continue;
            }
            let path = entry.path();
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file() {
                let rel = path
                    .strip_prefix(src)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                zw.start_file(rel, opts).map_err(|e| e.to_string())?;
                let mut f = std::fs::File::open(&path).map_err(|e| e.to_string())?;
                std::io::copy(&mut f, &mut zw).map_err(|e| e.to_string())?;
            }
        }
    }
    zw.finish().map_err(|e| e.to_string())?;
    Ok(std::fs::metadata(dest).map_err(|e| e.to_string())?.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_project(
        source_type: &str,
        kind: &str,
        deploy_mode: &str,
        local_path: &str,
        artifact_path: &str,
    ) -> Project {
        Project {
            id: 1,
            name: "demo".into(),
            kind: kind.into(),
            source_type: source_type.into(),
            deploy_mode: deploy_mode.into(),
            local_path: local_path.into(),
            build_command: "".into(),
            artifact_path: artifact_path.into(),
            pre_build_command: None,
            created_at: "".into(),
            pinned: false,
            sort_order: 0,
        }
    }

    fn mk_profile(jar_name: &str) -> DeployProfile {
        DeployProfile {
            project_id: 1,
            server_id: 1,
            env_name: "default".into(),
            remote_dir: "/opt/demo".into(),
            site_dir: "current".into(),
            jar_name: jar_name.into(),
            restart_command: "".into(),
            health_check_url: "".into(),
            backup_keep: 3,
            is_prod: false,
            strip_root: true,
            log_path: "".into(),
        }
    }

    #[test]
    fn inspect_detects_case_insensitive_formats_and_dirs() {
        let dir = std::env::temp_dir().join(format!("ys_pkg_inspect_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("dist")).unwrap();
        std::fs::write(dir.join("dist/index.html"), "hi").unwrap();
        std::fs::write(dir.join("APP-1.0.WAR"), "war").unwrap();
        std::fs::write(dir.join("WEB.TAR.GZ"), "tgz").unwrap();
        std::fs::write(dir.join("DIST.ZIP"), "zip").unwrap();
        std::fs::write(dir.join("my-server"), "bin").unwrap();

        let r_dir = inspect_package(&dir.join("dist").to_string_lossy()).unwrap();
        assert!(r_dir.exists && r_dir.is_dir);
        assert_eq!(r_dir.suggested_deploy_mode, "extract");
        assert_eq!(r_dir.size_bytes, 2);

        let r_war = inspect_package(&dir.join("APP-1.0.WAR").to_string_lossy()).unwrap();
        assert_eq!(r_war.suggested_type, "java");
        assert_eq!(r_war.suggested_deploy_mode, "file");
        assert_eq!(r_war.format_label, "WAR 包");

        let r_tgz = inspect_package(&dir.join("WEB.TAR.GZ").to_string_lossy()).unwrap();
        assert_eq!(r_tgz.suggested_deploy_mode, "extract");
        assert_eq!(r_tgz.suggested_project_name, "WEB");

        let r_zip = inspect_package(&dir.join("DIST.ZIP").to_string_lossy()).unwrap();
        assert_eq!(r_zip.suggested_deploy_mode, "extract");

        let r_bin = inspect_package(&dir.join("my-server").to_string_lossy()).unwrap();
        assert_eq!(r_bin.suggested_type, "package");
        assert_eq!(r_bin.suggested_deploy_mode, "file");

        let missing = inspect_package(&dir.join("no-such-file.jar").to_string_lossy()).unwrap();
        assert!(!missing.exists);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prepare_rejects_mismatched_mode_and_unsafe_filename() {
        let dir = std::env::temp_dir().join(format!("ys_pkg_err_{}", std::process::id()));
        let tmp = dir.join("tmp");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("static_dir")).unwrap();
        std::fs::create_dir_all(&tmp).unwrap();
        let jar = dir.join("app.jar");
        let cn_jar = dir.join("订单服务 v1.jar");
        std::fs::write(&jar, "jar").unwrap();
        std::fs::write(&cn_jar, "jar").unwrap();

        let p_extract = mk_project("package", "frontend", "extract", "", &jar.to_string_lossy());
        let err = prepare_artifact(&p_extract, &mk_profile(""), &DeployOptions::default(), &tmp)
            .unwrap_err();
        assert!(err.contains("单文件替换"), "unexpected: {err}");

        let p_file_dir = mk_project(
            "package",
            "package",
            "file",
            "",
            &dir.join("static_dir").to_string_lossy(),
        );
        let err = prepare_artifact(&p_file_dir, &mk_profile(""), &DeployOptions::default(), &tmp)
            .unwrap_err();
        assert!(err.contains("解压覆盖目录"), "unexpected: {err}");

        let p_unsafe = mk_project("package", "java", "file", "", &cn_jar.to_string_lossy());
        let err = prepare_artifact(&p_unsafe, &mk_profile(""), &DeployOptions::default(), &tmp)
            .unwrap_err();
        assert!(err.contains("远程目标文件名"), "unexpected: {err}");

        let ok = prepare_artifact(
            &p_unsafe,
            &mk_profile("order.jar"),
            &DeployOptions::default(),
            &tmp,
        )
        .unwrap();
        assert_eq!(ok.upload_name, "order.jar");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prepare_passthrough_zip_and_targz_and_zip_dir() {
        let dir = std::env::temp_dir().join(format!("ys_pkg_ok_{}", std::process::id()));
        let tmp = dir.join("tmp");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("dist")).unwrap();
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::write(dir.join("dist/index.html"), "hello").unwrap();
        let zip_f = dir.join("release-v1.zip");
        let tgz_f = dir.join("release-v1.tar.gz");
        std::fs::write(&zip_f, "PKzip").unwrap();
        std::fs::write(&tgz_f, "gzip").unwrap();

        let p_zip = mk_project("package", "frontend", "extract", "", &zip_f.to_string_lossy());
        let a = prepare_artifact(&p_zip, &mk_profile(""), &DeployOptions::default(), &tmp).unwrap();
        assert_eq!(a.local_file, zip_f);
        assert_eq!(a.upload_name, "bundle.zip");

        let p_tgz = mk_project("package", "package", "extract", "", &tgz_f.to_string_lossy());
        let b = prepare_artifact(&p_tgz, &mk_profile(""), &DeployOptions::default(), &tmp).unwrap();
        assert_eq!(b.local_file, tgz_f);
        assert_eq!(b.upload_name, "bundle.tar.gz");

        let p_dir = mk_project(
            "package",
            "frontend",
            "extract",
            "",
            &dir.join("dist").to_string_lossy(),
        );
        let c = prepare_artifact(&p_dir, &mk_profile(""), &DeployOptions::default(), &tmp).unwrap();
        assert_eq!(c.local_file, tmp.join("bundle.zip"));
        assert!(c.size_bytes > 0);

        let p_src = mk_project("source", "frontend", "extract", "Z:\\not-exist", "dist");
        let opts = DeployOptions {
            skip_build: false,
            package_override: Some(zip_f.to_string_lossy().into()),
        };
        assert!(validate_prepare(&p_src, &opts).unwrap());
        let d = prepare_artifact(&p_src, &mk_profile(""), &opts, &tmp).unwrap();
        assert_eq!(d.local_file, zip_f);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_safe_filename_blocks_traversal() {
        assert!(validate_safe_filename("app.jar").is_ok());
        assert!(validate_safe_filename("my-svc_1.0.war").is_ok());
        assert!(validate_safe_filename("").is_err());
        assert!(validate_safe_filename(".").is_err());
        assert!(validate_safe_filename("..").is_err());
        assert!(validate_safe_filename("../a.jar").is_err());
        assert!(validate_safe_filename("a/b.jar").is_err());
        assert!(validate_safe_filename("a b.jar").is_err());
    }

    #[test]
    fn source_mode_rejects_empty_artifact_path() {
        let dir = std::env::temp_dir().join(format!("ys_pkg_empty_art_{}", std::process::id()));
        let tmp = dir.join("tmp");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&tmp).unwrap();

        let p_extract = mk_project("source", "frontend", "extract", &dir.to_string_lossy(), "   ");
        let err = prepare_artifact(&p_extract, &mk_profile(""), &DeployOptions::default(), &tmp)
            .unwrap_err();
        assert!(err.contains("产物路径"), "unexpected: {err}");

        let p_file = mk_project("source", "java", "file", &dir.to_string_lossy(), "");
        let err2 = prepare_artifact(&p_file, &mk_profile("app.jar"), &DeployOptions::default(), &tmp)
            .unwrap_err();
        assert!(err2.contains("产物路径"), "unexpected: {err2}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_artifact_zips_dir_and_copies_jar() {
        let dir = std::env::temp_dir().join(format!("ys_pkg_export_{}", std::process::id()));
        let out = dir.join("out");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("dist")).unwrap();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        std::fs::write(dir.join("dist/index.html"), "<h1>ok</h1>").unwrap();
        std::fs::write(dir.join("target/demo-1.0.0.jar"), "jar-bytes").unwrap();

        let mut p_web = mk_project("source", "frontend", "extract", &dir.to_string_lossy(), "dist");
        p_web.name = "web/portal:prod".into();
        let exported_web = export_artifact(&p_web, &out, None).unwrap();
        assert_eq!(exported_web.file_name, "web_portal_prod.zip");
        assert!(exported_web.output_path.is_file());
        assert!(exported_web.size_bytes > 0);

        let exported_web_custom = export_artifact(&p_web, &out, Some("portal-v2.zip")).unwrap();
        assert_eq!(exported_web_custom.file_name, "portal-v2.zip");

        let mut p_java = mk_project("source", "java", "file", &dir.to_string_lossy(), "target/*.jar");
        p_java.name = "order-service".into();
        let exported_jar = export_artifact(&p_java, &out, None).unwrap();
        assert_eq!(exported_jar.file_name, "order-service.jar");
        assert_eq!(std::fs::read(&exported_jar.output_path).unwrap(), b"jar-bytes");

        let exported_jar_custom = export_artifact(&p_java, &out, Some("order-v1.2")).unwrap();
        assert_eq!(exported_jar_custom.file_name, "order-v1.2.jar");

        let exported_jar_with_ext = export_artifact(&p_java, &out, Some("order-final.JAR")).unwrap();
        assert_eq!(exported_jar_with_ext.file_name, "order-final.JAR");

        let p_pkg = mk_project("package", "java", "file", "", "app.jar");
        assert!(export_artifact(&p_pkg, &out, None).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
