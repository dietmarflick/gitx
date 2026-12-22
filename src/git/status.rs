use anyhow::{Result, bail};
use serde::Serialize;

use super::{FileStatusKind, GitService};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RepoOpState {
    Normal,
    Merging,
    Rebasing,
    CherryPicking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum WorkingChangeGroup {
    Staged,
    Unstaged,
    Untracked,
}

impl WorkingChangeGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Staged => "Staged",
            Self::Unstaged => "Unstaged",
            Self::Untracked => "Untracked",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkingChange {
    pub group: WorkingChangeGroup,
    pub status: FileStatusKind,
    pub path: String,
    pub old_path: Option<String>,
    pub is_conflicted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoStatus {
    pub in_repo: bool,
    pub repo_name: String,
    pub branch: String,
    pub detached_head: Option<String>,
    pub is_unborn: bool,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub staged_count: usize,
    pub unstaged_count: usize,
    pub untracked_count: usize,
    pub conflicted_count: usize,
    pub op_state: RepoOpState,
    pub changes: Vec<WorkingChange>,
}

impl RepoStatus {
    pub fn not_a_repo(dir_name: String) -> Self {
        Self {
            in_repo: false,
            repo_name: dir_name,
            branch: String::new(),
            detached_head: None,
            is_unborn: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            staged_count: 0,
            unstaged_count: 0,
            untracked_count: 0,
            conflicted_count: 0,
            op_state: RepoOpState::Normal,
            changes: Vec::new(),
        }
    }

    pub fn is_clean(&self) -> bool {
        self.staged_count == 0
            && self.unstaged_count == 0
            && self.untracked_count == 0
            && self.conflicted_count == 0
    }

    pub fn branch_display(&self) -> String {
        if !self.in_repo {
            return "no git repo".to_string();
        }
        if let Some(sha) = &self.detached_head {
            return format!("HEAD@{sha}");
        }
        self.branch.clone()
    }

    pub fn can_switch_or_sync(&self) -> Result<(), String> {
        if !self.in_repo {
            return Err("Not inside a Git repository.".to_string());
        }
        if self.op_state != RepoOpState::Normal {
            let label = match self.op_state {
                RepoOpState::Merging => "MERGING",
                RepoOpState::Rebasing => "REBASING",
                RepoOpState::CherryPicking => "CHERRY-PICKING",
                RepoOpState::Normal => unreachable!(),
            };
            return Err(format!(
                "Repository operation in progress ({label}). Finish or abort it first."
            ));
        }
        if !self.is_clean() {
            return Err("Working tree is not clean. Commit or stash changes first.".to_string());
        }
        Ok(())
    }
}

pub async fn query_status(git: &GitService) -> Result<RepoStatus> {
    let raw = git
        .run_git_raw(&[
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
            "-z",
        ])
        .await?;
    if !raw.status.success() {
        let stderr = String::from_utf8_lossy(&raw.stderr);
        bail!("git status failed: {}", stderr.trim());
    }

    let op_state = detect_op_state(git);
    Ok(parse_porcelain_v2_z(&raw.stdout, git.repo_name(), op_state))
}

fn detect_op_state(git: &GitService) -> RepoOpState {
    let gd = git.git_dir();
    if gd.join("rebase-merge").exists() || gd.join("rebase-apply").exists() {
        RepoOpState::Rebasing
    } else if gd.join("MERGE_HEAD").exists() {
        RepoOpState::Merging
    } else if gd.join("CHERRY_PICK_HEAD").exists() {
        RepoOpState::CherryPicking
    } else {
        RepoOpState::Normal
    }
}

pub fn parse_porcelain_v2_z(bytes: &[u8], repo_name: String, op_state: RepoOpState) -> RepoStatus {
    let mut status = RepoStatus {
        in_repo: true,
        repo_name,
        branch: "HEAD".to_string(),
        detached_head: None,
        is_unborn: false,
        upstream: None,
        ahead: 0,
        behind: 0,
        staged_count: 0,
        unstaged_count: 0,
        untracked_count: 0,
        conflicted_count: 0,
        op_state,
        changes: Vec::new(),
    };

    let mut head_oid: Option<String> = None;
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();

    let records: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
    let mut i = 0;
    while i < records.len() {
        let rec = records[i];
        if rec.is_empty() {
            i += 1;
            continue;
        }
        let line = String::from_utf8_lossy(rec);
        if let Some(rest) = line.strip_prefix("# ") {
            if let Some(oid) = rest.strip_prefix("branch.oid ") {
                if oid == "(initial)" {
                    status.is_unborn = true;
                } else {
                    head_oid = Some(oid.to_string());
                }
            } else if let Some(head) = rest.strip_prefix("branch.head ") {
                if head == "(detached)" {
                    status.branch = "detached".to_string();
                } else {
                    status.branch = head.to_string();
                }
            } else if let Some(up) = rest.strip_prefix("branch.upstream ") {
                status.upstream = Some(up.to_string());
            } else if let Some(ab) = rest.strip_prefix("branch.ab ") {
                for tok in ab.split_whitespace() {
                    if let Some(n) = tok.strip_prefix('+') {
                        status.ahead = n.parse().unwrap_or(0);
                    } else if let Some(n) = tok.strip_prefix('-') {
                        status.behind = n.parse().unwrap_or(0);
                    }
                }
            }
        } else if let Some(path) = line.strip_prefix("? ") {
            status.untracked_count += 1;
            untracked.push(WorkingChange {
                group: WorkingChangeGroup::Untracked,
                status: FileStatusKind::Untracked,
                path: path.to_string(),
                old_path: None,
                is_conflicted: false,
            });
        } else if line.starts_with("1 ") {
            // 1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>
            if let Some((xy, path)) = split_porcelain_ordinary(&line) {
                push_xy_changes(
                    xy,
                    path,
                    None,
                    false,
                    &mut status,
                    &mut staged,
                    &mut unstaged,
                );
            }
        } else if line.starts_with("2 ") {
            // 2 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <X><score> <path>\0<origPath>
            let orig_path = records
                .get(i + 1)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).to_string());
            i += 1;
            if let Some((xy, path)) = split_porcelain_rename(&line) {
                push_xy_changes(
                    xy,
                    path,
                    orig_path,
                    false,
                    &mut status,
                    &mut staged,
                    &mut unstaged,
                );
            }
        } else if line.starts_with("u ") {
            // u <XY> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>
            if let Some((xy, path)) = split_porcelain_unmerged(&line) {
                status.conflicted_count += 1;
                push_xy_changes(
                    xy,
                    path,
                    None,
                    true,
                    &mut status,
                    &mut staged,
                    &mut unstaged,
                );
            }
        }
        i += 1;
    }

    if status.branch == "detached" {
        let short = head_oid
            .as_deref()
            .map(|s| s.chars().take(7).collect::<String>())
            .unwrap_or_else(|| "HEAD".to_string());
        status.detached_head = Some(short);
    }

    status.changes.extend(staged);
    status.changes.extend(unstaged);
    status.changes.extend(untracked);
    status
}

fn split_porcelain_ordinary(line: &str) -> Option<(&str, String)> {
    let mut parts = line.splitn(9, ' ');
    let _tag = parts.next()?;
    let xy = parts.next()?;
    for _ in 0..6 {
        parts.next()?;
    }
    let path = parts.next()?.to_string();
    Some((xy, path))
}

fn split_porcelain_rename(line: &str) -> Option<(&str, String)> {
    let mut parts = line.splitn(10, ' ');
    let _tag = parts.next()?;
    let xy = parts.next()?;
    for _ in 0..7 {
        parts.next()?;
    }
    let path = parts.next()?.to_string();
    Some((xy, path))
}

fn split_porcelain_unmerged(line: &str) -> Option<(&str, String)> {
    let mut parts = line.splitn(11, ' ');
    let _tag = parts.next()?;
    let xy = parts.next()?;
    for _ in 0..8 {
        parts.next()?;
    }
    let path = parts.next()?.to_string();
    Some((xy, path))
}

fn push_xy_changes(
    xy: &str,
    path: String,
    old_path: Option<String>,
    is_conflicted: bool,
    status: &mut RepoStatus,
    staged: &mut Vec<WorkingChange>,
    unstaged: &mut Vec<WorkingChange>,
) {
    let mut chars = xy.chars();
    let x = chars.next().unwrap_or('.');
    let y = chars.next().unwrap_or('.');

    if is_conflicted {
        unstaged.push(WorkingChange {
            group: WorkingChangeGroup::Unstaged,
            status: FileStatusKind::Conflicted,
            path,
            old_path,
            is_conflicted: true,
        });
        return;
    }

    if x != '.' {
        status.staged_count += 1;
        staged.push(WorkingChange {
            group: WorkingChangeGroup::Staged,
            status: FileStatusKind::from_char(x),
            path: path.clone(),
            old_path: old_path.clone(),
            is_conflicted: false,
        });
    }

    if y != '.' {
        status.unstaged_count += 1;
        unstaged.push(WorkingChange {
            group: WorkingChangeGroup::Unstaged,
            status: FileStatusKind::from_char(y),
            path,
            old_path,
            is_conflicted: false,
        });
    }
}
