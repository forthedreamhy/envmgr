use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use serde::Deserialize;
use serde_json::json;

use crate::server::{AppState, decode_json, write_error, write_json};
use crate::tasks::TaskEngine;
use crate::util::{base_name_str, clean_path_string, format_cmd, validate_arg};

pub fn uv_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/uv/overview", get(handle_uv_overview))
        .route("/api/uv/pythons", get(handle_uv_pythons))
        .route("/api/uv/folder", get(handle_uv_folder))
        .route("/api/uv/python/install", post(handle_uv_python_install))
        .route("/api/uv/python/uninstall", post(handle_uv_python_uninstall))
        .route("/api/uv/python/pin", post(handle_uv_python_pin))
        .route("/api/uv/venv", post(handle_uv_venv))
        .route("/api/uv/tool/install", post(handle_uv_tool_install))
        .route("/api/uv/tool/upgrade", post(handle_uv_tool_upgrade))
        .route("/api/uv/tool/uninstall", post(handle_uv_tool_uninstall))
        .route("/api/uv/cache/prune", post(handle_uv_cache_prune))
        .route("/api/uv/cache/clean", post(handle_uv_cache_clean))
        .route("/api/uv/clean-downloads", post(handle_uv_clean_downloads))
}

async fn handle_uv_overview(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let refresh = matches!(q.get("refresh").map(String::as_str), Some("1" | "true"));
    match tokio::time::timeout(Duration::from_secs(30), state.uv_client.overview(refresh)).await {
        Ok(resp) => write_json(StatusCode::OK, &resp),
        Err(_) => write_error(StatusCode::GATEWAY_TIMEOUT, "获取 uv 概览超时"),
    }
}

async fn handle_uv_pythons(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let all_versions = matches!(q.get("all").map(String::as_str), Some("1" | "true"));
    let dir = q.get("dir").map(|s| s.trim()).unwrap_or("");

    let res = tokio::time::timeout(
        Duration::from_secs(45),
        state.uv_client.python_catalog(all_versions, dir),
    )
    .await;

    match res {
        Ok(Ok(items)) => write_json(
            StatusCode::OK,
            &json!({
                "total": items.len(),
                "items": items,
            }),
        ),
        Ok(Err(err)) => write_error(StatusCode::BAD_REQUEST, &err),
        Err(_) => write_error(StatusCode::GATEWAY_TIMEOUT, "获取 uv Python 列表超时"),
    }
}

async fn handle_uv_folder(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let dir = q.get("dir").map(|s| s.trim()).unwrap_or("");
    if dir.is_empty() {
        return write_error(StatusCode::BAD_REQUEST, "请提供文件夹路径");
    }

    match tokio::time::timeout(Duration::from_secs(20), state.uv_client.folder(dir)).await {
        Ok(Ok(st)) => write_json(StatusCode::OK, &json!({ "folder": st })),
        Ok(Err(err)) => write_error(StatusCode::BAD_REQUEST, &err),
        Err(_) => write_error(StatusCode::GATEWAY_TIMEOUT, "读取目录 uv 状态超时"),
    }
}

async fn handle_uv_python_install(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        version: String,
        #[serde(default)]
        default: bool,
        #[serde(default)]
        pin_dir: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if let Err(err) = validate_arg("Python 版本", &req.version) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }

    let ver = req.version.trim().to_string();
    let mut args = vec!["python".to_string(), "install".to_string()];
    if req.default {
        args.push("--default".to_string());
    }
    args.push(ver.clone());

    let pin_dir = req.pin_dir.trim().to_string();
    let title = if req.default {
        format!("uv 安装并设为默认 Python {ver}")
    } else if !pin_dir.is_empty() {
        format!("uv 安装并应用 Python {ver} ({})", base_name_str(&pin_dir))
    } else {
        format!("uv 安装 Python {ver}")
    };

    let cmd_text = format_cmd("uv", &args);
    let uv_client = Arc::clone(&state.uv_client);
    let is_default = req.default;
    let pin_dir_for_task = pin_dir.clone();

    let task = state.tasks.start_with_engine(
        TaskEngine::Uv,
        title,
        cmd_text,
        pin_dir,
        move |emit| async move {
            let res = uv_client.run_streaming("", Some(emit.clone()), &args).await;
            uv_client.invalidate_cache_size();
            res?;
            if is_default {
                emit(format!("$ uv python pin --global {ver}"));
                let pin_args = vec![
                    "python".to_string(),
                    "pin".to_string(),
                    "--global".to_string(),
                    ver.clone(),
                ];
                let _ = uv_client
                    .run_streaming("", Some(emit.clone()), &pin_args)
                    .await;
            }
            if !pin_dir_for_task.is_empty() {
                let clean_dir = clean_path_string(&pin_dir_for_task);
                if Path::new(&clean_dir).is_dir() {
                    emit(format!("$ uv python pin {ver}"));
                    let pin_args = vec!["python".to_string(), "pin".to_string(), ver];
                    return uv_client
                        .run_streaming(&clean_dir, Some(emit), &pin_args)
                        .await;
                }
            }
            Ok(())
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_uv_python_uninstall(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        version: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if let Err(err) = validate_arg("Python 版本", &req.version) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }

    let ver = req.version.trim().to_string();
    let args = vec!["python".to_string(), "uninstall".to_string(), ver.clone()];
    let cmd_text = format_cmd("uv", &args);
    let uv_client = Arc::clone(&state.uv_client);
    let task = state.tasks.start_with_engine(
        TaskEngine::Uv,
        format!("uv 卸载 Python {ver}"),
        cmd_text,
        String::new(),
        move |emit| async move {
            let res = uv_client.run_streaming("", Some(emit), &args).await;
            uv_client.invalidate_cache_size();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_uv_python_pin(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        scope: String,
        #[serde(default)]
        dir: String,
        #[serde(default)]
        version: String,
        #[serde(default)]
        remove: bool,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if !req.remove
        && let Err(err) = validate_arg("Python 版本", &req.version)
    {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }

    let mut args = vec!["python".to_string(), "pin".to_string()];
    let dir: String;
    let title: String;

    match req.scope.as_str() {
        "global" => {
            args.push("--global".to_string());
            dir = String::new();
            if req.remove {
                args.push("--rm".to_string());
                title = "uv 移除全局默认 Python Pin".to_string();
            } else {
                let ver = req.version.trim().to_string();
                args.push(ver.clone());
                title = format!("uv 切换全局 Python：{ver}");
            }
        }
        "folder" => {
            let clean_dir = clean_path_string(&req.dir);
            if req.dir.trim().is_empty() || !Path::new(&clean_dir).is_dir() {
                return write_error(StatusCode::BAD_REQUEST, "请先选择有效的文件夹");
            }
            let folder_name = base_name_str(&clean_dir);
            dir = clean_dir;
            if req.remove {
                args.push("--rm".to_string());
                title = format!("uv 移除目录 Python Pin ({folder_name})");
            } else {
                let ver = req.version.trim().to_string();
                args.push(ver.clone());
                title = format!("uv 切换目录 Python：{ver} ({folder_name})");
            }
        }
        _ => {
            return write_error(
                StatusCode::BAD_REQUEST,
                "无效的作用域，必须为 global 或 folder",
            );
        }
    }

    let cmd_text = format_cmd("uv", &args);
    let uv_client = Arc::clone(&state.uv_client);
    let dir_for_task = dir.clone();
    let task = state.tasks.start_with_engine(
        TaskEngine::Uv,
        title,
        cmd_text,
        dir,
        move |emit| async move {
            uv_client
                .run_streaming(&dir_for_task, Some(emit), &args)
                .await
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_uv_venv(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        dir: String,
        #[serde(default)]
        version: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    let clean_dir = clean_path_string(&req.dir);
    if req.dir.trim().is_empty() || !Path::new(&clean_dir).is_dir() {
        return write_error(StatusCode::BAD_REQUEST, "请先选择有效的文件夹");
    }

    let mut args = vec!["venv".to_string()];
    let ver = req.version.trim();
    if !ver.is_empty() {
        if let Err(err) = validate_arg("Python 版本", ver) {
            return write_error(StatusCode::BAD_REQUEST, &err);
        }
        args.push("--python".to_string());
        args.push(ver.to_string());
    }

    let title = format!("uv 创建虚拟环境 .venv ({})", base_name_str(&clean_dir));
    let cmd_text = format_cmd("uv", &args);
    let uv_client = Arc::clone(&state.uv_client);
    let dir_for_task = clean_dir.clone();
    let task = state.tasks.start_with_engine(
        TaskEngine::Uv,
        title,
        cmd_text,
        clean_dir,
        move |emit| async move {
            uv_client
                .run_streaming(&dir_for_task, Some(emit), &args)
                .await
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_uv_tool_install(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        name: String,
        #[serde(default)]
        python: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if let Err(err) = validate_arg("工具包名", &req.name) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }

    let name = req.name.trim().to_string();
    let mut args = vec!["tool".to_string(), "install".to_string()];
    let py = req.python.trim();
    if !py.is_empty() {
        if let Err(err) = validate_arg("Python 版本", py) {
            return write_error(StatusCode::BAD_REQUEST, &err);
        }
        args.push("--python".to_string());
        args.push(py.to_string());
    }
    args.push(name.clone());

    let cmd_text = format_cmd("uv", &args);
    let uv_client = Arc::clone(&state.uv_client);
    let task = state.tasks.start_with_engine(
        TaskEngine::Uv,
        format!("uv 安装全局工具：{name}"),
        cmd_text,
        String::new(),
        move |emit| async move {
            let res = uv_client.run_streaming("", Some(emit), &args).await;
            uv_client.invalidate_cache_size();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_uv_tool_upgrade(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        name: String,
        #[serde(default)]
        all: bool,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    let (args, title) = if req.all {
        (
            vec![
                "tool".to_string(),
                "upgrade".to_string(),
                "--all".to_string(),
            ],
            "uv 升级全部全局工具".to_string(),
        )
    } else {
        if let Err(err) = validate_arg("工具包名", &req.name) {
            return write_error(StatusCode::BAD_REQUEST, &err);
        }
        let name = req.name.trim().to_string();
        (
            vec!["tool".to_string(), "upgrade".to_string(), name.clone()],
            format!("uv 升级全局工具：{name}"),
        )
    };

    let cmd_text = format_cmd("uv", &args);
    let uv_client = Arc::clone(&state.uv_client);
    let task = state.tasks.start_with_engine(
        TaskEngine::Uv,
        title,
        cmd_text,
        String::new(),
        move |emit| async move {
            let res = uv_client.run_streaming("", Some(emit), &args).await;
            uv_client.invalidate_cache_size();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_uv_tool_uninstall(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        name: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if let Err(err) = validate_arg("工具包名", &req.name) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }

    let name = req.name.trim().to_string();
    let args = vec!["tool".to_string(), "uninstall".to_string(), name.clone()];
    let cmd_text = format_cmd("uv", &args);
    let uv_client = Arc::clone(&state.uv_client);
    let task = state.tasks.start_with_engine(
        TaskEngine::Uv,
        format!("uv 卸载全局工具：{name}"),
        cmd_text,
        String::new(),
        move |emit| async move {
            let res = uv_client.run_streaming("", Some(emit), &args).await;
            uv_client.invalidate_cache_size();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_uv_cache_prune(State(state): State<Arc<AppState>>) -> Response {
    let args = vec!["cache".to_string(), "prune".to_string()];
    let cmd_text = format_cmd("uv", &args);
    let uv_client = Arc::clone(&state.uv_client);
    let task = state.tasks.start_with_engine(
        TaskEngine::Uv,
        "uv 清理悬空缓存".to_string(),
        cmd_text,
        String::new(),
        move |emit| async move {
            let res = uv_client.run_streaming("", Some(emit), &args).await;
            uv_client.invalidate_cache_size();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_uv_cache_clean(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        confirm: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if req.confirm.trim() != "clean all" {
        return write_error(
            StatusCode::BAD_REQUEST,
            r#"清空 uv 缓存需要输入 "clean all" 进行确认"#,
        );
    }

    let args = vec!["cache".to_string(), "clean".to_string()];
    let cmd_text = format_cmd("uv", &args);
    let uv_client = Arc::clone(&state.uv_client);
    let task = state.tasks.start_with_engine(
        TaskEngine::Uv,
        "uv 清空全部缓存".to_string(),
        cmd_text,
        String::new(),
        move |emit| async move {
            let res = uv_client.run_streaming("", Some(emit), &args).await;
            uv_client.invalidate_cache_size();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_uv_clean_downloads(State(state): State<Arc<AppState>>) -> Response {
    let uv_client = Arc::clone(&state.uv_client);
    let task = state.tasks.start_with_engine(
        TaskEngine::Uv,
        "清理 uv 安装包与残留".to_string(),
        "uv cache clean + 清理 .temp 安装残留".to_string(),
        String::new(),
        move |emit| async move {
            let res = uv_client.clean_downloads(Some(emit)).await;
            uv_client.invalidate_cache_size();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}
