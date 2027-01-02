use std::sync::Arc;

use crate::mise;
use crate::store;
use crate::tasks;
use crate::uv;

#[cfg(any(windows, target_os = "macos", feature = "linux-desktop"))]
const WINDOW_TITLE: &str = "EnvMgr — mise · uv 运行时与版本管理器";

#[cfg(windows)]
mod single_instance {
    use std::ffi::c_void;
    use std::ptr;

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const SW_RESTORE: i32 = 9;

    type Handle = *mut c_void;
    type Hwnd = *mut c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateMutexW(attrs: *mut c_void, initial_owner: i32, name: *const u16) -> Handle;
        fn GetLastError() -> u32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class_name: *const u16, window_name: *const u16) -> Hwnd;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, cmd_show: i32) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub struct SingleInstanceGuard {
        handle: Handle,
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }

    /// Acquires a per-session named mutex. Returns `None` if another EnvMgr instance is already
    /// running (and attempts to restore & focus its existing window).
    pub fn acquire_or_focus_existing(window_title: &str) -> Option<SingleInstanceGuard> {
        let mutex_name = to_wide_null(r"Local\EnvMgrSingleInstanceMutex");
        let handle = unsafe { CreateMutexW(ptr::null_mut(), 0, mutex_name.as_ptr()) };
        if handle.is_null() {
            // If mutex creation unexpectedly fails, allow startup rather than blocking the user.
            return Some(SingleInstanceGuard {
                handle: ptr::null_mut(),
            });
        }
        let last_err = unsafe { GetLastError() };
        if last_err == ERROR_ALREADY_EXISTS {
            let title_w = to_wide_null(window_title);
            unsafe {
                let hwnd = FindWindowW(ptr::null(), title_w.as_ptr());
                if !hwnd.is_null() {
                    if IsIconic(hwnd) != 0 {
                        ShowWindow(hwnd, SW_RESTORE);
                    }
                    SetForegroundWindow(hwnd);
                }
                CloseHandle(handle);
            }
            return None;
        }
        Some(SingleInstanceGuard { handle })
    }
}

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
    use crate::store::WindowState;

    #[cfg(windows)]
    let _single_instance = match single_instance::acquire_or_focus_existing(WINDOW_TITLE) {
        Some(guard) => guard,
        None => return Ok(()),
    };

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

    fn is_app_origin(url: &str) -> bool {
        url == "about:blank"
            || url.starts_with("envmgr://localhost")
            || url.starts_with("http://envmgr.localhost")
            || url.starts_with("https://envmgr.localhost")
    }

    let saved_win = store.window_state();
    let init_width = saved_win
        .map(|w| w.width.clamp(960.0, 3840.0))
        .unwrap_or(1280.0);
    let init_height = saved_win
        .map(|w| w.height.clamp(640.0, 2160.0))
        .unwrap_or(820.0);
    let init_maximized = saved_win.map(|w| w.maximized).unwrap_or(false);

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

    let store_for_window = Arc::clone(&store);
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
        .with_title(WINDOW_TITLE)
        .with_inner_size(LogicalSize::new(init_width, init_height))
        .with_min_inner_size(LogicalSize::new(960.0_f64, 640.0_f64))
        .with_maximized(init_maximized);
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
        .with_new_window_req_handler(|url, _features| {
            if !is_app_origin(&url) && crate::server::explorer::is_valid_external_http_url(&url) {
                let _ = crate::server::explorer::open_external_url(&url);
            }
            wry::NewWindowResponse::Deny
        })
        .with_navigation_handler(|url| {
            if is_app_origin(&url) {
                return true;
            }
            if crate::server::explorer::is_valid_external_http_url(&url) {
                let _ = crate::server::explorer::open_external_url(&url);
            }
            false
        })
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
    let mut last_normal_size = (init_width, init_height);

    event_loop.run(move |event, _, control_flow| {
        #[cfg(windows)]
        let _keep_mutex_alive = &_single_instance;
        let _keep_webview_alive = &_webview;

        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::Resized(phys_size),
                ..
            } => {
                if !window.is_maximized() && phys_size.width > 0 && phys_size.height > 0 {
                    let logical: LogicalSize<f64> = phys_size.to_logical(window.scale_factor());
                    if logical.width >= 960.0 && logical.height >= 640.0 {
                        last_normal_size = (logical.width.round(), logical.height.round());
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let maximized = window.is_maximized();
                let (width, height) = if maximized {
                    last_normal_size
                } else {
                    let logical: LogicalSize<f64> =
                        window.inner_size().to_logical(window.scale_factor());
                    if logical.width >= 960.0 && logical.height >= 640.0 {
                        (logical.width.round(), logical.height.round())
                    } else {
                        last_normal_size
                    }
                };
                store_for_window.save_window_state(WindowState {
                    width,
                    height,
                    maximized,
                });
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
