use std::path::{Component, Path, PathBuf};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rand::RngCore;

pub const TOKEN_COOKIE_NAME: &str = "gitx_token";

/// Generates a 4-character lowercase hex token.
pub fn generate_token() -> String {
    let mut bytes = [0u8; 2];
    rand::rng().fill_bytes(&mut bytes);
    let mut out = String::with_capacity(4);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Constant-time string comparison to avoid timing side channels on token checks.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Returns true only when `host` refers to loopback (`localhost`, `127.0.0.1`, `[::1]`)
/// with an optional valid numeric port.
pub fn is_allowed_host(host: &str) -> bool {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return false;
    }

    let (hostname, port_opt) = if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((ipv6, after)) = rest.split_once(']') else {
            return false;
        };
        let port = if after.is_empty() {
            None
        } else if let Some(p) = after.strip_prefix(':') {
            Some(p)
        } else {
            return false;
        };
        (ipv6, port)
    } else if let Some((h, p)) = trimmed.rsplit_once(':') {
        // Reject unbracketed IPv6 or multiple colons
        if h.contains(':') {
            return false;
        }
        (h, Some(p))
    } else {
        (trimmed, None)
    };

    if let Some(p) = port_opt
        && (p.is_empty() || p.parse::<u16>().is_err())
    {
        return false;
    }

    hostname.eq_ignore_ascii_case("localhost") || hostname == "127.0.0.1" || hostname == "::1"
}

/// Returns true if an `Origin` header matches an allowed loopback HTTP origin.
pub fn is_allowed_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    let Some(rest) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
    else {
        return false;
    };
    if rest.contains('/') || rest.contains('?') || rest.contains('#') || rest.contains('@') {
        return false;
    }
    is_allowed_host(rest)
}

pub fn extract_cookie_token(headers: &HeaderMap) -> Option<&str> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(cookie_str) = value.to_str() else {
            continue;
        };
        for part in cookie_str.split(';') {
            let trimmed = part.trim();
            if let Some((name, val)) = trimmed.split_once('=')
                && name.trim() == TOKEN_COOKIE_NAME
            {
                return Some(val.trim());
            }
        }
    }
    None
}

/// Validates a commit OID passed via URL path/query (hex characters only, 4..=64 chars).
pub fn is_valid_oid(oid: &str) -> bool {
    (4..=64).contains(&oid.len()) && oid.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Rejects path traversal, absolute paths, Windows drive prefixes, null bytes, and `.git` segments.
pub fn validate_rel_path(rel_path: &str) -> Result<String, StatusCode> {
    if rel_path.is_empty() || rel_path.contains('\0') {
        return Err(StatusCode::BAD_REQUEST);
    }
    let normalized = rel_path.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(StatusCode::BAD_REQUEST);
    }
    let path = Path::new(&normalized);
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(s) => {
                let text = s.to_str().ok_or(StatusCode::BAD_REQUEST)?;
                if text.eq_ignore_ascii_case(".git") {
                    return Err(StatusCode::FORBIDDEN);
                }
                parts.push(text);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(StatusCode::BAD_REQUEST);
            }
        }
    }
    if parts.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(parts.join("/"))
}

/// Resolves a relative path safely within `base_dir`, preventing symlink escapes and `.git` access.
pub fn resolve_safe_repo_path(base_dir: &Path, rel_path: &str) -> Result<PathBuf, StatusCode> {
    let clean = validate_rel_path(rel_path)?;
    let canon_base =
        std::fs::canonicalize(base_dir).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let joined = canon_base.join(&clean);
    let canon_target = std::fs::canonicalize(&joined).map_err(|_| StatusCode::NOT_FOUND)?;
    if !canon_target.starts_with(&canon_base) {
        return Err(StatusCode::FORBIDDEN);
    }
    let rel = canon_target
        .strip_prefix(&canon_base)
        .map_err(|_| StatusCode::FORBIDDEN)?;
    for comp in rel.components() {
        if let Component::Normal(s) = comp
            && s.to_string_lossy().eq_ignore_ascii_case(".git")
        {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    Ok(canon_target)
}

/// Middleware that enforces loopback-only `Host`/`Origin` headers and attaches security headers.
pub async fn security_middleware(req: Request, next: Next) -> Response {
    let headers = req.headers();

    let host_ok = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .is_some_and(is_allowed_host);
    if !host_ok {
        return (StatusCode::FORBIDDEN, "Forbidden host").into_response();
    }

    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin_ok = origin.to_str().ok().is_some_and(is_allowed_origin);
        if !origin_ok {
            return (StatusCode::FORBIDDEN, "Forbidden origin").into_response();
        }
    }

    let mut resp = next.run(req).await;
    let resp_headers = resp.headers_mut();
    resp_headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    resp_headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp_headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    resp_headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert_with(|| {
            HeaderValue::from_static(
                "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'",
            )
        });
    resp
}

/// Middleware requiring a valid `gitx_token` cookie on `/api/*` routes when auth is enabled.
pub async fn require_auth_middleware(
    State(expected_token): State<Option<String>>,
    req: Request,
    next: Next,
) -> Response {
    if let Some(token) = expected_token.as_deref() {
        let valid =
            extract_cookie_token(req.headers()).is_some_and(|tok| constant_time_eq(tok, token));
        if !valid {
            return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
        }
    }

    let mut resp = next.run(req).await;
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}
