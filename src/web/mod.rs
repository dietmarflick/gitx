pub mod api;
pub mod assets;
pub mod security;

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result, anyhow};
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use qrcode::{Color as QrColor, QrCode};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::event::AppEvent;
use crate::explore::discover_child_repos;
use crate::git::{GitService, RepoStatus};
use crate::watcher::RepoWatcher;

use self::security::{
    TOKEN_COOKIE_NAME, constant_time_eq, extract_cookie_token, generate_token,
    require_auth_middleware, security_middleware,
};

pub const DEFAULT_PORT: u16 = 8787;

pub struct ActiveWorkspace {
    pub cwd: PathBuf,
    pub git: Option<GitService>,
    pub active_repo: Option<String>,
    watcher: Option<RepoWatcher>,
    watcher_bridge: Option<JoinHandle<()>>,
}

impl ActiveWorkspace {
    fn stop_watcher(&mut self) {
        if let Some(bridge) = self.watcher_bridge.take() {
            bridge.abort();
        }
        self.watcher = None;
    }
}

#[derive(Clone)]
pub struct WebState {
    pub root_cwd: PathBuf,
    pub root_is_repo: bool,
    pub active: Arc<RwLock<ActiveWorkspace>>,
    pub token: String,
    pub allow_network: bool,
    pub changes_tx: broadcast::Sender<()>,
}

impl WebState {
    pub fn snapshot(&self) -> (PathBuf, Option<GitService>) {
        let guard = self
            .active
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (guard.cwd.clone(), guard.git.clone())
    }

    pub fn active_repo(&self) -> Option<String> {
        let guard = self
            .active
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.active_repo.clone()
    }

    pub fn root_name(&self) -> String {
        self.root_cwd
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.root_cwd.display().to_string())
    }

    pub async fn switch_repo(
        &self,
        name: Option<String>,
    ) -> Result<RepoStatus, (StatusCode, String)> {
        if self.root_is_repo {
            return Err((
                StatusCode::BAD_REQUEST,
                "Repository switching is only available when opened in a non-git root folder."
                    .to_string(),
            ));
        }

        match name {
            None => {
                {
                    let mut guard = self
                        .active
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.stop_watcher();
                    guard.cwd = self.root_cwd.clone();
                    guard.git = None;
                    guard.active_repo = None;
                }
                let _ = self.changes_tx.send(());
                Ok(RepoStatus::not_a_repo(self.root_name()))
            }
            Some(raw_name) => {
                let trimmed = raw_name.trim();
                if trimmed.is_empty()
                    || trimmed.contains('/')
                    || trimmed.contains('\\')
                    || trimmed.contains('\0')
                    || trimmed == "."
                    || trimmed == ".."
                {
                    return Err((
                        StatusCode::BAD_REQUEST,
                        "Invalid repository name".to_string(),
                    ));
                }
                let repos = discover_child_repos(&self.root_cwd);
                let Some(child) = repos.into_iter().find(|r| r.name == trimmed) else {
                    return Err((
                        StatusCode::NOT_FOUND,
                        format!("Repository '{trimmed}' not found"),
                    ));
                };
                let discovered = GitService::discover(&child.path)
                    .await
                    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
                let Some(svc) = discovered else {
                    return Err((
                        StatusCode::BAD_REQUEST,
                        format!("'{trimmed}' is not a valid Git repository"),
                    ));
                };
                let (watcher, watcher_bridge) = start_web_watcher(Some(&svc), &self.changes_tx);
                let status = svc
                    .status()
                    .await
                    .unwrap_or_else(|_| RepoStatus::not_a_repo(svc.repo_name()));
                {
                    let mut guard = self
                        .active
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.stop_watcher();
                    guard.cwd = child.path;
                    guard.git = Some(svc);
                    guard.active_repo = Some(child.name);
                    guard.watcher = watcher;
                    guard.watcher_bridge = watcher_bridge;
                }
                let _ = self.changes_tx.send(());
                Ok(status)
            }
        }
    }
}

pub struct ServerHandle {
    pub addr: SocketAddr,
    pub token: String,
    pub url: String,
    pub allow_network: bool,
    pub network_url: Option<String>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
    active: Arc<RwLock<ActiveWorkspace>>,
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
        if let Ok(mut guard) = self.active.write() {
            guard.stop_watcher();
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }

    pub async fn wait_shutdown(mut self) {
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
        if let Ok(mut guard) = self.active.write() {
            guard.stop_watcher();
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
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>gitx – Sign in</title><style>body{font-family:system-ui,sans-serif;background:#0f1117;color:#e6edf3;display:grid;place-items:center;min-height:100dvh;margin:0;padding:1.5rem}.card{width:100%;max-width:460px;background:#161b22;border:1px solid #30363d;border-radius:12px;padding:1.5rem;box-sizing:border-box}h1{margin:0 0 .5rem;font-size:1.25rem}p{margin:0 0 1.25rem;color:#8b949e;line-height:1.5;font-size:.95rem}form{display:flex;gap:.5rem}input{flex:1;min-width:0;font-family:ui-monospace,monospace;font-size:.9rem;letter-spacing:.04em;text-align:center;padding:.65rem .75rem;border-radius:8px;border:1px solid #30363d;background:#0d1117;color:#e6edf3;outline:none}input:focus{border-color:#58a6ff}button{padding:.65rem 1.1rem;border-radius:8px;border:none;background:#238636;color:#fff;font-size:.95rem;font-weight:600;cursor:pointer}button:hover{background:#2ea043}</style></head><body><div class=\"card\"><h1>Authentication required</h1><p>Enter the token printed by <code>gitx</code> (after <code>/t/</code>), or open the full URL.</p><form action=\"/\" method=\"get\"><input type=\"text\" name=\"t\" placeholder=\"token\" maxlength=\"64\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" autofocus required><button type=\"submit\">Open</button></form></div></body></html>",
        ),
    )
        .into_response()
}

async fn asset_handler(Path(path): Path<String>) -> Response {
    assets::serve_asset(&path)
}

pub fn build_router(state: WebState) -> Router {
    let allow_network = state.allow_network;
    let api_router = Router::new()
        .route("/status", get(api::get_status))
        .route("/repos", get(api::get_repos))
        .route("/repos/switch", post(api::switch_repo))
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
            state.token.clone(),
            require_auth_middleware,
        ));

    Router::new()
        .route("/", get(index_handler))
        .route("/t/{token}", get(token_login_handler))
        .route("/assets/{*path}", get(asset_handler))
        .nest("/api", api_router)
        .layer(middleware::from_fn_with_state(
            allow_network,
            security_middleware,
        ))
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

fn is_virtual_adapter_header(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.contains("wsl")
        || lower.contains("vethernet")
        || lower.contains("docker")
        || lower.contains("hyper-v")
        || lower.contains("virtualbox")
        || lower.contains("vmware")
        || lower.contains("loopback")
}

fn ipv4_lan_priority(ip: std::net::Ipv4Addr) -> u8 {
    let o = ip.octets();
    if o[0] == 192 && o[1] == 168 {
        0
    } else if o[0] == 10 {
        1
    } else if o[0] == 172 && (16..=31).contains(&o[1]) {
        2
    } else {
        3
    }
}

/// Parses `ipconfig` / `ipconfig.exe` output and returns the preferred non-virtual LAN IPv4
/// address (prioritizing `192.168.*`, then `10.*`, then `172.16.0.0/12`).
pub fn parse_preferred_ipv4_from_ipconfig(output: &str) -> Option<IpAddr> {
    let mut best: Option<(u8, std::net::Ipv4Addr)> = None;
    let mut skip_adapter = false;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Adapter section headers start at column 0 and end with ':'.
        if !line.starts_with(char::is_whitespace) && trimmed.ends_with(':') {
            skip_adapter = is_virtual_adapter_header(trimmed);
            continue;
        }
        if skip_adapter {
            continue;
        }
        if !trimmed.to_ascii_lowercase().contains("ipv4") {
            continue;
        }
        let Some((_, rhs)) = trimmed.split_once(':') else {
            continue;
        };
        let candidate = rhs
            .trim()
            .split(|c: char| c.is_ascii_whitespace() || c == '(')
            .next()
            .unwrap_or("");
        let Ok(ip) = candidate.parse::<std::net::Ipv4Addr>() else {
            continue;
        };
        if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() {
            continue;
        }
        let prio = ipv4_lan_priority(ip);
        if best.is_none_or(|(best_prio, _)| prio < best_prio) {
            best = Some((prio, ip));
        }
    }

    best.map(|(_, ip)| IpAddr::V4(ip))
}

fn detect_wsl_host_lan_ip() -> Option<IpAddr> {
    #[cfg(target_os = "linux")]
    {
        let version = std::fs::read_to_string("/proc/version").ok()?;
        let lower = version.to_ascii_lowercase();
        if !lower.contains("microsoft") && !lower.contains("wsl") {
            return None;
        }
        let out = std::process::Command::new("ipconfig.exe").output().ok()?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        parse_preferred_ipv4_from_ipconfig(&stdout)
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

fn detect_local_ip() -> Option<IpAddr> {
    if let Some(ip) = detect_wsl_host_lan_ip() {
        return Some(ip);
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = std::process::Command::new("ipconfig").output() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if let Some(ip) = parse_preferred_ipv4_from_ipconfig(&stdout) {
                return Some(ip);
            }
        }
    }
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    // Does not send any packets; queries the OS routing table for the outbound interface IP.
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        None
    } else {
        Some(ip)
    }
}

fn start_web_watcher(
    git: Option<&GitService>,
    changes_tx: &broadcast::Sender<()>,
) -> (Option<RepoWatcher>, Option<JoinHandle<()>>) {
    let Some(svc) = git else {
        return (None, None);
    };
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
            (Some(w), Some(bridge))
        }
        Err(_) => (None, None),
    }
}

pub async fn start_server(
    cwd: PathBuf,
    git: Option<GitService>,
    port: u16,
    allow_network: bool,
) -> Result<ServerHandle> {
    let bind_ip = if allow_network {
        [0, 0, 0, 0]
    } else {
        [127, 0, 0, 1]
    };
    let bind_addr = SocketAddr::from((bind_ip, port));
    let listener = TcpListener::bind(bind_addr).await.map_err(|err| {
        if err.kind() == std::io::ErrorKind::AddrInUse {
            anyhow!("Port {port} is already in use on {}. Try a different port with --web <port> or /web <port>.", bind_addr.ip())
        } else {
            anyhow!("Failed to bind {bind_addr}: {err}")
        }
    })?;
    let addr = listener
        .local_addr()
        .context("failed to read bound web server address")?;

    let token = generate_token();
    let (changes_tx, _) = broadcast::channel::<()>(32);

    let root_is_repo = git.is_some();
    let (watcher, watcher_bridge) = start_web_watcher(git.as_ref(), &changes_tx);
    let active = Arc::new(RwLock::new(ActiveWorkspace {
        cwd: cwd.clone(),
        git,
        active_repo: None,
        watcher,
        watcher_bridge,
    }));

    let state = WebState {
        root_cwd: cwd,
        root_is_repo,
        active: Arc::clone(&active),
        token: token.clone(),
        allow_network,
        changes_tx,
    };
    let app = build_router(state);
    let url = format!("http://127.0.0.1:{}/t/{token}", addr.port());
    let network_url = if allow_network {
        detect_local_ip().map(|ip| format!("http://{ip}:{}/t/{token}", addr.port()))
    } else {
        None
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
        allow_network,
        network_url,
        shutdown_tx: Some(shutdown_tx),
        task: Some(task),
        active,
    })
}

/// Renders `text` as a scannable Unicode half-block QR code with a white quiet zone.
pub fn render_qr_lines(text: &str) -> Result<Vec<Line<'static>>> {
    let code =
        QrCode::new(text.as_bytes()).map_err(|err| anyhow!("failed to encode QR code: {err:?}"))?;
    let width = code.width();
    let colors = code.to_colors();
    let quiet: isize = 2;
    let total = width as isize + quiet * 2;
    let qr_style = Style::default().fg(Color::Black).bg(Color::White);

    let is_dark = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= width as isize || y >= width as isize {
            false
        } else {
            colors[y as usize * width + x as usize] == QrColor::Dark
        }
    };

    let mut lines = Vec::new();
    let mut y = -quiet;
    while y < width as isize + quiet {
        let mut row = String::with_capacity(total as usize);
        let mut x = -quiet;
        while x < width as isize + quiet {
            let top = is_dark(x, y);
            let bottom = is_dark(x, y + 1);
            let ch = match (top, bottom) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            };
            row.push(ch);
            x += 1;
        }
        lines.push(Line::from(Span::styled(row, qr_style)));
        y += 2;
    }

    Ok(lines)
}
