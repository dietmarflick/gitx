use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

pub const INDEX_HTML: &str = include_str!("../../web/index.html");

pub fn serve_asset(path: &str) -> Response {
    let is_vendor = path.starts_with("vendor/");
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
        "markdown.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/markdown.js"),
        )),
        "mermaid-viewer.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/mermaid-viewer.js"),
        )),
        "bpmn-viewer.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/bpmn-viewer.js"),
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
        "views/branches.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/views/branches.js"),
        )),
        "views/prs.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/views/prs.js"),
        )),
        "vendor/marked.min.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/vendor/marked.min.js"),
        )),
        "vendor/highlight.min.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/vendor/highlight.min.js"),
        )),
        "vendor/highlight-github-dark.css" => Some((
            "text/css; charset=utf-8",
            include_str!("../../web/vendor/highlight-github-dark.css"),
        )),
        "vendor/mermaid.min.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/vendor/mermaid.min.js"),
        )),
        "vendor/bpmn-navigated-viewer.production.min.js" => Some((
            "application/javascript; charset=utf-8",
            include_str!("../../web/vendor/bpmn-navigated-viewer.production.min.js"),
        )),
        "vendor/diagram-js.css" => Some((
            "text/css; charset=utf-8",
            include_str!("../../web/vendor/diagram-js.css"),
        )),
        "vendor/bpmn-js.css" => Some((
            "text/css; charset=utf-8",
            include_str!("../../web/vendor/bpmn-js.css"),
        )),
        _ => None,
    };

    let cache_control = if is_vendor {
        "public, max-age=86400"
    } else {
        "no-cache"
    };

    match entry {
        Some((content_type, body)) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, content_type),
                (header::CACHE_CONTROL, cache_control),
            ],
            body,
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}
