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
use axum::routing::{get, post};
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
    pub auth_enabled: bool,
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
        .route("/branches", get(api::get_branches))
        .route("/branches/switch", post(api::switch_branch))
        .route("/git/fetch", post(api::git_fetch))
        .route("/git/pull", post(api::git_pull))
        .route("/prs", get(api::get_prs))
        .route("/commits", get(api::get_commits))
        .route("/commits/{oid}/files", get(api::get_commit_files))
        .route("/tree", get(api::get_tree))
        .route("/diff", get(api::get_diff))
        .route("/file", get(api::get_file))
        .route("/raw", get(api::get_raw))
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

/// Attempts to find and terminate another `gitx` process listening on `port`.
/// Returns `Ok(true)` if at least one matching `gitx` process was killed.
pub async fn kill_existing_gitx_on_port(port: u16) -> Result<bool> {
    let self_pid = std::process::id();
    let killed = tokio::task::spawn_blocking(move || kill_gitx_on_port_sync(port, self_pid))
        .await
        .context("force-kill task panicked")??;

    if killed {
        let bind_addr = SocketAddr::from(([127, 0, 0, 1], port));
        for _ in 0..20 {
            if TcpListener::bind(bind_addr).await.is_ok() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    Ok(killed)
}

#[cfg(target_os = "windows")]
fn kill_gitx_on_port_sync(port: u16, self_pid: u32) -> Result<bool> {
    let out = std::process::Command::new("netstat")
        .args(["-ano", "-p", "TCP"])
        .output()
        .context("failed to run netstat")?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let pids = parse_windows_netstat_pids(&stdout, port, self_pid);
    let mut killed = false;

    for pid in pids {
        let tl = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output();
        let Ok(tl_out) = tl else {
            continue;
        };
        let line = String::from_utf8_lossy(&tl_out.stdout);
        if is_gitx_tasklist_output(&line) {
            let status = std::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/F"])
                .status();
            if status.is_ok_and(|s| s.success()) {
                killed = true;
            }
        }
    }
    Ok(killed)
}

#[cfg(not(target_os = "windows"))]
fn kill_gitx_on_port_sync(port: u16, self_pid: u32) -> Result<bool> {
    let out = std::process::Command::new("lsof")
        .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"])
        .output();
    let Ok(out) = out else {
        return Ok(false);
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut killed = false;
    for raw in stdout.lines() {
        let Ok(pid) = raw.trim().parse::<u32>() else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        let ps = std::process::Command::new("ps")
            .args(["-p", &pid.to_string(), "-o", "comm="])
            .output();
        let Ok(ps_out) = ps else {
            continue;
        };
        let comm = String::from_utf8_lossy(&ps_out.stdout);
        let base = comm.trim().rsplit('/').next().unwrap_or("");
        if base.eq_ignore_ascii_case("gitx") {
            let status = std::process::Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .status();
            if status.is_ok_and(|s| s.success()) {
                killed = true;
            }
        }
    }
    Ok(killed)
}

pub fn parse_windows_netstat_pids(stdout: &str, port: u16, self_pid: u32) -> Vec<u32> {
    let suffix = format!(":{port}");
    let mut pids = Vec::new();
    for line in stdout.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 5 {
            continue;
        }
        if !cols[0].eq_ignore_ascii_case("TCP") {
            continue;
        }
        let local_addr = cols[1];
        if !local_addr.ends_with(&suffix) {
            continue;
        }
        let foreign_addr = cols[2];
        let is_listening = matches!(foreign_addr, "0.0.0.0:0" | "[::]:0" | "*:*")
            || cols[3].eq_ignore_ascii_case("LISTENING");
        if !is_listening {
            continue;
        }
        if let Ok(pid) = cols[4].parse::<u32>()
            && pid != 0
            && pid != self_pid
            && !pids.contains(&pid)
        {
            pids.push(pid);
        }
    }
    pids
}

pub fn is_gitx_tasklist_output(output: &str) -> bool {
    output.lines().any(|line| {
        let trimmed = line.trim();
        let name = trimmed.split(',').next().unwrap_or("").trim_matches('"');
        name.eq_ignore_ascii_case("gitx.exe") || name.eq_ignore_ascii_case("gitx")
    })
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
        auth_enabled,
        shutdown_tx: Some(shutdown_tx),
        task: Some(task),
        _watcher: watcher,
        watcher_bridge,
    })
}
