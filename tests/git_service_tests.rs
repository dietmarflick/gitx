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
