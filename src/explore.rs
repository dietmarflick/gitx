use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde::Serialize;

use crate::git::{FileStatusKind, GitService, WorkingChange, WorkingChangeGroup};

const MAX_NON_REPO_FILES: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum ExploreStatus {
    Clean,
    Untracked,
    Added,
    Modified,
    Deleted,
    Conflicted,
}

impl ExploreStatus {
    pub fn from_file_status(status: FileStatusKind) -> Self {
        match status {
            FileStatusKind::Conflicted => Self::Conflicted,
            FileStatusKind::Deleted => Self::Deleted,
            FileStatusKind::Untracked => Self::Untracked,
            FileStatusKind::Added => Self::Added,
            FileStatusKind::Modified
            | FileStatusKind::Renamed
            | FileStatusKind::Copied
            | FileStatusKind::TypeChanged
            | FileStatusKind::Unknown(_) => Self::Modified,
        }
    }

    pub fn badge(self) -> Option<&'static str> {
        match self {
            Self::Clean => None,
            Self::Untracked => Some("?"),
            Self::Added => Some("A"),
            Self::Modified => Some("M"),
            Self::Deleted => Some("D"),
            Self::Conflicted => Some("U"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChildRepo {
    pub name: String,
    #[serde(skip_serializing)]
    pub path: PathBuf,
}

/// Non-recursive, first-level scan for direct subdirectories containing `.git`.
pub fn discover_child_repos(root: &Path) -> Vec<ChildRepo> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut repos = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(
            name.as_str(),
            ".git" | "target" | "node_modules" | ".venv" | "__pycache__"
        ) {
            continue;
        }
        if path.is_dir() && path.join(".git").exists() {
            repos.push(ChildRepo { name, path });
        }
    }
    repos.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    repos
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExploreFileEntry {
    pub rel_path: String,
    pub status: ExploreStatus,
    pub working_group: Option<WorkingChangeGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExploreRow {
    pub rel_path: String,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub is_expanded: bool,
    pub is_last_sibling: bool,
    pub ancestor_has_next: Vec<bool>,
    pub status: ExploreStatus,
    pub working_group: Option<WorkingChangeGroup>,
}

pub fn compute_display_prefix(cwd: &Path, git: Option<&GitService>) -> Option<String> {
    let svc = git?;
    let root = svc.repo_root();
    let cwd_canon = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    let root_canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let rel = cwd_canon.strip_prefix(&root_canon).ok()?;
    let norm = normalize_rel_path(&rel.to_string_lossy());
    if norm.is_empty() || norm == "." {
        None
    } else {
        Some(norm)
    }
}

pub async fn load_explore_entries(
    cwd: &Path,
    git: Option<&GitService>,
    changes: &[WorkingChange],
) -> Result<Vec<ExploreFileEntry>> {
    let Some(svc) = git else {
        let root = cwd.to_path_buf();
        return tokio::task::spawn_blocking(move || walk_non_repo_files(&root)).await?;
    };

    let prefix = compute_display_prefix(cwd, Some(svc));
    let out = svc
        .run_git_raw(&[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .await?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("git ls-files failed: {}", err.trim());
    }

    let mut status_map: HashMap<String, (ExploreStatus, WorkingChangeGroup)> = HashMap::new();
    for ch in changes {
        let path = normalize_rel_path(&ch.path);
        let st = ExploreStatus::from_file_status(ch.status);
        status_map
            .entry(path)
            .and_modify(|(cur_st, cur_grp)| {
                if st > *cur_st {
                    *cur_st = st;
                    *cur_grp = ch.group;
                } else if st == *cur_st && ch.group == WorkingChangeGroup::Unstaged {
                    *cur_grp = ch.group;
                }
            })
            .or_insert((st, ch.group));
    }

    let mut seen: HashSet<String> = HashSet::new();
    let mut entries = Vec::new();

    for rec in out.stdout.split(|&b| b == 0) {
        if rec.is_empty() {
            continue;
        }
        let path = normalize_rel_path(&String::from_utf8_lossy(rec));
        if !matches_prefix(&path, prefix.as_deref()) {
            continue;
        }
        if seen.insert(path.clone()) {
            let (status, working_group) = status_map
                .get(&path)
                .map(|(s, g)| (*s, Some(*g)))
                .unwrap_or((ExploreStatus::Clean, None));
            entries.push(ExploreFileEntry {
                rel_path: path,
                status,
                working_group,
            });
        }
    }

    // Union with `changes` so staged/unstaged deletions (omitted from ls-files --cached/--others)
    // still appear in the file tree with Deleted styling.
    for (path, (st, grp)) in status_map {
        if !matches_prefix(&path, prefix.as_deref()) {
            continue;
        }
        if seen.insert(path.clone()) {
            entries.push(ExploreFileEntry {
                rel_path: path,
                status: st,
                working_group: Some(grp),
            });
        }
    }

    entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(entries)
}

fn matches_prefix(path: &str, prefix: Option<&str>) -> bool {
    let Some(pfx) = prefix else {
        return true;
    };
    path.strip_prefix(pfx)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn strip_display_prefix<'a>(path: &'a str, prefix: Option<&str>) -> &'a str {
    let Some(pfx) = prefix else {
        return path;
    };
    path.strip_prefix(pfx)
        .and_then(|r| r.strip_prefix('/'))
        .unwrap_or(path)
}

fn normalize_rel_path(raw: &str) -> String {
    raw.replace('\\', "/").trim_matches('/').to_string()
}

fn walk_non_repo_files(root: &Path) -> Result<Vec<ExploreFileEntry>> {
    let mut entries = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for item in rd.flatten() {
            let p = item.path();
            let name = item.file_name();
            let name_s = name.to_string_lossy();
            let Ok(ft) = item.file_type() else {
                continue;
            };
            if ft.is_dir() {
                if matches!(
                    name_s.as_ref(),
                    ".git" | "target" | "node_modules" | ".venv" | "__pycache__"
                ) {
                    continue;
                }
                stack.push(p);
            } else if ft.is_file() {
                if let Ok(rel) = p.strip_prefix(root) {
                    let norm = normalize_rel_path(&rel.to_string_lossy());
                    if !norm.is_empty() {
                        entries.push(ExploreFileEntry {
                            rel_path: norm,
                            status: ExploreStatus::Clean,
                            working_group: None,
                        });
                    }
                }
                if entries.len() >= MAX_NON_REPO_FILES {
                    entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
                    return Ok(entries);
                }
            }
        }
    }

    entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(entries)
}

pub fn all_dir_paths(
    entries: &[ExploreFileEntry],
    display_prefix: Option<&str>,
) -> HashSet<String> {
    let mut dirs = HashSet::new();
    for entry in entries {
        let local = strip_display_prefix(&entry.rel_path, display_prefix);
        let parts: Vec<&str> = local.split('/').collect();
        if parts.len() <= 1 {
            continue;
        }
        let mut acc = display_prefix.map(ToString::to_string).unwrap_or_default();
        for part in &parts[..parts.len() - 1] {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            dirs.insert(acc.clone());
        }
    }
    dirs
}

pub fn default_expanded_dirs(
    entries: &[ExploreFileEntry],
    display_prefix: Option<&str>,
) -> HashSet<String> {
    let mut expanded = HashSet::new();
    let expand_all = entries.len() <= 60;

    for entry in entries {
        let local = strip_display_prefix(&entry.rel_path, display_prefix);
        let parts: Vec<&str> = local.split('/').collect();
        if parts.len() <= 1 {
            continue;
        }
        let mut acc = display_prefix.map(ToString::to_string).unwrap_or_default();
        for (idx, part) in parts[..parts.len() - 1].iter().enumerate() {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            if expand_all || idx == 0 || entry.status != ExploreStatus::Clean {
                expanded.insert(acc.clone());
            }
        }
    }

    expanded
}

#[derive(Default)]
struct TreeNode {
    rel_path: String,
    dirs: BTreeMap<String, TreeNode>,
    files: Vec<FileLeaf>,
    status: Option<ExploreStatus>,
}

struct FileLeaf {
    rel_path: String,
    name: String,
    status: ExploreStatus,
    working_group: Option<WorkingChangeGroup>,
}

impl TreeNode {
    fn compute_status(&mut self) -> ExploreStatus {
        let mut max_st = ExploreStatus::Clean;
        for child in self.dirs.values_mut() {
            max_st = max_st.max(child.compute_status());
        }
        for f in &self.files {
            max_st = max_st.max(f.status);
        }
        self.status = Some(max_st);
        max_st
    }
}

pub fn build_visible_rows(
    entries: &[ExploreFileEntry],
    expanded_dirs: &HashSet<String>,
    display_prefix: Option<&str>,
) -> Vec<ExploreRow> {
    let mut root = TreeNode::default();

    for entry in entries {
        let local = strip_display_prefix(&entry.rel_path, display_prefix);
        if local.is_empty() {
            continue;
        }
        let parts: Vec<&str> = local.split('/').collect();
        let mut cur = &mut root;
        let mut acc = display_prefix.map(ToString::to_string).unwrap_or_default();

        for part in &parts[..parts.len() - 1] {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(part);
            let dir_rel = acc.clone();
            cur = cur
                .dirs
                .entry((*part).to_string())
                .or_insert_with(|| TreeNode {
                    rel_path: dir_rel,
                    ..TreeNode::default()
                });
        }

        let file_name = (*parts.last().unwrap_or(&"")).to_string();
        cur.files.push(FileLeaf {
            rel_path: entry.rel_path.clone(),
            name: file_name,
            status: entry.status,
            working_group: entry.working_group,
        });
    }

    root.compute_status();

    let mut rows = Vec::new();
    flatten_node(&root, 0, &[], expanded_dirs, &mut rows);
    rows
}

fn flatten_node(
    node: &TreeNode,
    depth: usize,
    ancestor_has_next: &[bool],
    expanded_dirs: &HashSet<String>,
    out: &mut Vec<ExploreRow>,
) {
    let mut dir_items: Vec<(&String, &TreeNode)> = node.dirs.iter().collect();
    dir_items.sort_by(|a, b| {
        a.0.to_ascii_lowercase()
            .cmp(&b.0.to_ascii_lowercase())
            .then_with(|| a.0.cmp(b.0))
    });

    let mut file_items: Vec<&FileLeaf> = node.files.iter().collect();
    file_items.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });

    let total_children = dir_items.len() + file_items.len();
    let mut child_idx = 0usize;

    for (name, child_dir) in dir_items {
        child_idx += 1;
        let is_last = child_idx == total_children;
        let is_expanded = expanded_dirs.contains(&child_dir.rel_path);
        out.push(ExploreRow {
            rel_path: child_dir.rel_path.clone(),
            name: name.clone(),
            depth,
            is_dir: true,
            is_expanded,
            is_last_sibling: is_last,
            ancestor_has_next: ancestor_has_next.to_vec(),
            status: child_dir.status.unwrap_or(ExploreStatus::Clean),
            working_group: None,
        });

        if is_expanded {
            let mut next_anc = ancestor_has_next.to_vec();
            next_anc.push(!is_last);
            flatten_node(child_dir, depth + 1, &next_anc, expanded_dirs, out);
        }
    }

    for file in file_items {
        child_idx += 1;
        let is_last = child_idx == total_children;
        out.push(ExploreRow {
            rel_path: file.rel_path.clone(),
            name: file.name.clone(),
            depth,
            is_dir: false,
            is_expanded: false,
            is_last_sibling: is_last,
            ancestor_has_next: ancestor_has_next.to_vec(),
            status: file.status,
            working_group: file.working_group,
        });
    }
}
