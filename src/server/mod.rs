pub mod explorer;
pub mod uv_api;

use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Query, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::mise;
use crate::store;
use crate::tasks::{self, TaskEngine};
use crate::ui;
use crate::util::{base_name_str, clean_path_string, format_cmd, validate_arg};
use crate::uv;

/// Asynchronous callback that opens a native OS directory selection dialog.
/// Returns `Ok(Some(path))` if a folder was picked, `Ok(None)` if cancelled.
pub type FolderPickerFn = Arc<
    dyn Fn(String) -> Pin<Box<dyn Future<Output = Result<Option<String>, String>> + Send>>
        + Send
        + Sync,
>;

pub struct AppState {
    pub mise_client: Arc<mise::Client>,
    pub uv_client: Arc<uv::Client>,
    pub store: Arc<store::Store>,
    pub tasks: Arc<tasks::Manager>,
    pub pick_folder: Option<FolderPickerFn>,
}

/// Builds the Axum router serving `/api/*`, `/api/uv/*`, and optionally embedded static UI assets.
pub fn build_router(state: Arc<AppState>, serve_assets: bool) -> Router {
    build_router_with_options(state, serve_assets, false)
}

/// Builds the Axum router with optional CSRF same-origin protection (enabled for `--web` mode).
pub fn build_router_with_options(
    state: Arc<AppState>,
    serve_assets: bool,
    protect_csrf: bool,
) -> Router {
    let mut router = Router::new()
        .route("/api/overview", get(handle_overview))
        .route("/api/outdated", get(handle_outdated))
        .route("/api/registry", get(handle_registry))
        .route("/api/remote", get(handle_remote))
        .route("/api/state", get(handle_state))
        .route("/api/folder", get(handle_folder))
        .route("/api/folders/pick", post(handle_pick_folder))
        .route("/api/folders/pin", post(handle_pin_folder))
        .route("/api/folders/remove", post(handle_remove_folder))
        .route("/api/folders/open-explorer", post(handle_open_explorer))
        .route("/api/files/open", post(handle_open_file))
        .route("/api/tools/favorite", post(handle_favorite_tool))
        .route("/api/actions/use", post(handle_use))
        .route("/api/actions/install", post(handle_install))
        .route("/api/actions/uninstall", post(handle_uninstall))
        .route("/api/actions/unuse", post(handle_unuse))
        .route("/api/actions/trust", post(handle_trust))
        .route("/api/actions/prune", post(handle_prune))
        .route("/api/actions/clean-downloads", post(handle_clean_downloads))
        .route("/api/tasks", get(handle_tasks))
        .route("/api/tasks/clear", post(handle_clear_tasks))
        .route("/api/tasks/cancel", post(handle_cancel_task))
        .merge(uv_api::uv_routes())
        .with_state(state);

    if protect_csrf {
        router = router.layer(middleware::from_fn(csrf_guard));
    }

    if serve_assets {
        router = router.fallback(ui::serve_asset);
    }

    router
}

/// Blocks cross-site state-changing browser requests in `--web` mode.
async fn csrf_guard(req: Request, next: Next) -> Response {
    let is_mutation = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if is_mutation && req.uri().path().starts_with("/api/") {
        let headers = req.headers();
        if let Some(site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok())
            && site.eq_ignore_ascii_case("cross-site")
        {
            return write_error(StatusCode::FORBIDDEN, "拒绝跨站请求");
        }

        let origin = headers
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            .map(str::trim);
        if let Some(orig) = origin {
            let host = headers
                .get(header::HOST)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            if !origin_matches_host(orig, host) {
                return write_error(StatusCode::FORBIDDEN, "请求来源不匹配，已拒绝访问");
            }
        }

        // For browser requests carrying Origin or Sec-Fetch-Site, require either our custom client
        // header or JSON Content-Type so cross-site HTML forms / text/plain requests are rejected.
        let is_browser_req = origin.is_some() || headers.contains_key("sec-fetch-site");
        if is_browser_req {
            let has_client_hdr = headers
                .get("x-envmgr-client")
                .and_then(|v| v.to_str().ok())
                .map(|v| v.trim() == "1")
                .unwrap_or(false);
            let is_json_ct = headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|v| v.to_ascii_lowercase().starts_with("application/json"))
                .unwrap_or(false);
            if !has_client_hdr && !is_json_ct {
                return write_error(StatusCode::FORBIDDEN, "缺少有效客户端请求头");
            }
        }
    }

    next.run(req).await
}

fn origin_matches_host(origin: &str, host: &str) -> bool {
    let stripped = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"));
    let Some(rest) = stripped else {
        return false;
    };
    let origin_authority = rest.split('/').next().unwrap_or("");
    if origin_authority.is_empty() || host.trim().is_empty() {
        return false;
    }
    origin_authority.eq_ignore_ascii_case(host.trim())
}

async fn handle_overview(State(state): State<Arc<AppState>>) -> Response {
    match tokio::time::timeout(Duration::from_secs(30), state.mise_client.overview()).await {
        Ok(resp) => write_json(StatusCode::OK, &resp),
        Err(_) => write_error(StatusCode::GATEWAY_TIMEOUT, "获取 mise 概览超时"),
    }
}

async fn handle_outdated(
    State(state): State<Arc<AppState>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let refresh = matches!(query.get("refresh").map(String::as_str), Some("1" | "true"));
    match tokio::time::timeout(Duration::from_secs(30), state.mise_client.outdated(refresh)).await {
        Ok(Ok(items)) => write_json(StatusCode::OK, &json!({ "items": items })),
        Ok(Err(err)) => write_error(StatusCode::BAD_REQUEST, &err),
        Err(_) => write_error(StatusCode::GATEWAY_TIMEOUT, "检查可升级版本超时"),
    }
}

async fn handle_registry(
    State(state): State<Arc<AppState>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let refresh = query.get("refresh").map(String::as_str) == Some("1");
    let q = query
        .get("q")
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();

    let all =
        match tokio::time::timeout(Duration::from_secs(30), state.mise_client.registry(refresh))
            .await
        {
            Ok(Ok(list)) => list,
            Ok(Err(err)) => return write_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
            Err(_) => return write_error(StatusCode::GATEWAY_TIMEOUT, "获取工具列表超时"),
        };

    const MAX_LIMIT: usize = 120;
    let total = all.len();
    let mut matched = Vec::with_capacity(total.min(MAX_LIMIT));

    if q.is_empty() {
        matched.extend(all.into_iter().take(MAX_LIMIT));
    } else {
        // Rank exact & prefix matches before substring matches.
        let mut exact = Vec::new();
        let mut prefix = Vec::new();
        let mut contains = Vec::new();

        for item in all {
            let short_low = item.short.to_lowercase();
            if short_low == q {
                exact.push(item);
                continue;
            }
            if short_low.starts_with(&q) {
                prefix.push(item);
                continue;
            }
            if short_low.contains(&q)
                || item.description.to_lowercase().contains(&q)
                || contains_slice(&item.aliases, &q)
                || contains_slice(&item.bins, &q)
            {
                contains.push(item);
            }
        }

        for group in [exact, prefix, contains] {
            for item in group {
                matched.push(item);
                if matched.len() >= MAX_LIMIT {
                    break;
                }
            }
            if matched.len() >= MAX_LIMIT {
                break;
            }
        }
    }

    write_json(
        StatusCode::OK,
        &json!({
            "total": total,
            "items": matched,
        }),
    )
}

fn contains_slice(items: &[String], q: &str) -> bool {
    items.iter().any(|it| it.to_lowercase().contains(q))
}

async fn handle_remote(
    State(state): State<Arc<AppState>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let tool = query.get("tool").map(|s| s.trim()).unwrap_or("");
    if let Err(err) = validate_arg("工具名", tool) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }
    let prerelease = matches!(
        query.get("prerelease").map(String::as_str),
        Some("1" | "true")
    );
    let refresh = matches!(query.get("refresh").map(String::as_str), Some("1" | "true"));
    let dir = query.get("dir").map(|s| s.trim()).unwrap_or("");

    match tokio::time::timeout(
        Duration::from_secs(60),
        state
            .mise_client
            .remote_versions(tool, prerelease, dir, refresh),
    )
    .await
    {
        Ok(Ok(versions)) => write_json(
            StatusCode::OK,
            &json!({
                "tool": tool,
                "total": versions.len(),
                "versions": versions,
            }),
        ),
        Ok(Err(err)) => write_error(StatusCode::BAD_REQUEST, &err),
        Err(_) => write_error(StatusCode::GATEWAY_TIMEOUT, "获取远程版本超时"),
    }
}

async fn handle_state(State(state): State<Arc<AppState>>) -> Response {
    write_json(
        StatusCode::OK,
        &json!({
            "state": state.store.snapshot(),
            "can_pick": state.pick_folder.is_some(),
            "working_dir": current_working_dir(),
            "config_file": state.store.path(),
            "app_version": env!("CARGO_PKG_VERSION"),
        }),
    )
}

fn current_working_dir() -> String {
    std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

async fn handle_folder(
    State(state): State<Arc<AppState>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let dir = query.get("dir").map(|s| s.trim()).unwrap_or("");
    if dir.is_empty() {
        return write_error(StatusCode::BAD_REQUEST, "请提供文件夹路径");
    }
    let remember = query.get("remember").map(String::as_str) != Some("0");

    let status =
        match tokio::time::timeout(Duration::from_secs(30), state.mise_client.folder(dir)).await {
            Ok(Ok(st)) => st,
            Ok(Err(err)) => return write_error(StatusCode::BAD_REQUEST, &err),
            Err(_) => return write_error(StatusCode::GATEWAY_TIMEOUT, "读取目录状态超时"),
        };

    let st = if status.exists && remember {
        state.store.record_folder(&status.dir)
    } else {
        state.store.snapshot()
    };

    write_json(
        StatusCode::OK,
        &json!({
            "folder": status,
            "state": st,
        }),
    )
}

async fn handle_pick_folder(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    let Some(ref picker) = state.pick_folder else {
        return write_error(
            StatusCode::NOT_IMPLEMENTED,
            "当前运行模式不支持系统文件夹对话框，请直接输入路径",
        );
    };

    #[derive(Deserialize, Default)]
    struct Req {
        #[serde(default)]
        default_dir: String,
    }
    let req: Req = serde_json::from_slice(&body).unwrap_or_default();

    let picked = match picker(req.default_dir).await {
        Ok(Some(p)) if !p.trim().is_empty() => p,
        Ok(_) => return write_json(StatusCode::OK, &json!({ "cancelled": true })),
        Err(err) => return write_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
    };

    let status = match tokio::time::timeout(
        Duration::from_secs(30),
        state.mise_client.folder(&picked),
    )
    .await
    {
        Ok(Ok(st)) => st,
        Ok(Err(err)) => return write_error(StatusCode::BAD_REQUEST, &err),
        Err(_) => return write_error(StatusCode::GATEWAY_TIMEOUT, "读取目录状态超时"),
    };

    let st = state.store.record_folder(&status.dir);
    write_json(
        StatusCode::OK,
        &json!({
            "cancelled": false,
            "folder": status,
            "state": st,
        }),
    )
}

async fn handle_pin_folder(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        dir: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    write_json(
        StatusCode::OK,
        &json!({ "state": state.store.toggle_pin(&req.dir) }),
    )
}

async fn handle_remove_folder(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        dir: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    write_json(
        StatusCode::OK,
        &json!({ "state": state.store.remove_folder(&req.dir) }),
    )
}

async fn handle_favorite_tool(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        tool: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if let Err(err) = validate_arg("工具名", &req.tool) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }
    write_json(
        StatusCode::OK,
        &json!({ "state": state.store.toggle_favorite_tool(&req.tool) }),
    )
}

async fn handle_open_explorer(body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        dir: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let clean = clean_path_string(&req.dir);
    if req.dir.trim().is_empty() || !Path::new(&clean).is_dir() {
        return write_error(StatusCode::BAD_REQUEST, "目录不存在");
    }
    if let Err(err) = explorer::open_in_file_manager(&clean) {
        return write_error(StatusCode::INTERNAL_SERVER_ERROR, &err);
    }
    write_json(StatusCode::OK, &json!({ "ok": true }))
}

async fn handle_open_file(body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        path: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    match explorer::open_config_file(&req.path) {
        Ok(()) => write_json(StatusCode::OK, &json!({ "ok": true })),
        Err(err) => write_error(StatusCode::BAD_REQUEST, &err),
    }
}

async fn handle_use(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        scope: String,
        #[serde(default)]
        dir: String,
        #[serde(default)]
        target_file: String,
        #[serde(default)]
        tool: String,
        #[serde(default)]
        version: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if let Err(err) = validate_arg("工具名", &req.tool) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }
    if let Err(err) = validate_arg("版本号", &req.version) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }

    let spec = format!("{}@{}", req.tool.trim(), req.version.trim());
    let (args, title, dir) = match req.scope.as_str() {
        "global" => (
            vec!["use".to_string(), "--global".to_string(), spec.clone()],
            format!("切换全局默认：{spec}"),
            String::new(),
        ),
        "folder" => {
            let clean_dir = clean_path_string(&req.dir);
            if req.dir.trim().is_empty() || !Path::new(&clean_dir).is_dir() {
                return write_error(StatusCode::BAD_REQUEST, "请先选择有效的文件夹");
            }
            let target_path = mise::resolve_folder_target_path(&clean_dir, &req.target_file);
            let title = format!("切换目录版本：{spec} ({})", base_name_str(&clean_dir));
            (
                vec!["use".to_string(), "--path".to_string(), target_path, spec],
                title,
                clean_dir,
            )
        }
        _ => {
            return write_error(
                StatusCode::BAD_REQUEST,
                "无效的作用域，必须为 global 或 folder",
            );
        }
    };

    let cmd_text = format_cmd("mise", &args);
    let client = Arc::clone(&state.mise_client);
    let dir_for_task = dir.clone();
    let task = state.tasks.start_with_engine(
        TaskEngine::Mise,
        title,
        cmd_text,
        dir,
        move |emit| async move {
            let res = client.run_streaming(&dir_for_task, Some(emit), &args).await;
            client.invalidate_caches();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_install(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        tool: String,
        #[serde(default)]
        version: String,
        #[serde(default)]
        dir: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    let (args, title, dir) = if req.tool.trim().is_empty() {
        // Install all missing tools for a selected folder.
        let clean_dir = clean_path_string(&req.dir);
        if req.dir.trim().is_empty() || !Path::new(&clean_dir).is_dir() {
            return write_error(StatusCode::BAD_REQUEST, "请提供工具名或有效目录");
        }
        let title = format!("安装目录缺失工具 ({})", base_name_str(&clean_dir));
        (vec!["install".to_string()], title, clean_dir)
    } else {
        if let Err(err) = validate_arg("工具名", &req.tool) {
            return write_error(StatusCode::BAD_REQUEST, &err);
        }
        let mut spec = req.tool.trim().to_string();
        if !req.version.trim().is_empty() {
            if let Err(err) = validate_arg("版本号", &req.version) {
                return write_error(StatusCode::BAD_REQUEST, &err);
            }
            spec = format!("{spec}@{}", req.version.trim());
        }
        let title = format!("安装 {spec}");
        (vec!["install".to_string(), spec], title, String::new())
    };

    let cmd_text = format_cmd("mise", &args);
    let client = Arc::clone(&state.mise_client);
    let dir_for_task = dir.clone();
    let task = state.tasks.start_with_engine(
        TaskEngine::Mise,
        title,
        cmd_text,
        dir,
        move |emit| async move {
            let res = client.run_streaming(&dir_for_task, Some(emit), &args).await;
            client.invalidate_caches();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_uninstall(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        tool: String,
        #[serde(default)]
        version: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if let Err(err) = validate_arg("工具名", &req.tool) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }
    if let Err(err) = validate_arg("版本号", &req.version) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }

    let spec = format!("{}@{}", req.tool.trim(), req.version.trim());
    let args = vec!["uninstall".to_string(), spec.clone()];
    let cmd_text = format_cmd("mise", &args);
    let client = Arc::clone(&state.mise_client);
    let task = state.tasks.start_with_engine(
        TaskEngine::Mise,
        format!("卸载 {spec}"),
        cmd_text,
        String::new(),
        move |emit| async move {
            let res = client.run_streaming("", Some(emit), &args).await;
            client.invalidate_caches();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_unuse(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        scope: String,
        #[serde(default)]
        dir: String,
        #[serde(default)]
        target_file: String,
        #[serde(default)]
        tool: String,
        #[serde(default)]
        prune: bool,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    if let Err(err) = validate_arg("工具名", &req.tool) {
        return write_error(StatusCode::BAD_REQUEST, &err);
    }

    let tool = req.tool.trim().to_string();
    let mut args = vec!["unuse".to_string()];
    if !req.prune {
        args.push("--no-prune".to_string());
    }

    let (title, dir) = match req.scope.as_str() {
        "global" => {
            args.push("--global".to_string());
            args.push(tool.clone());
            (format!("移除全局配置：{tool}"), String::new())
        }
        "folder" => {
            let clean_dir = clean_path_string(&req.dir);
            if req.dir.trim().is_empty() || !Path::new(&clean_dir).is_dir() {
                return write_error(StatusCode::BAD_REQUEST, "请先选择有效的文件夹");
            }
            if !req.target_file.trim().is_empty() {
                let target_path = mise::resolve_folder_target_path(&clean_dir, &req.target_file);
                args.push("--path".to_string());
                args.push(target_path);
            }
            args.push(tool.clone());
            let title = format!("移除目录配置：{tool} ({})", base_name_str(&clean_dir));
            (title, clean_dir)
        }
        _ => {
            return write_error(
                StatusCode::BAD_REQUEST,
                "无效的作用域，必须为 global 或 folder",
            );
        }
    };

    let cmd_text = format_cmd("mise", &args);
    let client = Arc::clone(&state.mise_client);
    let dir_for_task = dir.clone();
    let task = state.tasks.start_with_engine(
        TaskEngine::Mise,
        title,
        cmd_text,
        dir,
        move |emit| async move {
            let res = client.run_streaming(&dir_for_task, Some(emit), &args).await;
            client.invalidate_caches();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_trust(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        dir: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let clean_dir = clean_path_string(&req.dir);
    if req.dir.trim().is_empty() || !Path::new(&clean_dir).is_dir() {
        return write_error(StatusCode::BAD_REQUEST, "目录不存在");
    }

    let args = vec!["trust".to_string(), clean_dir.clone()];
    let title = format!("信任目录：{}", base_name_str(&clean_dir));
    let cmd_text = format_cmd("mise", &args);
    let client = Arc::clone(&state.mise_client);
    let dir_for_task = clean_dir.clone();
    let task = state.tasks.start_with_engine(
        TaskEngine::Mise,
        title,
        cmd_text,
        clean_dir,
        move |emit| async move { client.run_streaming(&dir_for_task, Some(emit), &args).await },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_prune(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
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
            r#"清理操作需要输入 "clean all" 进行二次确认"#,
        );
    }

    let args = vec!["prune".to_string(), "--yes".to_string()];
    let cmd_text = format_cmd("mise", &args);
    let client = Arc::clone(&state.mise_client);
    let task = state.tasks.start_with_engine(
        TaskEngine::Mise,
        "清理未使用的已安装版本".to_string(),
        cmd_text,
        String::new(),
        move |emit| async move {
            let res = client.run_streaming("", Some(emit), &args).await;
            client.invalidate_caches();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_clean_downloads(State(state): State<Arc<AppState>>) -> Response {
    let client = Arc::clone(&state.mise_client);
    let task = state.tasks.start_with_engine(
        TaskEngine::Mise,
        "清理 mise 安装包与残留".to_string(),
        "mise cache clear + 清理 downloads / 安装临时残留".to_string(),
        String::new(),
        move |emit| async move {
            let res = client.clean_downloads(Some(emit)).await;
            client.invalidate_caches();
            res
        },
    );

    write_json(StatusCode::ACCEPTED, &task)
}

async fn handle_tasks(
    State(state): State<Arc<AppState>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let rev = state.tasks.revision();
    if let Some(since) = query.get("since").and_then(|s| s.parse::<u64>().ok())
        && since == rev
    {
        return write_json(
            StatusCode::OK,
            &json!({
                "revision": rev,
                "unchanged": true,
            }),
        );
    }
    write_json(
        StatusCode::OK,
        &json!({
            "revision": rev,
            "unchanged": false,
            "tasks": state.tasks.list(),
        }),
    )
}

async fn handle_clear_tasks(State(state): State<Arc<AppState>>) -> Response {
    let tasks = state.tasks.clear_finished();
    write_json(
        StatusCode::OK,
        &json!({
            "revision": state.tasks.revision(),
            "tasks": tasks,
        }),
    )
}

async fn handle_cancel_task(State(state): State<Arc<AppState>>, body: Bytes) -> Response {
    #[derive(Deserialize)]
    struct Req {
        #[serde(default)]
        id: String,
    }
    let req: Req = match decode_json(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    match state.tasks.cancel(&req.id) {
        Ok(task) => write_json(StatusCode::OK, &task),
        Err(err) => write_error(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) fn decode_json<T: DeserializeOwned>(body: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(body)
        .map_err(|_| write_error(StatusCode::BAD_REQUEST, "请求 JSON 格式无效"))
}

pub(crate) fn write_json<T: Serialize>(status: StatusCode, payload: &T) -> Response {
    let mut data = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    data.push(b'\n');
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(data))
        .expect("valid JSON response")
}

pub(crate) fn write_error(status: StatusCode, message: &str) -> Response {
    write_json(status, &json!({ "error": message }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::http::Request;
    use tempfile::TempDir;
    use tower::ServiceExt;

    fn percent_encode_query(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }

    #[tokio::test]
    async fn test_api_routes_validation_and_state() {
        let tmp = TempDir::new().unwrap();
        let st = Arc::new(store::Store::new(
            &tmp.path().join("state.json").to_string_lossy(),
        ));
        let tm = Arc::new(tasks::Manager::new());
        let client = Arc::new(mise::Client::new());
        let uv_client = Arc::new(uv::Client::new());
        let app = build_router(
            Arc::new(AppState {
                mise_client: client,
                uv_client,
                store: st,
                tasks: tm,
                pick_folder: None,
            }),
            false,
        );

        // GET /api/state includes app_version
        let resp = app
            .clone()
            .oneshot(Request::get("/api/state").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let state_json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(state_json["app_version"], env!("CARGO_PKG_VERSION"));

        // GET /api/tasks incremental revision check
        let resp = app
            .clone()
            .oneshot(Request::get("/api/tasks").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let tasks_json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let rev = tasks_json["revision"].as_u64().unwrap();
        let resp2 = app
            .clone()
            .oneshot(
                Request::get(format!("/api/tasks?since={rev}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes2 = to_bytes(resp2.into_body(), usize::MAX).await.unwrap();
        let unchanged_json: serde_json::Value = serde_json::from_slice(&bytes2).unwrap();
        assert_eq!(unchanged_json["unchanged"], true);

        // POST /api/actions/use rejects flag injection
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/actions/use")
                    .body(Body::from(
                        r#"{"scope":"global","tool":"--evil","version":"22"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        // POST /api/files/open rejects non-config files
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/files/open")
                    .body(Body::from(r#"{"path":"/tmp/not-allowed.exe"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        // GET /api/folder with non-existent dir does not require local mise binary
        let missing_dir = tmp
            .path()
            .join("does-not-exist")
            .to_string_lossy()
            .into_owned();
        let uri = format!("/api/folder?dir={}", percent_encode_query(&missing_dir));
        let resp = app
            .clone()
            .oneshot(Request::get(&uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        #[derive(Deserialize)]
        struct FolderResp {
            folder: mise::FolderStatus,
        }
        let missing_resp: FolderResp = serde_json::from_slice(&bytes).unwrap();
        assert!(!missing_resp.folder.exists);

        // GET /api/folder with real temp dir when mise is available
        if which::which("mise").is_ok() {
            let real_dir = TempDir::new().unwrap();
            let real_str = real_dir.path().to_string_lossy().into_owned();
            let uri = format!("/api/folder?dir={}", percent_encode_query(&real_str));
            let resp = app
                .clone()
                .oneshot(Request::get(&uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
            let parsed: FolderResp = serde_json::from_slice(&bytes).unwrap();
            assert!(parsed.folder.exists);
        }

        // POST /api/actions/prune requires exact "clean all" confirmation
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/actions/prune")
                    .body(Body::from(r#"{"confirm":"wrong"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        // POST /api/uv/cache/clean requires exact "clean all" confirmation
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/uv/cache/clean")
                    .body(Body::from(r#"{"confirm":"no"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn test_web_mode_csrf_protection() {
        let tmp = TempDir::new().unwrap();
        let st = Arc::new(store::Store::new(
            &tmp.path().join("state.json").to_string_lossy(),
        ));
        let tm = Arc::new(tasks::Manager::new());
        let app = build_router_with_options(
            Arc::new(AppState {
                mise_client: Arc::new(mise::Client::new()),
                uv_client: Arc::new(uv::Client::new()),
                store: st,
                tasks: tm,
                pick_folder: None,
            }),
            false,
            true,
        );

        // Cross-site Origin is rejected with 403
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/tools/favorite")
                    .header(header::HOST, "127.0.0.1:8787")
                    .header(header::ORIGIN, "https://evil.example")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"tool":"node"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        // Browser simple request (text/plain without X-EnvMgr-Client) is rejected with 403
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/tools/favorite")
                    .header(header::HOST, "127.0.0.1:8787")
                    .header(header::ORIGIN, "http://127.0.0.1:8787")
                    .header(header::CONTENT_TYPE, "text/plain")
                    .body(Body::from(r#"{"tool":"node"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        // Same-origin request with X-EnvMgr-Client: 1 succeeds
        let resp = app
            .clone()
            .oneshot(
                Request::post("/api/tools/favorite")
                    .header(header::HOST, "127.0.0.1:8787")
                    .header(header::ORIGIN, "http://127.0.0.1:8787")
                    .header("x-envmgr-client", "1")
                    .body(Body::from(r#"{"tool":"node"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_clean_downloads_routes_accepted() {
        let tmp = TempDir::new().unwrap();
        let st = Arc::new(store::Store::new(
            &tmp.path().join("state.json").to_string_lossy(),
        ));
        let tm = Arc::new(tasks::Manager::new());
        // Use nonexistent binary paths so async tasks exit cleanly without touching host caches.
        let client = Arc::new(mise::Client::with_binary(
            tmp.path()
                .join("missing-mise")
                .to_string_lossy()
                .into_owned(),
        ));
        let uv_client = Arc::new(uv::Client::with_binary(
            tmp.path().join("missing-uv").to_string_lossy().into_owned(),
        ));
        let app = build_router(
            Arc::new(AppState {
                mise_client: client,
                uv_client,
                store: st,
                tasks: Arc::clone(&tm),
                pick_folder: None,
            }),
            false,
        );

        for (endpoint, want_name) in [
            ("/api/actions/clean-downloads", "清理 mise 安装包与残留"),
            ("/api/uv/clean-downloads", "清理 uv 安装包与残留"),
        ] {
            let resp = app
                .clone()
                .oneshot(Request::post(endpoint).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::ACCEPTED);
            let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
            let task: tasks::Task = serde_json::from_slice(&bytes).unwrap();
            assert!(!task.id.is_empty());
            assert_eq!(task.title, want_name);

            let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
            let mut finished = false;
            while tokio::time::Instant::now() < deadline {
                if let Some(tk) = tm.get(&task.id)
                    && tk.status != tasks::Status::Running
                {
                    finished = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(finished, "task {} did not finish in time", task.id);
        }
    }
}
