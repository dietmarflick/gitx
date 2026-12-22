use anyhow::{Result, bail};
use serde::Serialize;

use crate::config::PullStrategy;

use super::GitService;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BranchEntry {
    pub name: String,
    pub short_oid: String,
    pub is_current: bool,
    pub is_remote: bool,
    pub is_tag: bool,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub relative_date: String,
    pub subject: String,
}

/// Validates a branch name before passing it to `git switch`.
/// Rejects empty strings, flag-like leading `-`, `..`, control chars, whitespace,
/// and trailing `/` or `.lock`.
pub fn validate_branch_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Branch name cannot be empty.".to_string());
    }
    if name.starts_with('-') || name.starts_with('/') || name.ends_with('/') {
        return Err(format!("Invalid branch name: {name}"));
    }
    if name.contains("..") || name.contains("//") || name.contains("@{") || name.ends_with(".lock")
    {
        return Err(format!("Invalid branch name: {name}"));
    }
    if name.chars().any(|c| {
        c.is_control() || c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
    }) {
        return Err(format!("Invalid branch name: {name}"));
    }
    Ok(())
}

pub async fn query_branches(git: &GitService) -> Result<Vec<BranchEntry>> {
    let format_arg = "--format=%1e%(refname)%1f%(refname:short)%1f%(objectname:short)%1f%(HEAD)%1f%(upstream:short)%1f%(upstream:track)%1f%(creatordate:relative)%1f%(subject)%1f%(symref)";
    let out = git
        .run_git_text(&[
            "for-each-ref",
            "--sort=-HEAD",
            "--sort=-creatordate",
            format_arg,
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ])
        .await?;

    if out.status_code != 0 {
        bail!("git for-each-ref failed: {}", out.stderr.trim());
    }

    Ok(parse_branches_output(&out.stdout))
}

pub fn parse_branches_output(stdout: &str) -> Vec<BranchEntry> {
    let mut entries = Vec::new();
    for rec in stdout.split('\x1e') {
        let trimmed = rec.trim_matches(['\r', '\n']);
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(9, '\x1f');
        let Some(refname) = parts.next() else {
            continue;
        };
        let short_name = parts.next().unwrap_or("").trim();
        let short_oid = parts.next().unwrap_or("").trim().to_string();
        let head_marker = parts.next().unwrap_or("").trim();
        let upstream_raw = parts.next().unwrap_or("").trim();
        let track_raw = parts.next().unwrap_or("").trim();
        let relative_date = parts.next().unwrap_or("").trim().to_string();
        let subject = parts
            .next()
            .unwrap_or("")
            .trim_end_matches(['\r', '\n'])
            .to_string();
        let symref = parts.next().unwrap_or("").trim();

        if short_name.is_empty() || !symref.is_empty() {
            continue;
        }
        let is_remote = refname.starts_with("refs/remotes/");
        let is_tag = refname.starts_with("refs/tags/");
        if is_remote && short_name.ends_with("/HEAD") {
            continue;
        }

        let (ahead, behind) = parse_upstream_track(track_raw);
        let upstream = (!upstream_raw.is_empty()).then(|| upstream_raw.to_string());

        entries.push(BranchEntry {
            name: short_name.to_string(),
            short_oid,
            is_current: head_marker == "*",
            is_remote,
            is_tag,
            upstream,
            ahead,
            behind,
            relative_date,
            subject,
        });
    }
    entries
}

fn parse_upstream_track(track: &str) -> (usize, usize) {
    let mut ahead = 0usize;
    let mut behind = 0usize;
    let inner = track.trim().trim_start_matches('[').trim_end_matches(']');
    if inner.is_empty() {
        return (0, 0);
    }
    for part in inner.split(',') {
        let p = part.trim();
        if let Some(n) = p.strip_prefix("ahead ") {
            ahead = n.trim().parse().unwrap_or(0);
        } else if let Some(n) = p.strip_prefix("behind ") {
            behind = n.trim().parse().unwrap_or(0);
        }
    }
    (ahead, behind)
}

async fn ensure_clean_before_action(git: &GitService) -> Result<(), String> {
    let status = git.status().await.map_err(|e| e.to_string())?;
    status.can_switch_or_sync()
}

fn summarize_action_output(stdout: &str, stderr: &str, fallback: &str) -> String {
    let out = stdout.trim();
    let err = stderr.trim();
    if !out.is_empty() {
        out.lines().next().unwrap_or(fallback).to_string()
    } else if !err.is_empty() {
        err.lines().next().unwrap_or(fallback).to_string()
    } else {
        fallback.to_string()
    }
}

pub async fn switch_branch(
    git: &GitService,
    name: &str,
    is_remote: bool,
) -> Result<String, String> {
    validate_branch_name(name)?;
    ensure_clean_before_action(git).await?;

    let args: Vec<&str> = if is_remote {
        vec!["switch", "--track", "--", name]
    } else {
        vec!["switch", "--", name]
    };

    let out = git.run_git_action(&args).await.map_err(|e| e.to_string())?;
    if out.status_code != 0 {
        let msg = summarize_action_output(&out.stdout, &out.stderr, "git switch failed");
        return Err(msg);
    }

    Ok(summarize_action_output(
        &out.stdout,
        &out.stderr,
        &format!("Switched to {name}"),
    ))
}

pub async fn fetch(git: &GitService) -> Result<String, String> {
    ensure_clean_before_action(git).await?;

    let out = git
        .run_git_action(&["fetch", "--prune"])
        .await
        .map_err(|e| e.to_string())?;
    if out.status_code != 0 {
        return Err(summarize_action_output(
            &out.stdout,
            &out.stderr,
            "git fetch failed",
        ));
    }

    Ok(summarize_action_output(
        &out.stdout,
        &out.stderr,
        "Fetched updates from remote",
    ))
}

pub async fn pull(git: &GitService, strategy: PullStrategy) -> Result<String, String> {
    ensure_clean_before_action(git).await?;

    let flag = strategy.git_flag();
    let out = git
        .run_git_action(&["pull", flag])
        .await
        .map_err(|e| e.to_string())?;
    if out.status_code != 0 {
        return Err(summarize_action_output(
            &out.stdout,
            &out.stderr,
            "git pull failed",
        ));
    }

    Ok(summarize_action_output(
        &out.stdout,
        &out.stderr,
        &format!("Pull completed ({})", strategy.label()),
    ))
}
