use std::sync::Arc;

use crate::mise;
use crate::store;
use crate::tasks;
use crate::uv;

#[cfg(any(windows, target_os = "macos", feature = "linux-desktop"))]
pub fn run(
    rt_handle: tokio::runtime::Handle,
    mise_client: Arc<mise::Client>,
    uv_client: Arc<uv::Client>,
    store: Arc<store::Store>,
    tasks: Arc<tasks::Manager>,
) -> Result<(), String> {
    use std::borrow::Cow;
    use std::io::Cursor;
    use std::path::{Path, PathBuf};

    use axum::body::{Body, to_bytes};
    use axum::http::Request as AxumRequest;
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::{Icon, WindowBuilder};
    use tokio::sync::oneshot;
    use tower::ServiceExt;
    use wry::{WebContext, WebViewBuilder};

    use crate::server::{AppState, FolderPickerFn, build_router};

    const ICON_ICO: &[u8] = include_bytes!("../assets/icon.ico");

    enum UserEvent {
        PickFolder {
            default_dir: String,
            reply: oneshot::Sender<Result<Option<String>, String>>,
        },
    }

    fn load_window_icon() -> Option<Icon> {
        let icon_dir = ico::IconDir::read(Cursor::new(ICON_ICO)).ok()?;
        let best = icon_dir
            .entries()
            .iter()
            .max_by_key(|e| (e.width(), e.height(), e.bits_per_pixel()))?;
        let image = best.decode().ok()?;
        let width = image.width();
        let height = image.height();
        let rgba = image.rgba_data().to_vec();
        Icon::from_rgba(rgba, width, height).ok()
    }

    fn webview_data_dir() -> Option<PathBuf> {
        #[cfg(windows)]
        {
            std::env::var_os("LOCALAPPDATA")
                .filter(|v| !v.is_empty())
                .map(|base| {
                    let dir = PathBuf::from(base).join("envmgr").join("WebView2");
                    let _ = std::fs::create_dir_all(&dir);
                    dir
                })
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let pick_folder: FolderPickerFn = Arc::new(move |default_dir: String| {
        let proxy = proxy.clone();
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            proxy
                .send_event(UserEvent::PickFolder {
                    default_dir,
                    reply: tx,
                })
                .map_err(|_| "桌面窗口事件循环已关闭".to_string())?;
            rx.await.map_err(|_| "文件夹选择对话框已中断".to_string())?
        })
    });

    let router = build_router(
        Arc::new(AppState {
            mise_client,
            uv_client,
            store,
            tasks,
            pick_folder: Some(pick_folder),
        }),
        true,
    );

    let mut wb = WindowBuilder::new()
        .with_title("EnvMgr — mise · uv 运行时与版本管理器")
        .with_inner_size(LogicalSize::new(1280.0_f64, 820.0_f64))
        .with_min_inner_size(LogicalSize::new(960.0_f64, 640.0_f64));
    if let Some(icon) = load_window_icon() {
        wb = wb.with_window_icon(Some(icon));
    }
    let window = wb
        .build(&event_loop)
        .map_err(|e| format!("创建桌面窗口失败: {e}"))?;

    let mut web_context = WebContext::new(webview_data_dir());

    let router_for_proto = router.clone();
    let rt_for_proto = rt_handle.clone();

    let _webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_background_color((15, 17, 23, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_asynchronous_custom_protocol(
            "envmgr".into(),
            move |_webview_id, request, responder| {
                let router = router_for_proto.clone();
                rt_for_proto.spawn(async move {
                    let (parts, body_bytes) = request.into_parts();
                    let path_and_query = parts
                        .uri
                        .path_and_query()
                        .map(|pq| pq.as_str())
                        .unwrap_or("/");

                    let mut req_builder = AxumRequest::builder()
                        .method(parts.method)
                        .uri(path_and_query);
                    for (name, value) in &parts.headers {
                        if name != http::header::HOST {
                            req_builder = req_builder.header(name, value);
                        }
                    }

                    let axum_req = match req_builder.body(Body::from(body_bytes)) {
                        Ok(r) => r,
                        Err(err) => {
                            let resp = http::Response::builder()
                                .status(http::StatusCode::BAD_REQUEST)
                                .header(http::header::CONTENT_TYPE, "text/plain; charset=utf-8")
                                .body(Cow::Owned(err.to_string().into_bytes()))
                                .expect("valid error response");
                            responder.respond(resp);
                            return;
                        }
                    };

                    let Ok(axum_resp) = router.oneshot(axum_req).await;
                    let (resp_parts, resp_body) = axum_resp.into_parts();
                    let bytes = to_bytes(resp_body, 64 * 1024 * 1024)
                        .await
                        .unwrap_or_default();
                    let mut out = http::Response::builder().status(resp_parts.status);
                    for (name, value) in &resp_parts.headers {
                        out = out.header(name, value);
                    }
                    let resp = out
                        .body(Cow::Owned(bytes.to_vec()))
                        .expect("valid protocol response");
                    responder.respond(resp);
                });
            },
        )
        .with_url("envmgr://localhost/")
        .build(&window)
        .map_err(|e| format!("初始化 WebView 失败: {e}"))?;

    let rt_for_dialog = rt_handle;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::PickFolder { default_dir, reply }) => {
                let mut dialog = rfd::AsyncFileDialog::new()
                    .set_title("选择项目文件夹")
                    .set_parent(&window);
                let trimmed = default_dir.trim();
                if !trimmed.is_empty() && Path::new(trimmed).is_dir() {
                    dialog = dialog.set_directory(trimmed);
                }
                let fut = dialog.pick_folder();
                rt_for_dialog.spawn(async move {
                    let picked = fut
                        .await
                        .map(|handle| handle.path().to_string_lossy().into_owned());
                    let _ = reply.send(Ok(picked));
                });
            }
            _ => {}
        }
    });
}

#[cfg(not(any(windows, target_os = "macos", feature = "linux-desktop")))]
pub fn run(
    _rt_handle: tokio::runtime::Handle,
    _mise_client: Arc<mise::Client>,
    _uv_client: Arc<uv::Client>,
    _store: Arc<store::Store>,
    _tasks: Arc<tasks::Manager>,
) -> Result<(), String> {
    Err(
        "当前 Linux 构建未启用桌面窗口（linux-desktop feature）。请使用 `--web 127.0.0.1:8787` 启动本地 Web 模式，或安装 libgtk-3-dev / libwebkit2gtk-4.1-dev 后使用 `--features linux-desktop` 编译。"
            .to_string(),
    )
}
