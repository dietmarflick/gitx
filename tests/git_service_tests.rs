use std::fs;
use std::path::Path;
use std::process::Command;

use gitx::explore::{ExploreStatus, load_explore_entries};
use gitx::git::{DiffSource, FileStatusKind, GitService, WorkingChangeGroup};
use tempfile::TempDir;

fn run_git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test User")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test User")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .status()
        .expect("failed to run git");
    assert!(status.success(), "git {:?} failed", args);
}

#[tokio::test]
async fn unborn_repo_status_and_empty_views() {
    let dir = TempDir::new().unwrap();
    run_git(dir.path(), &["init", "-b", "main"]);

    let svc = GitService::discover(dir.path())
        .await
        .unwrap()
        .expect("should discover repo");
    let st = svc.status().await.unwrap();
    assert!(st.in_repo);
    assert!(st.is_unborn);
    assert_eq!(st.branch, "main");
    assert!(st.is_clean());

    let commits = svc.list_commits(50, 0, None).await.unwrap();
    assert!(commits.is_empty());

    let tree = svc.list_tree(50).await.unwrap();
    assert!(tree.is_empty());
}

#[tokio::test]
async fn outside_repo_returns_none() {
    let dir = TempDir::new().unwrap();
    let svc = GitService::discover(dir.path()).await.unwrap();
    assert!(svc.is_none());
}

#[tokio::test]
async fn working_changes_commits_tree_and_diffs() {
    let dir = TempDir::new().unwrap();
    run_git(dir.path(), &["init", "-b", "main"]);

    // Initial commit
    fs::write(dir.path().join("alpha.txt"), "hello\nworld\n").unwrap();
    run_git(dir.path(), &["add", "alpha.txt"]);
    run_git(dir.path(), &["commit", "-m", "initial commit"]);

    // Branch + second commit
    run_git(dir.path(), &["checkout", "-b", "feat/demo"]);
    fs::write(dir.path().join("alpha.txt"), "hello\nrustacean\n").unwrap();
    fs::write(dir.path().join("beta.bin"), [0u8, 1, 2, 0, 255]).unwrap();
    run_git(dir.path(), &["add", "alpha.txt", "beta.bin"]);
    run_git(dir.path(), &["commit", "-m", "update alpha and add binary"]);

    // Working tree changes: staged, unstaged, untracked
    fs::write(dir.path().join("staged.txt"), "staged line\n").unwrap();
    run_git(dir.path(), &["add", "staged.txt"]);
    fs::write(dir.path().join("alpha.txt"), "hello\ngitx!\n").unwrap();
    fs::write(dir.path().join("untracked.md"), "# Untracked\nline 2\n").unwrap();

    let svc = GitService::discover(dir.path()).await.unwrap().unwrap();
    let st = svc.status().await.unwrap();
    assert_eq!(st.branch, "feat/demo");
    assert!(!st.is_unborn);
    assert_eq!(st.staged_count, 1);
    assert_eq!(st.unstaged_count, 1);
    assert_eq!(st.untracked_count, 1);

    assert!(
        st.changes
            .iter()
            .any(|c| c.group == WorkingChangeGroup::Staged
                && c.path == "staged.txt"
                && c.status == FileStatusKind::Added)
    );
    assert!(
        st.changes
            .iter()
            .any(|c| c.group == WorkingChangeGroup::Unstaged
                && c.path == "alpha.txt"
                && c.status == FileStatusKind::Modified)
    );
    assert!(
        st.changes
            .iter()
            .any(|c| c.group == WorkingChangeGroup::Untracked
                && c.path == "untracked.md"
                && c.status == FileStatusKind::Untracked)
    );

    // Commits & file-scoped log
    let commits = svc.list_commits(20, 0, None).await.unwrap();
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].subject, "update alpha and add binary");

    let alpha_commits = svc.list_commits(20, 0, Some("alpha.txt")).await.unwrap();
    assert_eq!(alpha_commits.len(), 2);

    // Commit files & binary check
    let files = svc.commit_files(&commits[0].oid).await.unwrap();
    assert_eq!(files.len(), 2);
    let bin = files.iter().find(|f| f.path == "beta.bin").unwrap();
    assert!(bin.is_binary);

    // Tree graph
    let tree = svc.list_tree(20).await.unwrap();
    assert!(tree.iter().filter(|r| r.commit.is_some()).count() == 2);

    // Diffs: unstaged, untracked, commit file, binary
    let unstaged_diff = svc
        .load_diff(&DiffSource::WorkingUnstaged {
            path: "alpha.txt".into(),
        })
        .await
        .unwrap();
    assert_eq!(unstaged_diff.additions, 1);
    assert_eq!(unstaged_diff.deletions, 1);
    assert!(!unstaged_diff.hunks.is_empty());

    let untracked_diff = svc
        .load_diff(&DiffSource::WorkingUntracked {
            path: "untracked.md".into(),
        })
        .await
        .unwrap();
    assert_eq!(untracked_diff.additions, 2);
    assert_eq!(untracked_diff.hunks.len(), 1);

    let bin_diff = svc
        .load_diff(&DiffSource::CommitFile {
            oid: commits[0].oid.clone(),
            path: "beta.bin".into(),
        })
        .await
        .unwrap();
    assert!(bin_diff.is_binary);

    // Editor file view loader: full file with syntax spans & added line markers
    fs::write(
        dir.path().join("demo.rs"),
        "fn main() {\n    let x = 42;\n}\n",
    )
    .unwrap();
    run_git(dir.path(), &["add", "demo.rs"]);
    run_git(dir.path(), &["commit", "-m", "add demo.rs"]);
    fs::write(
        dir.path().join("demo.rs"),
        "fn main() {\n    let x = 42;\n    let added = x + 1;\n}\n",
    )
    .unwrap();

    let rs_src = DiffSource::WorkingUnstaged {
        path: "demo.rs".into(),
    };
    let rs_diff = svc.load_diff(&rs_src).await.unwrap();
    let rs_editor = svc
        .load_editor_file(&rs_src, rs_diff.added_line_numbers())
        .await
        .unwrap();
    assert_eq!(rs_editor.lines.len(), 4);
    assert_eq!(rs_editor.added_line_count, 1);
    assert!(!rs_editor.lines[0].is_added);
    assert!(rs_editor.lines[2].is_added);
    assert_eq!(rs_editor.lines[2].line_no, 3);
    assert!(rs_editor.lines[0].spans.iter().any(|s| s.fg.is_some()));

    // Untracked editor file marks all lines as added
    let untracked_editor = svc
        .load_editor_file(
            &DiffSource::WorkingUntracked {
                path: "untracked.md".into(),
            },
            Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(untracked_editor.lines.len(), 2);
    assert!(untracked_editor.lines.iter().all(|l| l.is_added));

    // WorkingFile diff & editor view vs HEAD (combines staged + unstaged additions)
    let wf_src = DiffSource::WorkingFile {
        path: "demo.rs".into(),
    };
    let wf_diff = svc.load_diff(&wf_src).await.unwrap();
    let wf_editor = svc
        .load_editor_file(&wf_src, wf_diff.added_line_numbers())
        .await
        .unwrap();
    assert_eq!(wf_editor.added_line_count, 1);
    assert!(wf_editor.lines[2].is_added);
}

#[tokio::test]
async fn explore_entries_cover_clean_modified_deleted_added_untracked_and_non_repo() {
    let dir = TempDir::new().unwrap();
    run_git(dir.path(), &["init", "-b", "main"]);

    fs::write(dir.path().join(".gitignore"), "ignored.log\n").unwrap();
    fs::write(dir.path().join("clean.txt"), "clean\n").unwrap();
    fs::write(dir.path().join("modified.rs"), "fn a() {}\n").unwrap();
    fs::write(dir.path().join("deleted_unstaged.txt"), "bye\n").unwrap();
    fs::write(dir.path().join("deleted_staged.txt"), "gone\n").unwrap();
    run_git(dir.path(), &["add", "."]);
    run_git(dir.path(), &["commit", "-m", "base"]);

    fs::write(dir.path().join("modified.rs"), "fn a() { let x = 1; }\n").unwrap();
    fs::remove_file(dir.path().join("deleted_unstaged.txt")).unwrap();
    run_git(dir.path(), &["rm", "-q", "deleted_staged.txt"]);
    fs::write(dir.path().join("added.rs"), "fn b() {}\n").unwrap();
    run_git(dir.path(), &["add", "added.rs"]);
    fs::write(dir.path().join("untracked.txt"), "new\n").unwrap();
    fs::write(dir.path().join("ignored.log"), "secret\n").unwrap();

    let svc = GitService::discover(dir.path()).await.unwrap().unwrap();
    let status = svc.status().await.unwrap();
    let entries = load_explore_entries(dir.path(), Some(&svc), &status.changes)
        .await
        .unwrap();

    let status_of = |p: &str| entries.iter().find(|e| e.rel_path == p).map(|e| e.status);
    assert_eq!(status_of("clean.txt"), Some(ExploreStatus::Clean));
    assert_eq!(status_of("modified.rs"), Some(ExploreStatus::Modified));
    assert_eq!(
        status_of("deleted_unstaged.txt"),
        Some(ExploreStatus::Deleted)
    );
    assert_eq!(
        status_of("deleted_staged.txt"),
        Some(ExploreStatus::Deleted)
    );
    assert_eq!(status_of("added.rs"), Some(ExploreStatus::Added));
    assert_eq!(status_of("untracked.txt"), Some(ExploreStatus::Untracked));
    assert_eq!(status_of("ignored.log"), None);

    // Non-repo directory listing works too
    let plain = TempDir::new().unwrap();
    fs::create_dir_all(plain.path().join("sub")).unwrap();
    fs::write(plain.path().join("sub/hello.txt"), "hi").unwrap();
    let plain_entries = load_explore_entries(plain.path(), None, &[]).await.unwrap();
    assert_eq!(plain_entries.len(), 1);
    assert_eq!(plain_entries[0].rel_path, "sub/hello.txt");
    assert_eq!(plain_entries[0].status, ExploreStatus::Clean);
}

#[test]
fn branch_name_validation_and_parsing() {
    use gitx::git::branches::{parse_branches_output, validate_branch_name};

    assert!(validate_branch_name("main").is_ok());
    assert!(validate_branch_name("feature/login-form").is_ok());
    assert!(validate_branch_name("origin/release-1.0").is_ok());
    assert!(validate_branch_name("").is_err());
    assert!(validate_branch_name("-b").is_err());
    assert!(validate_branch_name("foo..bar").is_err());
    assert!(validate_branch_name("foo bar").is_err());
    assert!(validate_branch_name("bad.lock").is_err());

    let sample = "\x1erefs/heads/main\x1fmain\x1fabc1234\x1f*\x1forigin/main\x1f[ahead 2, behind 1]\x1f2 hours ago\x1fInitial\x1f\n\
                  \x1erefs/remotes/origin/HEAD\x1forigin/HEAD\x1fabc1234\x1f\x1f\x1f\x1f2 hours ago\x1fInitial\x1frefs/remotes/origin/main\n\
                  \x1erefs/remotes/origin/feat\x1forigin/feat\x1fdef5678\x1f\x1f\x1f\x1f1 day ago\x1fFeature work\x1f\n";
    let parsed = parse_branches_output(sample);
    assert_eq!(parsed.len(), 2);
    assert!(parsed[0].is_current);
    assert_eq!(parsed[0].ahead, 2);
    assert_eq!(parsed[0].behind, 1);
    assert!(parsed[1].is_remote);
    assert_eq!(parsed[1].name, "origin/feat");
}

#[test]
fn pr_provider_detection_parsing_and_safety() {
    use gitx::git::prs::{
        PrErrorKind, PrProvider, classify_az_error, classify_gh_error, detect_pr_provider,
        is_safe_http_url, parse_az_prs_json, parse_gh_prs_json,
    };

    assert_eq!(
        detect_pr_provider("https://github.com/org/repo.git"),
        Some(PrProvider::GitHub)
    );
    assert_eq!(
        detect_pr_provider("git@github.com:org/repo.git"),
        Some(PrProvider::GitHub)
    );
    assert_eq!(
        detect_pr_provider("https://dev.azure.com/org/proj/_git/repo"),
        Some(PrProvider::AzureDevOps)
    );
    assert_eq!(
        detect_pr_provider("git@ssh.dev.azure.com:v3/org/proj/repo"),
        Some(PrProvider::AzureDevOps)
    );
    assert_eq!(detect_pr_provider("https://gitlab.com/org/repo.git"), None);

    assert!(is_safe_http_url("https://github.com/org/repo/pull/1"));
    assert!(is_safe_http_url("http://localhost:8080/pr/1"));
    assert!(!is_safe_http_url("javascript:alert(1)"));
    assert!(!is_safe_http_url("file:///etc/passwd"));

    assert_eq!(
        classify_gh_error("To get started with GitHub CLI, please run:  gh auth login"),
        PrErrorKind::NotAuthenticated
    );
    assert_eq!(
        classify_az_error("Please run 'az login' to setup account."),
        PrErrorKind::NotAuthenticated
    );

    let gh_json = r#"[{"number":42,"title":"Add PR view","author":{"login":"octocat"},"headRefName":"feat/prs","baseRefName":"main","isDraft":false,"url":"https://github.com/org/repo/pull/42","updatedAt":"2026-12-22T12:00:00Z","state":"OPEN","reviewDecision":"APPROVED","body":"Details here"}]"#;
    let gh_prs = parse_gh_prs_json(gh_json).unwrap();
    assert_eq!(gh_prs.len(), 1);
    assert_eq!(gh_prs[0].number, 42);
    assert_eq!(gh_prs[0].author, "octocat");
    assert_eq!(gh_prs[0].review_decision.as_deref(), Some("APPROVED"));

    let az_json = r#"[{"pullRequestId":7,"title":"Fix build","createdBy":{"displayName":"Alice"},"sourceRefName":"refs/heads/fix/build","targetRefName":"refs/heads/main","isDraft":true,"status":"active","creationDate":"2026-12-20T09:00:00Z","description":"Build fix","repository":{"webUrl":"https://dev.azure.com/org/proj/_git/repo"}}]"#;
    let az_prs = parse_az_prs_json(az_json, None).unwrap();
    assert_eq!(az_prs.len(), 1);
    assert_eq!(az_prs[0].number, 7);
    assert_eq!(az_prs[0].source_branch, "fix/build");
    assert_eq!(az_prs[0].target_branch, "main");
    assert!(az_prs[0].is_draft);
    assert_eq!(
        az_prs[0].url,
        "https://dev.azure.com/org/proj/_git/repo/pullrequest/7"
    );
}

#[tokio::test]
async fn branch_switch_fetch_pull_gated_on_clean_status() {
    use gitx::config::PullStrategy;

    let remote_dir = TempDir::new().unwrap();
    let remote = remote_dir.path();
    run_git(remote, &["init", "--bare", "-b", "main"]);

    let repo_dir = TempDir::new().unwrap();
    let root = repo_dir.path();
    run_git(root, &["init", "-b", "main"]);
    run_git(root, &["config", "user.name", "Tester"]);
    run_git(root, &["config", "user.email", "tester@example.com"]);
    fs::write(root.join("README.md"), "hello\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "init"]);
    run_git(root, &["remote", "add", "origin", remote.to_str().unwrap()]);
    run_git(root, &["push", "-u", "origin", "main"]);
    run_git(root, &["checkout", "-b", "feature/test"]);
    fs::write(root.join("feat.txt"), "feat\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "feature commit"]);
    run_git(root, &["checkout", "main"]);

    let git = GitService::discover(root).await.unwrap().unwrap();
    assert!(git.status().await.unwrap().can_switch_or_sync().is_ok());

    let branches = git.list_branches().await.unwrap();
    assert!(branches.iter().any(|b| b.name == "main" && b.is_current));
    assert!(
        branches
            .iter()
            .any(|b| b.name == "feature/test" && !b.is_current)
    );
    assert!(
        branches
            .iter()
            .any(|b| b.name == "origin/main" && b.is_remote)
    );

    // Dirty tree blocks switch, fetch, and pull
    fs::write(root.join("dirty.txt"), "untracked\n").unwrap();
    assert!(git.switch_branch("feature/test", false).await.is_err());
    assert!(git.fetch().await.is_err());
    assert!(git.pull(PullStrategy::FfOnly).await.is_err());

    // Clean tree allows switch, fetch, and pull
    fs::remove_file(root.join("dirty.txt")).unwrap();
    assert!(git.switch_branch("feature/test", false).await.is_ok());
    assert_eq!(git.status().await.unwrap().branch, "feature/test");
    assert!(git.switch_branch("main", false).await.is_ok());
    assert!(git.fetch().await.is_ok());
    assert!(git.pull(PullStrategy::FfOnly).await.is_ok());
}

#[test]
fn discover_child_repos_is_first_level_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // First-level git repo (directory .git)
    let repo_a = root.join("alpha");
    fs::create_dir_all(repo_a.join(".git")).unwrap();

    // First-level git repo (file .git, e.g. worktree/submodule)
    let repo_b = root.join("Beta");
    fs::create_dir_all(&repo_b).unwrap();
    fs::write(repo_b.join(".git"), "gitdir: /tmp/somewhere\n").unwrap();

    // Non-git folder containing a nested grandchild git repo (must NOT be returned)
    let plain = root.join("plain");
    fs::create_dir_all(plain.join("nested").join(".git")).unwrap();

    // Regular file at root (must be ignored)
    fs::write(root.join("notes.txt"), "hello").unwrap();

    let found = gitx::explore::discover_child_repos(root);
    let names: Vec<String> = found.into_iter().map(|r| r.name).collect();
    assert_eq!(names, vec!["alpha", "Beta"]);
}
