#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;
use std::sync::Arc;

use envmgr::{desktop, mise, server, store, tasks, uv};

fn parse_web_addr() -> Result<Option<String>, String> {
    let mut args = std::env::args().skip(1);
    let mut web_addr: Option<String> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "EnvMgr — mise · uv 运行时与版本管理器\n\n用法:\n  envmgr                        启动原生桌面窗口\n  envmgr --web 127.0.0.1:8787   以本地 Web 服务模式启动（不弹出桌面窗口）\n  envmgr --version              显示版本信息"
                );
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("envmgr {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--web" | "-web" => {
                let val = args.next().ok_or_else(|| {
                    "参数 --web 需要指定监听地址（例如 127.0.0.1:8787）".to_string()
                })?;
                web_addr = Some(val);
            }
            other if other.starts_with("--web=") => {
                web_addr = Some(other.trim_start_matches("--web=").to_string());
            }
            other if other.starts_with("-web=") => {
                web_addr = Some(other.trim_start_matches("-web=").to_string());
            }
            other => {
                return Err(format!("未知参数: {other}（可使用 --help 查看帮助）"));
            }
        }
    }

    Ok(web_addr)
}

fn resolve_bind_and_display_url(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    if let Some(port) = trimmed.strip_prefix(':') {
        (
            format!("0.0.0.0:{port}"),
            format!("http://127.0.0.1:{port}"),
        )
    } else {
        (trimmed.to_string(), format!("http://{trimmed}"))
    }
}

fn main() -> ExitCode {
    let web_addr = match parse_web_addr() {
        Ok(addr) => addr,
        Err(err) => {
            eprintln!("参数解析失败: {err}");
            return ExitCode::FAILURE;
        }
    };

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("初始化异步运行时失败: {err}");
            return ExitCode::FAILURE;
        }
    };

    let mise_client = Arc::new(mise::Client::new());
    let uv_client = Arc::new(uv::Client::new());
    let st = Arc::new(store::Store::new_default());
    let tm = Arc::new(tasks::Manager::new());

    if let Some(addr) = web_addr {
        let (bind_addr, display_url) = resolve_bind_and_display_url(&addr);
        let router = server::build_router_with_options(
            Arc::new(server::AppState {
                mise_client,
                uv_client,
                store: st,
                tasks: tm,
                pick_folder: None,
            }),
            true,
            true,
        );

        let res = rt.block_on(async move {
            let listener = tokio::net::TcpListener::bind(&bind_addr)
                .await
                .map_err(|e| format!("绑定 {bind_addr} 失败: {e}"))?;
            println!("envmgr Web 模式已启动: {display_url}");
            axum::serve(listener, router)
                .await
                .map_err(|e| format!("Web 服务异常退出: {e}"))
        });

        if let Err(err) = res {
            eprintln!("启动 Web 服务失败: {err}");
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }

    if let Err(err) = desktop::run(rt.handle().clone(), mise_client, uv_client, st, tm) {
        eprintln!("启动 envmgr 桌面窗口失败: {err}");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
