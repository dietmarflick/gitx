use std::fs;
use std::process::Command;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use gitx::config::{
    DEFAULT_LIST_SPACING, FontFamily, GitxConfig, MAX_FONT_SIZE, MAX_LIST_SPACING, MIN_FONT_SIZE,
    MIN_LIST_SPACING, PullStrategy, ThemeMode,
};
use gitx::git::GitService;
use gitx::web::security::{
    is_allowed_host, is_allowed_origin, is_same_origin, is_valid_host_header,
    resolve_safe_repo_path, validate_rel_path,
};
use gitx::web::{
    is_gitx_tasklist_output, parse_preferred_ipv4_from_ipconfig, parse_windows_netstat_pids,
    render_qr_lines, start_server,
};

async fn raw_http_get(
    addr: std::net::SocketAddr,
    path: &str,
    host: &str,
    extra_headers: &[(&str, &str)],
) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let mut req = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.expect("write");
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.expect("read");
    String::from_utf8_lossy(&buf).to_string()
}

fn status_code(resp: &str) -> u16 {
    resp.lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .unwrap_or(0)
}

fn header_value<'a>(resp: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{}:", name.to_ascii_lowercase());
    resp.lines().find_map(|line| {
        if line.to_ascii_lowercase().starts_with(&needle) {
            Some(line[needle.len()..].trim())
        } else {
            None
        }
    })
}

fn init_temp_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .env("GIT_AUTHOR_NAME", "Test User")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test User")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-b", "main"]);
    fs::write(dir.path().join("hello.txt"), "hello world\n").unwrap();
    run(&["add", "hello.txt"]);
    run(&["commit", "-m", "initial commit"]);
    fs::write(dir.path().join("hello.txt"), "hello rust\n").unwrap();
    dir
}

#[test]
fn host_and_origin_allowlist() {
    assert!(is_allowed_host("127.0.0.1:8787"));
    assert!(is_allowed_host("localhost:8787"));
    assert!(is_allowed_host("localhost"));
    assert!(is_allowed_host("[::1]:8787"));
    assert!(!is_allowed_host("evil.com"));
    assert!(!is_allowed_host("127.0.0.1.evil.com:8787"));
    assert!(!is_allowed_host("192.168.1.5:8787"));
    assert!(!is_allowed_host("localhost:notaport"));

    assert!(is_allowed_origin("http://127.0.0.1:8787"));
    assert!(is_allowed_origin("http://localhost:8787"));
    assert!(is_allowed_origin("http://[::1]:8787"));
    assert!(!is_allowed_origin("http://evil.com"));
    assert!(!is_allowed_origin("https://localhost.evil.com"));
    assert!(!is_allowed_origin("null"));

    assert!(is_valid_host_header("192.168.1.5:8787"));
    assert!(is_valid_host_header("my-host.local:8787"));
    assert!(!is_valid_host_header("evil.com/path"));
    assert!(!is_valid_host_header("user@evil.com:8787"));
    assert!(!is_valid_host_header(""));

    assert!(is_same_origin(
        "http://192.168.1.5:8787",
        "192.168.1.5:8787"
    ));
    assert!(!is_same_origin("http://evil.com", "192.168.1.5:8787"));
    assert!(!is_same_origin("null", "192.168.1.5:8787"));
}

#[test]
fn path_validation_blocks_traversal_and_git_dir() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    fs::write(dir.path().join(".git/config"), "[core]\n").unwrap();
    fs::write(dir.path().join("ok.txt"), "ok\n").unwrap();

    assert!(validate_rel_path("ok.txt").is_ok());
    assert!(validate_rel_path("src/main.rs").is_ok());
    assert!(validate_rel_path("../secret").is_err());
    assert!(validate_rel_path("a/../../secret").is_err());
    assert!(validate_rel_path("/etc/passwd").is_err());
    assert!(validate_rel_path(".git/config").is_err());
    assert!(validate_rel_path("sub/.git/HEAD").is_err());

    assert!(resolve_safe_repo_path(dir.path(), "ok.txt").is_ok());
    assert!(resolve_safe_repo_path(dir.path(), ".git/config").is_err());
    assert!(resolve_safe_repo_path(dir.path(), "../secret").is_err());
}

#[test]
fn config_parses_clamps_and_saves_font_size() {
    let dir = tempfile::tempdir().unwrap();
    let cfg_path = dir.path().join(".gitx.conf");

    let cfg = GitxConfig {
        font_size: 16,
        list_spacing: 2,
        font_family: FontFamily::Jetbrains,
        theme: ThemeMode::Light,
        pull_strategy: PullStrategy::Rebase,
    };
    cfg.save_to(&cfg_path).unwrap();
    let loaded = GitxConfig::load_from(&cfg_path);
    assert_eq!(loaded.font_size, 16);
    assert_eq!(loaded.list_spacing, 2);
    assert_eq!(loaded.font_family, FontFamily::Jetbrains);
    assert_eq!(loaded.theme, ThemeMode::Light);
    assert_eq!(loaded.pull_strategy, PullStrategy::Rebase);

    // Backwards-compatible legacy config with only font_size
    let legacy = GitxConfig::parse("# comment\nfont_size = 4\n");
    assert_eq!(legacy.font_size, MIN_FONT_SIZE);
    assert_eq!(legacy.list_spacing, DEFAULT_LIST_SPACING);
    assert_eq!(legacy.font_family, FontFamily::SystemMono);
    assert_eq!(legacy.theme, ThemeMode::Dark);
    assert_eq!(legacy.pull_strategy, PullStrategy::FfOnly);

    assert_eq!(
        GitxConfig::parse("list_spacing=99\n").list_spacing,
        MAX_LIST_SPACING
    );
    assert_eq!(
        GitxConfig::parse("list_spacing=0\n").list_spacing,
        MIN_LIST_SPACING
    );

    assert_eq!(GitxConfig::parse("font_size=99\n").font_size, MAX_FONT_SIZE);
    assert_eq!(GitxConfig::parse("invalid").font_size, 14);
    assert_eq!(
        GitxConfig::parse("theme=light\npull_strategy=merge\n").pull_strategy,
        PullStrategy::Merge
    );
}

#[tokio::test]
async fn web_server_enforces_auth_host_origin_and_serves_api() {
    let dir = init_temp_repo();
    let git = GitService::discover(dir.path()).await.unwrap();
    let mut handle = start_server(dir.path().to_path_buf(), git, 0, false)
        .await
        .expect("start server");
    let addr = handle.addr;
    let host = addr.to_string();

    // Missing token -> 401
    let r = raw_http_get(addr, "/", &host, &[]).await;
    assert_eq!(status_code(&r), 401);
    let r = raw_http_get(addr, "/api/status", &host, &[]).await;
    assert_eq!(status_code(&r), 401);

    // Foreign Host -> 403
    let r = raw_http_get(addr, "/", "evil.example:8787", &[]).await;
    assert_eq!(status_code(&r), 403);

    // Foreign Origin -> 403
    let r = raw_http_get(addr, "/", &host, &[("Origin", "http://evil.example")]).await;
    assert_eq!(status_code(&r), 403);

    // Valid token (32 hex chars / 128-bit) -> 303 redirect setting HttpOnly SameSite=Lax cookie
    assert!(!handle.allow_network);
    assert_eq!(handle.token.len(), 32);
    assert!(handle.token.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(handle.url.ends_with(&format!("/t/{}", handle.token)));
    let token_path = format!("/t/{}", handle.token);
    let r = raw_http_get(addr, &token_path, &host, &[]).await;
    assert_eq!(status_code(&r), 303);
    assert_eq!(header_value(&r, "location"), Some("/"));
    // Legacy query parameter `?t=` still works
    let legacy_path = format!("/?t={}", handle.token);
    let r_legacy = raw_http_get(addr, &legacy_path, &host, &[]).await;
    assert_eq!(status_code(&r_legacy), 303);
    let set_cookie = header_value(&r, "set-cookie").expect("set-cookie header");
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    let cookie = set_cookie.split(';').next().unwrap();

    // Index & bundled JS served with cookie
    let r = raw_http_get(addr, "/", &host, &[("Cookie", cookie)]).await;
    assert_eq!(status_code(&r), 200);
    assert!(r.contains("/assets/app.js"));
    let r = raw_http_get(addr, "/assets/app.js", &host, &[]).await;
    assert_eq!(status_code(&r), 200);

    // API routes
    let r = raw_http_get(addr, "/api/status", &host, &[("Cookie", cookie)]).await;
    assert_eq!(status_code(&r), 200);
    assert!(r.contains("\"in_repo\":true"));

    let r = raw_http_get(addr, "/api/changes", &host, &[("Cookie", cookie)]).await;
    assert_eq!(status_code(&r), 200);
    assert!(r.contains("hello.txt"));

    let r = raw_http_get(addr, "/api/explore", &host, &[("Cookie", cookie)]).await;
    assert_eq!(status_code(&r), 200);
    assert!(r.contains("hello.txt"));

    let r = raw_http_get(addr, "/api/commits", &host, &[("Cookie", cookie)]).await;
    assert_eq!(status_code(&r), 200);
    assert!(r.contains("initial commit"));

    let r = raw_http_get(addr, "/api/tree", &host, &[("Cookie", cookie)]).await;
    assert_eq!(status_code(&r), 200);
    assert!(r.contains("initial commit"));

    let r = raw_http_get(
        addr,
        "/api/diff?source=unstaged&path=hello.txt",
        &host,
        &[("Cookie", cookie)],
    )
    .await;
    assert_eq!(status_code(&r), 200);
    assert!(r.contains("rust"));
    assert!(r.contains("world"));

    let r = raw_http_get(
        addr,
        "/api/file?source=local&path=.git/config",
        &host,
        &[("Cookie", cookie)],
    )
    .await;
    assert_eq!(status_code(&r), 403);

    let r = raw_http_get(
        addr,
        "/api/file?source=local&path=../escape.txt",
        &host,
        &[("Cookie", cookie)],
    )
    .await;
    assert_eq!(status_code(&r), 400);

    // Port already in use returns clear error
    let err = start_server(dir.path().to_path_buf(), None, addr.port(), false)
        .await
        .expect_err("should fail on port in use");
    assert!(err.to_string().contains("already in use"));

    handle.stop();
}

#[tokio::test]
async fn web_server_serves_vendor_assets_and_raw_files() {
    let dir = init_temp_repo();
    fs::write(
        dir.path().join("README.md"),
        "# Hello\n\n```rust\nfn main() {}\n```\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("diagram.svg"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"></svg>",
    )
    .unwrap();
    fs::write(
        dir.path().join("process.bpmn"),
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><definitions/>",
    )
    .unwrap();
    let png_bytes: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    fs::write(dir.path().join("tiny.png"), png_bytes).unwrap();

    // Stage README.md to verify staged raw fetch
    let add = Command::new("git")
        .args(["add", "README.md"])
        .current_dir(dir.path())
        .output()
        .expect("git add");
    assert!(add.status.success());

    let git = GitService::discover(dir.path()).await.unwrap();
    let mut handle = start_server(dir.path().to_path_buf(), git, 0, false)
        .await
        .expect("start server");
    let addr = handle.addr;
    let host = addr.to_string();

    let login = raw_http_get(addr, &format!("/t/{}", handle.token), &host, &[]).await;
    let set_cookie = header_value(&login, "set-cookie").expect("set-cookie header");
    let cookie = set_cookie.split(';').next().unwrap();

    // Vendor assets are served with caching
    for (asset, expected_ct) in [
        ("/assets/markdown.js", "application/javascript"),
        ("/assets/mermaid-viewer.js", "application/javascript"),
        ("/assets/bpmn-viewer.js", "application/javascript"),
        ("/assets/vendor/marked.min.js", "application/javascript"),
        ("/assets/vendor/highlight.min.js", "application/javascript"),
        ("/assets/vendor/highlight-github-dark.css", "text/css"),
        ("/assets/vendor/mermaid.min.js", "application/javascript"),
        (
            "/assets/vendor/bpmn-navigated-viewer.production.min.js",
            "application/javascript",
        ),
        ("/assets/vendor/diagram-js.css", "text/css"),
        ("/assets/vendor/bpmn-js.css", "text/css"),
    ] {
        let r = raw_http_get(addr, asset, &host, &[]).await;
        assert_eq!(status_code(&r), 200, "asset failed: {asset}");
        let ct = header_value(&r, "content-type").unwrap_or("");
        assert!(
            ct.contains(expected_ct),
            "unexpected content-type for {asset}: {ct}"
        );
    }

    // /api/raw requires auth and rejects traversal / .git
    let r = raw_http_get(addr, "/api/raw?source=local&path=README.md", &host, &[]).await;
    assert_eq!(status_code(&r), 401);
    let r = raw_http_get(
        addr,
        "/api/raw?source=local&path=.git/config",
        &host,
        &[("Cookie", cookie)],
    )
    .await;
    assert_eq!(status_code(&r), 403);
    let r = raw_http_get(
        addr,
        "/api/raw?source=local&path=../secret",
        &host,
        &[("Cookie", cookie)],
    )
    .await;
    assert_eq!(status_code(&r), 400);

    // Markdown, SVG (with sandbox CSP), BPMN, PNG
    let r = raw_http_get(
        addr,
        "/api/raw?source=staged&path=README.md",
        &host,
        &[("Cookie", cookie)],
    )
    .await;
    assert_eq!(status_code(&r), 200);
    assert!(
        header_value(&r, "content-type")
            .unwrap_or("")
            .contains("text/markdown")
    );
    assert!(r.contains("# Hello"));

    let r = raw_http_get(
        addr,
        "/api/raw?source=working&path=diagram.svg",
        &host,
        &[("Cookie", cookie)],
    )
    .await;
    assert_eq!(status_code(&r), 200);
    assert_eq!(header_value(&r, "content-type"), Some("image/svg+xml"));
    let csp = header_value(&r, "content-security-policy").unwrap_or("");
    assert!(
        csp.contains("sandbox"),
        "expected sandbox CSP for SVG, got: {csp}"
    );

    let r = raw_http_get(
        addr,
        "/api/raw?source=working&path=process.bpmn",
        &host,
        &[("Cookie", cookie)],
    )
    .await;
    assert_eq!(status_code(&r), 200);
    assert!(
        header_value(&r, "content-type")
            .unwrap_or("")
            .contains("application/xml")
    );

    let r = raw_http_get(
        addr,
        "/api/raw?source=local&path=tiny.png",
        &host,
        &[("Cookie", cookie)],
    )
    .await;
    assert_eq!(status_code(&r), 200);
    assert_eq!(header_value(&r, "content-type"), Some("image/png"));

    handle.stop();
}

#[test]
fn parses_windows_netstat_and_tasklist_for_force_kill() {
    let netstat = "\
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    127.0.0.1:8787         0.0.0.0:0              LISTENING       1234
  TCP    127.0.0.1:8787         0.0.0.0:0              LISTENING       9999
  TCP    127.0.0.1:87870        0.0.0.0:0              LISTENING       5555
  TCP    127.0.0.1:8787         127.0.0.1:54321        ESTABLISHED     4321
  TCP    [::1]:8787             [::]:0                 LISTENING       6789
";
    assert_eq!(
        parse_windows_netstat_pids(netstat, 8787, 9999),
        vec![1234, 6789]
    );

    let netstat_de = "\
Aktive Verbindungen

  Proto  Lokale Adresse         Remoteadresse          Status           PID
  TCP    127.0.0.1:8787         0.0.0.0:0              ABHREN          2468
  TCP    127.0.0.1:8787         127.0.0.1:51234        HERGESTELLT      1357
";
    assert_eq!(
        parse_windows_netstat_pids(netstat_de, 8787, 9999),
        vec![2468]
    );

    assert!(is_gitx_tasklist_output(
        "\"gitx.exe\",\"1234\",\"Console\",\"1\",\"12,345 K\"\r\n"
    ));
    assert!(is_gitx_tasklist_output("\"GITX.EXE\",\"1234\""));
    assert!(!is_gitx_tasklist_output(
        "\"node.exe\",\"1234\",\"Console\",\"1\",\"50,000 K\"\r\n"
    ));
    assert!(!is_gitx_tasklist_output("INFO: No tasks are running"));
}

#[tokio::test]
async fn web_server_network_mode_enforces_auth_and_same_origin() {
    let dir = init_temp_repo();
    let git = GitService::discover(dir.path()).await.unwrap();
    let mut handle = start_server(dir.path().to_path_buf(), git, 0, true)
        .await
        .expect("start server in network mode");
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], handle.addr.port()));
    let lan_host = format!("192.168.1.50:{}", handle.addr.port());
    let lan_origin = format!("http://{lan_host}");

    assert!(handle.allow_network);
    assert!(handle.addr.ip().is_unspecified());
    assert_eq!(handle.token.len(), 32);

    // Non-loopback Host is accepted, but auth is still required.
    let r = raw_http_get(addr, "/", &lan_host, &[]).await;
    assert_eq!(status_code(&r), 401);
    let r = raw_http_get(addr, "/api/status", &lan_host, &[]).await;
    assert_eq!(status_code(&r), 401);

    // Matching Origin is allowed; cross-origin is rejected.
    let r = raw_http_get(addr, "/", &lan_host, &[("Origin", &lan_origin)]).await;
    assert_eq!(status_code(&r), 401);
    let r = raw_http_get(addr, "/", &lan_host, &[("Origin", "http://evil.example")]).await;
    assert_eq!(status_code(&r), 403);

    // Malformed Host is rejected.
    let r = raw_http_get(addr, "/", "evil.example/bad", &[]).await;
    assert_eq!(status_code(&r), 403);

    // Full-length token login and API access work with LAN Host.
    let login = raw_http_get(
        addr,
        &format!("/t/{}", handle.token),
        &lan_host,
        &[("Origin", &lan_origin)],
    )
    .await;
    assert_eq!(status_code(&login), 303);
    let set_cookie = header_value(&login, "set-cookie").expect("set-cookie header");
    let cookie = set_cookie.split(';').next().unwrap();

    let r = raw_http_get(addr, "/api/status", &lan_host, &[("Cookie", cookie)]).await;
    assert_eq!(status_code(&r), 200);
    assert!(r.contains("\"in_repo\":true"));

    handle.stop();
}

#[test]
fn render_qr_lines_produces_half_block_square_with_quiet_zone() {
    let lines = render_qr_lines("http://192.168.1.50:8787/t/0123456789abcdef0123456789abcdef")
        .expect("render qr");
    assert!(lines.len() >= 15);
    let widths: Vec<usize> = lines
        .iter()
        .map(|l| l.spans.iter().map(|s| s.content.chars().count()).sum())
        .collect();
    let expected_w = widths[0];
    assert!(widths.iter().all(|&w| w == expected_w));
    // Top row is part of the 2-module white quiet zone.
    assert!(lines[0].spans[0].content.chars().all(|c| c == ' '));
    // Body contains dark half/full block characters.
    assert!(lines.iter().any(|l| {
        l.spans[0]
            .content
            .chars()
            .any(|c| matches!(c, '█' | '▀' | '▄'))
    }));
}

#[test]
fn parse_preferred_ipv4_from_ipconfig_skips_wsl_and_prefers_192_168() {
    let sample_en = "\
Ethernet adapter vEthernet (WSL (Hyper-V firewall)):

   IPv4 Address. . . . . . . . . . . : 172.23.160.1
   Subnet Mask . . . . . . . . . . . : 255.255.240.0

Wireless LAN adapter Wi-Fi:

   IPv4 Address. . . . . . . . . . . : 192.168.0.119(Preferred)
   Subnet Mask . . . . . . . . . . . : 255.255.255.0
";
    assert_eq!(
        parse_preferred_ipv4_from_ipconfig(sample_en)
            .unwrap()
            .to_string(),
        "192.168.0.119"
    );

    let sample_de = "\
Ethernet-Adapter vEthernet (WSL):

   IPv4-Adresse  . . . . . . . . . . : 172.23.160.1

Drahtlos-LAN-Adapter WLAN:

   IPv4-Adresse  . . . . . . . . . . : 192.168.0.42(Bevorzugt)
";
    assert_eq!(
        parse_preferred_ipv4_from_ipconfig(sample_de)
            .unwrap()
            .to_string(),
        "192.168.0.42"
    );
}

async fn raw_http_post_json(
    addr: std::net::SocketAddr,
    path: &str,
    cookie: &str,
    body: &str,
) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        addr.port(),
        body.len()
    );
    stream.write_all(req.as_bytes()).await.expect("write");
    let mut buf = String::new();
    stream.read_to_string(&mut buf).await.expect("read");
    buf
}

#[tokio::test]
async fn web_server_lists_and_switches_child_repos_and_back_to_root() {
    let root = tempfile::tempdir().unwrap();
    let child_repo = root.path().join("repo_a");
    fs::create_dir_all(&child_repo).unwrap();
    let run = |dir: &std::path::Path, args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git command");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&child_repo, &["init", "-b", "main"]);
    run(&child_repo, &["config", "user.name", "Test User"]);
    run(&child_repo, &["config", "user.email", "test@example.com"]);
    fs::write(child_repo.join("hello.txt"), "hi\n").unwrap();
    run(&child_repo, &["add", "."]);
    run(&child_repo, &["commit", "-m", "initial"]);

    // Non-git folder with a nested grandchild repo (should NOT appear in /api/repos)
    let nested = root.path().join("plain").join("deep_repo");
    fs::create_dir_all(nested.join(".git")).unwrap();

    let mut handle = start_server(root.path().to_path_buf(), None, 0, false)
        .await
        .expect("start server");
    let addr = handle.addr;
    let host = format!("127.0.0.1:{}", addr.port());
    let cookie = format!("gitx_token={}", handle.token);
    let cookie_hdr = [("Cookie", cookie.as_str())];

    // Initial status is non-repo
    let st = raw_http_get(addr, "/api/status", &host, &cookie_hdr).await;
    assert_eq!(status_code(&st), 200);
    assert!(st.contains("\"in_repo\":false"), "body: {st}");

    // /api/repos lists only first-level git repos and their statuses
    let repos = raw_http_get(addr, "/api/repos", &host, &cookie_hdr).await;
    assert_eq!(status_code(&repos), 200);
    assert!(repos.contains("\"root_is_repo\":false"), "body: {repos}");
    assert!(repos.contains("\"repo_a\""), "body: {repos}");
    assert!(repos.contains("\"repo_a\":\"clean\""), "body: {repos}");
    assert!(!repos.contains("deep_repo"), "body: {repos}");

    // Modify a file in repo_a and confirm repo_statuses reflects unstaged change
    fs::write(child_repo.join("hello.txt"), "modified\n").unwrap();
    let repos_dirty = raw_http_get(addr, "/api/repos", &host, &cookie_hdr).await;
    assert_eq!(status_code(&repos_dirty), 200);
    assert!(
        repos_dirty.contains("\"repo_a\":\"unstaged\""),
        "body: {repos_dirty}"
    );
    fs::write(child_repo.join("hello.txt"), "hi\n").unwrap();

    // Reject path traversal
    let bad = raw_http_post_json(addr, "/api/repos/switch", &cookie, "{\"name\":\"../etc\"}").await;
    assert_eq!(status_code(&bad), 400);

    // Switch into child repo_a
    let sw = raw_http_post_json(addr, "/api/repos/switch", &cookie, "{\"name\":\"repo_a\"}").await;
    assert_eq!(status_code(&sw), 200, "body: {sw}");
    assert!(sw.contains("\"in_repo\":true"), "body: {sw}");

    // Explore now shows only repo_a contents
    let exp = raw_http_get(addr, "/api/explore", &host, &cookie_hdr).await;
    assert_eq!(status_code(&exp), 200);
    assert!(exp.contains("\"in_repo\":true"), "body: {exp}");
    assert!(exp.contains("hello.txt"), "body: {exp}");
    assert!(!exp.contains("plain"), "body: {exp}");

    // /api/repos reports active_repo
    let repos_active = raw_http_get(addr, "/api/repos", &host, &cookie_hdr).await;
    assert!(
        repos_active.contains("\"active_repo\":\"repo_a\""),
        "body: {repos_active}"
    );

    // Switch back to root
    let back = raw_http_post_json(addr, "/api/repos/switch", &cookie, "{\"name\":null}").await;
    assert_eq!(status_code(&back), 200, "body: {back}");
    assert!(back.contains("\"in_repo\":false"), "body: {back}");

    let st_after = raw_http_get(addr, "/api/status", &host, &cookie_hdr).await;
    assert!(st_after.contains("\"in_repo\":false"), "body: {st_after}");

    handle.stop();
}
