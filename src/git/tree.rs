use anyhow::{Result, bail};
use serde::Serialize;

use super::log::{CommitEntry, parse_single_commit};
use super::{GitService, is_unborn_error};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum GraphCellKind {
    Space,
    Commit,
    Vertical,
    Slash,
    Backslash,
    Horizontal,
    Other(char),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct GraphCell {
    pub kind: GraphCellKind,
    pub lane: usize,
}

impl GraphCell {
    pub fn glyph(self) -> char {
        match self.kind {
            GraphCellKind::Space => ' ',
            GraphCellKind::Commit => '●',
            GraphCellKind::Vertical => '│',
            GraphCellKind::Slash => '╱',
            GraphCellKind::Backslash => '╲',
            GraphCellKind::Horizontal => '─',
            GraphCellKind::Other(c) => c,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TreeRow {
    pub graph: Vec<GraphCell>,
    pub commit: Option<CommitEntry>,
}

pub async fn query_tree(git: &GitService, limit: usize) -> Result<Vec<TreeRow>> {
    let limit_arg = format!("--max-count={limit}");
    let out = git
        .run_git_text(&[
            "log",
            "--all",
            "--graph",
            "--decorate=short",
            "--date=relative",
            &limit_arg,
            "--format=%x1e%H%x1f%h%x1f%an%x1f%ar%x1f%D%x1f%s",
        ])
        .await?;

    if out.status_code != 0 {
        if is_unborn_error(&out.stderr) {
            return Ok(Vec::new());
        }
        bail!("git log --graph failed: {}", out.stderr.trim());
    }

    Ok(parse_tree_output(&out.stdout))
}

pub fn parse_tree_output(stdout: &str) -> Vec<TreeRow> {
    let mut rows = Vec::new();
    for line in stdout.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Some((graph_part, commit_part)) = line.split_once('\x1e') {
            let graph = parse_graph_prefix(graph_part);
            let commit = parse_single_commit(commit_part);
            rows.push(TreeRow { graph, commit });
        } else {
            let graph = parse_graph_prefix(line);
            rows.push(TreeRow {
                graph,
                commit: None,
            });
        }
    }
    rows
}

fn parse_graph_prefix(prefix: &str) -> Vec<GraphCell> {
    prefix
        .chars()
        .enumerate()
        .map(|(col, ch)| {
            let kind = match ch {
                ' ' => GraphCellKind::Space,
                '*' => GraphCellKind::Commit,
                '|' => GraphCellKind::Vertical,
                '/' => GraphCellKind::Slash,
                '\\' => GraphCellKind::Backslash,
                '_' | '-' => GraphCellKind::Horizontal,
                other => GraphCellKind::Other(other),
            };
            GraphCell {
                kind,
                lane: col / 2,
            }
        })
        .collect()
}
