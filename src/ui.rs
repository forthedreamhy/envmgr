use axum::body::Body;
use axum::http::{Response, StatusCode, Uri, header};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "ui/dist"]
pub struct Assets;

/// Serves an embedded static asset from `ui/dist` matching the requested URI path.
pub async fn serve_asset(uri: Uri) -> Response<Body> {
    let raw_path = uri.path().trim_start_matches('/');
    let path = if raw_path.is_empty() {
        "index.html"
    } else {
        raw_path
    };

    if let Some(file) = Assets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        let content_type = match mime.essence_str() {
            "text/html"
            | "text/css"
            | "application/javascript"
            | "text/javascript"
            | "image/svg+xml"
            | "application/json" => format!("{}; charset=utf-8", mime.essence_str()),
            other => other.to_string(),
        };
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, content_type)
            .body(Body::from(file.data.into_owned()))
            .expect("valid asset response");
    }

    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from("404 page not found\n"))
        .expect("valid 404 response")
}
