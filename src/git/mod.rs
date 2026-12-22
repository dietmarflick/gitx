pub mod branches;
pub mod diff;
pub mod log;
pub mod prs;
pub mod status;
pub mod tree;

use std::path::{Path, PathBuf};
use std::process::Output;

use anyhow::{Context, Result, bail};
use tokio::process::Command;

pub use branches::BranchEntry;
pub use diff::{
    DiffDocument, DiffHunk, DiffLine, DiffLineKind, DiffSource, EditorFileDocument, EditorFileLine,
    InlineSegment, load_local_editor_file,
};
pub use log::{CommitEntry, CommitFileChange, FileStatusKind, RefBadge, RefKind};
pub use prs::{PrEntry, PrErrorKind, PrListResponse, PrProvider, is_safe_http_url};
pub use status::{RepoOpState, RepoStatus, WorkingChange, WorkingChangeGroup};
pub use tree::{GraphCell, GraphCellKind, TreeRow};

#[derive(Debug, Clone)]
pub struct GitService {
    repo_root: PathBuf,
    git_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct GitTextOutput {
    pub status_code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl GitService {
    pub fn new(repo_root: PathBuf, git_dir: PathBuf) -> Self {
        Self { repo_root, git_dir }
    }

    pub fn repo_root(&self) -> &Path {
        &self.repo_root
    }

    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    pub fn repo_name(&self) -> String {
        self.repo_root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.repo_root.display().to_string())
    }

    /// Discover the Git repository containing `cwd`. Returns `Ok(None)` if `cwd`
    /// is outside any Git working tree.
    pub async fn discover(cwd: &Path) -> Result<Option<Self>> {
        let top = Command::new("git")
            .args(["--no-pager", "rev-parse", "--show-toplevel"])
            .current_dir(cwd)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .await;

        let Ok(top_out) = top else {
            return Ok(None);
        };
        if !top_out.status.success() {
            return Ok(None);
        }

        let root_str = String::from_utf8_lossy(&top_out.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string();
        if root_str.is_empty() {
            return Ok(None);
        }
        let repo_root = PathBuf::from(root_str);

        let gd_out = Command::new("git")
            .args(["--no-pager", "rev-parse", "--git-dir"])
            .current_dir(&repo_root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .await
            .context("failed to query git dir")?;

        let git_dir = if gd_out.status.success() {
            let raw = String::from_utf8_lossy(&gd_out.stdout)
                .trim_end_matches(['\r', '\n'])
                .to_string();
            let p = PathBuf::from(raw);
            if p.is_absolute() {
                p
            } else {
                repo_root.join(p)
            }
        } else {
            repo_root.join(".git")
        };

        Ok(Some(Self { repo_root, git_dir }))
    }

    pub async fn run_git_raw(&self, args: &[&str]) -> Result<Output> {
        let mut cmd = Command::new("git");
        cmd.args([
            "--no-pager",
            "--no-optional-locks",
            "-c",
            "color.ui=never",
            "-c",
            "core.quotepath=false",
        ]);
        cmd.args(args);
        cmd.current_dir(&self.repo_root);
        cmd.env("GIT_TERMINAL_PROMPT", "0");
        let out = cmd
            .output()
            .await
            .with_context(|| format!("failed to execute git {}", args.join(" ")))?;
        Ok(out)
    }

    pub async fn run_git_text(&self, args: &[&str]) -> Result<GitTextOutput> {
        let out = self.run_git_raw(args).await?;
        let status_code = out.status.code().unwrap_or(-1);
        let stdout = normalize_crlf(&String::from_utf8_lossy(&out.stdout));
        let stderr = normalize_crlf(&String::from_utf8_lossy(&out.stderr));
        Ok(GitTextOutput {
            status_code,
            stdout,
            stderr,
        })
    }

    pub async fn run_git_checked(&self, args: &[&str]) -> Result<String> {
        let out = self.run_git_text(args).await?;
        if out.status_code != 0 {
            bail!(
                "git {} failed ({}): {}",
                args.join(" "),
                out.status_code,
                out.stderr.trim()
            );
        }
        Ok(out.stdout)
    }

    /// Runs a mutating git command without `--no-optional-locks` so refs/index can be updated.
    pub async fn run_git_action(&self, args: &[&str]) -> Result<GitTextOutput> {
        let mut cmd = Command::new("git");
        cmd.args([
            "--no-pager",
            "-c",
            "color.ui=never",
            "-c",
            "core.quotepath=false",
        ]);
        cmd.args(args);
        cmd.current_dir(&self.repo_root);
        cmd.env("GIT_TERMINAL_PROMPT", "0");
        let out = cmd
            .output()
            .await
            .with_context(|| format!("failed to execute git {}", args.join(" ")))?;
        let status_code = out.status.code().unwrap_or(-1);
        let stdout = normalize_crlf(&String::from_utf8_lossy(&out.stdout));
        let stderr = normalize_crlf(&String::from_utf8_lossy(&out.stderr));
        Ok(GitTextOutput {
            status_code,
            stdout,
            stderr,
        })
    }

    pub async fn status(&self) -> Result<RepoStatus> {
        status::query_status(self).await
    }

    pub async fn list_commits(
        &self,
        limit: usize,
        skip: usize,
        file_filter: Option<&str>,
    ) -> Result<Vec<CommitEntry>> {
        log::query_commits(self, limit, skip, file_filter).await
    }

    pub async fn list_commits_for_ref(
        &self,
        ref_name: &str,
        base_ref: Option<&str>,
        limit: usize,
        skip: usize,
        file_filter: Option<&str>,
    ) -> Result<Vec<CommitEntry>> {
        branches::validate_branch_name(ref_name).map_err(|e| anyhow::anyhow!(e))?;
        if let Some(base) = base_ref {
            branches::validate_branch_name(base).map_err(|e| anyhow::anyhow!(e))?;
        }
        log::query_commits_for_ref(self, Some(ref_name), base_ref, limit, skip, file_filter).await
    }

    pub async fn commit_files(&self, oid: &str) -> Result<Vec<CommitFileChange>> {
        log::query_commit_files(self, oid).await
    }

    pub async fn list_tree(&self, limit: usize) -> Result<Vec<TreeRow>> {
        tree::query_tree(self, limit).await
    }

    pub async fn load_diff(&self, source: &DiffSource) -> Result<DiffDocument> {
        diff::query_diff(self, source).await
    }

    pub async fn load_editor_file(
        &self,
        source: &DiffSource,
        added_lines: std::collections::HashSet<usize>,
    ) -> Result<EditorFileDocument> {
        diff::query_editor_file(self, source, added_lines).await
    }

    pub async fn list_branches(&self) -> Result<Vec<BranchEntry>> {
        branches::query_branches(self).await
    }

    pub async fn switch_branch(&self, name: &str, is_remote: bool) -> Result<String, String> {
        branches::switch_branch(self, name, is_remote).await
    }

    pub async fn fetch(&self) -> Result<String, String> {
        branches::fetch(self).await
    }

    pub async fn pull(&self, strategy: crate::config::PullStrategy) -> Result<String, String> {
        branches::pull(self, strategy).await
    }

    pub async fn list_open_prs(&self) -> PrListResponse {
        prs::query_open_prs(self).await
    }
}

pub(crate) fn normalize_crlf(input: &str) -> String {
    if input.contains('\r') {
        input.replace("\r\n", "\n")
    } else {
        input.to_owned()
    }
}

pub(crate) fn is_unborn_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("does not have any commits yet")
        || lower.contains("bad default revision 'head'")
        || lower.contains("ambiguous argument 'head'")
}
