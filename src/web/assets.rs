use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

pub const INDEX_HTML: &str = include_str!("../../web/index.html");

pub fn serve_asset(path: &str) -> Response {
    let entry: Option<(&'static str, &'static str)> = match path {
        "style.css" => Some((
            "text/css; charset=utf-8",
            include_str!("../../web/style.css"),
        )),
        "app.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/app.js"),
        )),
        "api.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/api.js"),
        )),
        "util.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/util.js"),
        )),
        "splitter.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/splitter.js"),
        )),
        "palette.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/palette.js"),
        )),
        "views/explore.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/views/explore.js"),
        )),
        "views/changes.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/views/changes.js"),
        )),
        "views/commits.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/views/commits.js"),
        )),
        "views/graph.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/views/graph.js"),
        )),
        "views/diff.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/views/diff.js"),
        )),
        _ => None,
    };

    match entry {
        Some((content_type, body)) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, content_type),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            body,
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}
