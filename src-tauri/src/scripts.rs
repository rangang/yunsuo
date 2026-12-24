//! 远程部署 / 回滚 shell 脚本模板。
//! 原则：临时目录上传 → 备份旧版 → 原子替换 → 重启 → 清理；成功判据为退出码 0 且输出含 DEPLOY_OK。
//! 注意：文件操作用 if 语句（避免 set -e 下 [ ] && cmd 条件为假时静默退出）；
//! 重启命令在 set +e 下执行并显式报告退出码（避免 kill 失败等被静默吞掉）。
use crate::model::{DeployProfile, Project};
use crate::package::{ArchiveKind, PreparedDeployKind};

use crate::shell_util::sh_quote as q;

/// 精确匹配 YYYYMMDD_HHMMSS 时间戳，防止同目录下 `app` 与 `app.jar` 备份产生前缀碰撞
const TS_GLOB: &str = "[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]_[0-9][0-9][0-9][0-9][0-9][0-9]";

/// 严格校验回滚时间戳格式（YYYYMMDD_HHMMSS），防止路径穿越（如 `../../`）
pub fn validate_backup_ts(ts: &str) -> Result<String, String> {
    let trimmed = ts.trim();
    let bytes = trimmed.as_bytes();
    let ok = bytes.len() == 15
        && bytes[8] == b'_'
        && bytes[..8].iter().all(|b| b.is_ascii_digit())
        && bytes[9..].iter().all(|b| b.is_ascii_digit());
    if !ok {
        return Err(format!(
            "非法备份时间戳格式: {trimmed}（应为 YYYYMMDD_HHMMSS）"
        ));
    }
    Ok(trimmed.to_string())
}

fn cleanup_extract_backups(keep: i64) -> String {
    let n = keep.max(1);
    format!(
        "(cd \"$APP_DIR/.backups\" && ls -1r -- {TS_GLOB}.tar.gz 2>/dev/null || true) | tail -n +{} | while read -r f; do if [ -n \"$f\" ]; then rm -f \"$APP_DIR/.backups/$f\"; fi; done\n",
        n + 1
    )
}

fn cleanup_file_backups(keep: i64) -> String {
    let n = keep.max(1);
    // NOTE: 备份使用 cp -p 保留原文件 mtime，不能用 ls -1t（按 mtime 排序）否则回滚后再部署可能误删最新备份，必须按文件名时间戳倒序 ls -1r
    format!(
        "(cd \"$APP_DIR/.backups\" && ls -1r -- \"${{TARGET}}.\"{TS_GLOB}\".bak\" 2>/dev/null || true) | tail -n +{} | while read -r f; do if [ -n \"$f\" ]; then rm -f \"$APP_DIR/.backups/$f\"; fi; done\n",
        n + 1
    )
}

/// 重启命令包装：子 shell + </dev/null 执行 → 捕获退出码 → 失败显式报错
/// 使用子 shell 可防止重启命令中的 `exit` 跳过后续 DEPLOY_OK 输出；
/// 重定向 `</dev/null` 可防止重启命令抢读 `sh -s` 的 stdin。
fn restart_block(restart: &str) -> String {
    if restart.is_empty() {
        return String::new();
    }
    format!(
        "set +e\n(\n{restart}\n) </dev/null\nRESTART_CODE=$?\nset -e\n\
         if [ \"$RESTART_CODE\" -ne 0 ]; then echo \"RESTART_FAILED code=$RESTART_CODE\"; exit \"$RESTART_CODE\"; fi\n\
         echo \"[deploy] restart ok\"\n"
    )
}

pub fn deploy_script(
    _project: &Project,
    profile: &DeployProfile,
    ts: &str,
    upload_name: &str,
    deploy_kind: &PreparedDeployKind,
) -> String {
    let dir = q(&profile.remote_dir);
    let site = q(&profile.site_dir);
    let upload = q(upload_name);
    let restart = profile.restart_command.trim();
    let mut s = String::new();
    s.push_str("set -e\n");
    s.push_str(&format!(
        "APP_DIR={dir}\nSITE={site}\nTS={}\nUPLOAD={upload}\n",
        q(ts)
    ));
    s.push_str("mkdir -p \"$APP_DIR/.backups\"\n");
    // NOTE: 发布前预检目标分区可用空间（至少保留 20MB 基础余量 + 上传包体积的 2 倍），防止写满磁盘损坏备份或线上站点
    s.push_str(
        "PKG_KB=$(du -sk \"$APP_DIR/.deploy_tmp/$TS/$UPLOAD\" 2>/dev/null | awk '{print $1}' || echo 0)\n\
         AVAIL_KB=$(df -Pk \"$APP_DIR\" 2>/dev/null | awk 'NR==2 {print $4}' || echo 0)\n\
         NEED_KB=$((PKG_KB * 2 + 20480))\n\
         if [ \"${AVAIL_KB:-0}\" -gt 0 ] && [ \"$AVAIL_KB\" -lt \"$NEED_KB\" ]; then\n\
           echo \"[deploy] 远端磁盘剩余空间不足（可用 ${AVAIL_KB}KB，预计需要 ${NEED_KB}KB），已中止发布\" >&2\n\
           rm -rf \"$APP_DIR/.deploy_tmp/$TS\"\n\
           exit 1\n\
         fi\n",
    );
    match deploy_kind {
        PreparedDeployKind::Extract { archive_kind } => {
            s.push_str(
                "if [ -d \"$APP_DIR/$SITE\" ]; then tar -czf \"$APP_DIR/.backups/$TS.tar.gz\" -C \"$APP_DIR\" \"$SITE\"; echo \"[deploy] backup created: $TS.tar.gz\"; fi\n\
                 RAW=\"$APP_DIR/.deploy_tmp/$TS/raw\"\n\
                 mkdir -p \"$RAW\"\n",
            );
            match archive_kind {
                ArchiveKind::Zip => {
                    s.push_str(
                        "if command -v unzip >/dev/null 2>&1; then\n\
                           unzip -q \"$APP_DIR/.deploy_tmp/$TS/$UPLOAD\" -d \"$RAW\"\n\
                         elif command -v python3 >/dev/null 2>&1; then\n\
                           python3 -m zipfile -e \"$APP_DIR/.deploy_tmp/$TS/$UPLOAD\" \"$RAW\"\n\
                         elif command -v jar >/dev/null 2>&1; then\n\
                           (cd \"$RAW\" && jar xf \"$APP_DIR/.deploy_tmp/$TS/$UPLOAD\")\n\
                         else\n\
                           echo \"服务器未安装 unzip、python3 或 jar，无法解压 zip 包\" >&2\n\
                           exit 1\n\
                         fi\n",
                    );
                }
                ArchiveKind::TarGz => {
                    s.push_str("tar -xzf \"$APP_DIR/.deploy_tmp/$TS/$UPLOAD\" -C \"$RAW\"\n");
                }
            }
            if profile.strip_root {
                s.push_str(
                    "rm -rf \"$RAW/__MACOSX\"\n\
                     SRC_DIR=\"$RAW\"\n\
                     ENTRY_COUNT=$(find \"$RAW\" -mindepth 1 -maxdepth 1 | wc -l | tr -d ' ')\n\
                     if [ \"$ENTRY_COUNT\" -eq 1 ]; then\n\
                       SINGLE_DIR=$(find \"$RAW\" -mindepth 1 -maxdepth 1 -type d | head -n 1)\n\
                       if [ -n \"$SINGLE_DIR\" ]; then\n\
                         SRC_DIR=\"$SINGLE_DIR\"\n\
                       fi\n\
                     fi\n",
                );
            } else {
                s.push_str("SRC_DIR=\"$RAW\"\n");
            }
            // NOTE: 目录替换失败时自动将 $SITE.old 移回原位，防止线上 404；替换成功后清理 .old 释放磁盘
            s.push_str(
                "rm -rf \"$APP_DIR/$SITE.old\"\n\
                 if [ -d \"$APP_DIR/$SITE\" ]; then mv \"$APP_DIR/$SITE\" \"$APP_DIR/$SITE.old\"; fi\n\
                 if ! mv \"$SRC_DIR\" \"$APP_DIR/$SITE\"; then\n\
                   if [ -d \"$APP_DIR/$SITE.old\" ]; then mv \"$APP_DIR/$SITE.old\" \"$APP_DIR/$SITE\"; fi\n\
                   echo \"[deploy] site replace failed, restored previous site\" >&2\n\
                   exit 1\n\
                 fi\n\
                 rm -rf \"$APP_DIR/$SITE.old\" \"$APP_DIR/.deploy_tmp/$TS\"\n\
                 echo \"[deploy] site replaced: $SITE\"\n",
            );
            s.push_str(&cleanup_extract_backups(profile.backup_keep));
        }
        PreparedDeployKind::File { target_name } => {
            s.push_str(&format!("TARGET={}\n", q(target_name)));
            s.push_str(
                "if [ -f \"$APP_DIR/$TARGET\" ]; then cp -p \"$APP_DIR/$TARGET\" \"$APP_DIR/.backups/${TARGET}.$TS.bak\"; echo \"[deploy] backup created: ${TARGET}.$TS.bak\"; fi\n\
                 if [ -x \"$APP_DIR/$TARGET\" ]; then chmod +x \"$APP_DIR/.deploy_tmp/$TS/$UPLOAD\"; fi\n\
                 mv -f \"$APP_DIR/.deploy_tmp/$TS/$UPLOAD\" \"$APP_DIR/$TARGET\"\n\
                 rm -rf \"$APP_DIR/.deploy_tmp/$TS\"\n\
                 echo \"[deploy] file replaced: $TARGET\"\n",
            );
            s.push_str(&cleanup_file_backups(profile.backup_keep));
        }
    }
    s.push_str(&restart_block(restart));
    s.push_str("echo \"DEPLOY_OK\"\n");
    s
}

/// backup_ts = None 时回滚到最新备份
pub fn rollback_script(project: &Project, profile: &DeployProfile, backup_ts: Option<&str>) -> String {
    let dir = q(&profile.remote_dir);
    let site = q(&profile.site_dir);
    let restart = profile.restart_command.trim();
    // 兜底防线：即便调用方绕过校验，此处也会拒绝含路径穿越的非法时间戳
    let safe_backup_ts = match backup_ts {
        Some(ts) => match validate_backup_ts(ts) {
            Ok(valid) => Some(valid),
            Err(e) => {
                return format!(
                    "echo {} >&2\nexit 1\n",
                    q(&format!("[rollback] {e}"))
                );
            }
        },
        None => None,
    };
    let backup_ts = safe_backup_ts.as_deref();
    let mut s = String::new();
    s.push_str("set -e\n");
    s.push_str(&format!("APP_DIR={dir}\nSITE={site}\n"));
    if project.effective_deploy_mode() == "extract" {
        match backup_ts {
            Some(ts) => s.push_str(&format!("BACKUP={}\n", q(&format!("{ts}.tar.gz")))),
            None => s.push_str(&format!(
                "BACKUP=$(cd \"$APP_DIR/.backups\" && ls -1r -- {TS_GLOB}.tar.gz 2>/dev/null | head -n 1 || true)\n\
                 if [ -z \"$BACKUP\" ]; then\n\
                   BACKUP=$(cd \"$APP_DIR/.backups\" && ls -1r -- *.tar.gz 2>/dev/null | head -n 1 || true)\n\
                 fi\n"
            )),
        }
        s.push_str(
            "if [ -z \"$BACKUP\" ] || [ ! -f \"$APP_DIR/.backups/$BACKUP\" ]; then echo \"NO_BACKUP\"; exit 1; fi\n\
             rm -rf \"$APP_DIR/$SITE.failed\"\n\
             if [ -d \"$APP_DIR/$SITE\" ]; then mv \"$APP_DIR/$SITE\" \"$APP_DIR/$SITE.failed\"; fi\n\
             if ! tar -xzf \"$APP_DIR/.backups/$BACKUP\" -C \"$APP_DIR\"; then\n\
               rm -rf \"$APP_DIR/$SITE\"\n\
               if [ -d \"$APP_DIR/$SITE.failed\" ]; then mv \"$APP_DIR/$SITE.failed\" \"$APP_DIR/$SITE\"; fi\n\
               echo \"[rollback] tar extract failed, restored previous site\" >&2\n\
               exit 1\n\
             fi\n\
             rm -rf \"$APP_DIR/$SITE.failed\"\n\
             echo \"[rollback] site restored: $BACKUP\"\n",
        );
    } else {
        let configured_target = profile.jar_name.trim();
        if !configured_target.is_empty() {
            s.push_str(&format!("TARGET={}\n", q(configured_target)));
            match backup_ts {
                Some(ts) => {
                    let q_ts = q(ts);
                    s.push_str(&format!(
                        "TS={q_ts}\n\
                         BACKUP=\"\"\n\
                         if [ -f \"$APP_DIR/.backups/${{TARGET}}.${{TS}}.bak\" ]; then\n\
                           BACKUP=\"${{TARGET}}.${{TS}}.bak\"\n\
                         elif [ -f \"$APP_DIR/.backups/app_${{TS}}.jar\" ]; then\n\
                           BACKUP=\"app_${{TS}}.jar\"\n\
                         fi\n"
                    ));
                }
                None => {
                    // NOTE: 按文件名时间戳倒序（ls -1r）选取最新备份，避免 cp -p 保留旧 mtime 导致 ls -1t 选错版本
                    s.push_str(&format!(
                        "BACKUP=$(cd \"$APP_DIR/.backups\" && ls -1r -- \"${{TARGET}}.\"{TS_GLOB}\".bak\" 2>/dev/null | head -n 1 || true)\n\
                         if [ -z \"$BACKUP\" ]; then\n\
                           BACKUP=$(cd \"$APP_DIR/.backups\" && ls -1r -- app_*.jar 2>/dev/null | head -n 1 || true)\n\
                         fi\n"
                    ));
                }
            }
        } else {
            s.push_str("TARGET=\"\"\nBACKUP=\"\"\n");
            match backup_ts {
                Some(ts) => {
                    let q_ts = q(ts);
                    s.push_str(&format!(
                        "TS={q_ts}\n\
                         BACKUP=$(cd \"$APP_DIR/.backups\" && ls -1r -- *\".${{TS}}.bak\" 2>/dev/null | head -n 1 || true)\n\
                         if [ -n \"$BACKUP\" ]; then\n\
                           TARGET=\"${{BACKUP%.${{TS}}.bak}}\"\n\
                         elif [ -f \"$APP_DIR/.backups/app_${{TS}}.jar\" ]; then\n\
                           BACKUP=\"app_${{TS}}.jar\"\n\
                           TARGET=\"app.jar\"\n\
                         fi\n"
                    ));
                }
                None => {
                    // NOTE: 未指定目标文件名时可能存在多种前缀备份，提取末尾 YYYYMMDD_HHMMSS 时间戳倒序排序，确保选出真正最新的备份
                    s.push_str(&format!(
                        "BACKUP=$(cd \"$APP_DIR/.backups\" && ls -1 -- *.{TS_GLOB}.bak 2>/dev/null | sed -n 's/^\\(.*\\)\\.\\({TS_GLOB}\\)\\.bak$/\\2 \\1.\\2.bak/p' | sort -r | head -n 1 | cut -d' ' -f2- || true)\n\
                         if [ -n \"$BACKUP\" ]; then\n\
                           TARGET=$(printf '%s' \"$BACKUP\" | sed 's/\\.{TS_GLOB}\\.bak$//')\n\
                         else\n\
                           BACKUP=$(cd \"$APP_DIR/.backups\" && ls -1r -- app_*.jar 2>/dev/null | head -n 1 || true)\n\
                           if [ -n \"$BACKUP\" ]; then TARGET=\"app.jar\"; fi\n\
                         fi\n"
                    ));
                }
            }
        }
        s.push_str(
            "if [ -z \"$BACKUP\" ] || [ -z \"$TARGET\" ] || [ ! -f \"$APP_DIR/.backups/$BACKUP\" ]; then echo \"NO_BACKUP\"; exit 1; fi\n\
             RB_TMP=\"$APP_DIR/.${TARGET}.rollback_tmp.$$\"\n\
             cp -p \"$APP_DIR/.backups/$BACKUP\" \"$RB_TMP\"\n\
             if [ -x \"$APP_DIR/$TARGET\" ]; then chmod +x \"$RB_TMP\"; fi\n\
             mv -f \"$RB_TMP\" \"$APP_DIR/$TARGET\"\n\
             echo \"[rollback] file restored: $BACKUP -> $TARGET\"\n",
        );
    }
    s.push_str(&restart_block(restart));
    s.push_str("echo \"DEPLOY_OK\"\n");
    s
}

pub fn health_check_script(url: &str) -> String {
    let qu = q(url);
    format!(
        "if command -v curl >/dev/null 2>&1; then curl -s -o /dev/null -w '%{{http_code}}' --max-time 10 {qu}; elif command -v wget >/dev/null 2>&1; then wget -q -S -O /dev/null -T 10 {qu} 2>&1 | awk '/^  HTTP\\// {{code=$2}} END {{print code+0}}'; else echo 000; fi"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::{ArchiveKind, PreparedDeployKind};

    fn mk_project(kind: &str, deploy_mode: &str) -> Project {
        Project {
            id: 1,
            name: "demo".into(),
            kind: kind.into(),
            source_type: "package".into(),
            deploy_mode: deploy_mode.into(),
            local_path: "".into(),
            build_command: "".into(),
            artifact_path: "".into(),
            pre_build_command: None,
            created_at: "".into(),
            pinned: false,
            sort_order: 0,
        }
    }

    fn mk_profile(jar_name: &str, strip_root: bool) -> DeployProfile {
        DeployProfile {
            project_id: 1,
            server_id: 1,
            env_name: "default".into(),
            remote_dir: "/opt/app".into(),
            site_dir: "current".into(),
            jar_name: jar_name.into(),
            restart_command: "systemctl restart demo".into(),
            health_check_url: "".into(),
            backup_keep: 3,
            is_prod: false,
            strip_root,
            log_path: "".into(),
        }
    }

    #[test]
    fn extract_zip_with_strip_root_and_python_fallback() {
        let s = deploy_script(
            &mk_project("frontend", "extract"),
            &mk_profile("", true),
            "20261211_120000",
            "bundle.zip",
            &PreparedDeployKind::Extract {
                archive_kind: ArchiveKind::Zip,
            },
        );
        assert!(s.contains("command -v unzip"));
        assert!(s.contains("python3 -m zipfile -e"));
        assert!(s.contains("__MACOSX"));
        assert!(s.contains(".tar.gz"));
        assert!(s.contains("[deploy] backup created:"));
        assert!(s.contains("DEPLOY_OK"));
    }

    #[test]
    fn extract_targz_without_strip_root() {
        let s = deploy_script(
            &mk_project("package", "extract"),
            &mk_profile("", false),
            "20261211_120000",
            "bundle.tar.gz",
            &PreparedDeployKind::Extract {
                archive_kind: ArchiveKind::TarGz,
            },
        );
        assert!(s.contains("tar -xzf"));
        assert!(!s.contains("SINGLE_DIR"));
        assert!(s.contains("DEPLOY_OK"));
    }

    #[test]
    fn file_deploy_isolates_backup_and_preserves_exec_bit() {
        let s = deploy_script(
            &mk_project("package", "file"),
            &mk_profile("order.jar", true),
            "20261211_120000",
            "order.jar",
            &PreparedDeployKind::File {
                target_name: "order.jar".into(),
            },
        );
        assert!(s.contains("${TARGET}.$TS.bak") || s.contains("order.jar.$TS.bak"));
        assert!(s.contains("chmod +x"));
        assert!(s.contains("DEPLOY_OK"));
    }

    #[test]
    fn file_rollback_supports_legacy_and_empty_target() {
        let s_named = rollback_script(
            &mk_project("java", "file"),
            &mk_profile("app.jar", true),
            Some("20261120_100000"),
        );
        assert!(s_named.contains("app_20261120_100000.jar") || s_named.contains("app_${TS}.jar"));
        assert!(s_named.contains("NO_BACKUP"));
        assert!(s_named.contains("DEPLOY_OK"));

        let s_empty = rollback_script(&mk_project("package", "file"), &mk_profile("", true), None);
        assert!(s_empty.contains("NO_BACKUP"));
        assert!(s_empty.contains(".bak"));
        assert!(s_empty.contains("DEPLOY_OK"));
    }

    #[test]
    fn file_backup_matching_prevents_prefix_collision_and_rollback_is_atomic() {
        let ts_glob = "[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]_[0-9][0-9][0-9][0-9][0-9][0-9]";
        let dep = deploy_script(
            &mk_project("package", "file"),
            &mk_profile("app", true),
            "20261211_120000",
            "app",
            &PreparedDeployKind::File {
                target_name: "app".into(),
            },
        );
        assert!(
            dep.contains(ts_glob),
            "cleanup should anchor backup glob to timestamp to avoid app vs app.jar collision: {dep}"
        );
        assert!(dep.contains("ls -1r --"));
        assert!(!dep.contains("ls -1t"), "cleanup must not sort by mtime due to cp -p: {dep}");

        let rb = rollback_script(&mk_project("package", "file"), &mk_profile("app", true), None);
        assert!(
            rb.contains(ts_glob),
            "rollback latest lookup should anchor to timestamp: {rb}"
        );
        assert!(rb.contains("ls -1r --"));
        assert!(!rb.contains("ls -1t"), "rollback must not sort by mtime due to cp -p: {rb}");
        assert!(
            rb.contains("mv -f ") && rb.contains(".rollback_tmp"),
            "file rollback must restore via temp file + atomic mv -f to avoid ETXTBSY: {rb}"
        );

        let rb_extract = rollback_script(&mk_project("frontend", "extract"), &mk_profile("", true), None);
        assert!(!rb_extract.contains("ls -1t"));
        assert!(
            rb_extract.contains("if ! tar -xzf") && rb_extract.contains("mv \"$APP_DIR/$SITE.failed\" \"$APP_DIR/$SITE\""),
            "extract rollback must restore previous site if tar fails: {rb_extract}"
        );
    }

    #[test]
    fn restart_block_isolates_subshell_and_stdin() {
        let s = deploy_script(
            &mk_project("java", "file"),
            &mk_profile("yjl-system.jar", true),
            "20261222_114700",
            "yjl-system.jar",
            &PreparedDeployKind::File {
                target_name: "yjl-system.jar".into(),
            },
        );
        assert!(s.contains("(\nsystemctl restart demo\n) </dev/null"));
        assert!(s.contains("RESTART_FAILED code=$RESTART_CODE"));
        assert!(s.contains("echo \"DEPLOY_OK\""));
    }
}