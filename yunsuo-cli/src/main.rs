//! 云梭（YunSuo）命令行工具与 MCP Server 入口。
//! 与桌面端共享本地数据库和系统凭据保险箱，支持脚本调用及 Cursor / Claude Code 等 AI Agent 接入。

use deploypilot_lib::default_data_dir;
use deploypilot_lib::mcp::HeadlessContext;
use deploypilot_lib::model::DeployOptions;
use std::path::PathBuf;

fn print_help() {
    println!(
        r#"云梭（YunSuo）CLI & MCP Server v{}

用法:
  yunsuo-cli [--data-dir <目录>] <子命令> [选项]

子命令:
  mcp                                启动标准 stdio MCP Server（供 Cursor / Claude Code 调用）
  list-projects                      列出已配置的项目
  list-servers                       列出已配置的服务器（不含敏感凭据）
  list-envs --project <ID|名称>       列出指定项目已配置的部署环境
  deploy --project <ID|名称> [--server <ID|名称>] [--env <环境>] [--skip-build] [--package <路径>] [--confirm-prod]
                                     执行部署流水线（支持源码跳过构建或指定成品包直传）
  rollback --project <ID|名称> [--server <ID|名称>] [--env <环境>] [--backup <时间戳>] [--confirm-prod]
                                     回滚到最近或指定备份版本
  history [--project <ID|名称>] [--limit <条数>]
                                     查看最近部署/回滚历史

通用选项:
  --data-dir <目录>                  覆盖默认数据目录（也可用 YUNSUO_DATA_DIR 环境变量）
  -h, --help                         显示帮助信息
  -v, --version                      显示版本号"#,
        env!("CARGO_PKG_VERSION")
    );
}

fn take_opt(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

#[tokio::main]
async fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args.is_empty() || has_flag(&raw_args, "-h") || has_flag(&raw_args, "--help") {
        print_help();
        return;
    }
    if has_flag(&raw_args, "-v") || has_flag(&raw_args, "--version") {
        println!("yunsuo-cli {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let data_dir = match take_opt(&raw_args, "--data-dir") {
        Some(dir) => PathBuf::from(dir),
        None => match default_data_dir() {
            Ok(d) => d,
            Err(e) => {
                eprintln!("错误: {e}");
                std::process::exit(1);
            }
        },
    };

    // 找到第一个非选项参数作为子命令（跳过 --data-dir 及其值）
    let mut subcommand: Option<&str> = None;
    let mut i = 0;
    while i < raw_args.len() {
        if raw_args[i] == "--data-dir" {
            i += 2;
            continue;
        }
        if !raw_args[i].starts_with('-') {
            subcommand = Some(raw_args[i].as_str());
            break;
        }
        i += 1;
    }

    let Some(cmd) = subcommand else {
        print_help();
        std::process::exit(1);
    };

    let ctx = match HeadlessContext::open(data_dir) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("初始化失败: {e}");
            std::process::exit(1);
        }
    };

    let exit_code = match cmd {
        "mcp" => match deploypilot_lib::mcp::run_mcp_stdio(ctx).await {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("MCP Server 异常退出: {e}");
                1
            }
        },
        "list-projects" => print_json(ctx.list_projects()),
        "list-servers" => print_json(ctx.list_servers()),
        "list-envs" => {
            let project = take_opt(&raw_args, "--project").unwrap_or_default();
            print_json(ctx.list_project_environments(&project))
        }
        "deploy" => {
            let project = take_opt(&raw_args, "--project").unwrap_or_default();
            let server = take_opt(&raw_args, "--server");
            let env = take_opt(&raw_args, "--env");
            let confirm_prod = has_flag(&raw_args, "--confirm-prod");
            let options = DeployOptions {
                skip_build: has_flag(&raw_args, "--skip-build"),
                package_override: take_opt(&raw_args, "--package"),
            };
            match ctx
                .deploy(&project, server.as_deref(), env.as_deref(), confirm_prod, options)
                .await
            {
                Ok(report) => {
                    let ok = report.ok;
                    let _ = print_json(Ok(report));
                    if ok { 0 } else { 2 }
                }
                Err(e) => {
                    eprintln!("部署失败: {e}");
                    1
                }
            }
        }
        "rollback" => {
            let project = take_opt(&raw_args, "--project").unwrap_or_default();
            let server = take_opt(&raw_args, "--server");
            let env = take_opt(&raw_args, "--env");
            let backup = take_opt(&raw_args, "--backup");
            let confirm_prod = has_flag(&raw_args, "--confirm-prod");
            match ctx
                .rollback(
                    &project,
                    server.as_deref(),
                    env.as_deref(),
                    backup,
                    confirm_prod,
                )
                .await
            {
                Ok(report) => {
                    let ok = report.ok;
                    let _ = print_json(Ok(report));
                    if ok { 0 } else { 2 }
                }
                Err(e) => {
                    eprintln!("回滚失败: {e}");
                    1
                }
            }
        }
        "history" => {
            let project = take_opt(&raw_args, "--project");
            let limit = take_opt(&raw_args, "--limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(10);
            print_json(ctx.list_history(project.as_deref(), limit))
        }
        other => {
            eprintln!("未知子命令: {other}\n");
            print_help();
            1
        }
    };

    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}

fn print_json<T: serde::Serialize>(res: Result<T, String>) -> i32 {
    match res {
        Ok(val) => match serde_json::to_string_pretty(&val) {
            Ok(s) => {
                println!("{s}");
                0
            }
            Err(e) => {
                eprintln!("序列化结果失败: {e}");
                1
            }
        },
        Err(e) => {
            eprintln!("错误: {e}");
            1
        }
    }
}
