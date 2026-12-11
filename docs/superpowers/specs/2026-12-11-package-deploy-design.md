# 成品包直传与免构建部署 设计规格

日期：2026-12-11
状态：已经用户逐节批准
范围：deploypilot（云梭）子模块 A（成品包直传 / 源码跳过构建部署）

## 1. 背景与目标

云梭现有部署流程强依赖「本地源码目录 + 构建命令 + 相对产物路径」。在实际发版中存在两类高频痛点：

1. **无源码仅有成品包**：运维或开发者手上只有同事/外包/CI 产出的现成包（如 `.jar`、`.war`、`dist.zip`、`dist` 目录、`.tar.gz`、二进制文件等），没有本地源码仓库，也不需要执行构建命令。
2. **有源码但无需重复构建**：源码项目在本地刚刚编译/打包过，本次发版只想直接上传已有产物（或临时指定一个本地包），跳过耗时的 `mvn package` / `npm run build`。

本规格实现统一、向后兼容的双模式能力：

- **项目支持双来源模式**：`source`（源码构建，现有项目默认）与 `package`（成品包直传，免填源码目录和构建命令）。
- **成品包格式全覆盖**：支持前端静态包（本地目录 / `.zip` / `.tar.gz` / `.tgz` 解压覆盖）、Java 服务包（`.jar` / `.war` 单文件原子替换）以及通用单文件 / 通用压缩包。
- **双入口交互**：成品包项目在部署页支持展示包信息、点击换包、窗口拖拽新包并一键设为默认；源码项目在部署页支持勾选「跳过构建」或临时指定本地包发版。
- **全链路复用**：同时兼容 SSH 与宝塔 API 双传输通道，完整复用自动备份、原子替换、一键回滚、健康检查、生产二次确认、部署历史与 CLI / MCP Server。

明确不做（范围外）：服务器进程监控（子模块 B）、远程服务日志查看（子模块 C）、远程成品包仓库管理、增量 rsync 文件同步。

## 2. 数据模型与向后兼容迁移

### 2.1 `project` 表新增列

沿用 `store.rs` 现有忽略式 `ALTER TABLE` 迁移模式，对老库零破坏：

| 列 | 类型 | 默认值 | 说明 |
|---|---|---|---|
| `source_type` | `TEXT NOT NULL` | `'source'` | 项目来源：`source`（源码构建） \| `package`（成品包直传） |
| `deploy_mode` | `TEXT NOT NULL` | `''` | 远程部署模式：`extract`（解压覆盖目录） \| `file`（单文件原子替换）；空值按 `kind` 自动兜底 |

同步调整与兼容约定：

- `kind`（前端 JSON 字段名 `type`）取值扩展为 `frontend` \| `java` \| `package`（`package` 用于通用成品包）。
- `Project::effective_deploy_mode(&self) -> &str` 统一计算生效模式：
  - `deploy_mode == "extract"` → `"extract"`
  - `deploy_mode == "file"` → `"file"`
  - 其他（老数据空串）→ `if kind == "frontend" { "extract" } else { "file" }`
- `Project::is_package_source(&self) -> bool`：`source_type == "package"`。
- 不同 `source_type` 下字段语义：
  - **`source`（源码项目）**：沿用原有语义（`local_path` 为源码目录、`build_command` 为构建命令、`artifact_path` 为相对产物目录或 glob 模式、`pre_build_command` 可选）。
  - **`package`（成品包项目）**：`local_path` 存空串 `""`、`build_command` 存空串 `""`、`pre_build_command` 为 `None`；`artifact_path` 存默认成品包的**本地绝对路径**（可指向文件或目录，也允许留空表示“每次部署前临时选包/拖入”）。

### 2.2 `deploy_profile` 表新增列与校验调整

| 列 | 类型 | 默认值 | 说明 |
|---|---|---|---|
| `strip_root` | `INTEGER NOT NULL` | `1` | 解压模式下是否自动剥离压缩包内唯一顶层目录（`1` = 开启，`0` = 关闭） |

校验规则与字段语义调整（`commands.rs::save_profile`）：

- `site_dir`：沿用安全字符校验（仅允许字母、数字、`. _ -`，不能为空），仅在 `extract` 模式下生效。
- `jar_name`（保留数据库列名与 JSON 字段名以保证存量数据及 CLI / MCP 兼容）：语义升级为**远程目标文件名**。
  - 允许留空（留空表示单文件部署时沿用本地成品包的原始文件名）。
  - 非空时不再强制要求 `.jar` 结尾，改为安全文件名校验：不能为 `.` 或 `..`，且仅允许 ASCII 字母、数字、`. _ -`（防止路径穿越与 shell 注入）。
- `restart_command`：取消对 Java 项目保存/启动时的空值强制拦截（支持 `.war` 热部署或仅替换配置文件/静态二进制的场景）。新建 Java 部署配置时前端仍预填默认重启命令模板；留空时在界面展示温和提示，不阻断部署。

### 2.3 模型同步清单

- Rust：`model.rs`（`Project`、`ProjectInput`、`DeployProfile`、`ProfileInput`、新增 `PackageInspectResult`、`DeployOptions`），`store.rs`（`init`、`PROJECT_COLS`、`row_to_project`、`save_project`、`clone_project`、`get_profile`、`save_profile`、`list_profiles_by_project`）。
- TypeScript：`src/ipc/types.ts` 同步增加 `source_type`、`deploy_mode`、`strip_root`、`PackageInspectResult`、`DeployOptions`。
- 反序列化兼容：`ProjectInput` 的 `source_type` 默认 `"source"`、`deploy_mode` 默认 `""`；`ProfileInput` 的 `strip_root` 默认 `true`，兼容未传新字段的旧调用方。

## 3. 成品包识别与流水线设计

### 3.1 成品包探测命令 `inspect_package(path: String) -> Result<PackageInspectResult, String>`

供前端在选包、拖入包和加载默认包元信息时调用，返回结构：

```rust
pub struct PackageInspectResult {
    pub path: String,
    pub name: String,            // 文件名或目录名
    pub exists: bool,
    pub is_dir: bool,
    pub size_bytes: u64,         // 文件大小；目录为递归累计大小（遍历上限防超大目录卡顿）
    pub modified_at: Option<String>, // 本地格式化时间 YYYY-MM-DD HH:MM:SS
    pub suggested_project_name: String, // 去扩展名后的建议项目名
    pub suggested_type: String,  // "frontend" | "java" | "package"
    pub suggested_deploy_mode: String, // "extract" | "file"
    pub format_label: String,    // 展示用格式说明，如 "JAR 包"、"ZIP 压缩包"、"静态目录"、"单文件"
}
```

自动推断规则：

- 是目录 → `suggested_type = "frontend"`，`suggested_deploy_mode = "extract"`，`format_label = "目录"`
- 后缀 `.jar` / `.war`（不区分大小写）→ `suggested_type = "java"`，`suggested_deploy_mode = "file"`，`format_label = "JAR 包" / "WAR 包"`
- 后缀 `.zip` / `.tar.gz` / `.tgz` → `suggested_type = "frontend"`（用户可切为通用包），`suggested_deploy_mode = "extract"`，`format_label = "ZIP 压缩包" / "TAR.GZ 压缩包"`
- 其他文件 → `suggested_type = "package"`，`suggested_deploy_mode = "file"`，`format_label = "单文件"`

### 3.2 流水线触发选项与 `prepare` / `build` 分支

`pipeline::run` 与 `pipeline::run_headless` 增加 `options: DeployOptions`：

```rust
#[derive(Debug, Clone, Default, Deserialize)]
pub struct DeployOptions {
    #[serde(default)]
    pub skip_build: bool,
    #[serde(default)]
    pub package_override: Option<String>,
}
```

步骤判定规则：

1. **解析本次有效包覆盖**：`override_path = options.package_override.as_deref().map(str::trim).filter(|s| !s.is_empty())`。
2. **是否以成品包直传运行**：`direct_package = project.is_package_source() || override_path.is_some()`。
3. **步骤 1（`prepare`）**：
   - 若 `direct_package`：解析包路径 `pkg_path = override_path.unwrap_or(project.artifact_path.trim())`；若为空报错「请先选择要部署的成品包文件或目录」；若路径不存在报错「成品包路径不存在: {pkg_path}」。
   - 否则（常规源码项目）：沿用现有逻辑，校验 `project.local_path` 目录存在。
4. **步骤 2（`build`）**：
   - 若 `direct_package`：跳过构建，输出日志 `▶ 成品包直传模式，跳过本地构建`，发送 `step("build", "done", Some("跳过"))`。
   - 否则若 `options.skip_build`：跳过构建，输出日志 `▶ 已开启「跳过构建」，直接使用本地现有产物`，发送 `step("build", "done", Some("已跳过"))`。
   - 否则：沿用现有 `pre_build_command` + `build_command` 流式执行逻辑。

### 3.3 步骤 3（`package`）产物准备与安全校验

根据 `effective_mode = project.effective_deploy_mode()` 分为两支：

#### 分支 A：`extract`（解压覆盖模式）

确定输入路径 `source_path`：
- `direct_package`：直接使用 `PathBuf::from(pkg_path)`。
- 源码模式：先检查 `local_dir.join(&project.artifact_path)` 是否直接存在（目录或文件）；若包含通配符或不存在，再按 `glob` 匹配取最新修改的文件或目录。

按 `source_path` 形态处理：
- **目录**：沿用 `zip_dir` 压缩到 `tmp_dir/bundle.zip`，设置 `upload_name = "bundle.zip"`、`archive_kind = "zip"`。
- **`.zip` 文件**：无需重新压缩，直接使用原文件上传，`upload_name = "bundle.zip"`、`archive_kind = "zip"`，日志记录原文件名与大小。
- **`.tar.gz` 或 `.tgz` 文件**：直接使用原文件上传，`upload_name = "bundle.tar.gz"`、`archive_kind = "tar.gz"`，日志记录原文件名与大小。
- **其他文件**（如误选 `.jar`）：标记 `package` 失败并报错「解压部署模式仅支持文件夹、.zip、.tar.gz / .tgz；若需原样部署单文件，请在项目设置中切换为「单文件替换」模式」。

#### 分支 B：`file`（单文件替换模式）

确定输入文件 `source_file`：
- `direct_package`：检查 `PathBuf::from(pkg_path)` 存在且为文件；若是目录则报错「单文件替换模式不支持部署文件夹，请改选单个文件或在项目设置中切换为「解压覆盖目录」模式」。
- 源码模式：先检查 `local_dir.join(&project.artifact_path)` 是否直接为文件；否则沿用现有 `glob` 匹配（过滤 `sources` / `javadoc` / `original` / `.plain.jar`，按修改时间取最新）。

确定远端目标文件名 `target_name`：
- 若 `profile.jar_name.trim()` 非空 → 使用 `profile.jar_name.trim()`。
- 若为空 → 取 `source_file.file_name()`，并校验为安全文件名（仅 ASCII 字母、数字、`. _ -` 且不为 `.` / `..`）；若原文件名含中文、空格或特殊字符，在上传前直接报错「本地文件名包含空格或非 ASCII 字符，请在「部署配置 → 远程目标文件名」中指定安全英文文件名（如 app.jar）」。

临时上传名 `upload_name` 直接采用已校验安全的 `target_name`。

## 4. 远程部署与回滚脚本（`scripts.rs`）

统一保持 SSH 与宝塔 API 双通道兼容，沿用 `DEPLOY_OK` / `NO_BACKUP` / `RESTART_FAILED` 哨兵协议。

### 4.1 `extract` 模式部署与回滚

- **部署参数**：`archive_kind`（`"zip"` \| `"tar.gz"`）、`upload_name`、`profile.site_dir`、`profile.strip_root`、`profile.backup_keep`、`profile.restart_command`。
- **备份**：若 `$APP_DIR/$SITE` 存在，打包为 `$APP_DIR/.backups/$TS.tar.gz`，仅按 `backup_keep` 清理多余的 `.tar.gz` 备份（不误删同目录其他类型备份）。
- **解压**：
  - `zip`：优先用 `unzip -q` 解压到 `$APP_DIR/.deploy_tmp/$TS/raw`；若服务器无 `unzip`，回退尝试 `python3 -m zipfile -e`；若两者都不可用，输出清晰中文错误提示安装 `unzip` 并以非 0 退出。
  - `tar.gz`：用 `tar -xzf` 解压到 `$APP_DIR/.deploy_tmp/$TS/raw`。
- **单层目录剥离（`strip_root == true`）**：
  - 删除解压根目录下的 `__MACOSX`（macOS 常见元数据目录）。
  - 统计 `$RAW` 下顶层条目数（含隐藏文件排除 `.` / `..`）；若恰好只有 1 个条目且该条目为目录，则令 `SRC_DIR="$SINGLE_DIR"`，否则 `SRC_DIR="$RAW"`。
- **原子替换**：删除旧 `$SITE.old` → 将现有 `$SITE` 移至 `$SITE.old` → `mv "$SRC_DIR" "$APP_DIR/$SITE"` → 清理 `.deploy_tmp/$TS` → 执行可选重启命令 → 输出 `DEPLOY_OK`。
- **回滚**：与现有前端回滚一致，从 `.backups/$TS.tar.gz`（或最新 `.tar.gz`）恢复 `$APP_DIR/$SITE` 并执行重启命令。

### 4.2 `file` 模式部署与回滚

- **目标文件名解析**：
  - 部署时传入已解析的 `target_name`；
  - 回滚时若 `profile.jar_name` 非空则用 `profile.jar_name`，若留空且能从最新备份文件名 `<target>.<ts>.bak` 推断出 `<target>` 则自动解析，否则若无匹配则报 `NO_BACKUP`。
- **备份与清理隔离**：
  - 旧文件 `$APP_DIR/$TARGET` 存在时，备份为 `$APP_DIR/.backups/${TARGET}.${TS}.bak`。
  - 备份清理仅清理当前目标文件的备份（匹配 `${TARGET}.*.bak`），保留最近 `backup_keep` 份，避免同一远程目录下多个服务互相误删备份。
- **权限保留与原子替换**：
  - 若旧 `$APP_DIR/$TARGET` 存在且具有可执行权限（`[ -x "$APP_DIR/$TARGET" ]`），先对临时目录中的新文件执行 `chmod +x`；
  - `mv -f "$APP_DIR/.deploy_tmp/$TS/$UPLOAD" "$APP_DIR/$TARGET"` → 清理 `.deploy_tmp/$TS` → 执行可选重启命令 → 输出 `DEPLOY_OK`。
- **向下兼容回滚**：
  - 当 `profile.jar_name` 非空（令 `TARGET = profile.jar_name`）：
    - 指定 `backup_ts` 时：优先查找 `.backups/${TARGET}.${TS}.bak`，不存在时兜底查找老版本格式 `.backups/app_${TS}.jar`；
    - 未指定 `backup_ts` 时：在 `.backups` 中按时间倒序优先匹配 `${TARGET}.*.bak`，未找到时兜底匹配 `app_*.jar`。
  - 当 `profile.jar_name` 留空（曾沿用原始包文件名部署）：
    - 指定 `backup_ts` 时：在 `.backups` 中查找匹配 `*.${TS}.bak` 的最新备份并剥离 `.${TS}.bak` 后缀还原 `TARGET`（找不到则兜底查 `app_${TS}.jar` 并令 `TARGET=app.jar`）；
    - 未指定 `backup_ts` 时：按时间倒序取最新 `*.[0-9]*_[0-9]*.bak` 并剥离时间戳后缀还原 `TARGET`（找不到则兜底查最新 `app_*.jar` 并令 `TARGET=app.jar`）。
  - 若仍未找到匹配备份则输出 `NO_BACKUP` 并退出；恢复后保留原目标可执行权限并执行可选重启命令。

## 5. 前端界面与交互设计

### 5.1 新增文件选择与原生拖拽能力（`src/ipc/index.ts`）

- 新增 `pickFile()`：Tauri 端调用 `@tauri-apps/plugin-dialog` 的 `open({ directory: false, multiple: false })`，浏览器调试模式降级为 `window.prompt`。
- 新增 `onFileDrop(cb)`：Tauri 端封装 `getCurrentWebview().onDragDropEvent`，监听 `over` / `drop` / `leave` 状态，将用户拖入窗口的本地绝对路径回传给当前 `ProjectView`；浏览器调试模式提供空注销函数，不影响 `npm run dev`。
- 新增 `api.inspectPackage(path)`，以及更新 `api.startDeploy(projectId, serverId, envName, remoteDir, options?)`。

### 5.2 项目弹窗（`ProjectModal.vue`）

- 顶部增加「项目来源」分段控件：**「源码构建」**（`source`） / **「成品包直传」**（`package`）；编辑已有项目时也支持查看和切换。
- **源码构建模式**：完全保持原有表单字段与交互。
- **成品包直传模式**：
  - 隐藏「项目路径」「构建命令」「构建前钩子」；
  - 显示「成品包路径（可选）」输入框 + 「选文件…」「选文件夹…」按钮；选择后自动调用 `inspectPackage`，自动填充空白的项目名、推荐的分类与部署方式，并在下方显示识别结果（如 `已识别：JAR 包 · 42.3 MB`）；
  - 「分类」提供三项：`前端` / `Java` / `通用包`；
  - 「部署方式」提供两项：`解压覆盖目录` / `单文件替换`（选包时自动匹配，允许手动切换）。
- 克隆项目时一并复制 `source_type` 与 `deploy_mode`。

### 5.3 部署配置弹窗（`ProfileModal.vue`）

- 改为依据项目的有效 `deploy_mode` 渲染差异字段，而非写死 `project.type === 'java'`：
  - **`extract` 模式**：显示「站点 / 目标子目录名（`site_dir`）」+ 「自动剥离单层顶层目录（`strip_root`）」开关 + 可选「重启命令」。
  - **`file` 模式**：显示「远程目标文件名（留空沿用本地包原名）」+ 可选「重启命令」（Java 仍预填 `systemctl restart <name>`，留空显示温和提示而非红色拦截错误）。

### 5.4 项目部署页（`ProjectView.vue`）、确认弹窗与侧边栏

- **侧边栏（`Sidebar.vue`）**：新增包裹图标用于 `type === "package"` 或成品包项目；保留前端文件夹图标与 Java 立方体图标。
- **页头（`ProjectView.vue`）**：
  - 显示类型徽标（前端 / Java / 通用包）以及成品包项目的专属「成品包」徽标；
  - 副标题在成品包模式下展示默认包路径（若未配置显示「未固定默认包 · 每次发版时选择或拖入」）。
- **成品包项目的目标卡片**：
  - 展示「待部署成品包」卡片条（含包名、大小、修改时间、来源标签「默认包 / 本次临时包」），支持直接拖拽本地文件/目录到窗口高亮放入，也提供「选文件」「选目录」按钮；
  - 当选入临时包且与默认包不同时，右侧提供「设为默认」一键保存回项目配置，以及「恢复默认」按钮；
  - 步骤条动态精简为 4 步：**「产物准备 → 上传服务器 → 远程部署 → 健康检查」**；
  - 若既无默认包也未临时选包，一键部署按钮禁用并提示先选包。
- **源码项目的目标卡片**：
  - 在底部元信息行增加复选框 **「跳过构建（直接部署已有产物）」** 及 **「临时选包…」** 快捷按钮；
  - 当选择了临时包时，清晰展示临时包条（带「清除」按钮恢复正常构建），自动跳过构建直接上传该包。
- **生产确认弹窗（`ConfirmDeployModal.vue`）**：
  - 接收当前部署方式与待发包信息；成品包直传或跳过构建时，展示「待发成品包（名称 + 大小）」「部署方式（解压覆盖 / 单文件替换）」和准确的远程目标路径（`file` 模式且 `jar_name` 留空时自动拼接实际上传包的文件名，不出现悬空斜杠），确保线上发布信息一目了然。

## 6. CLI 与 MCP Server 同步扩展

- **`yunsuo-cli deploy`**：
  - 新增 `--skip-build` 开关：源码项目跳过构建直接上传已有产物。
  - 新增 `--package <路径>` 选项：本次临时指定本地成品包文件或目录进行部署（自动跳过构建）。
  - 更新 `--help` 输出说明。
- **MCP Server（`src-tauri/src/mcp.rs`）**：
  - `deploy` 工具输入 schema 新增可选属性 `skip_build`（boolean）与 `package_path`（string）；
  - `HeadlessContext::deploy` 透传 `DeployOptions` 至 `pipeline::run_headless`；
  - `list_projects` 直接序列化更新后的 `Project`（包含 `source_type`、`deploy_mode`）；
  - 生产环境 `is_prod` 安全护栏保持不变。

## 7. 测试与验证计划

1. **Rust 单元测试（`cargo test`）**：
   - `store.rs`：旧版 `project` 与 `deploy_profile` 表的自动迁移默认值测试；成品包项目与 `strip_root` / 空 `jar_name` 的增删改查和克隆测试。
   - `pipeline.rs`（及包准备辅助函数）：`inspect_package` 对目录 / `.jar` / `.war` / `.zip` / `.tar.gz` / 通用文件的识别；形态不匹配拦截；单文件模式非安全文件名拦截；`skip_build` 与 `package_override` 路径解析测试。
   - `scripts.rs`：`extract` 模式 `.zip`（含 `unzip` 降级与 `strip_root` 开关）与 `.tar.gz` 脚本断言；`file` 模式按 `${TARGET}.${TS}.bak` 独立备份清理、保留 `+x` 权限，以及回滚兼容旧 `app_${TS}.jar` 格式的脚本断言。
2. **CLI 与类型编译验证**：
   - `cargo test --manifest-path src-tauri/Cargo.toml`
   - `cargo check --manifest-path yunsuo-cli/Cargo.toml --target-dir src-tauri/target`
   - `npm run build`（`vue-tsc --noEmit && vite build`）
3. **浏览器 Mock 调试补齐**：
   - `src/ipc/index.ts` 的 `mockApi` 同步支持 `inspect_package`、新字段和 `skip_build` / `package_override` 模拟，确保 `npm run dev` 可直接验证所有 UI 状态。
