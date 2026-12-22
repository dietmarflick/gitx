use serde::Serialize;
use serde_json::Value;
use tokio::process::Command;

use super::GitService;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PrProvider {
    GitHub,
    AzureDevOps,
}

impl PrProvider {
    pub fn label(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::AzureDevOps => "Azure DevOps",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PrErrorKind {
    CliMissing,
    NotAuthenticated,
    UnsupportedRemote,
    CommandFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PrEntry {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub source_branch: String,
    pub target_branch: String,
    pub is_draft: bool,
    pub state: String,
    pub updated_at: String,
    pub url: String,
    pub review_decision: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PrListResponse {
    pub provider: Option<PrProvider>,
    pub prs: Vec<PrEntry>,
    pub closed_prs: Vec<PrEntry>,
    pub error_kind: Option<PrErrorKind>,
    pub message: Option<String>,
}

impl PrListResponse {
    pub fn error(
        provider: Option<PrProvider>,
        kind: PrErrorKind,
        message: impl Into<String>,
    ) -> Self {
        Self {
            provider,
            prs: Vec::new(),
            closed_prs: Vec::new(),
            error_kind: Some(kind),
            message: Some(message.into()),
        }
    }
}

/// Ensures PR links only allow `http://` or `https://` URLs.
pub fn is_safe_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return false;
    }
    trimmed.starts_with("https://") || trimmed.starts_with("http://")
}

/// Detects GitHub vs Azure DevOps from a Git remote URL.
pub fn detect_pr_provider(remote_url: &str) -> Option<PrProvider> {
    let lower = remote_url.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower.contains("github.com") {
        return Some(PrProvider::GitHub);
    }
    if lower.contains("dev.azure.com") || lower.contains("visualstudio.com") {
        return Some(PrProvider::AzureDevOps);
    }
    None
}

pub async fn query_open_prs(git: &GitService) -> PrListResponse {
    let remote_out = git.run_git_text(&["remote", "get-url", "origin"]).await;
    let Ok(out) = remote_out else {
        return PrListResponse::error(
            None,
            PrErrorKind::CommandFailed,
            "Failed to read git remote 'origin'.",
        );
    };
    if out.status_code != 0 {
        return PrListResponse::error(
            None,
            PrErrorKind::UnsupportedRemote,
            "No 'origin' remote configured for this repository.",
        );
    }

    let remote_url = out.stdout.trim();
    let Some(provider) = detect_pr_provider(remote_url) else {
        return PrListResponse::error(
            None,
            PrErrorKind::UnsupportedRemote,
            format!(
                "Unsupported remote host for pull requests: {remote_url}. Supports GitHub (gh) and Azure DevOps (az)."
            ),
        );
    };

    match provider {
        PrProvider::GitHub => fetch_github_prs(git).await,
        PrProvider::AzureDevOps => fetch_azure_prs(git, remote_url).await,
    }
}

async fn fetch_github_prs_with_state(
    git: &GitService,
    state: &str,
    limit: &str,
) -> Result<Vec<PrEntry>, PrListResponse> {
    let output = Command::new("gh")
        .args([
            "pr",
            "list",
            "--state",
            state,
            "--limit",
            limit,
            "--json",
            "number,title,author,headRefName,baseRefName,isDraft,url,updatedAt,state,reviewDecision,body",
        ])
        .current_dir(git.repo_root())
        .env("GH_PROMPT_DISABLED", "1")
        .output()
        .await;

    let out = match output {
        Ok(o) => o,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(PrListResponse::error(
                Some(PrProvider::GitHub),
                PrErrorKind::CliMissing,
                "GitHub CLI (gh) is not installed or not on PATH. Install it from https://cli.github.com/",
            ));
        }
        Err(err) => {
            return Err(PrListResponse::error(
                Some(PrProvider::GitHub),
                PrErrorKind::CommandFailed,
                format!("Failed to run gh: {err}"),
            ));
        }
    };

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let kind = classify_gh_error(&stderr);
        let msg = match kind {
            PrErrorKind::NotAuthenticated => {
                "GitHub CLI (gh) is not authenticated. Run 'gh auth login' and click Refresh."
                    .to_string()
            }
            _ if stderr.is_empty() => "gh pr list failed.".to_string(),
            _ => stderr,
        };
        return Err(PrListResponse::error(Some(PrProvider::GitHub), kind, msg));
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_gh_prs_json(&stdout).map_err(|err| {
        PrListResponse::error(
            Some(PrProvider::GitHub),
            PrErrorKind::CommandFailed,
            format!("Failed to parse gh output: {err}"),
        )
    })
}

async fn fetch_github_prs(git: &GitService) -> PrListResponse {
    let (open_res, closed_res) = tokio::join!(
        fetch_github_prs_with_state(git, "open", "50"),
        fetch_github_prs_with_state(git, "closed", "10"),
    );

    let prs = match open_res {
        Ok(list) => list,
        Err(err_resp) => return err_resp,
    };
    let closed_prs = closed_res.unwrap_or_default();

    PrListResponse {
        provider: Some(PrProvider::GitHub),
        prs,
        closed_prs,
        error_kind: None,
        message: None,
    }
}

pub fn classify_gh_error(stderr: &str) -> PrErrorKind {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("not logged into")
        || lower.contains("gh auth login")
        || lower.contains("authentication")
        || lower.contains("bad credentials")
        || lower.contains("401")
    {
        PrErrorKind::NotAuthenticated
    } else {
        PrErrorKind::CommandFailed
    }
}

pub fn parse_gh_prs_json(json: &str) -> Result<Vec<PrEntry>, String> {
    let items: Vec<Value> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut prs = Vec::with_capacity(items.len());
    for item in items {
        let number = item.get("number").and_then(Value::as_u64).unwrap_or(0);
        if number == 0 {
            continue;
        }
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let author = item
            .get("author")
            .and_then(|a| a.get("login"))
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let source_branch = item
            .get("headRefName")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let target_branch = item
            .get("baseRefName")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let is_draft = item
            .get("isDraft")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let state = item
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("OPEN")
            .to_ascii_lowercase();
        let updated_at = item
            .get("updatedAt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let url_raw = item.get("url").and_then(Value::as_str).unwrap_or("");
        let url = if is_safe_http_url(url_raw) {
            url_raw.to_string()
        } else {
            String::new()
        };
        let review_decision = item
            .get("reviewDecision")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let body = item
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        prs.push(PrEntry {
            number,
            title,
            author,
            source_branch,
            target_branch,
            is_draft,
            state,
            updated_at,
            url,
            review_decision,
            body,
        });
    }
    Ok(prs)
}

async fn run_az_output(git: &GitService, args: &[&str]) -> std::io::Result<std::process::Output> {
    let make_cmd = |bin: &str| {
        let mut cmd = Command::new(bin);
        cmd.args(args)
            .current_dir(git.repo_root())
            .env("AZURE_CORE_NO_COLOR", "true");
        cmd
    };

    #[cfg(windows)]
    {
        // On Windows, Azure CLI is typically installed as `az.cmd`, which
        // `Command::new("az")` does not resolve directly.
        match make_cmd("az.cmd").output().await {
            Ok(out) => Ok(out),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => make_cmd("az").output().await,
            Err(err) => Err(err),
        }
    }
    #[cfg(not(windows))]
    {
        make_cmd("az").output().await
    }
}

async fn fetch_azure_prs_with_status(
    git: &GitService,
    remote_url: &str,
    status: &str,
    top: &str,
) -> Result<Vec<PrEntry>, PrListResponse> {
    let output = run_az_output(
        git,
        &[
            "repos", "pr", "list", "--status", status, "--top", top, "--output", "json",
        ],
    )
    .await;

    let out = match output {
        Ok(o) => o,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(PrListResponse::error(
                Some(PrProvider::AzureDevOps),
                PrErrorKind::CliMissing,
                "Azure CLI (az) is not installed or not on PATH. Install Azure CLI and run 'az extension add --name azure-devops'.",
            ));
        }
        Err(err) => {
            return Err(PrListResponse::error(
                Some(PrProvider::AzureDevOps),
                PrErrorKind::CommandFailed,
                format!("Failed to run az: {err}"),
            ));
        }
    };

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let kind = classify_az_error(&stderr);
        let msg = match kind {
            PrErrorKind::NotAuthenticated => {
                "Azure CLI (az) is not authenticated. Run 'az login' and click Refresh.".to_string()
            }
            PrErrorKind::CliMissing => {
                "Azure DevOps CLI extension is missing. Run 'az extension add --name azure-devops' and click Refresh.".to_string()
            }
            _ if stderr.is_empty() => "az repos pr list failed.".to_string(),
            _ => stderr,
        };
        return Err(PrListResponse::error(
            Some(PrProvider::AzureDevOps),
            kind,
            msg,
        ));
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_az_prs_json(&stdout, Some(remote_url)).map_err(|err| {
        PrListResponse::error(
            Some(PrProvider::AzureDevOps),
            PrErrorKind::CommandFailed,
            format!("Failed to parse az output: {err}"),
        )
    })
}

async fn fetch_azure_prs(git: &GitService, remote_url: &str) -> PrListResponse {
    let (active_res, completed_res, abandoned_res) = tokio::join!(
        fetch_azure_prs_with_status(git, remote_url, "active", "50"),
        fetch_azure_prs_with_status(git, remote_url, "completed", "10"),
        fetch_azure_prs_with_status(git, remote_url, "abandoned", "10"),
    );

    let prs = match active_res {
        Ok(list) => list,
        Err(err_resp) => return err_resp,
    };

    let mut closed_prs = completed_res.unwrap_or_default();
    closed_prs.extend(abandoned_res.unwrap_or_default());
    closed_prs.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    closed_prs.truncate(10);

    PrListResponse {
        provider: Some(PrProvider::AzureDevOps),
        prs,
        closed_prs,
        error_kind: None,
        message: None,
    }
}

pub fn classify_az_error(stderr: &str) -> PrErrorKind {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("az login")
        || lower.contains("not logged in")
        || lower.contains("unauthorized")
        || lower.contains("before you can run azure devops commands")
        || lower.contains("401")
    {
        PrErrorKind::NotAuthenticated
    } else if lower.contains("azure-devops")
        && (lower.contains("not installed") || lower.contains("extension"))
    {
        PrErrorKind::CliMissing
    } else {
        PrErrorKind::CommandFailed
    }
}

pub fn parse_az_prs_json(json: &str, remote_url: Option<&str>) -> Result<Vec<PrEntry>, String> {
    let items: Vec<Value> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut prs = Vec::with_capacity(items.len());
    for item in items {
        let number = item
            .get("pullRequestId")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if number == 0 {
            continue;
        }
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let author = item
            .get("createdBy")
            .and_then(|c| c.get("displayName"))
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        let source_branch = strip_heads_prefix(
            item.get("sourceRefName")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let target_branch = strip_heads_prefix(
            item.get("targetRefName")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        let is_draft = item
            .get("isDraft")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let state = item
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("active")
            .to_ascii_lowercase();
        let updated_at = item
            .get("creationDate")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let repo_web_url = item
            .get("repository")
            .and_then(|r| r.get("webUrl"))
            .and_then(Value::as_str)
            .filter(|s| is_safe_http_url(s))
            .map(|s| s.trim_end_matches('/').to_string());
        let url_candidate = repo_web_url
            .map(|base| format!("{base}/pullrequest/{number}"))
            .or_else(|| {
                remote_url
                    .filter(|r| is_safe_http_url(r))
                    .map(|r| format!("{}/pullrequest/{number}", r.trim_end_matches('/')))
            })
            .unwrap_or_default();
        let url = if is_safe_http_url(&url_candidate) {
            url_candidate
        } else {
            String::new()
        };
        let body = item
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        prs.push(PrEntry {
            number,
            title,
            author,
            source_branch,
            target_branch,
            is_draft,
            state,
            updated_at,
            url,
            review_decision: None,
            body,
        });
    }
    Ok(prs)
}

fn strip_heads_prefix(ref_name: &str) -> String {
    ref_name
        .strip_prefix("refs/heads/")
        .unwrap_or(ref_name)
        .to_string()
}
