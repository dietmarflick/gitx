use std::path::{Component, Path, PathBuf};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rand::RngCore;

pub const TOKEN_COOKIE_NAME: &str = "gitx_token";

/// Generates a 128-bit cryptographically random hex token (32 lowercase hex chars).
pub fn generate_token() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    let mut out = String::with_capacity(32);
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

/// Parses a `Host` header value into `(hostname, optional_port)`.
fn parse_host_header(host: &str) -> Option<(&str, Option<u16>)> {
    let trimmed = host.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('@')
        || trimmed.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }

    let (hostname, port_opt) = if let Some(rest) = trimmed.strip_prefix('[') {
        let (ipv6, after) = rest.split_once(']')?;
        let port = if after.is_empty() {
            None
        } else {
            Some(after.strip_prefix(':')?)
        };
        (ipv6, port)
    } else if let Some((h, p)) = trimmed.rsplit_once(':') {
        // Reject unbracketed IPv6 or multiple colons
        if h.contains(':') {
            return None;
        }
        (h, Some(p))
    } else {
        (trimmed, None)
    };

    if hostname.is_empty() {
        return None;
    }

    let port = match port_opt {
        Some(p) => {
            if p.is_empty() {
                return None;
            }
            Some(p.parse::<u16>().ok()?)
        }
        None => None,
    };

    Some((hostname, port))
}

/// Returns true only when `host` refers to loopback (`localhost`, `127.0.0.1`, `[::1]`)
/// with an optional valid numeric port.
pub fn is_allowed_host(host: &str) -> bool {
    let Some((hostname, _)) = parse_host_header(host) else {
        return false;
    };
    hostname.eq_ignore_ascii_case("localhost") || hostname == "127.0.0.1" || hostname == "::1"
}

/// Returns true when `host` is a syntactically valid HTTP `Host` header.
pub fn is_valid_host_header(host: &str) -> bool {
    parse_host_header(host).is_some()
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

/// Returns true if an `Origin` header matches the request's `Host` header.
pub fn is_same_origin(origin: &str, host: &str) -> bool {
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
    is_valid_host_header(rest) && rest.eq_ignore_ascii_case(host.trim())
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

/// Middleware that enforces `Host`/`Origin` validation and attaches security headers.
///
/// In loopback mode (`allow_network == false`), only loopback hosts/origins are allowed.
/// In network mode (`allow_network == true`), any syntactically valid `Host` is allowed and
/// `Origin` (when present) must match `Host`.
pub async fn security_middleware(
    State(allow_network): State<bool>,
    req: Request,
    next: Next,
) -> Response {
    let headers = req.headers();

    let host_header = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    let host_ok = match (allow_network, host_header) {
        (false, Some(h)) => is_allowed_host(h),
        (true, Some(h)) => is_valid_host_header(h),
        (_, None) => false,
    };
    if !host_ok {
        return (StatusCode::FORBIDDEN, "Forbidden host").into_response();
    }

    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin_ok = match (allow_network, origin.to_str().ok(), host_header) {
            (false, Some(o), _) => is_allowed_origin(o),
            (true, Some(o), Some(h)) => is_same_origin(o, h),
            _ => false,
        };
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

/// Middleware requiring a valid `gitx_token` cookie on `/api/*` routes.
pub async fn require_auth_middleware(
    State(expected_token): State<String>,
    req: Request,
    next: Next,
) -> Response {
    let valid = extract_cookie_token(req.headers())
        .is_some_and(|tok| constant_time_eq(tok, &expected_token));
    if !valid {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }

    let mut resp = next.run(req).await;
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}
