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
    is_allowed_host, is_allowed_origin, resolve_safe_repo_path, validate_rel_path,
};
use gitx::web::{is_gitx_tasklist_output, parse_windows_netstat_pids, start_server};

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
    let mut handle = start_server(dir.path().to_path_buf(), git, 0, true)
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

    // Valid token (4 chars) -> 303 redirect setting HttpOnly SameSite=Strict cookie
    assert!(handle.auth_enabled);
    assert_eq!(handle.token.len(), 4);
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
    let err = start_server(dir.path().to_path_buf(), None, addr.port(), true)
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
    let mut handle = start_server(dir.path().to_path_buf(), git, 0, true)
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
async fn web_server_without_auth_allows_direct_access() {
    let dir = init_temp_repo();
    let git = GitService::discover(dir.path()).await.unwrap();
    let mut handle = start_server(dir.path().to_path_buf(), git, 0, false)
        .await
        .expect("start server without auth");
    let addr = handle.addr;
    let host = addr.to_string();
    assert!(!handle.auth_enabled);
    assert_eq!(handle.url, format!("http://{addr}/"));

    let r = raw_http_get(addr, "/", &host, &[]).await;
    assert_eq!(status_code(&r), 200);
    let r = raw_http_get(addr, "/api/status", &host, &[]).await;
    assert_eq!(status_code(&r), 200);
    assert!(r.contains("\"in_repo\":true"));

    // Foreign Host is still rejected even with auth disabled.
    let r = raw_http_get(addr, "/", "evil.example:8787", &[]).await;
    assert_eq!(status_code(&r), 403);

    handle.stop();
}
