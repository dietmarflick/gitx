use anyhow::{Result, bail};
use serde::Serialize;

use super::{GitService, is_unborn_error};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FileStatusKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Untracked,
    Conflicted,
    Unknown(char),
}

impl FileStatusKind {
    pub fn from_char(c: char) -> Self {
        match c {
            'A' => Self::Added,
            'M' => Self::Modified,
            'D' => Self::Deleted,
            'R' => Self::Renamed,
            'C' => Self::Copied,
            'T' => Self::TypeChanged,
            '?' => Self::Untracked,
            'U' => Self::Conflicted,
            other => Self::Unknown(other),
        }
    }

    pub fn code(self) -> char {
        match self {
            Self::Added => 'A',
            Self::Modified => 'M',
            Self::Deleted => 'D',
            Self::Renamed => 'R',
            Self::Copied => 'C',
            Self::TypeChanged => 'T',
            Self::Untracked => '?',
            Self::Conflicted => 'U',
            Self::Unknown(c) => c,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RefKind {
    Head,
    LocalBranch,
    RemoteBranch,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefBadge {
    pub kind: RefKind,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitEntry {
    pub oid: String,
    pub short_oid: String,
    pub author: String,
    pub relative_date: String,
    pub refs: Vec<RefBadge>,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitFileChange {
    pub status: FileStatusKind,
    pub path: String,
    pub old_path: Option<String>,
    pub additions: Option<usize>,
    pub deletions: Option<usize>,
    pub is_binary: bool,
}

pub async fn query_commits(
    git: &GitService,
    limit: usize,
    skip: usize,
    file_filter: Option<&str>,
) -> Result<Vec<CommitEntry>> {
    query_commits_for_ref(git, None, None, limit, skip, file_filter).await
}

pub async fn query_commits_for_ref(
    git: &GitService,
    ref_name: Option<&str>,
    base_ref: Option<&str>,
    limit: usize,
    skip: usize,
    file_filter: Option<&str>,
) -> Result<Vec<CommitEntry>> {
    let limit_arg = format!("--max-count={limit}");
    let skip_arg = format!("--skip={skip}");
    let format_arg = "--format=%x1e%H%x1f%h%x1f%an%x1f%ar%x1f%D%x1f%s";

    let range_spec = match (base_ref, ref_name) {
        (Some(base), Some(r)) => Some(format!("{base}..{r}")),
        (None, Some(r)) => Some(r.to_string()),
        _ => None,
    };

    let mut args = vec![
        "log",
        &limit_arg,
        &skip_arg,
        "--date=relative",
        "--decorate=short",
        format_arg,
    ];
    if let Some(ref spec) = range_spec {
        args.push(spec);
    }
    if let Some(path) = file_filter {
        args.push("--follow");
        args.push("--");
        args.push(path);
    }

    let out = git.run_git_text(&args).await?;
    if out.status_code != 0 {
        if is_unborn_error(&out.stderr) {
            return Ok(Vec::new());
        }
        bail!("git log failed: {}", out.stderr.trim());
    }

    Ok(parse_commit_records(&out.stdout))
}

pub(crate) fn parse_commit_records(stdout: &str) -> Vec<CommitEntry> {
    let mut commits = Vec::new();
    for rec in stdout.split('\x1e') {
        let trimmed = rec.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(entry) = parse_single_commit(trimmed) {
            commits.push(entry);
        }
    }
    commits
}

pub(crate) fn parse_single_commit(record: &str) -> Option<CommitEntry> {
    let mut parts = record.splitn(6, '\x1f');
    let oid = parts.next()?.trim().to_string();
    if oid.is_empty() {
        return None;
    }
    let short_oid = parts.next().unwrap_or("").trim().to_string();
    let author = parts.next().unwrap_or("").trim().to_string();
    let relative_date = parts.next().unwrap_or("").trim().to_string();
    let refs_raw = parts.next().unwrap_or("").trim();
    let subject = parts
        .next()
        .unwrap_or("")
        .trim_end_matches(['\r', '\n'])
        .to_string();

    Some(CommitEntry {
        oid,
        short_oid,
        author,
        relative_date,
        refs: parse_decorations(refs_raw),
        subject,
    })
}

pub fn parse_decorations(raw: &str) -> Vec<RefBadge> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    let mut badges = Vec::new();
    for token in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(branch) = token.strip_prefix("HEAD -> ") {
            badges.push(RefBadge {
                kind: RefKind::Head,
                label: branch.trim().to_string(),
            });
        } else if token == "HEAD" {
            badges.push(RefBadge {
                kind: RefKind::Head,
                label: "HEAD".to_string(),
            });
        } else if let Some(tag) = token.strip_prefix("tag: ") {
            badges.push(RefBadge {
                kind: RefKind::Tag,
                label: tag.trim().to_string(),
            });
        } else if token.contains('/') {
            badges.push(RefBadge {
                kind: RefKind::RemoteBranch,
                label: token.to_string(),
            });
        } else {
            badges.push(RefBadge {
                kind: RefKind::LocalBranch,
                label: token.to_string(),
            });
        }
    }
    badges
}

pub async fn query_commit_files(git: &GitService, oid: &str) -> Result<Vec<CommitFileChange>> {
    let ns_out = git
        .run_git_raw(&[
            "diff-tree",
            "--no-commit-id",
            "--name-status",
            "-r",
            "-M",
            "--root",
            "-z",
            oid,
        ])
        .await?;
    if !ns_out.status.success() {
        let err = String::from_utf8_lossy(&ns_out.stderr);
        bail!("git diff-tree --name-status failed: {}", err.trim());
    }

    let num_out = git
        .run_git_raw(&[
            "diff-tree",
            "--no-commit-id",
            "--numstat",
            "-r",
            "-M",
            "--root",
            "-z",
            oid,
        ])
        .await?;

    let mut files = parse_name_status_z(&ns_out.stdout);
    if num_out.status.success() {
        let stats = parse_numstat_z(&num_out.stdout);
        for file in &mut files {
            if let Some((add, del, is_bin)) = stats.get(&file.path) {
                file.additions = *add;
                file.deletions = *del;
                file.is_binary = *is_bin;
            }
        }
    }
    Ok(files)
}

fn parse_name_status_z(bytes: &[u8]) -> Vec<CommitFileChange> {
    let tokens: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
    let mut files = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        if tok.is_empty() {
            i += 1;
            continue;
        }
        let code_str = String::from_utf8_lossy(tok);
        let first_char = code_str.chars().next().unwrap_or('?');
        let status = FileStatusKind::from_char(first_char);
        if matches!(status, FileStatusKind::Renamed | FileStatusKind::Copied) {
            let old_path = tokens
                .get(i + 1)
                .map(|s| String::from_utf8_lossy(s).to_string());
            let new_path = tokens
                .get(i + 2)
                .map(|s| String::from_utf8_lossy(s).to_string())
                .unwrap_or_default();
            i += 3;
            if !new_path.is_empty() {
                files.push(CommitFileChange {
                    status,
                    path: new_path,
                    old_path,
                    additions: None,
                    deletions: None,
                    is_binary: false,
                });
            }
        } else {
            let path = tokens
                .get(i + 1)
                .map(|s| String::from_utf8_lossy(s).to_string())
                .unwrap_or_default();
            i += 2;
            if !path.is_empty() {
                files.push(CommitFileChange {
                    status,
                    path,
                    old_path: None,
                    additions: None,
                    deletions: None,
                    is_binary: false,
                });
            }
        }
    }
    files
}

fn parse_numstat_z(
    bytes: &[u8],
) -> std::collections::HashMap<String, (Option<usize>, Option<usize>, bool)> {
    let mut map = std::collections::HashMap::new();
    let tokens: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        if tok.is_empty() {
            i += 1;
            continue;
        }
        let line = String::from_utf8_lossy(tok);
        let mut parts = line.splitn(3, '\t');
        let add_s = parts.next().unwrap_or("");
        let del_s = parts.next().unwrap_or("");
        let path_s = parts.next().unwrap_or("");
        let is_binary = add_s == "-" || del_s == "-";
        let add = add_s.parse::<usize>().ok();
        let del = del_s.parse::<usize>().ok();

        if path_s.is_empty() {
            // Rename format with -z: "<add>\t<del>\t\0<old_path>\0<new_path>\0"
            let new_path = tokens
                .get(i + 2)
                .map(|s| String::from_utf8_lossy(s).to_string())
                .unwrap_or_default();
            i += 3;
            if !new_path.is_empty() {
                map.insert(new_path, (add, del, is_binary));
            }
        } else {
            map.insert(path_s.to_string(), (add, del, is_binary));
            i += 1;
        }
    }
    map
}
