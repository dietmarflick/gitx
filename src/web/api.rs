use std::collections::{BTreeMap, HashSet};
use std::convert::Infallible;
use std::time::Duration;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{
    IntoResponse, Response,
    sse::{Event, KeepAlive, Sse},
};
use serde::{Deserialize, Serialize};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

use crate::config::GitxConfig;
use crate::explore::{
    ExploreFileEntry, compute_display_prefix, discover_child_repos, load_explore_entries,
};
use crate::git::{
    BranchEntry, CommitEntry, CommitFileChange, DiffDocument, DiffSource, EditorFileDocument,
    GitService, PrListResponse, RepoStatus, TreeRow, WorkingChange, WorkingChangeGroup,
    branches::validate_branch_name, load_local_editor_file,
};

use super::WebState;
use super::security::{is_valid_oid, resolve_safe_repo_path, validate_rel_path};

fn repo_not_found_status(cwd: &std::path::Path) -> RepoStatus {
    let name = cwd
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| cwd.display().to_string());
    RepoStatus::not_a_repo(name)
}

fn repo_status_key(status: &RepoStatus) -> &'static str {
    if !status.in_repo {
        "clean"
    } else if status.conflicted_count > 0 {
        "conflicted"
    } else if status.unstaged_count > 0 {
        "unstaged"
    } else if status.staged_count > 0 {
        "staged"
    } else if status.untracked_count > 0 {
        "untracked"
    } else {
        "clean"
    }
}

#[derive(Debug, Serialize)]
pub struct ReposResponse {
    pub root_is_repo: bool,
    pub root_name: String,
    pub active_repo: Option<String>,
    pub repos: Vec<String>,
    pub repo_statuses: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
pub struct SwitchRepoRequest {
    pub name: Option<String>,
}

pub async fn get_repos(State(state): State<WebState>) -> Json<ReposResponse> {
    let (repos, repo_statuses) = if state.root_is_repo {
        (Vec::new(), BTreeMap::new())
    } else {
        let discovered = discover_child_repos(&state.root_cwd);
        let status_futs = discovered.iter().map(|r| async {
            let key = match GitService::discover(&r.path).await {
                Ok(Some(svc)) => svc
                    .status()
                    .await
                    .map(|s| repo_status_key(&s))
                    .unwrap_or("clean"),
                _ => "clean",
            };
            (r.name.clone(), key.to_string())
        });
        let statuses: BTreeMap<String, String> = futures::future::join_all(status_futs)
            .await
            .into_iter()
            .collect();
        let names = discovered.into_iter().map(|r| r.name).collect();
        (names, statuses)
    };
    Json(ReposResponse {
        root_is_repo: state.root_is_repo,
        root_name: state.root_name(),
        active_repo: state.active_repo(),
        repos,
        repo_statuses,
    })
}

pub async fn switch_repo(
    State(state): State<WebState>,
    Json(req): Json<SwitchRepoRequest>,
) -> Result<Json<RepoStatus>, (StatusCode, String)> {
    let status = state.switch_repo(req.name).await?;
    Ok(Json(status))
}

pub async fn get_status(State(state): State<WebState>) -> Json<RepoStatus> {
    let (cwd, git) = state.snapshot();
    let status = match &git {
        Some(svc) => svc
            .status()
            .await
            .unwrap_or_else(|_| RepoStatus::not_a_repo(svc.repo_name())),
        None => repo_not_found_status(&cwd),
    };
    Json(status)
}

#[derive(Debug, Serialize)]
pub struct ChangesResponse {
    pub in_repo: bool,
    pub repo_name: String,
    pub staged: Vec<WorkingChange>,
    pub unstaged: Vec<WorkingChange>,
    pub untracked: Vec<WorkingChange>,
}

pub async fn get_changes(State(state): State<WebState>) -> Json<ChangesResponse> {
    let (cwd, git) = state.snapshot();
    let status = match &git {
        Some(svc) => svc
            .status()
            .await
            .unwrap_or_else(|_| RepoStatus::not_a_repo(svc.repo_name())),
        None => repo_not_found_status(&cwd),
    };
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();
    for ch in status.changes {
        match ch.group {
            WorkingChangeGroup::Staged => staged.push(ch),
            WorkingChangeGroup::Unstaged => unstaged.push(ch),
            WorkingChangeGroup::Untracked => untracked.push(ch),
        }
    }
    Json(ChangesResponse {
        in_repo: status.in_repo,
        repo_name: status.repo_name,
        staged,
        unstaged,
        untracked,
    })
}

#[derive(Debug, Serialize)]
pub struct ExploreResponse {
    pub in_repo: bool,
    pub display_prefix: Option<String>,
    pub entries: Vec<ExploreFileEntry>,
}

pub async fn get_explore(
    State(state): State<WebState>,
) -> Result<Json<ExploreResponse>, (StatusCode, String)> {
    let (cwd, git) = state.snapshot();
    let changes = match &git {
        Some(svc) => svc.status().await.map(|s| s.changes).unwrap_or_default(),
        None => Vec::new(),
    };
    let entries = load_explore_entries(&cwd, git.as_ref(), &changes)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let display_prefix = compute_display_prefix(&cwd, git.as_ref());
    Ok(Json(ExploreResponse {
        in_repo: git.is_some(),
        display_prefix,
        entries,
    }))
}

#[derive(Debug, Deserialize)]
pub struct CommitsQuery {
    pub skip: Option<usize>,
    pub limit: Option<usize>,
    pub file: Option<String>,
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
    pub base: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CommitsResponse {
    pub commits: Vec<CommitEntry>,
    pub has_more: bool,
}

pub async fn get_commits(
    State(state): State<WebState>,
    Query(q): Query<CommitsQuery>,
) -> Result<Json<CommitsResponse>, (StatusCode, String)> {
    let (_, git) = state.snapshot();
    let Some(svc) = &git else {
        return Ok(Json(CommitsResponse {
            commits: Vec::new(),
            has_more: false,
        }));
    };
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let skip = q.skip.unwrap_or(0);
    let file_filter = match q.file.as_deref() {
        Some(f) if !f.is_empty() => {
            Some(validate_rel_path(f).map_err(|code| (code, "Invalid file path".to_string()))?)
        }
        _ => None,
    };

    let mut commits = match q.git_ref.as_deref() {
        Some(r) if !r.is_empty() => {
            validate_branch_name(r).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
            let base = match q.base.as_deref() {
                Some(b) if !b.is_empty() => {
                    validate_branch_name(b).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
                    Some(b)
                }
                _ => None,
            };
            svc.list_commits_for_ref(r, base, limit + 1, skip, file_filter.as_deref())
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        }
        _ => svc
            .list_commits(limit + 1, skip, file_filter.as_deref())
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?,
    };
    let has_more = commits.len() > limit;
    if has_more {
        commits.truncate(limit);
    }
    Ok(Json(CommitsResponse { commits, has_more }))
}

pub async fn get_commit_files(
    State(state): State<WebState>,
    Path(oid): Path<String>,
) -> Result<Json<Vec<CommitFileChange>>, (StatusCode, String)> {
    if !is_valid_oid(&oid) {
        return Err((StatusCode::BAD_REQUEST, "Invalid commit id".to_string()));
    }
    let (_, git) = state.snapshot();
    let Some(svc) = &git else {
        return Err((StatusCode::BAD_REQUEST, "Not a git repository".to_string()));
    };
    let files = svc
        .commit_files(&oid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(files))
}

#[derive(Debug, Deserialize)]
pub struct TreeQuery {
    pub limit: Option<usize>,
}

pub async fn get_tree(
    State(state): State<WebState>,
    Query(q): Query<TreeQuery>,
) -> Result<Json<Vec<TreeRow>>, (StatusCode, String)> {
    let (_, git) = state.snapshot();
    let Some(svc) = &git else {
        return Ok(Json(Vec::new()));
    };
    let limit = q.limit.unwrap_or(150).clamp(1, 500);
    let rows = svc
        .list_tree(limit)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(rows))
}

#[derive(Debug, Deserialize)]
pub struct DiffQuery {
    pub source: String,
    pub path: String,
    pub oid: Option<String>,
}

fn parse_diff_source(q: &DiffQuery) -> Result<DiffSource, (StatusCode, String)> {
    let clean_path =
        validate_rel_path(&q.path).map_err(|code| (code, "Invalid path".to_string()))?;
    match q.source.as_str() {
        "staged" => Ok(DiffSource::WorkingStaged { path: clean_path }),
        "unstaged" => Ok(DiffSource::WorkingUnstaged { path: clean_path }),
        "untracked" => Ok(DiffSource::WorkingUntracked { path: clean_path }),
        "working" => Ok(DiffSource::WorkingFile { path: clean_path }),
        "commit" => {
            let oid = q
                .oid
                .as_deref()
                .ok_or((StatusCode::BAD_REQUEST, "Missing oid".to_string()))?;
            if !is_valid_oid(oid) {
                return Err((StatusCode::BAD_REQUEST, "Invalid oid".to_string()));
            }
            Ok(DiffSource::CommitFile {
                oid: oid.to_string(),
                path: clean_path,
            })
        }
        _ => Err((StatusCode::BAD_REQUEST, "Invalid diff source".to_string())),
    }
}

pub async fn get_diff(
    State(state): State<WebState>,
    Query(q): Query<DiffQuery>,
) -> Result<Json<DiffDocument>, (StatusCode, String)> {
    let (_, git) = state.snapshot();
    let Some(svc) = &git else {
        return Err((StatusCode::BAD_REQUEST, "Not a git repository".to_string()));
    };
    let source = parse_diff_source(&q)?;
    if matches!(
        source,
        DiffSource::WorkingUntracked { .. }
            | DiffSource::WorkingUnstaged { .. }
            | DiffSource::WorkingFile { .. }
    ) {
        // Guard against symlink escapes if the file exists in the working tree.
        match resolve_safe_repo_path(svc.repo_root(), source.path()) {
            Ok(_) | Err(StatusCode::NOT_FOUND) => {}
            Err(code) => return Err((code, "Access denied".to_string())),
        }
    }
    let doc = svc
        .load_diff(&source)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(doc))
}

pub async fn get_file(
    State(state): State<WebState>,
    Query(q): Query<DiffQuery>,
) -> Result<Json<EditorFileDocument>, (StatusCode, String)> {
    let clean_path =
        validate_rel_path(&q.path).map_err(|code| (code, "Invalid path".to_string()))?;
    let (cwd, git) = state.snapshot();

    if q.source == "local" || git.is_none() {
        resolve_safe_repo_path(&cwd, &clean_path)
            .map_err(|code| (code, "Access denied".to_string()))?;
        let doc = load_local_editor_file(&cwd, &clean_path)
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        return Ok(Json(doc));
    }

    let svc = git.as_ref().unwrap();
    let source = parse_diff_source(&q)?;
    if matches!(
        source,
        DiffSource::WorkingUntracked { .. }
            | DiffSource::WorkingUnstaged { .. }
            | DiffSource::WorkingFile { .. }
    ) {
        match resolve_safe_repo_path(svc.repo_root(), source.path()) {
            Ok(_) | Err(StatusCode::NOT_FOUND) => {}
            Err(code) => return Err((code, "Access denied".to_string())),
        }
    }

    let added_lines = match svc.load_diff(&source).await {
        Ok(d) => d.added_line_numbers(),
        Err(_) => HashSet::new(),
    };
    let doc = svc
        .load_editor_file(&source, added_lines)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(doc))
}

const MAX_RAW_FILE_BYTES: usize = 10 * 1024 * 1024;

fn content_type_for_path(path: &str) -> &'static str {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/x-icon",
        Some("avif") => "image/avif",
        Some("md") | Some("markdown") | Some("mdown") | Some("mkd") | Some("mkdn") => {
            "text/markdown; charset=utf-8"
        }
        Some("bpmn") => "application/xml; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn read_raw_limited(
    full_path: &std::path::Path,
    max_bytes: usize,
) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read as _;

    let Ok(meta) = std::fs::metadata(full_path) else {
        return Ok(None);
    };
    if meta.is_dir() {
        return Ok(None);
    }
    let file = std::fs::File::open(full_path)?;
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(max_bytes + 1));
    file.take((max_bytes + 1) as u64).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

pub async fn get_raw(
    State(state): State<WebState>,
    Query(q): Query<DiffQuery>,
) -> Result<Response, (StatusCode, String)> {
    let clean_path =
        validate_rel_path(&q.path).map_err(|code| (code, "Invalid path".to_string()))?;
    let (cwd, git) = state.snapshot();

    let bytes = match &git {
        Some(svc) if q.source != "local" => {
            let source = parse_diff_source(&q)?;
            match &source {
                DiffSource::WorkingUntracked { path }
                | DiffSource::WorkingUnstaged { path }
                | DiffSource::WorkingFile { path } => {
                    let target = resolve_safe_repo_path(svc.repo_root(), path)
                        .map_err(|code| (code, "Access denied".to_string()))?;
                    tokio::task::spawn_blocking(move || {
                        read_raw_limited(&target, MAX_RAW_FILE_BYTES)
                    })
                    .await
                    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                }
                DiffSource::WorkingStaged { path } => {
                    let spec = format!(":{path}");
                    let out = svc
                        .run_git_raw(&["show", &spec])
                        .await
                        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
                    if out.status.success() {
                        Some(out.stdout)
                    } else {
                        None
                    }
                }
                DiffSource::CommitFile { oid, path } => {
                    let spec = format!("{oid}:{path}");
                    let out = svc
                        .run_git_raw(&["show", &spec])
                        .await
                        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
                    if out.status.success() {
                        Some(out.stdout)
                    } else {
                        None
                    }
                }
            }
        }
        _ => {
            let target = resolve_safe_repo_path(&cwd, &clean_path)
                .map_err(|code| (code, "Access denied".to_string()))?;
            tokio::task::spawn_blocking(move || read_raw_limited(&target, MAX_RAW_FILE_BYTES))
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        }
    };

    let Some(bytes) = bytes else {
        return Err((StatusCode::NOT_FOUND, "File not found".to_string()));
    };
    if bytes.len() > MAX_RAW_FILE_BYTES {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "File exceeds 10 MiB preview limit".to_string(),
        ));
    }

    let content_type = content_type_for_path(&clean_path);
    let mut resp = (StatusCode::OK, bytes).into_response();
    let headers = resp.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if content_type == "image/svg+xml" {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "sandbox; default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'",
            ),
        );
    }
    Ok(resp)
}

pub async fn get_config() -> Json<GitxConfig> {
    Json(GitxConfig::load())
}

pub async fn update_config(
    Json(mut cfg): Json<GitxConfig>,
) -> Result<Json<GitxConfig>, (StatusCode, String)> {
    cfg.font_size = GitxConfig::clamp_font_size(cfg.font_size);
    cfg.list_spacing = GitxConfig::clamp_list_spacing(cfg.list_spacing);
    cfg.save()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(cfg))
}

#[derive(Debug, Serialize)]
pub struct BranchesResponse {
    pub in_repo: bool,
    pub can_mutate: bool,
    pub blocked_reason: Option<String>,
    pub current_branch: String,
    pub pull_strategy: crate::config::PullStrategy,
    pub branches: Vec<BranchEntry>,
}

pub async fn get_branches(
    State(state): State<WebState>,
) -> Result<Json<BranchesResponse>, (StatusCode, String)> {
    let pull_strategy = GitxConfig::load().pull_strategy;
    let (_, git) = state.snapshot();
    let Some(svc) = &git else {
        return Ok(Json(BranchesResponse {
            in_repo: false,
            can_mutate: false,
            blocked_reason: Some("Not inside a Git repository.".to_string()),
            current_branch: String::new(),
            pull_strategy,
            branches: Vec::new(),
        }));
    };
    let status = svc
        .status()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let blocked_reason = status.can_switch_or_sync().err();
    let can_mutate = blocked_reason.is_none();
    let branches = svc
        .list_branches()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(BranchesResponse {
        in_repo: true,
        can_mutate,
        blocked_reason,
        current_branch: status.branch_display(),
        pull_strategy,
        branches,
    }))
}

#[derive(Debug, Deserialize)]
pub struct SwitchBranchRequest {
    pub name: String,
    #[serde(default)]
    pub is_remote: bool,
}

#[derive(Debug, Serialize)]
pub struct GitActionResponse {
    pub ok: bool,
    pub message: String,
}

pub async fn switch_branch(
    State(state): State<WebState>,
    Json(req): Json<SwitchBranchRequest>,
) -> Result<Json<GitActionResponse>, (StatusCode, String)> {
    validate_branch_name(&req.name).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let (_, git) = state.snapshot();
    let Some(svc) = &git else {
        return Err((StatusCode::BAD_REQUEST, "Not a git repository".to_string()));
    };
    let status = svc
        .status()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if let Err(reason) = status.can_switch_or_sync() {
        return Err((StatusCode::CONFLICT, reason));
    }
    let message = svc
        .switch_branch(&req.name, req.is_remote)
        .await
        .map_err(|e| (StatusCode::CONFLICT, e))?;
    let _ = state.changes_tx.send(());
    Ok(Json(GitActionResponse { ok: true, message }))
}

pub async fn git_fetch(
    State(state): State<WebState>,
) -> Result<Json<GitActionResponse>, (StatusCode, String)> {
    let (_, git) = state.snapshot();
    let Some(svc) = &git else {
        return Err((StatusCode::BAD_REQUEST, "Not a git repository".to_string()));
    };
    let status = svc
        .status()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if let Err(reason) = status.can_switch_or_sync() {
        return Err((StatusCode::CONFLICT, reason));
    }
    let message = svc
        .fetch()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let _ = state.changes_tx.send(());
    Ok(Json(GitActionResponse { ok: true, message }))
}

pub async fn git_pull(
    State(state): State<WebState>,
) -> Result<Json<GitActionResponse>, (StatusCode, String)> {
    let (_, git) = state.snapshot();
    let Some(svc) = &git else {
        return Err((StatusCode::BAD_REQUEST, "Not a git repository".to_string()));
    };
    let status = svc
        .status()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if let Err(reason) = status.can_switch_or_sync() {
        return Err((StatusCode::CONFLICT, reason));
    }
    let strategy = GitxConfig::load().pull_strategy;
    let message = svc
        .pull(strategy)
        .await
        .map_err(|e| (StatusCode::CONFLICT, e))?;
    let _ = state.changes_tx.send(());
    Ok(Json(GitActionResponse { ok: true, message }))
}

pub async fn get_prs(State(state): State<WebState>) -> Json<PrListResponse> {
    let (_, git) = state.snapshot();
    let Some(svc) = &git else {
        return Json(PrListResponse::error(
            None,
            crate::git::PrErrorKind::UnsupportedRemote,
            "Not inside a Git repository.",
        ));
    };
    Json(svc.list_open_prs().await)
}

pub async fn get_events(
    State(state): State<WebState>,
) -> Sse<impl futures::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.changes_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|item| match item {
        Ok(()) => Some(Ok(Event::default().event("repo_changed").data("1"))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(20))
            .text("ping"),
    )
}
