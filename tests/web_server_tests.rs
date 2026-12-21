use std::fs;
use std::process::Command;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use gitx::config::{GitxConfig, MAX_FONT_SIZE, MIN_FONT_SIZE};
use gitx::git::GitService;
use gitx::web::security::{
    is_allowed_host, is_allowed_origin, resolve_safe_repo_path, validate_rel_path,
};
use gitx::web::start_server;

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

    let cfg = GitxConfig { font_size: 16 };
    cfg.save_to(&cfg_path).unwrap();
    assert_eq!(GitxConfig::load_from(&cfg_path).font_size, 16);

    assert_eq!(
        GitxConfig::parse("# comment\nfont_size = 4\n").font_size,
        MIN_FONT_SIZE
    );
    assert_eq!(GitxConfig::parse("font_size=99\n").font_size, MAX_FONT_SIZE);
    assert_eq!(GitxConfig::parse("invalid").font_size, 14);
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
async fn web_server_without_auth_allows_direct_access() {
    let dir = init_temp_repo();
    let git = GitService::discover(dir.path()).await.unwrap();
    let mut handle = start_server(dir.path().to_path_buf(), git, 0, false)
        .await
        .expect("start server without auth");
    let addr = handle.addr;
    let host = addr.to_string();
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
