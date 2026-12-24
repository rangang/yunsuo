use crate::model::{
    DeployProfile, HistoryPage, HistoryRecord, LocalService, LocalServiceInput, ProfileInput,
    Project, ProjectInput, RemoteService, RemoteServiceInput, Server, ServerInput,
};
use rusqlite::{params, Connection, OptionalExtension};

pub fn init(conn: &Connection) -> rusqlite::Result<()> {
    // NOTE: 开启 WAL 与 busy_timeout，支持桌面端与 yunsuo-cli / MCP Server 并发访问同一 data.db
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
        PRAGMA busy_timeout = 5000;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        CREATE TABLE IF NOT EXISTS server (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            host TEXT NOT NULL,
            port INTEGER NOT NULL DEFAULT 22,
            username TEXT NOT NULL,
            auth_type TEXT NOT NULL,
            key_path TEXT,
            has_credential INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            pinned INTEGER NOT NULL DEFAULT 0,
            sort_order INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS project (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            kind TEXT NOT NULL,
            local_path TEXT NOT NULL,
            build_command TEXT NOT NULL,
            artifact_path TEXT NOT NULL,
            pre_build_command TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime')),
            source_type TEXT NOT NULL DEFAULT 'source',
            deploy_mode TEXT NOT NULL DEFAULT '',
            pinned INTEGER NOT NULL DEFAULT 0,
            sort_order INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS deploy_profile (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            project_id INTEGER NOT NULL,
            server_id INTEGER NOT NULL,
            env_name TEXT NOT NULL DEFAULT 'default',
            remote_dir TEXT NOT NULL,
            site_dir TEXT NOT NULL DEFAULT 'current',
            jar_name TEXT NOT NULL DEFAULT 'app.jar',
            restart_command TEXT NOT NULL DEFAULT '',
            health_check_url TEXT NOT NULL DEFAULT '',
            backup_keep INTEGER NOT NULL DEFAULT 3,
            is_prod INTEGER NOT NULL DEFAULT 0,
            strip_root INTEGER NOT NULL DEFAULT 1,
            log_path TEXT NOT NULL DEFAULT '',
            UNIQUE(project_id, server_id, env_name)
        );
        CREATE TABLE IF NOT EXISTS deploy_record (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            project_id INTEGER NOT NULL,
            server_id INTEGER NOT NULL,
            env_name TEXT NOT NULL DEFAULT 'default',
            kind TEXT NOT NULL DEFAULT 'deploy',
            status TEXT NOT NULL,
            started_at TEXT NOT NULL,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            failed_step TEXT,
            message TEXT,
            log_file TEXT,
            backup_ref TEXT,
            remote_dir TEXT
        );
        CREATE TABLE IF NOT EXISTS setting (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS local_service (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            group_name TEXT NOT NULL DEFAULT '',
            work_dir TEXT NOT NULL,
            module_path TEXT NOT NULL DEFAULT '',
            run_mode TEXT NOT NULL DEFAULT 'maven',
            build_command TEXT NOT NULL DEFAULT '',
            run_command TEXT NOT NULL DEFAULT '',
            spring_profile TEXT NOT NULL DEFAULT '',
            jvm_args TEXT NOT NULL DEFAULT '',
            env_vars TEXT NOT NULL DEFAULT '',
            port INTEGER NOT NULL DEFAULT 0,
            jdwp_port INTEGER NOT NULL DEFAULT 0,
            pinned INTEGER NOT NULL DEFAULT 0,
            sort_order INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
        );
        CREATE TABLE IF NOT EXISTS remote_service (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            server_id INTEGER NOT NULL,
            name TEXT NOT NULL,
            category TEXT NOT NULL DEFAULT 'other',
            match_type TEXT NOT NULL DEFAULT 'keyword',
            match_value TEXT NOT NULL DEFAULT '',
            start_command TEXT NOT NULL DEFAULT '',
            stop_command TEXT NOT NULL DEFAULT '',
            restart_command TEXT NOT NULL DEFAULT '',
            log_path TEXT NOT NULL DEFAULT '',
            work_dir TEXT NOT NULL DEFAULT '',
            sort_order INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
        );
        CREATE INDEX IF NOT EXISTS idx_deploy_record_project_id ON deploy_record(project_id, id DESC);",
    )?;
    // M2 旧库迁移：补齐新增列（已存在则忽略）
    for col in [
        "ALTER TABLE deploy_profile ADD COLUMN restart_command TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE deploy_profile ADD COLUMN health_check_url TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE deploy_profile ADD COLUMN backup_keep INTEGER NOT NULL DEFAULT 3",
        "ALTER TABLE deploy_profile ADD COLUMN is_prod INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE deploy_profile ADD COLUMN site_dir TEXT NOT NULL DEFAULT 'current'",
        "ALTER TABLE deploy_profile ADD COLUMN jar_name TEXT NOT NULL DEFAULT 'app.jar'",
        "ALTER TABLE deploy_record ADD COLUMN env_name TEXT NOT NULL DEFAULT 'default'",
        "ALTER TABLE server ADD COLUMN server_type TEXT NOT NULL DEFAULT 'ssh'",
        "ALTER TABLE server ADD COLUMN panel_url TEXT",
        "ALTER TABLE server ADD COLUMN tls_insecure INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE server ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE server ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE project ADD COLUMN source_type TEXT NOT NULL DEFAULT 'source'",
        "ALTER TABLE project ADD COLUMN deploy_mode TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE project ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE project ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE local_service ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE deploy_profile ADD COLUMN strip_root INTEGER NOT NULL DEFAULT 1",
        "ALTER TABLE deploy_profile ADD COLUMN log_path TEXT NOT NULL DEFAULT ''",
    ] {
        let _ = conn.execute_batch(col);
    }
    // M3 旧库迁移：deploy_profile 增加 env_name 并重建唯一约束
    let has_env = conn.prepare("SELECT env_name FROM deploy_profile LIMIT 0").is_ok();
    if !has_env {
        conn.execute_batch(
            "CREATE TABLE deploy_profile_new (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                project_id INTEGER NOT NULL,
                server_id INTEGER NOT NULL,
                env_name TEXT NOT NULL DEFAULT 'default',
                remote_dir TEXT NOT NULL,
                site_dir TEXT NOT NULL DEFAULT 'current',
                jar_name TEXT NOT NULL DEFAULT 'app.jar',
                restart_command TEXT NOT NULL DEFAULT '',
                health_check_url TEXT NOT NULL DEFAULT '',
                backup_keep INTEGER NOT NULL DEFAULT 3,
                is_prod INTEGER NOT NULL DEFAULT 0,
                strip_root INTEGER NOT NULL DEFAULT 1,
                log_path TEXT NOT NULL DEFAULT '',
                UNIQUE(project_id, server_id, env_name)
            );
            INSERT INTO deploy_profile_new (project_id, server_id, env_name, remote_dir, site_dir, jar_name, restart_command, health_check_url, backup_keep, is_prod, strip_root, log_path)
                SELECT project_id, server_id, 'default', remote_dir, 'current', 'app.jar', restart_command, health_check_url, backup_keep, is_prod, 1, '' FROM deploy_profile;
            DROP TABLE deploy_profile;
            ALTER TABLE deploy_profile_new RENAME TO deploy_profile;",
        )?;
    }
    Ok(())
}

fn row_to_server(row: &rusqlite::Row) -> rusqlite::Result<Server> {
    Ok(Server {
        id: row.get(0)?,
        name: row.get(1)?,
        host: row.get(2)?,
        port: row.get::<_, i64>(3)? as u16,
        username: row.get(4)?,
        auth_type: row.get(5)?,
        key_path: row.get(6)?,
        has_credential: row.get::<_, i64>(7)? != 0,
        created_at: row.get(8)?,
        server_type: row.get(9)?,
        panel_url: row.get(10)?,
        tls_insecure: row.get::<_, i64>(11)? != 0,
        pinned: row.get::<_, i64>(12)? != 0,
        sort_order: row.get(13)?,
    })
}

const SERVER_COLS: &str =
    "id, name, host, port, username, auth_type, key_path, has_credential, created_at, server_type, panel_url, tls_insecure, pinned, sort_order";

pub fn list_servers(conn: &Connection) -> Result<Vec<Server>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {SERVER_COLS} FROM server ORDER BY pinned DESC, sort_order ASC, id ASC"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], row_to_server)
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

pub fn get_server(conn: &Connection, id: i64) -> Result<Server, String> {
    conn.query_row(
        &format!("SELECT {SERVER_COLS} FROM server WHERE id = ?1"),
        params![id],
        row_to_server,
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("服务器不存在 (id={id})"))
}

pub fn insert_server(conn: &Connection, input: &ServerInput) -> Result<i64, String> {
    // 新建服务器默认排在非置顶列表末尾
    let next_order: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM server WHERE pinned = 0",
            [],
            |row| row.get(0),
        )
        .unwrap_or(1);
    conn.execute(
        "INSERT INTO server (name, host, port, username, auth_type, key_path, server_type, panel_url, tls_insecure, pinned, sort_order)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,0,?10)",
        params![input.name, input.host, input.port as i64, input.username, input.auth_type, input.key_path,
                input.server_type, input.panel_url, input.tls_insecure as i64, next_order],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

/// 切换服务器节点置顶状态：置顶时移至置顶区首位，取消置顶时移至普通区首位
pub fn toggle_server_pin(conn: &Connection, id: i64, pinned: bool) -> Result<Server, String> {
    let target_flag = if pinned { 1_i64 } else { 0_i64 };
    let min_order: Option<i64> = conn
        .query_row(
            "SELECT MIN(sort_order) FROM server WHERE pinned = ?1 AND id != ?2",
            params![target_flag, id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let next_order = min_order.map(|m| m - 1).unwrap_or(0);
    let n = conn
        .execute(
            "UPDATE server SET pinned = ?1, sort_order = ?2 WHERE id = ?3",
            params![target_flag, next_order, id],
        )
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err(format!("服务器不存在 (id={id})"));
    }
    get_server(conn, id)
}

/// 批量保存服务器节点排序（按传入 ID 列表顺序写入 sort_order）
pub fn reorder_servers(conn: &Connection, ordered_ids: &[i64]) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    {
        let mut stmt = tx
            .prepare("UPDATE server SET sort_order = ?1 WHERE id = ?2")
            .map_err(|e| e.to_string())?;
        for (idx, server_id) in ordered_ids.iter().enumerate() {
            stmt.execute(params![idx as i64, server_id])
                .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn update_server(conn: &Connection, id: i64, input: &ServerInput) -> Result<(), String> {
    let n = conn.execute(
        "UPDATE server SET name=?1, host=?2, port=?3, username=?4, auth_type=?5, key_path=?6,
                           server_type=?7, panel_url=?8, tls_insecure=?9 WHERE id=?10",
        params![input.name, input.host, input.port as i64, input.username, input.auth_type, input.key_path,
                input.server_type, input.panel_url, input.tls_insecure as i64, id],
    )
    .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err(format!("服务器不存在 (id={id})"));
    }
    Ok(())
}

pub fn set_has_credential(conn: &Connection, id: i64, has: bool) -> Result<(), String> {
    conn.execute(
        "UPDATE server SET has_credential=?1 WHERE id=?2",
        params![has as i64, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn delete_server(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM remote_service WHERE server_id=?1", params![id])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM server WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn row_to_project(row: &rusqlite::Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get(0)?,
        name: row.get(1)?,
        kind: row.get(2)?,
        local_path: row.get(3)?,
        build_command: row.get(4)?,
        artifact_path: row.get(5)?,
        pre_build_command: row.get(6)?,
        created_at: row.get(7)?,
        source_type: row.get(8)?,
        deploy_mode: row.get(9)?,
        pinned: row.get::<_, i64>(10)? != 0,
        sort_order: row.get(11)?,
    })
}

const PROJECT_COLS: &str =
    "id, name, kind, local_path, build_command, artifact_path, pre_build_command, created_at, source_type, deploy_mode, pinned, sort_order";

pub fn list_projects(conn: &Connection) -> Result<Vec<Project>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {PROJECT_COLS} FROM project ORDER BY pinned DESC, sort_order ASC, id ASC"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], row_to_project)
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

pub fn get_project(conn: &Connection, id: i64) -> Result<Project, String> {
    conn.query_row(
        &format!("SELECT {PROJECT_COLS} FROM project WHERE id = ?1"),
        params![id],
        row_to_project,
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("项目不存在 (id={id})"))
}

pub fn save_project(conn: &Connection, input: &ProjectInput) -> Result<Project, String> {
    let source_type = if input.source_type == "package" { "package" } else { "source" };
    let id = match input.id {
        Some(id) => {
            let n = conn.execute(
                "UPDATE project SET name=?1, kind=?2, local_path=?3, build_command=?4, artifact_path=?5, pre_build_command=?6, source_type=?7, deploy_mode=?8 WHERE id=?9",
                params![input.name, input.kind, input.local_path, input.build_command, input.artifact_path, input.pre_build_command, source_type, input.deploy_mode, id],
            )
            .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err(format!("项目不存在 (id={id})"));
            }
            id
        }
        None => {
            // 新建项目默认排在非置顶列表末尾
            let next_order: i64 = conn
                .query_row(
                    "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM project WHERE pinned = 0",
                    [],
                    |row| row.get(0),
                )
                .unwrap_or(1);
            conn.execute(
                "INSERT INTO project (name, kind, local_path, build_command, artifact_path, pre_build_command, source_type, deploy_mode, pinned, sort_order) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,0,?9)",
                params![input.name, input.kind, input.local_path, input.build_command, input.artifact_path, input.pre_build_command, source_type, input.deploy_mode, next_order],
            )
            .map_err(|e| e.to_string())?;
            conn.last_insert_rowid()
        }
    };
    get_project(conn, id)
}

/// 切换项目置顶状态：置顶时移至置顶区首位，取消置顶时移至普通区首位，避免视觉跳失
pub fn toggle_project_pin(conn: &Connection, id: i64, pinned: bool) -> Result<Project, String> {
    let target_flag = if pinned { 1_i64 } else { 0_i64 };
    let min_order: Option<i64> = conn
        .query_row(
            "SELECT MIN(sort_order) FROM project WHERE pinned = ?1 AND id != ?2",
            params![target_flag, id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let next_order = min_order.map(|m| m - 1).unwrap_or(0);
    let n = conn
        .execute(
            "UPDATE project SET pinned = ?1, sort_order = ?2 WHERE id = ?3",
            params![target_flag, next_order, id],
        )
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err(format!("项目不存在 (id={id})"));
    }
    get_project(conn, id)
}

/// 批量保存项目排序（按传入 ID 列表顺序写入 sort_order）
pub fn reorder_projects(conn: &Connection, ordered_ids: &[i64]) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    {
        let mut stmt = tx
            .prepare("UPDATE project SET sort_order = ?1 WHERE id = ?2")
            .map_err(|e| e.to_string())?;
        for (idx, project_id) in ordered_ids.iter().enumerate() {
            stmt.execute(params![idx as i64, project_id])
                .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn delete_project(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM deploy_profile WHERE project_id=?1", params![id])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM project WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// 克隆项目：创建新项目记录，并按需复制原项目的全部部署配置（deploy_profile）
pub fn clone_project(
    conn: &Connection,
    source_id: i64,
    input: &ProjectInput,
    copy_profiles: bool,
) -> Result<Project, String> {
    // 校验源项目存在
    let _ = get_project(conn, source_id)?;
    let mut create_input = ProjectInput {
        id: None,
        name: input.name.clone(),
        kind: input.kind.clone(),
        source_type: input.source_type.clone(),
        deploy_mode: input.deploy_mode.clone(),
        local_path: input.local_path.clone(),
        build_command: input.build_command.clone(),
        artifact_path: input.artifact_path.clone(),
        pre_build_command: input.pre_build_command.clone(),
    };
    create_input.id = None;
    let created = save_project(conn, &create_input)?;
    if copy_profiles {
        conn.execute(
            "INSERT INTO deploy_profile (project_id, server_id, env_name, remote_dir, site_dir, jar_name, restart_command, health_check_url, backup_keep, is_prod, strip_root, log_path)
             SELECT ?1, server_id, env_name, remote_dir, site_dir, jar_name, restart_command, health_check_url, backup_keep, is_prod, strip_root, log_path
             FROM deploy_profile WHERE project_id = ?2",
            params![created.id, source_id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(created)
}

pub fn get_profile(conn: &Connection, project_id: i64, server_id: i64, env_name: &str) -> Result<Option<DeployProfile>, String> {
    conn.query_row(
        "SELECT project_id, server_id, env_name, remote_dir, site_dir, jar_name, restart_command, health_check_url, backup_keep, is_prod, strip_root, log_path
         FROM deploy_profile WHERE project_id=?1 AND server_id=?2 AND env_name=?3",
        params![project_id, server_id, env_name],
        |row| {
            Ok(DeployProfile {
                project_id: row.get(0)?,
                server_id: row.get(1)?,
                env_name: row.get(2)?,
                remote_dir: row.get(3)?,
                site_dir: row.get(4)?,
                jar_name: row.get(5)?,
                restart_command: row.get(6)?,
                health_check_url: row.get(7)?,
                backup_keep: row.get(8)?,
                is_prod: row.get::<_, i64>(9)? != 0,
                strip_root: row.get::<_, i64>(10)? != 0,
                log_path: row.get(11)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn save_profile(conn: &Connection, input: &ProfileInput) -> Result<DeployProfile, String> {
    conn.execute(
        "INSERT INTO deploy_profile (project_id, server_id, env_name, remote_dir, site_dir, jar_name, restart_command, health_check_url, backup_keep, is_prod, strip_root, log_path)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
         ON CONFLICT(project_id, server_id, env_name) DO UPDATE SET
           remote_dir=excluded.remote_dir, site_dir=excluded.site_dir, jar_name=excluded.jar_name, restart_command=excluded.restart_command,
           health_check_url=excluded.health_check_url, backup_keep=excluded.backup_keep, is_prod=excluded.is_prod, strip_root=excluded.strip_root, log_path=excluded.log_path",
        params![input.project_id, input.server_id, input.env_name, input.remote_dir, input.site_dir, input.jar_name, input.restart_command, input.health_check_url, input.backup_keep, input.is_prod as i64, input.strip_root as i64, input.log_path],
    )
    .map_err(|e| e.to_string())?;
    get_profile(conn, input.project_id, input.server_id, &input.env_name)?
        .ok_or_else(|| "保存部署配置失败".into())
}

pub fn list_environments(conn: &Connection, project_id: i64, server_id: i64) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare("SELECT DISTINCT env_name FROM deploy_profile WHERE project_id=?1 AND server_id=?2 ORDER BY env_name")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![project_id, server_id], |row| row.get(0))
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<String>>>()
        .map_err(|e| e.to_string())
}

/// 查询指定项目下的全部部署配置，供 CLI 与 MCP Server 解析目标环境
pub fn list_profiles_by_project(conn: &Connection, project_id: i64) -> Result<Vec<DeployProfile>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT project_id, server_id, env_name, remote_dir, site_dir, jar_name, restart_command, health_check_url, backup_keep, is_prod, strip_root, log_path
             FROM deploy_profile WHERE project_id=?1 ORDER BY server_id, env_name",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![project_id], |row| {
            Ok(DeployProfile {
                project_id: row.get(0)?,
                server_id: row.get(1)?,
                env_name: row.get(2)?,
                remote_dir: row.get(3)?,
                site_dir: row.get(4)?,
                jar_name: row.get(5)?,
                restart_command: row.get(6)?,
                health_check_url: row.get(7)?,
                backup_keep: row.get(8)?,
                is_prod: row.get::<_, i64>(9)? != 0,
                strip_root: row.get::<_, i64>(10)? != 0,
                log_path: row.get(11)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<DeployProfile>>>()
        .map_err(|e| e.to_string())
}

/// 查询指定服务器下关联的全部部署配置，供服务器监控视图自动关联项目运行态与生产标记
pub fn list_profiles_by_server(conn: &Connection, server_id: i64) -> Result<Vec<DeployProfile>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT project_id, server_id, env_name, remote_dir, site_dir, jar_name, restart_command, health_check_url, backup_keep, is_prod, strip_root, log_path
             FROM deploy_profile WHERE server_id=?1 ORDER BY project_id, env_name",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![server_id], |row| {
            Ok(DeployProfile {
                project_id: row.get(0)?,
                server_id: row.get(1)?,
                env_name: row.get(2)?,
                remote_dir: row.get(3)?,
                site_dir: row.get(4)?,
                jar_name: row.get(5)?,
                restart_command: row.get(6)?,
                health_check_url: row.get(7)?,
                backup_keep: row.get(8)?,
                is_prod: row.get::<_, i64>(9)? != 0,
                strip_root: row.get::<_, i64>(10)? != 0,
                log_path: row.get(11)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<DeployProfile>>>()
        .map_err(|e| e.to_string())
}

pub fn get_setting(conn: &Connection, key: &str, default: &str) -> String {
    conn.query_row("SELECT value FROM setting WHERE key=?1", params![key], |row| row.get::<_, String>(0))
        .unwrap_or_else(|_| default.to_string())
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO setting (key, value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn insert_record(
    conn: &Connection,
    project_id: i64,
    server_id: i64,
    env_name: &str,
    kind: &str,
    status: &str,
    started_at: &str,
    duration_ms: i64,
    failed_step: Option<&str>,
    message: &str,
    log_file: &str,
    backup_ref: Option<&str>,
    remote_dir: &str,
) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO deploy_record (project_id, server_id, env_name, kind, status, started_at, duration_ms, failed_step, message, log_file, backup_ref, remote_dir)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![project_id, server_id, env_name, kind, status, started_at, duration_ms, failed_step, message, log_file, backup_ref, remote_dir],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

fn row_to_record(row: &rusqlite::Row) -> rusqlite::Result<HistoryRecord> {
    Ok(HistoryRecord {
        id: row.get(0)?,
        project_id: row.get(1)?,
        server_id: row.get(2)?,
        env_name: row.get(3)?,
        kind: row.get(4)?,
        status: row.get(5)?,
        started_at: row.get(6)?,
        duration_ms: row.get(7)?,
        failed_step: row.get(8)?,
        message: row.get(9)?,
        log_file: row.get(10)?,
        backup_ref: row.get(11)?,
        remote_dir: row.get(12)?,
    })
}

const RECORD_COLS: &str =
    "id, project_id, server_id, env_name, kind, status, started_at, duration_ms, failed_step, message, log_file, backup_ref, remote_dir";

pub fn list_records(conn: &Connection, project_id: Option<i64>) -> Result<Vec<HistoryRecord>, String> {
    let sql = match project_id {
        Some(_) => format!("SELECT {RECORD_COLS} FROM deploy_record WHERE project_id=?1 ORDER BY id DESC LIMIT 200"),
        None => format!("SELECT {RECORD_COLS} FROM deploy_record ORDER BY id DESC LIMIT 200"),
    };
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = match project_id {
        Some(id) => stmt.query_map(params![id], row_to_record),
        None => stmt.query_map([], row_to_record),
    }
    .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

/// 分页查询部署历史记录，并同步返回当前筛选条件下的聚合统计
pub fn list_records_page(
    conn: &Connection,
    project_id: Option<i64>,
    page: u32,
    page_size: u32,
) -> Result<HistoryPage, String> {
    let safe_size = page_size.clamp(1, 100);
    let requested_page = page.max(1);

    let (total, success_count, avg_duration_ms): (i64, i64, i64) = match project_id {
        Some(pid) => conn
            .query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(CASE WHEN status = 'success' THEN 1 ELSE 0 END), 0),
                        COALESCE(CAST(ROUND(AVG(duration_ms)) AS INTEGER), 0)
                 FROM deploy_record
                 WHERE project_id = ?1",
                params![pid],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(|e| e.to_string())?,
        None => conn
            .query_row(
                "SELECT COUNT(*),
                        COALESCE(SUM(CASE WHEN status = 'success' THEN 1 ELSE 0 END), 0),
                        COALESCE(CAST(ROUND(AVG(duration_ms)) AS INTEGER), 0)
                 FROM deploy_record",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(|e| e.to_string())?,
    };

    // 当筛选条件变化或记录减少导致页码越界时，自动修正到最后一页
    let total_pages = if total <= 0 {
        1
    } else {
        ((total as u64 + safe_size as u64 - 1) / safe_size as u64).min(u32::MAX as u64) as u32
    };
    let effective_page = requested_page.min(total_pages);
    let offset = (effective_page as i64 - 1) * safe_size as i64;

    let items = if total == 0 {
        Vec::new()
    } else {
        match project_id {
            Some(pid) => {
                let sql = format!(
                    "SELECT {RECORD_COLS} FROM deploy_record WHERE project_id=?1 ORDER BY id DESC LIMIT ?2 OFFSET ?3"
                );
                let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![pid, safe_size as i64, offset], row_to_record)
                    .map_err(|e| e.to_string())?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(|e| e.to_string())?
            }
            None => {
                let sql = format!(
                    "SELECT {RECORD_COLS} FROM deploy_record ORDER BY id DESC LIMIT ?1 OFFSET ?2"
                );
                let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![safe_size as i64, offset], row_to_record)
                    .map_err(|e| e.to_string())?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(|e| e.to_string())?
            }
        }
    };

    Ok(HistoryPage {
        items,
        total,
        page: effective_page,
        page_size: safe_size,
        success_count,
        avg_duration_ms,
    })
}

pub fn get_record(conn: &Connection, id: i64) -> Result<HistoryRecord, String> {
    conn.query_row(
        &format!("SELECT {RECORD_COLS} FROM deploy_record WHERE id=?1"),
        params![id],
        row_to_record,
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("记录不存在 (id={id})"))
}

/// 查询各项目最近一次部署/回滚状态（排除本地「仅打包」记录，避免误覆盖部署状态及 LIMIT 截断）
pub fn list_latest_deploy_statuses(
    conn: &Connection,
) -> Result<std::collections::HashMap<i64, String>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT r.project_id, r.status
             FROM deploy_record r
             INNER JOIN (
                 SELECT project_id, MAX(id) AS max_id
                 FROM deploy_record
                 WHERE kind != 'package'
                 GROUP BY project_id
             ) latest ON r.id = latest.max_id",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    let mut map = std::collections::HashMap::new();
    for item in rows {
        let (pid, status) = item.map_err(|e| e.to_string())?;
        map.insert(pid, status);
    }
    Ok(map)
}

const LOCAL_SERVICE_COLS: &str =
    "id, name, group_name, work_dir, module_path, run_mode, build_command, run_command, spring_profile, jvm_args, env_vars, port, jdwp_port, pinned, sort_order, created_at";

fn row_to_local_service(row: &rusqlite::Row) -> rusqlite::Result<LocalService> {
    Ok(LocalService {
        id: row.get(0)?,
        name: row.get(1)?,
        group_name: row.get(2)?,
        work_dir: row.get(3)?,
        module_path: row.get(4)?,
        run_mode: row.get(5)?,
        build_command: row.get(6)?,
        run_command: row.get(7)?,
        spring_profile: row.get(8)?,
        jvm_args: row.get(9)?,
        env_vars: row.get(10)?,
        port: row.get::<_, i64>(11)? as u16,
        jdwp_port: row.get::<_, i64>(12)? as u16,
        pinned: row.get::<_, i64>(13)? != 0,
        sort_order: row.get(14)?,
        created_at: row.get(15)?,
    })
}

pub fn list_local_services(conn: &Connection) -> Result<Vec<LocalService>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {LOCAL_SERVICE_COLS} FROM local_service ORDER BY pinned DESC, group_name ASC, sort_order ASC, id ASC"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], row_to_local_service)
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

pub fn get_local_service(conn: &Connection, id: i64) -> Result<LocalService, String> {
    conn.query_row(
        &format!("SELECT {LOCAL_SERVICE_COLS} FROM local_service WHERE id = ?1"),
        params![id],
        row_to_local_service,
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("本地服务不存在 (id={id})"))
}

pub fn save_local_service(conn: &Connection, input: &LocalServiceInput) -> Result<LocalService, String> {
    let id = match input.id {
        Some(id) => {
            let n = conn
                .execute(
                    "UPDATE local_service
                     SET name=?1, group_name=?2, work_dir=?3, module_path=?4, run_mode=?5,
                         build_command=?6, run_command=?7, spring_profile=?8, jvm_args=?9,
                         env_vars=?10, port=?11, jdwp_port=?12, sort_order=?13
                     WHERE id=?14",
                    params![
                        input.name,
                        input.group_name,
                        input.work_dir,
                        input.module_path,
                        input.run_mode,
                        input.build_command,
                        input.run_command,
                        input.spring_profile,
                        input.jvm_args,
                        input.env_vars,
                        input.port as i64,
                        input.jdwp_port as i64,
                        input.sort_order,
                        id
                    ],
                )
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err(format!("本地服务不存在 (id={id})"));
            }
            id
        }
        None => {
            let next_order = if input.sort_order > 0 {
                input.sort_order
            } else {
                conn.query_row(
                    "SELECT COALESCE(MAX(sort_order), 0) + 1 FROM local_service WHERE pinned = 0 AND group_name = ?1",
                    params![input.group_name],
                    |row| row.get(0),
                )
                .unwrap_or(1)
            };
            conn.execute(
                "INSERT INTO local_service
                 (name, group_name, work_dir, module_path, run_mode, build_command, run_command,
                  spring_profile, jvm_args, env_vars, port, jdwp_port, pinned, sort_order)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,0,?13)",
                params![
                    input.name,
                    input.group_name,
                    input.work_dir,
                    input.module_path,
                    input.run_mode,
                    input.build_command,
                    input.run_command,
                    input.spring_profile,
                    input.jvm_args,
                    input.env_vars,
                    input.port as i64,
                    input.jdwp_port as i64,
                    next_order
                ],
            )
            .map_err(|e| e.to_string())?;
            conn.last_insert_rowid()
        }
    };
    get_local_service(conn, id)
}

/// 切换本地运行服务置顶状态：置顶时移至置顶区首位，取消置顶时移至原分组首位
pub fn toggle_local_service_pin(
    conn: &Connection,
    id: i64,
    pinned: bool,
) -> Result<LocalService, String> {
    let current = get_local_service(conn, id)?;
    let target_flag = if pinned { 1_i64 } else { 0_i64 };
    let min_order: Option<i64> = if pinned {
        conn.query_row(
            "SELECT MIN(sort_order) FROM local_service WHERE pinned = 1 AND id != ?1",
            params![id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?
    } else {
        conn.query_row(
            "SELECT MIN(sort_order) FROM local_service WHERE pinned = 0 AND group_name = ?1 AND id != ?2",
            params![current.group_name, id],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?
    };
    let next_order = min_order.map(|m| m - 1).unwrap_or(0);
    conn.execute(
        "UPDATE local_service SET pinned = ?1, sort_order = ?2 WHERE id = ?3",
        params![target_flag, next_order, id],
    )
    .map_err(|e| e.to_string())?;
    get_local_service(conn, id)
}

/// 批量保存本地运行服务排序（按传入 ID 列表顺序写入 sort_order）
pub fn reorder_local_services(conn: &Connection, ordered_ids: &[i64]) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    {
        let mut stmt = tx
            .prepare("UPDATE local_service SET sort_order = ?1 WHERE id = ?2")
            .map_err(|e| e.to_string())?;
        for (idx, service_id) in ordered_ids.iter().enumerate() {
            stmt.execute(params![idx as i64, service_id])
                .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn delete_local_service(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM local_service WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

const REMOTE_SERVICE_COLS: &str =
    "id, server_id, name, category, match_type, match_value, start_command, stop_command, restart_command, log_path, work_dir, sort_order, created_at";

fn row_to_remote_service(row: &rusqlite::Row) -> rusqlite::Result<RemoteService> {
    Ok(RemoteService {
        id: row.get(0)?,
        server_id: row.get(1)?,
        name: row.get(2)?,
        category: row.get(3)?,
        match_type: row.get(4)?,
        match_value: row.get(5)?,
        start_command: row.get(6)?,
        stop_command: row.get(7)?,
        restart_command: row.get(8)?,
        log_path: row.get(9)?,
        work_dir: row.get(10)?,
        sort_order: row.get(11)?,
        created_at: row.get(12)?,
    })
}

pub fn list_remote_services(conn: &Connection, server_id: i64) -> Result<Vec<RemoteService>, String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {REMOTE_SERVICE_COLS} FROM remote_service WHERE server_id = ?1 ORDER BY sort_order, id"
        ))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![server_id], row_to_remote_service)
        .map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

pub fn get_remote_service(conn: &Connection, id: i64) -> Result<RemoteService, String> {
    conn.query_row(
        &format!("SELECT {REMOTE_SERVICE_COLS} FROM remote_service WHERE id = ?1"),
        params![id],
        row_to_remote_service,
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| format!("远程固定服务不存在 (id={id})"))
}

pub fn save_remote_service(
    conn: &Connection,
    input: &RemoteServiceInput,
) -> Result<RemoteService, String> {
    let id = match input.id {
        Some(id) => {
            let n = conn
                .execute(
                    "UPDATE remote_service
                     SET server_id=?1, name=?2, category=?3, match_type=?4, match_value=?5,
                         start_command=?6, stop_command=?7, restart_command=?8,
                         log_path=?9, work_dir=?10, sort_order=?11
                     WHERE id=?12",
                    params![
                        input.server_id,
                        input.name,
                        input.category,
                        input.match_type,
                        input.match_value,
                        input.start_command,
                        input.stop_command,
                        input.restart_command,
                        input.log_path,
                        input.work_dir,
                        input.sort_order,
                        id
                    ],
                )
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err(format!("远程固定服务不存在 (id={id})"));
            }
            id
        }
        None => {
            conn.execute(
                "INSERT INTO remote_service
                 (server_id, name, category, match_type, match_value, start_command, stop_command,
                  restart_command, log_path, work_dir, sort_order)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    input.server_id,
                    input.name,
                    input.category,
                    input.match_type,
                    input.match_value,
                    input.start_command,
                    input.stop_command,
                    input.restart_command,
                    input.log_path,
                    input.work_dir,
                    input.sort_order
                ],
            )
            .map_err(|e| e.to_string())?;
            conn.last_insert_rowid()
        }
    };
    get_remote_service(conn, id)
}

pub fn delete_remote_service(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM remote_service WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bt_input() -> ServerInput {
        ServerInput {
            id: None,
            name: "宝塔面板".into(),
            host: "1.2.3.4".into(),
            port: 0,
            username: "".into(),
            auth_type: "apikey".into(),
            key_path: None,
            secret: None,
            server_type: "bt".into(),
            panel_url: Some("https://1.2.3.4:8888".into()),
            tls_insecure: true,
        }
    }

    #[test]
    fn bt_server_roundtrip() {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        let id = insert_server(&conn, &bt_input()).unwrap();
        set_has_credential(&conn, id, true).unwrap();
        let s = get_server(&conn, id).unwrap();
        assert_eq!(s.server_type, "bt");
        assert_eq!(s.panel_url.as_deref(), Some("https://1.2.3.4:8888"));
        assert!(s.tls_insecure);
        assert!(s.has_credential);
        let mut upd = bt_input();
        upd.tls_insecure = false;
        update_server(&conn, id, &upd).unwrap();
        assert!(!get_server(&conn, id).unwrap().tls_insecure);
    }

    #[test]
    fn legacy_ssh_server_gets_defaults() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE server (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL, host TEXT NOT NULL,
                port INTEGER NOT NULL DEFAULT 22,
                username TEXT NOT NULL, auth_type TEXT NOT NULL,
                key_path TEXT,
                has_credential INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
            );
            INSERT INTO server (name, host, port, username, auth_type)
                VALUES ('old', '10.0.0.1', 22, 'root', 'password');",
        )
        .unwrap();
        init(&conn).unwrap();
        let s = get_server(&conn, 1).unwrap();
        assert_eq!(s.server_type, "ssh");
        assert_eq!(s.panel_url, None);
        assert!(!s.tls_insecure);
    }

    #[test]
    fn package_project_and_profile_roundtrip() {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        let saved = save_project(
            &conn,
            &ProjectInput {
                id: None,
                name: "order-pkg".into(),
                kind: "package".into(),
                source_type: "package".into(),
                deploy_mode: "file".into(),
                local_path: "".into(),
                build_command: "".into(),
                artifact_path: "D:\\pkg\\order-1.0.jar".into(),
                pre_build_command: None,
            },
        )
        .unwrap();
        assert_eq!(saved.source_type, "package");
        assert_eq!(saved.deploy_mode, "file");
        assert!(saved.is_package_source());
        assert_eq!(saved.effective_deploy_mode(), "file");

        let profile = save_profile(
            &conn,
            &ProfileInput {
                project_id: saved.id,
                server_id: 1,
                env_name: "default".into(),
                remote_dir: "/opt/apps".into(),
                site_dir: "current".into(),
                jar_name: "".into(),
                restart_command: "".into(),
                health_check_url: "".into(),
                backup_keep: 5,
                is_prod: false,
                strip_root: false,
                log_path: "".into(),
            },
        )
        .unwrap();
        assert_eq!(profile.jar_name, "");
        assert!(!profile.strip_root);

        let cloned = clone_project(
            &conn,
            saved.id,
            &ProjectInput {
                id: None,
                name: "order-pkg-copy".into(),
                kind: "package".into(),
                source_type: "package".into(),
                deploy_mode: "file".into(),
                local_path: "".into(),
                build_command: "".into(),
                artifact_path: "D:\\pkg\\order-2.0.jar".into(),
                pre_build_command: None,
            },
            true,
        )
        .unwrap();
        assert_eq!(cloned.source_type, "package");
        assert_eq!(cloned.deploy_mode, "file");
        let cloned_profile = get_profile(&conn, cloned.id, 1, "default").unwrap().unwrap();
        assert!(!cloned_profile.strip_root);
    }

    #[test]
    fn legacy_project_and_profile_get_defaults() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE project (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL, kind TEXT NOT NULL,
                local_path TEXT NOT NULL, build_command TEXT NOT NULL,
                artifact_path TEXT NOT NULL, pre_build_command TEXT,
                created_at TEXT NOT NULL DEFAULT (datetime('now','localtime'))
            );
            CREATE TABLE deploy_profile (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                project_id INTEGER NOT NULL, server_id INTEGER NOT NULL,
                env_name TEXT NOT NULL DEFAULT 'default',
                remote_dir TEXT NOT NULL, site_dir TEXT NOT NULL DEFAULT 'current',
                jar_name TEXT NOT NULL DEFAULT 'app.jar',
                restart_command TEXT NOT NULL DEFAULT '',
                health_check_url TEXT NOT NULL DEFAULT '',
                backup_keep INTEGER NOT NULL DEFAULT 3,
                is_prod INTEGER NOT NULL DEFAULT 0,
                UNIQUE(project_id, server_id, env_name)
            );
            INSERT INTO project (name, kind, local_path, build_command, artifact_path)
                VALUES ('web', 'frontend', 'D:\\web', 'npm run build', 'dist'),
                       ('api', 'java', 'D:\\api', 'mvn package', 'target/*.jar');
            INSERT INTO deploy_profile (project_id, server_id, env_name, remote_dir)
                VALUES (1, 1, 'default', '/var/www/web');",
        )
        .unwrap();
        init(&conn).unwrap();
        let web = get_project(&conn, 1).unwrap();
        assert_eq!(web.source_type, "source");
        assert_eq!(web.effective_deploy_mode(), "extract");
        let api = get_project(&conn, 2).unwrap();
        assert_eq!(api.effective_deploy_mode(), "file");
        let p = get_profile(&conn, 1, 1, "default").unwrap().unwrap();
        assert!(p.strip_root);
    }

    #[test]
    fn remote_service_crud_and_cascade_delete() {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        let s1 = insert_server(&conn, &bt_input()).unwrap();
        let s2 = insert_server(&conn, &bt_input()).unwrap();

        let svc1 = save_remote_service(
            &conn,
            &RemoteServiceInput {
                id: None,
                server_id: s1,
                name: "nacos".into(),
                category: "nacos".into(),
                match_type: "port".into(),
                match_value: "8848".into(),
                start_command: "sh /opt/nacos/bin/startup.sh -m standalone".into(),
                stop_command: "sh /opt/nacos/bin/shutdown.sh".into(),
                restart_command: "".into(),
                log_path: "/opt/nacos/logs/start.out".into(),
                work_dir: "/opt/nacos".into(),
                sort_order: 2,
            },
        )
        .unwrap();
        let svc2 = save_remote_service(
            &conn,
            &RemoteServiceInput {
                id: None,
                server_id: s1,
                name: "nginx".into(),
                category: "nginx".into(),
                match_type: "systemd".into(),
                match_value: "nginx.service".into(),
                start_command: "".into(),
                stop_command: "".into(),
                restart_command: "".into(),
                log_path: "/var/log/nginx/error.log".into(),
                work_dir: "".into(),
                sort_order: 1,
            },
        )
        .unwrap();
        let _other = save_remote_service(
            &conn,
            &RemoteServiceInput {
                id: None,
                server_id: s2,
                name: "redis".into(),
                category: "database".into(),
                match_type: "systemd".into(),
                match_value: "redis.service".into(),
                start_command: "".into(),
                stop_command: "".into(),
                restart_command: "".into(),
                log_path: "".into(),
                work_dir: "".into(),
                sort_order: 0,
            },
        )
        .unwrap();

        let list = list_remote_services(&conn, s1).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "nginx");
        assert_eq!(list[1].log_path, "/opt/nacos/logs/start.out");

        let updated = save_remote_service(
            &conn,
            &RemoteServiceInput {
                id: Some(svc1.id),
                server_id: s1,
                name: "nacos-standalone".into(),
                category: "nacos".into(),
                match_type: "keyword".into(),
                match_value: "nacos-server".into(),
                start_command: "sh /opt/nacos/bin/startup.sh -m standalone".into(),
                stop_command: "".into(),
                restart_command: "".into(),
                log_path: "/opt/nacos/logs/nacos.log".into(),
                work_dir: "/opt/nacos".into(),
                sort_order: 2,
            },
        )
        .unwrap();
        assert_eq!(updated.name, "nacos-standalone");
        assert_eq!(updated.match_type, "keyword");

        delete_remote_service(&conn, svc2.id).unwrap();
        assert_eq!(list_remote_services(&conn, s1).unwrap().len(), 1);

        // 删除服务器 s1 应级联清理 s1 的固定服务，不影响 s2
        delete_server(&conn, s1).unwrap();
        assert!(list_remote_services(&conn, s1).unwrap().is_empty());
        assert_eq!(list_remote_services(&conn, s2).unwrap().len(), 1);
    }

    #[test]
    fn list_profiles_by_server_returns_server_bindings() {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        save_profile(
            &conn,
            &ProfileInput {
                project_id: 1,
                server_id: 10,
                env_name: "prod".into(),
                remote_dir: "/opt/a".into(),
                site_dir: "current".into(),
                jar_name: "a.jar".into(),
                restart_command: "systemctl restart a".into(),
                health_check_url: "".into(),
                backup_keep: 3,
                is_prod: true,
                strip_root: true,
                log_path: "".into(),
            },
        )
        .unwrap();
        save_profile(
            &conn,
            &ProfileInput {
                project_id: 2,
                server_id: 20,
                env_name: "test".into(),
                remote_dir: "/opt/b".into(),
                site_dir: "current".into(),
                jar_name: "b.jar".into(),
                restart_command: "".into(),
                health_check_url: "".into(),
                backup_keep: 3,
                is_prod: false,
                strip_root: true,
                log_path: "".into(),
            },
        )
        .unwrap();

        let s10 = list_profiles_by_server(&conn, 10).unwrap();
        assert_eq!(s10.len(), 1);
        assert_eq!(s10[0].project_id, 1);
        assert!(s10[0].is_prod);
    }

    #[test]
    fn deploy_profile_log_path_roundtrip_and_legacy_default() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE deploy_profile (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                project_id INTEGER NOT NULL, server_id INTEGER NOT NULL,
                env_name TEXT NOT NULL DEFAULT 'default',
                remote_dir TEXT NOT NULL, site_dir TEXT NOT NULL DEFAULT 'current',
                jar_name TEXT NOT NULL DEFAULT 'app.jar',
                restart_command TEXT NOT NULL DEFAULT '',
                health_check_url TEXT NOT NULL DEFAULT '',
                backup_keep INTEGER NOT NULL DEFAULT 3,
                is_prod INTEGER NOT NULL DEFAULT 0,
                strip_root INTEGER NOT NULL DEFAULT 1,
                UNIQUE(project_id, server_id, env_name)
            );
            INSERT INTO deploy_profile (project_id, server_id, env_name, remote_dir)
                VALUES (1, 1, 'default', '/opt/legacy');",
        )
        .unwrap();
        init(&conn).unwrap();
        let legacy = get_profile(&conn, 1, 1, "default").unwrap().unwrap();
        assert_eq!(legacy.log_path, "");

        let proj = save_project(
            &conn,
            &ProjectInput {
                id: None,
                name: "order".into(),
                kind: "java".into(),
                source_type: "source".into(),
                deploy_mode: "file".into(),
                local_path: "D:\\order".into(),
                build_command: "mvn package".into(),
                artifact_path: "target/*.jar".into(),
                pre_build_command: None,
            },
        )
        .unwrap();
        let saved = save_profile(
            &conn,
            &ProfileInput {
                project_id: proj.id,
                server_id: 2,
                env_name: "prod".into(),
                remote_dir: "/opt/order".into(),
                site_dir: "current".into(),
                jar_name: "app.jar".into(),
                restart_command: "systemctl restart order".into(),
                health_check_url: "".into(),
                backup_keep: 3,
                is_prod: true,
                strip_root: true,
                log_path: "/opt/order/logs/app.log".into(),
            },
        )
        .unwrap();
        assert_eq!(saved.log_path, "/opt/order/logs/app.log");

        let cloned = clone_project(
            &conn,
            proj.id,
            &ProjectInput {
                id: None,
                name: "order-copy".into(),
                kind: "java".into(),
                source_type: "source".into(),
                deploy_mode: "file".into(),
                local_path: "D:\\order".into(),
                build_command: "mvn package".into(),
                artifact_path: "target/*.jar".into(),
                pre_build_command: None,
            },
            true,
        )
        .unwrap();
        let cloned_prof = get_profile(&conn, cloned.id, 2, "prod").unwrap().unwrap();
        assert_eq!(cloned_prof.log_path, "/opt/order/logs/app.log");
    }

    #[test]
    fn project_pin_and_reorder_persists_correctly() {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();

        let mk = |name: &str, kind: &str| ProjectInput {
            id: None,
            name: name.into(),
            kind: kind.into(),
            source_type: "source".into(),
            deploy_mode: "".into(),
            local_path: format!("D:\\{name}"),
            build_command: "".into(),
            artifact_path: "".into(),
            pre_build_command: None,
        };

        let p1 = save_project(&conn, &mk("web-a", "frontend")).unwrap();
        let p2 = save_project(&conn, &mk("java-b", "java")).unwrap();
        let p3 = save_project(&conn, &mk("web-c", "frontend")).unwrap();

        // 置顶 p3，应排到第一位
        let pinned_p3 = toggle_project_pin(&conn, p3.id, true).unwrap();
        assert!(pinned_p3.pinned);
        let ids: Vec<i64> = list_projects(&conn).unwrap().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![p3.id, p1.id, p2.id]);

        // 拖拽重排普通区顺序：p2 在 p1 之前
        reorder_projects(&conn, &[p3.id, p2.id, p1.id]).unwrap();
        let ids: Vec<i64> = list_projects(&conn).unwrap().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![p3.id, p2.id, p1.id]);

        // 取消置顶 p3，应排在普通区首位
        let unpinned_p3 = toggle_project_pin(&conn, p3.id, false).unwrap();
        assert!(!unpinned_p3.pinned);
        let ids: Vec<i64> = list_projects(&conn).unwrap().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, vec![p3.id, p2.id, p1.id]);
    }

    #[test]
    fn list_records_page_supports_pagination_filter_and_stats() {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();

        // 空表场景
        let empty = list_records_page(&conn, None, 1, 10).unwrap();
        assert_eq!(empty.total, 0);
        assert_eq!(empty.page, 1);
        assert_eq!(empty.page_size, 10);
        assert_eq!(empty.success_count, 0);
        assert_eq!(empty.avg_duration_ms, 0);
        assert!(empty.items.is_empty());

        // 插入 25 条记录：项目 1 有 15 条，项目 2 有 10 条
        for i in 1..=25 {
            let project_id = if i <= 15 { 1 } else { 2 };
            let status = if i % 3 == 0 { "failed" } else { "success" };
            insert_record(
                &conn,
                project_id,
                1,
                "prod",
                "deploy",
                status,
                "2026-12-22 10:00:00",
                i * 1000,
                if status == "failed" { Some("deploy") } else { None },
                "msg",
                "deploy.log",
                None,
                "/opt/app",
            )
            .unwrap();
        }

        // 第 1 页，每页 10 条：应按 id DESC 返回 25..=16
        let p1 = list_records_page(&conn, None, 1, 10).unwrap();
        assert_eq!(p1.total, 25);
        assert_eq!(p1.page, 1);
        assert_eq!(p1.items.len(), 10);
        assert_eq!(p1.items.first().unwrap().id, 25);
        assert_eq!(p1.items.last().unwrap().id, 16);
        assert_eq!(p1.success_count, 17); // 25 - 8 (3,6,9,12,15,18,21,24)
        assert_eq!(p1.avg_duration_ms, 13000); // avg(1..=25) = 13

        // 第 3 页，每页 10 条：应返回 5..=1
        let p3 = list_records_page(&conn, None, 3, 10).unwrap();
        assert_eq!(p3.page, 3);
        assert_eq!(p3.items.len(), 5);
        assert_eq!(p3.items.first().unwrap().id, 5);
        assert_eq!(p3.items.last().unwrap().id, 1);

        // 页码越界自动回退至末页
        let overflow = list_records_page(&conn, None, 99, 10).unwrap();
        assert_eq!(overflow.page, 3);
        assert_eq!(overflow.items.len(), 5);

        // 按项目过滤 + 分页
        let filtered = list_records_page(&conn, Some(1), 2, 10).unwrap();
        assert_eq!(filtered.total, 15);
        assert_eq!(filtered.page, 2);
        assert_eq!(filtered.items.len(), 5);
        assert!(filtered.items.iter().all(|r| r.project_id == 1));
        assert_eq!(filtered.success_count, 10); // 15 - 5 (3,6,9,12,15)
        assert_eq!(filtered.avg_duration_ms, 8000); // avg(1..=15) = 8
    }

    #[test]
    fn server_pin_and_reorder() {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        let mk = |name: &str| ServerInput {
            id: None,
            name: name.into(),
            host: "10.0.0.1".into(),
            port: 22,
            username: "root".into(),
            auth_type: "password".into(),
            key_path: None,
            secret: None,
            server_type: "ssh".into(),
            panel_url: None,
            tls_insecure: false,
        };
        let s1 = insert_server(&conn, &mk("node-a")).unwrap();
        let s2 = insert_server(&conn, &mk("node-b")).unwrap();
        let s3 = insert_server(&conn, &mk("node-c")).unwrap();

        let pinned_s3 = toggle_server_pin(&conn, s3, true).unwrap();
        assert!(pinned_s3.pinned);
        let ids: Vec<i64> = list_servers(&conn).unwrap().into_iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![s3, s1, s2]);

        reorder_servers(&conn, &[s3, s2, s1]).unwrap();
        let ids: Vec<i64> = list_servers(&conn).unwrap().into_iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![s3, s2, s1]);

        let unpinned = toggle_server_pin(&conn, s3, false).unwrap();
        assert!(!unpinned.pinned);
        let ids: Vec<i64> = list_servers(&conn).unwrap().into_iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![s3, s2, s1]);
    }

    #[test]
    fn local_service_pin_and_reorder() {
        let conn = Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        let mk = |name: &str, group: &str| LocalServiceInput {
            id: None,
            name: name.into(),
            group_name: group.into(),
            work_dir: "D:\\work".into(),
            module_path: name.into(),
            run_mode: "maven".into(),
            build_command: String::new(),
            run_command: String::new(),
            spring_profile: "dev".into(),
            jvm_args: String::new(),
            env_vars: String::new(),
            port: 8080,
            jdwp_port: 0,
            sort_order: 0,
        };
        let a = save_local_service(&conn, &mk("svc-a", "cloud")).unwrap();
        let b = save_local_service(&conn, &mk("svc-b", "cloud")).unwrap();
        let c = save_local_service(&conn, &mk("svc-c", "web")).unwrap();

        let pinned_c = toggle_local_service_pin(&conn, c.id, true).unwrap();
        assert!(pinned_c.pinned);
        let ids: Vec<i64> = list_local_services(&conn)
            .unwrap()
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids, vec![c.id, a.id, b.id]);

        reorder_local_services(&conn, &[b.id, a.id]).unwrap();
        let ids: Vec<i64> = list_local_services(&conn)
            .unwrap()
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids, vec![c.id, b.id, a.id]);

        let unpinned_c = toggle_local_service_pin(&conn, c.id, false).unwrap();
        assert!(!unpinned_c.pinned);
        let ids: Vec<i64> = list_local_services(&conn)
            .unwrap()
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids, vec![b.id, a.id, c.id]);
    }
}