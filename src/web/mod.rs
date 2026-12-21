pub mod api;
pub mod assets;
pub mod security;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::event::AppEvent;
use crate::git::GitService;
use crate::watcher::RepoWatcher;

use self::security::{
    TOKEN_COOKIE_NAME, constant_time_eq, extract_cookie_token, generate_token,
    require_auth_middleware, security_middleware,
};

pub const DEFAULT_PORT: u16 = 8787;

#[derive(Clone)]
pub struct WebState {
    pub cwd: PathBuf,
    pub git: Option<GitService>,
    pub token: String,
    pub auth_enabled: bool,
    pub changes_tx: broadcast::Sender<()>,
}

pub struct ServerHandle {
    pub addr: SocketAddr,
    pub token: String,
    pub url: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
    _watcher: Option<Arc<RepoWatcher>>,
    watcher_bridge: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for ServerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerHandle")
            .field("addr", &self.addr)
            .field("url", &self.url)
            .finish()
    }
}

impl ServerHandle {
    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(bridge) = self.watcher_bridge.take() {
            bridge.abort();
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }

    pub async fn wait_shutdown(mut self) {
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
        if let Some(bridge) = self.watcher_bridge.take() {
            bridge.abort();
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Debug, Deserialize)]
struct IndexQuery {
    t: Option<String>,
}

async fn token_login_handler(State(state): State<WebState>, Path(tok): Path<String>) -> Response {
    if constant_time_eq(&tok, &state.token) {
        return redirect_with_auth_cookie(&state.token);
    }
    unauthorized_html()
}

fn redirect_with_auth_cookie(token: &str) -> Response {
    let cookie = format!("{TOKEN_COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax");
    let mut resp = Redirect::to("/").into_response();
    if let Ok(val) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().append(header::SET_COOKIE, val);
    }
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

async fn index_handler(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(q): Query<IndexQuery>,
) -> Response {
    if !state.auth_enabled {
        return (
            StatusCode::OK,
            [(header::CACHE_CONTROL, "no-store")],
            Html(assets::INDEX_HTML),
        )
            .into_response();
    }

    if let Some(tok) = q.t.as_deref() {
        if constant_time_eq(tok, &state.token) {
            return redirect_with_auth_cookie(&state.token);
        }
        return unauthorized_html();
    }

    let cookie_ok =
        extract_cookie_token(&headers).is_some_and(|tok| constant_time_eq(tok, &state.token));
    if !cookie_ok {
        return unauthorized_html();
    }

    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "no-store")],
        Html(assets::INDEX_HTML),
    )
        .into_response()
}

fn unauthorized_html() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::CACHE_CONTROL, "no-store")],
        Html(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>gitx – Sign in</title><style>body{font-family:system-ui,sans-serif;background:#0f1117;color:#e6edf3;display:grid;place-items:center;min-height:100dvh;margin:0;padding:1.5rem}.card{width:100%;max-width:380px;background:#161b22;border:1px solid #30363d;border-radius:12px;padding:1.5rem;box-sizing:border-box}h1{margin:0 0 .5rem;font-size:1.25rem}p{margin:0 0 1.25rem;color:#8b949e;line-height:1.5;font-size:.95rem}form{display:flex;gap:.5rem}input{flex:1;min-width:0;font-family:ui-monospace,monospace;font-size:1.15rem;letter-spacing:.2em;text-align:center;padding:.65rem .75rem;border-radius:8px;border:1px solid #30363d;background:#0d1117;color:#e6edf3;outline:none}input:focus{border-color:#58a6ff}button{padding:.65rem 1.1rem;border-radius:8px;border:none;background:#238636;color:#fff;font-size:.95rem;font-weight:600;cursor:pointer}button:hover{background:#2ea043}</style></head><body><div class=\"card\"><h1>Authentication required</h1><p>Enter the 4-character token printed by <code>gitx</code> (after <code>/t/</code>), or open the full URL.</p><form action=\"/\" method=\"get\"><input type=\"text\" name=\"t\" placeholder=\"code\" maxlength=\"16\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" autofocus required><button type=\"submit\">Open</button></form></div></body></html>",
        ),
    )
        .into_response()
}

async fn asset_handler(Path(path): Path<String>) -> Response {
    assets::serve_asset(&path)
}

pub fn build_router(state: WebState) -> Router {
    let auth_state = state.auth_enabled.then(|| state.token.clone());
    let api_router = Router::new()
        .route("/status", get(api::get_status))
        .route("/changes", get(api::get_changes))
        .route("/explore", get(api::get_explore))
        .route("/commits", get(api::get_commits))
        .route("/commits/{oid}/files", get(api::get_commit_files))
        .route("/tree", get(api::get_tree))
        .route("/diff", get(api::get_diff))
        .route("/file", get(api::get_file))
        .route("/config", get(api::get_config).post(api::update_config))
        .route("/events", get(api::get_events))
        .route_layer(middleware::from_fn_with_state(
            auth_state,
            require_auth_middleware,
        ));

    Router::new()
        .route("/", get(index_handler))
        .route("/t/{token}", get(token_login_handler))
        .route("/assets/{*path}", get(asset_handler))
        .nest("/api", api_router)
        .layer(middleware::from_fn(security_middleware))
        .with_state(state)
}

pub async fn start_server(
    cwd: PathBuf,
    git: Option<GitService>,
    port: u16,
    auth_enabled: bool,
) -> Result<ServerHandle> {
    let bind_addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(bind_addr).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::AddrInUse {
            anyhow!("Port {port} is already in use on 127.0.0.1. Try a different port with --web <port> or /web <port>.")
        } else {
            anyhow!("Failed to bind 127.0.0.1:{port}: {err}")
        }
    })?;
    let addr = listener
        .local_addr()
        .context("failed to read bound web server address")?;

    let token = generate_token();
    let (changes_tx, _) = broadcast::channel::<()>(32);

    let (watcher, watcher_bridge) = match git.as_ref() {
        Some(svc) => {
            let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<AppEvent>();
            match RepoWatcher::start(svc.repo_root(), svc.git_dir(), ev_tx) {
                Ok(w) => {
                    let tx = changes_tx.clone();
                    let bridge = tokio::spawn(async move {
                        while let Some(ev) = ev_rx.recv().await {
                            if matches!(ev, AppEvent::RepoChanged) {
                                let _ = tx.send(());
                            }
                        }
                    });
                    (Some(Arc::new(w)), Some(bridge))
                }
                Err(_) => (None, None),
            }
        }
        None => (None, None),
    };

    let state = WebState {
        cwd,
        git,
        token: token.clone(),
        auth_enabled,
        changes_tx,
    };
    let app = build_router(state);
    let url = if auth_enabled {
        format!("http://{addr}/t/{token}")
    } else {
        format!("http://{addr}/")
    };

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let server = axum::serve(listener, app).with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });
        let _ = server.await;
    });

    Ok(ServerHandle {
        addr,
        token,
        url,
        shutdown_tx: Some(shutdown_tx),
        task: Some(task),
        _watcher: watcher,
        watcher_bridge,
    })
}
