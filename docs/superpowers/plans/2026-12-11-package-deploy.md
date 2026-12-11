# 成品包直传与免构建部署 实现计划

> **面向 AI 代理的工作者：** 必需子技能：使用 subagent-driven-development（推荐）或 executing-plans 逐任务实现此计划。步骤使用复选框（`- [ ]`）语法来跟踪进度。

**目标：** 为云梭（`deploypilot`）增加「成品包直传」项目来源与源码「跳过构建 / 临时选包」部署能力，覆盖前端静态包（目录 / `.zip` / `.tar.gz`）、Java 包（`.jar` / `.war`）与通用单文件/压缩包，全链路复用 SSH / 宝塔双通道、备份回滚、生产确认与 CLI / MCP。

**架构：** 在 `project` 表新增 `source_type` 与 `deploy_mode`，在 `deploy_profile` 表新增 `strip_root` 并放宽 `jar_name` / `restart_command` 校验。新增独立 Rust 模块 `src-tauri/src/package.rs` 负责成品包探测、形态校验与上传产物准备；升级 `scripts.rs` 支持 `.zip`/`.tar.gz` 解压与单层目录剥离，以及按目标名隔离的单文件备份与旧备份兼容回滚；流水线、Tauri IPC、CLI / MCP 与 Vue 前端按此契约协同接入。

**技术栈：** Tauri 2、Rust（rusqlite / tokio / zip / glob / chrono）、Vue 3 + TypeScript + Pinia + Vite

**规格：** [docs/superpowers/specs/2026-12-11-package-deploy-design.md](../specs/2026-12-11-package-deploy-design.md)

## 全局约束

- 所有回复、注释、错误提示与 UI 文案使用简体中文；代码标识符保持英文，不使用拼音。
- 向后兼容：SQLite 变更必须采用忽略式 `ALTER TABLE` 迁移；`jar_name` 保留原有列名与 JSON 键名；`ProjectInput` / `ProfileInput` / `DeployOptions` 新字段均提供 `#[serde(default)]` 兼容旧调用方。
- 双通道一致：`scripts.rs` 生成的远程 shell 脚本必须同时兼容 SSH 与宝塔 API，并保持 `DEPLOY_OK` / `NO_BACKUP` / `RESTART_FAILED` 哨兵协议。
- 安全边界：任何用户可输入的远程目录名、目标文件名必须通过安全文件名校验（仅 ASCII 字母、数字、`. _ -`，禁止 `/`、`\`、`..` 及单独的 `.`）；禁止在前端使用 `v-html` 渲染用户输入内容（仅保留既有静态 SVG 图标）。
- 浏览器调试模式（`npm run dev`）必须完整可用：`src/ipc/index.ts` 的 `mockApi` 同步补齐所有新增 IPC 与字段。

## 审查重点（Review Focus）

1. **含空格或中文的单文件包在 `jar_name` 留空时部署**：例如 `订单服务 v1.2.jar` 且未填写远程目标文件名 → 本地 `package` 阶段必须提前拦截报错，引导在「部署配置」填写安全英文目标名，绝不拼入远程 shell。
2. **包形态与 `deploy_mode` 不匹配**：例如 `extract` 模式误选 `.jar` 文件，或 `file` 模式误选本地目录 → 本地准备阶段必须直接报错并提示切换对应模式，绝不上传破坏远端目录。
3. **老库数据迁移与旧版备份回滚兼容**：升级后既有 `project` / `deploy_profile` 记录需自动补齐默认 `source_type='source'`、`deploy_mode=''`（按 `kind` 兜底）、`strip_root=1`；历史页回滚旧版 `app_<ts>.jar` 备份仍须成功恢复而非报 `NO_BACKUP`。
4. **大小写后缀、双扩展名与超大目录探测**：`DIST.ZIP`、`release.TAR.GZ`、`app-1.0.2.WAR` 必须正确识别；`inspect_package` 统计目录大小时必须限制遍历条目数上限，避免误选包含 `node_modules` 的目录导致界面卡死。
5. **切换项目或编辑项目时的临时状态隔离**：`ProjectView` 中的临时选包与「跳过构建」状态不能在切换项目时串用到另一项目；成品包项目既未配置默认包也未临时选包时，「一键部署」按钮必须禁用并显示清晰引导。

---

## 文件结构规划

| 文件 | 操作 | 职责 |
|---|---|---|
| `src-tauri/src/model.rs` | 修改 | 扩展 `Project`、`ProjectInput`、`DeployProfile`、`ProfileInput`；新增 `PackageInspectResult`、`DeployOptions` 及 `effective_deploy_mode` / `is_package_source` 方法 |
| `src-tauri/src/store.rs` | 修改 | 迁移 `source_type`、`deploy_mode`、`strip_root` 三列；更新 `project` / `deploy_profile` 查询、保存与 `clone_project`；补充迁移与 CRUD 单测 |
| `src-tauri/src/package.rs` | 创建 | 成品包探测（`inspect_package`）、安全文件名校验（`validate_safe_filename`）、上传前产物准备与压缩（`prepare_artifact`、`PreparedArtifact`、`ArchiveKind`）及完备单测 |
| `src-tauri/src/lib.rs` | 修改 | 导出 `pub mod package;` |
| `src-tauri/src/scripts.rs` | 修改 | 升级 `deploy_script` / `rollback_script` 支持 `extract`（zip/tar.gz、unzip 降级、`strip_root`、`.tar.gz` 隔离清理）与 `file`（`${TARGET}.${TS}.bak` 隔离备份、保留 `+x`、空 `jar_name` 回滚与旧 `app_${TS}.jar` 兼容）及单测 |
| `src-tauri/src/pipeline.rs` | 修改 | `run` / `run_headless` 接入 `DeployOptions`，复用 `package::prepare_artifact` 与新版 `scripts::deploy_script` |
| `src-tauri/src/commands.rs` | 修改 | 新增 `inspect_package` 命令；`start_deploy` 接收可选 `options`；放宽 `save_profile` 中 `jar_name` 校验并取消 Java `restart_command` 硬拦截 |
| `src-tauri/src/main.rs` | 修改 | 注册 `commands::inspect_package` |
| `src-tauri/src/mcp.rs` | 修改 | `HeadlessContext::deploy` 与 MCP `deploy` 工具支持 `skip_build`、`package_path` |
| `yunsuo-cli/src/main.rs` | 修改 | `deploy` 子命令新增 `--skip-build` 与 `--package <路径>` 参数及帮助文案 |
| `src/ipc/types.ts` | 修改 | 同步 TypeScript 类型定义 |
| `src/ipc/index.ts` | 修改 | 新增 `pickFile`、`onFileDrop`、`api.inspectPackage`，更新 `api.startDeploy` 与 `mockApi` |
| `src/components/Sidebar.vue` | 修改 | 通用包 / 成品包项目图标支持 |
| `src/components/ProjectModal.vue` | 修改 | 新增「源码构建 / 成品包直传」双来源模式表单与自动识别 |
| `src/components/ProfileModal.vue` | 修改 | 按 `deploy_mode` 动态切换 `site_dir + strip_root` 与远程目标文件名表单，放宽重启命令校验提示 |
| `src/components/ConfirmDeployModal.vue` | 修改 | 成品包 / 跳过构建模式下展示待发包信息、部署策略与准确远端目标路径 |
| `src/views/ProjectView.vue` | 修改 | 成品包项目待发包条、Tauri 原生文件拖放、换包/设为默认、4 步精简步骤条；源码项目「跳过构建」开关与临时选包 |
| `src/styles/base.css` | 修改 | 补齐成品包条、拖拽高亮覆盖层与轻量开关样式 |

---

### 任务 1：数据模型与 SQLite 向后兼容迁移

**文件：**
- 修改：`deploypilot/src-tauri/src/model.rs`
- 修改：`deploypilot/src-tauri/src/store.rs`

- [ ] **步骤 1：编写失败的存储与迁移单元测试**

在 `deploypilot/src-tauri/src/store.rs` 的 `#[cfg(test)] mod tests` 中新增以下 3 个测试：

```rust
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
```

- [ ] **步骤 2：运行测试验证失败**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml store::tests`
预期：FAIL，编译报错提示 `ProjectInput` 缺少 `source_type`/`deploy_mode`、`ProfileInput` 缺少 `strip_root`。

- [ ] **步骤 3：更新 `model.rs` 与 `store.rs`**

在 `deploypilot/src-tauri/src/model.rs` 中：
- `Project` 新增 `pub source_type: String`、`pub deploy_mode: String`，实现：
  - `pub fn is_package_source(&self) -> bool`（判断 `self.source_type == "package"`）
  - `pub fn effective_deploy_mode(&self) -> &str`（`"extract"` / `"file"`，其余按 `self.kind == "frontend"` 返回 `"extract"` 否则 `"file"`）
- `ProjectInput` 新增 `#[serde(default = "default_source_type")] pub source_type: String`（默认 `"source"`）与 `#[serde(default)] pub deploy_mode: String`。
- `DeployProfile` 新增 `pub strip_root: bool`；`ProfileInput` 新增 `#[serde(default = "default_true")] pub strip_root: bool`。
- 新增结构体：
  - `PackageInspectResult`（字段按规格 §3.1 定义，`#[derive(Debug, Clone, Serialize)]`）
  - `DeployOptions`（`skip_build: bool`、`package_override: Option<String>`，`#[derive(Debug, Clone, Default, Deserialize)]`）

在 `deploypilot/src-tauri/src/store.rs` 中：
- `init` 建表与迁移数组追加 `ALTER TABLE project ADD COLUMN source_type TEXT NOT NULL DEFAULT 'source'`、`ALTER TABLE project ADD COLUMN deploy_mode TEXT NOT NULL DEFAULT ''`、`ALTER TABLE deploy_profile ADD COLUMN strip_root INTEGER NOT NULL DEFAULT 1`（同时补齐 `deploy_profile_new` 迁移路径的 `strip_root` 列）。
- 更新 `PROJECT_COLS`、`row_to_project`、`save_project`、`clone_project`（复制 `source_type`、`deploy_mode` 及 `deploy_profile.strip_root`）、`get_profile`、`save_profile`、`list_profiles_by_project`。
- 同步修复 `commands.rs:317` 构造 `ProfileInput` 时补充 `strip_root: profile.strip_root`。

- [ ] **步骤 4：运行测试验证通过**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml store::tests`
预期：PASS（所有 `store::tests` 通过，包括老测试与 2 个新测试）。

- [ ] **步骤 5：Commit**

```bash
cd deploypilot
git add src-tauri/src/model.rs src-tauri/src/store.rs src-tauri/src/commands.rs
git commit -m "feat: 扩展项目与部署配置模型支持成品包直传与单层目录剥离"
```

---

### 任务 2：成品包探测与本地产物准备模块（`package.rs`）

**文件：**
- 创建：`deploypilot/src-tauri/src/package.rs`
- 修改：`deploypilot/src-tauri/src/lib.rs`

**接口定义（供任务 3、4 复用）：**
- `pub enum ArchiveKind { Zip, TarGz }`
- `pub enum PreparedDeployKind { Extract { archive_kind: ArchiveKind }, File { target_name: String } }`
- `pub struct PreparedArtifact { pub local_file: PathBuf, pub upload_name: String, pub display_name: String, pub size_bytes: u64, pub deploy_kind: PreparedDeployKind }`
- `pub fn validate_safe_filename(name: &str) -> Result<(), String>`
- `pub fn inspect_package(path: &str) -> Result<PackageInspectResult, String>`
- `pub fn validate_prepare(project: &Project, options: &DeployOptions) -> Result<bool, String>`（校验前置路径存在性，并返回是否处于成品包直传模式 `direct_package`）
- `pub fn prepare_artifact(project: &Project, profile: &DeployProfile, options: &DeployOptions, tmp_dir: &Path) -> Result<PreparedArtifact, String>`
- `pub fn zip_dir(src: &Path, dest: &Path) -> Result<u64, String>`

- [ ] **步骤 1：创建 `src-tauri/src/package.rs` 骨架与失败单元测试**

在 `deploypilot/src-tauri/src/lib.rs` 导出 `pub mod package;`。创建 `deploypilot/src-tauri/src/package.rs`，先编写以下单元测试（含「审查重点」第 1、2、4 项测试）：

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn mk_project(source_type: &str, kind: &str, deploy_mode: &str, local_path: &str, artifact_path: &str) -> Project {
        Project {
            id: 1, name: "demo".into(), kind: kind.into(),
            source_type: source_type.into(), deploy_mode: deploy_mode.into(),
            local_path: local_path.into(), build_command: "".into(),
            artifact_path: artifact_path.into(), pre_build_command: None,
            created_at: "".into(),
        }
    }

    fn mk_profile(jar_name: &str) -> DeployProfile {
        DeployProfile {
            project_id: 1, server_id: 1, env_name: "default".into(),
            remote_dir: "/opt/demo".into(), site_dir: "current".into(),
            jar_name: jar_name.into(), restart_command: "".into(),
            health_check_url: "".into(), backup_keep: 3, is_prod: false, strip_root: true,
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

        // extract 模式误选 .jar
        let p_extract = mk_project("package", "frontend", "extract", "", &jar.to_string_lossy());
        let err = prepare_artifact(&p_extract, &mk_profile(""), &DeployOptions::default(), &tmp).unwrap_err();
        assert!(err.contains("单文件替换"), "unexpected: {err}");

        // file 模式误选目录
        let p_file_dir = mk_project("package", "package", "file", "", &dir.join("static_dir").to_string_lossy());
        let err = prepare_artifact(&p_file_dir, &mk_profile(""), &DeployOptions::default(), &tmp).unwrap_err();
        assert!(err.contains("解压覆盖目录"), "unexpected: {err}");

        // file 模式留空目标名且本地包含中文/空格
        let p_unsafe = mk_project("package", "java", "file", "", &cn_jar.to_string_lossy());
        let err = prepare_artifact(&p_unsafe, &mk_profile(""), &DeployOptions::default(), &tmp).unwrap_err();
        assert!(err.contains("远程目标文件名"), "unexpected: {err}");

        // 但若在 profile 指定了安全英文目标名，则允许通过
        let ok = prepare_artifact(&p_unsafe, &mk_profile("order.jar"), &DeployOptions::default(), &tmp).unwrap();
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

        // 已有 .zip 直接透传且上传名规范为 bundle.zip
        let p_zip = mk_project("package", "frontend", "extract", "", &zip_f.to_string_lossy());
        let a = prepare_artifact(&p_zip, &mk_profile(""), &DeployOptions::default(), &tmp).unwrap();
        assert_eq!(a.local_file, zip_f);
        assert_eq!(a.upload_name, "bundle.zip");

        // 已有 .tar.gz 直接透传且上传名规范为 bundle.tar.gz
        let p_tgz = mk_project("package", "package", "extract", "", &tgz_f.to_string_lossy());
        let b = prepare_artifact(&p_tgz, &mk_profile(""), &DeployOptions::default(), &tmp).unwrap();
        assert_eq!(b.local_file, tgz_f);
        assert_eq!(b.upload_name, "bundle.tar.gz");

        // 目录被压缩到 tmp/bundle.zip
        let p_dir = mk_project("package", "frontend", "extract", "", &dir.join("dist").to_string_lossy());
        let c = prepare_artifact(&p_dir, &mk_profile(""), &DeployOptions::default(), &tmp).unwrap();
        assert_eq!(c.local_file, tmp.join("bundle.zip"));
        assert!(c.size_bytes > 0);

        // 源码项目传入 package_override 时优先使用临时包并判定为直传模式
        let p_src = mk_project("source", "frontend", "extract", "Z:\\not-exist", "dist");
        let opts = DeployOptions { skip_build: false, package_override: Some(zip_f.to_string_lossy().into()) };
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
}
```

- [ ] **步骤 2：运行测试验证失败**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml package::tests`
预期：FAIL（函数未实现）。

- [ ] **步骤 3：实现 `src-tauri/src/package.rs`**

按规格 §3.1、§3.2、§3.3 实现：
- `validate_safe_filename(name: &str) -> Result<(), String>`：禁止空串、`.`、`..`、以及非 `is_ascii_alphanumeric() | '.' | '_' | '-'` 字符。
- `inspect_package(path: &str) -> Result<PackageInspectResult, String>`：
  - 若路径不存在返回 `exists: false` 而非直接失败（便于前端显示「默认包已不存在」的红色提示）；
  - 目录递归统计字节大小设置遍历上限 `MAX_WALK_ENTRIES = 20_000` 防止大目录卡顿；
  - 大小写不敏感匹配 `.tar.gz` / `.tgz` / `.zip` / `.jar` / `.war`，并正确剥离双扩展名 `.tar.gz` 生成 `suggested_project_name`。
- `prepare_artifact(...)`：
  - 支持 `options.package_override` 覆盖路径、`project.is_package_source()` 直接使用绝对路径、源码项目使用 `local_dir.join(&project.artifact_path)` 或 `glob`（保持 `sources`/`javadoc`/`original`/`.plain.jar` 过滤并按修改时间取最新）；
  - `extract` 分支：目录走 `zip_dir` → `tmp_dir/bundle.zip`；`.zip` 直接透传为 `bundle.zip`；`.tar.gz` / `.tgz` 直接透传为 `bundle.tar.gz`；其他文件报错；
  - `file` 分支：拒绝目录；目标名优先 `profile.jar_name.trim()`，为空则取本地文件名并经 `validate_safe_filename` 校验（不通过返回规格 §3.3 指定报错文案）。
- `zip_dir` 从 `pipeline.rs` 迁入本模块（或保留复用）。

- [ ] **步骤 4：运行测试验证通过**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml package::tests`
预期：PASS（4 个测试全部通过）。

- [ ] **步骤 5：Commit**

```bash
cd deploypilot
git add src-tauri/src/package.rs src-tauri/src/lib.rs
git commit -m "feat: 新增成品包探测、形态校验与产物准备模块"
```

---

### 任务 3：远程部署与回滚脚本升级（`scripts.rs`）

**文件：**
- 修改：`deploypilot/src-tauri/src/scripts.rs`
- 修改：`deploypilot/src-tauri/src/pipeline.rs:534`（仅同步新签名调用点，确保任务 3 独立编译通过）

**接口变更：**
- `pub fn deploy_script(project: &Project, profile: &DeployProfile, ts: &str, upload_name: &str, deploy_kind: &PreparedDeployKind) -> String`
- `pub fn rollback_script(project: &Project, profile: &DeployProfile, backup_ts: Option<&str>) -> String`

- [ ] **步骤 1：编写失败的脚本生成单元测试**

在 `deploypilot/src-tauri/src/scripts.rs` 底部新增 `#[cfg(test)] mod tests`，覆盖规格 §4.1、§4.2 及「审查重点」第 3 项：

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::{ArchiveKind, PreparedDeployKind};

    fn mk_project(kind: &str, deploy_mode: &str) -> Project {
        Project {
            id: 1, name: "demo".into(), kind: kind.into(),
            source_type: "package".into(), deploy_mode: deploy_mode.into(),
            local_path: "".into(), build_command: "".into(),
            artifact_path: "".into(), pre_build_command: None, created_at: "".into(),
        }
    }

    fn mk_profile(jar_name: &str, strip_root: bool) -> DeployProfile {
        DeployProfile {
            project_id: 1, server_id: 1, env_name: "default".into(),
            remote_dir: "/opt/app".into(), site_dir: "current".into(),
            jar_name: jar_name.into(), restart_command: "systemctl restart demo".into(),
            health_check_url: "".into(), backup_keep: 3, is_prod: false, strip_root,
        }
    }

    #[test]
    fn extract_zip_with_strip_root_and_python_fallback() {
        let s = deploy_script(
            &mk_project("frontend", "extract"),
            &mk_profile("", true),
            "20261211_120000",
            "bundle.zip",
            &PreparedDeployKind::Extract { archive_kind: ArchiveKind::Zip },
        );
        assert!(s.contains("command -v unzip"));
        assert!(s.contains("python3 -m zipfile -e"));
        assert!(s.contains("__MACOSX"));
        assert!(s.contains("*.tar.gz"));
        assert!(s.contains("DEPLOY_OK"));
    }

    #[test]
    fn extract_targz_without_strip_root() {
        let s = deploy_script(
            &mk_project("package", "extract"),
            &mk_profile("", false),
            "20261211_120000",
            "bundle.tar.gz",
            &PreparedDeployKind::Extract { archive_kind: ArchiveKind::TarGz },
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
            &PreparedDeployKind::File { target_name: "order.jar".into() },
        );
        assert!(s.contains("order.jar.$TS.bak") || s.contains("${TARGET}.$TS.bak"));
        assert!(s.contains("chmod +x"));
        assert!(s.contains("DEPLOY_OK"));
    }

    #[test]
    fn file_rollback_supports_legacy_and_empty_target() {
        // 指定目标名时同时支持新备份格式与老格式 app_<ts>.jar 兜底
        let s_named = rollback_script(
            &mk_project("java", "file"),
            &mk_profile("app.jar", true),
            Some("20261120_100000"),
        );
        assert!(s_named.contains("app_20261120_100000.jar") || s_named.contains("app_${TS}.jar"));
        assert!(s_named.contains("NO_BACKUP"));
        assert!(s_named.contains("DEPLOY_OK"));

        // 留空 jar_name 时支持从 .backups/*.bak 剥离时间戳后缀还原目标文件名
        let s_empty = rollback_script(
            &mk_project("package", "file"),
            &mk_profile("", true),
            None,
        );
        assert!(s_empty.contains("NO_BACKUP"));
        assert!(s_empty.contains(".bak"));
        assert!(s_empty.contains("DEPLOY_OK"));
    }
}
```

- [ ] **步骤 2：运行测试验证失败**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml scripts::tests`
预期：FAIL（签名不匹配）。

- [ ] **步骤 3：实现新版 `scripts.rs`**

按规格 §4.1、§4.2 更新 `deploypilot/src-tauri/src/scripts.rs`：
- `extract` 部署：
  - 备份旧 `$APP_DIR/$SITE` 到 `$APP_DIR/.backups/$TS.tar.gz`，清理仅作用于 `.backups/*.tar.gz`；
  - `ArchiveKind::Zip` 生成 `if command -v unzip >/dev/null 2>&1; then unzip -q ...; elif command -v python3 >/dev/null 2>&1; then python3 -m zipfile -e ...; else echo "服务器未安装 unzip 或 python3，无法解压 zip 包" >&2; exit 1; fi`；
  - `ArchiveKind::TarGz` 使用 `tar -xzf ... -C "$RAW"`；
  - `profile.strip_root == true` 时清理 `$RAW/__MACOSX`，统计 `$RAW` 下 `find "$RAW" -mindepth 1 -maxdepth 1` 条目数，若等于 1 且为目录则赋值 `SRC_DIR="$SINGLE_DIR"`，否则 `SRC_DIR="$RAW"`；
  - 原子替换 `$SITE` 并执行 `restart_block`。
- `file` 部署：
  - 使用安全变量 `TARGET=<q(target_name)>` 与 `UPLOAD=<q(upload_name)>`；
  - 备份至 `$APP_DIR/.backups/${TARGET}.$TS.bak`，仅清理 `${TARGET}.*.bak` 保留 `backup_keep` 份；
  - 若 `[ -x "$APP_DIR/$TARGET" ]` 对新文件 `chmod +x`，原子 `mv -f` 替换并执行 `restart_block`。
- `rollback_script` 按 `project.effective_deploy_mode()` 分发：
  - `extract`：匹配 `$TS.tar.gz` 或最新 `*.tar.gz` 恢复；
  - `file`：完整实现规格 §4.2 的 `jar_name` 非空 / 留空两支逻辑与 `app_${TS}.jar` / `app_*.jar` 向下兼容兜底，并保留可执行权限。
- 同步在 `pipeline.rs:534` 处暂时适配调用参数（或在任务 4 一并收口；若任务 3 单独编译需先传兼容占位以让 `cargo test` 通过，更简洁的做法是先把 `pipeline.rs:534` 临时对齐或直接推进任务 4 前保证 `cargo test` 绿）。

- [ ] **步骤 4：运行测试验证通过**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml scripts::tests`
预期：PASS（4 个脚本测试全部通过）。

- [ ] **步骤 5：Commit**

```bash
cd deploypilot
git add src-tauri/src/scripts.rs src-tauri/src/pipeline.rs
git commit -m "feat: 升级远程部署与回滚脚本支持多格式压缩包、目录剥离与单文件隔离备份"
```

---

### 任务 4：流水线接入、Tauri IPC 命令与 CLI / MCP 同步

**文件：**
- 修改：`deploypilot/src-tauri/src/pipeline.rs`
- 修改：`deploypilot/src-tauri/src/commands.rs`
- 修改：`deploypilot/src-tauri/src/main.rs`
- 修改：`deploypilot/src-tauri/src/mcp.rs`
- 修改：`deploypilot/yunsuo-cli/src/main.rs`

- [ ] **步骤 1：编写 `commands` / `mcp` 校验与选项测试**

在 `deploypilot/src-tauri/src/commands.rs` 新增 `#[cfg(test)] mod tests` 覆盖 `validate_profile_input`（抽取 `save_profile` 的纯校验逻辑以便单测）：
- 允许空 `jar_name`、允许 `app.war` / `my-bin`、拒绝 `../evil` 与 `含空格.jar`；
- 校验 `site_dir` 安全字符不变。

- [ ] **步骤 2：运行测试验证失败**

运行：`cargo test --manifest-path deploypilot/src-tauri/Cargo.toml commands::tests`
预期：FAIL（`validate_profile_input` 尚未定义）。

- [ ] **步骤 3：改造 `pipeline.rs`、`commands.rs`、`main.rs`、`mcp.rs` 与 `yunsuo-cli/src/main.rs`**

1. **`pipeline.rs`**：
   - `run` 与 `run_headless` 增加参数 `options: DeployOptions`；
   - `run_inner` 按规格 §3.2 判定 `direct_package` / `skip_build`：
     - `prepare`：直传模式校验包路径非空且存在，源码模式校验 `local_dir.is_dir()`；
     - `build`：直传模式或 `skip_build` 时跳过构建，输出对应中文日志并发送 `step("build", "done", Some(...))`；
     - `package`：在 `spawn_blocking` 中调用 `package::prepare_artifact`，输出定位/打包日志（原文件名与大小）；
     - `deploy`：将 `PreparedArtifact` 的 `upload_name` 和 `deploy_kind` 传入 `scripts::deploy_script`。
   - 删除 `pipeline.rs` 底部重复的 `zip_dir`（已迁入 `package.rs`）。
2. **`commands.rs` 与 `main.rs`**：
   - 抽出 `validate_profile_input(input: ProfileInput) -> Result<ProfileInput, String>`，在 `save_profile` 中调用：保留 `site_dir` 校验；`jar_name` 留空直接通过，非空调用 `package::validate_safe_filename`。
   - `start_deploy` 新增参数 `options: Option<DeployOptions>`（取消 `project.kind == "java" && restart_command.is_empty()` 的硬拦截），透传 `options.unwrap_or_default()` 给 `pipeline::run`。
   - 新增 `#[tauri::command] pub fn inspect_package(path: String) -> Result<PackageInspectResult, String>`，并在 `main.rs` 的 `invoke_handler!` 注册 `commands::inspect_package`。
3. **`mcp.rs` 与 `yunsuo-cli/src/main.rs`**：
   - `HeadlessContext::deploy` 新增 `options: DeployOptions` 参数，透传给 `pipeline::run_headless`；
   - MCP `deploy` 工具 schema 增加 `skip_build`（boolean）与 `package_path`（string），并在 `handle_tool_call` 中解析构造 `DeployOptions`；
   - `yunsuo-cli` 的 `deploy` 子命令解析 `--skip-build` 与 `--package <路径>`，更新 `print_help()` 文本。

- [ ] **步骤 4：全量 Rust 测试与 CLI 编译验证**

运行：
- `cargo test --manifest-path deploypilot/src-tauri/Cargo.toml`
- `cargo check --manifest-path deploypilot/yunsuo-cli/Cargo.toml --target-dir deploypilot/src-tauri/target`
预期：全部测试 PASS，无编译错误。

- [ ] **步骤 5：Commit**

```bash
cd deploypilot
git add src-tauri/src/pipeline.rs src-tauri/src/commands.rs src-tauri/src/main.rs src-tauri/src/mcp.rs yunsuo-cli/src/main.rs
git commit -m "feat: 流水线、Tauri IPC 与 CLI/MCP 接入成品包直传及跳过构建能力"
```

---

### 任务 5：前端 IPC、Mock、侧边栏与三类核心弹窗升级

**文件：**
- 修改：`deploypilot/src/ipc/types.ts`
- 修改：`deploypilot/src/ipc/index.ts`
- 修改：`deploypilot/src/components/Sidebar.vue`
- 修改：`deploypilot/src/components/ProjectModal.vue`
- 修改：`deploypilot/src/components/ProfileModal.vue`
- 修改：`deploypilot/src/components/ConfirmDeployModal.vue`

- [ ] **步骤 1：更新前端类型与 IPC 封装（含浏览器 Mock）**

- `src/ipc/types.ts`：
  - `Project` / `ProjectInput`：`type` 扩展为 `"frontend" | "java" | "package"`；新增 `source_type: "source" | "package"`、`deploy_mode: "extract" | "file" | ""`；提供辅助函数 `effectiveDeployMode(p: Pick<Project, "type" | "deploy_mode">): "extract" | "file"`（或在共用位置提供，避免多组件重复判断）。
  - `DeployProfile` 新增 `strip_root: boolean`。
  - 新增 `PackageInspectResult`、`DeployOptions` 类型。
- `src/ipc/index.ts`：
  - 新增 `pickFile()`（Tauri 使用 `@tauri-apps/plugin-dialog` 的 `open({ directory: false, multiple: false })`，浏览器降级 `window.prompt`）；
  - 新增 `onFileDrop(cb: (ev: { kind: "over" | "drop" | "leave"; paths: string[] }) => void): Promise<() => void>`（Tauri 封装 `getCurrentWebview().onDragDropEvent`，浏览器返回空取消函数）；
  - 新增 `api.inspectPackage(path: string)`，更新 `api.startDeploy(projectId, serverId, envName, remoteDir, options?: DeployOptions)`；
  - `mockApi` 同步补齐 `source_type`、`deploy_mode`、`strip_root`、新增一条成品包 mock 项目、`inspect_package` 模拟、以及 `start_deploy` 在 `skipBuild` / `packageOverride` 或成品包项目时跳过构建步骤的完整事件流模拟。

- [ ] **步骤 2：升级 `Sidebar.vue`、`ProjectModal.vue`、`ProfileModal.vue`、`ConfirmDeployModal.vue`**

- `Sidebar.vue`：为 `p.type === "package"`（或通用包）提供专属包裹 SVG 图标。
- `ProjectModal.vue`：
  - 顶部新增「项目来源」分段按钮：「源码构建」 / 「成品包直传」；
  - 「成品包直传」隐藏源码路径/构建命令/构建前钩子，展示：成品包路径（可选，带「选文件…」「选文件夹…」按钮，选定后调 `api.inspectPackage` 自动填充空白项目名、分类与部署方式并展示识别摘要）、项目名称（必填）、分类（前端 / Java / 通用包）、部署方式（解压覆盖目录 / 单文件替换）；
  - 保存校验：源码模式要求 `name` + `local_path` + `build_command` + `artifact_path`；成品包模式仅要求 `name` 非空（`artifact_path` 允许留空）；克隆模式完整透传 `source_type` 与 `deploy_mode`。
- `ProfileModal.vue`：
  - 根据 `effectiveDeployMode(props.project)` 切换表单：
    - `extract`：显示 `site_dir` 与「自动剥离单层顶层目录（`strip_root`）」toggle 开关；
    - `file`：显示「远程目标文件名（留空则沿用本地包原名）」；
  - 移除对 Java `restart_command` 留空的硬性阻断，改为留空时显示温和提示文字（新建 Java 配置仍默认预填 `systemctl restart` 模板）。
- `ConfirmDeployModal.vue`：
  - 接收可选属性 `skipBuild?: boolean`、`packageLabel?: string`、`packageTargetName?: string`；
  - 成品包直传或跳过构建时将「构建命令」替换为「待发成品包」与「部署方式」，「部署位置」按 `effectiveDeployMode` 准确拼接 `remote_dir/site_dir` 或 `remote_dir/<jar_name || packageTargetName || 原文件名>`。

- [ ] **步骤 3：运行前端类型检查与构建验证**

运行：`npm --prefix deploypilot run build`
预期：`vue-tsc --noEmit && vite build` 零错误通过。

- [ ] **步骤 4：Commit**

```bash
cd deploypilot
git add src/ipc/types.ts src/ipc/index.ts src/components/Sidebar.vue src/components/ProjectModal.vue src/components/ProfileModal.vue src/components/ConfirmDeployModal.vue
git commit -m "feat: 前端 IPC、侧边栏及项目/部署配置/生产确认弹窗支持成品包模式"
```

---

### 任务 6：项目部署页（拖放换包 / 跳过构建 / 4 步精简步骤条）与全量验收

**文件：**
- 修改：`deploypilot/src/views/ProjectView.vue`
- 修改：`deploypilot/src/styles/base.css`

- [ ] **步骤 1：实现 `ProjectView.vue` 成品包交互、原生文件拖放与源码跳过构建**

在 `deploypilot/src/views/ProjectView.vue` 中（注意组件已由 `App.vue` 通过 `:key="store.view.id"` 按项目隔离挂载，确保临时选包和跳过构建不跨项目泄漏）：
- **状态与探测**：
  - 维护 `packageOverride = ref<string | null>(null)`、`skipBuild = ref(false)`、`pkgInfo = ref<PackageInspectResult | null>(null)`、`dragOver = ref(false)`；
  - `effectivePackagePath` 计算最终包路径（`packageOverride` 优先，其次成品包项目的 `project.artifact_path`）；路径变更时自动调用 `api.inspectPackage` 刷新包名、格式、大小与修改时间。
- **成品包项目视图**：
  - 页头显示类型徽标 + 「成品包」徽标，副标题展示默认包路径或「未固定默认包 · 每次发版时选择或拖入」；
  - 目标卡片内渲染「待部署成品包」区域：展示包名、格式标签、大小、修改时间、来源徽标（默认包 / 本次临时包），提供「选文件…」「选目录…」按钮；存在临时包时提供「设为默认」（调用 `api.saveProject` 更新默认 `artifact_path` 并刷新）与「恢复默认」按钮；若包不存在显示红色醒目提示；
  - 挂载时订阅 `onFileDrop`（卸载时注销）：拖入窗口显示拖拽高亮提示框，放下文件/目录时自动写入 `packageOverride`（运行中时忽略拖放）；
  - `uiSteps` 针对成品包项目精简为 4 步：`产物准备` / `上传服务器` / `远程部署` / `健康检查`；
  - 既无有效包路径或包不存在时禁用「一键部署」按钮。
- **源码项目视图**：
  - 保留 5 步步骤条；在元信息区增加「跳过构建（直接部署已有产物）」复选框与「临时选包…」按钮；选入临时包后展示临时包信息条（含「清除」按钮恢复源码构建），并同样支持窗口拖拽临时包。
- **发起部署与确认弹窗**：
  - `doStart` 将 `{ skip_build: skipBuild.value, package_override: packageOverride.value }` 传给 `api.startDeploy`；
  - 向 `ConfirmDeployModal` 传入 `skipBuild`、`packageLabel` 与 `packageTargetName`。
- 在 `deploypilot/src/styles/base.css` 中补充成品包条、拖拽高亮层及复选框的基础样式，保持深色/浅色双主题变量一致。

- [ ] **步骤 2：全量自动化验证（前端构建 + Rust 测试 + CLI 编译）**

运行：
1. `npm --prefix deploypilot run build`
2. `cargo test --manifest-path deploypilot/src-tauri/Cargo.toml`
3. `cargo check --manifest-path deploypilot/yunsuo-cli/Cargo.toml --target-dir deploypilot/src-tauri/target`
预期：三项全部以退出码 0 通过，零报错零未处理的 TS 类型错误。

- [ ] **步骤 3：Commit**

```bash
cd deploypilot
git add src/views/ProjectView.vue src/styles/base.css
git commit -m "feat: 项目部署页支持成品包拖放换包、一键设为默认与源码跳过构建"
```
