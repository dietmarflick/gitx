use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::event::AppEvent;

const WATCH_DEBOUNCE: Duration = Duration::from_millis(250);

pub struct RepoWatcher {
    _watcher: RecommendedWatcher,
    debounce_task: JoinHandle<()>,
}

impl Drop for RepoWatcher {
    fn drop(&mut self) {
        self.debounce_task.abort();
    }
}

impl RepoWatcher {
    pub fn start(
        repo_root: &Path,
        git_dir: &Path,
        app_tx: mpsc::UnboundedSender<AppEvent>,
    ) -> notify::Result<Self> {
        let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<()>();
        let suspended = Arc::new(AtomicBool::new(false));
        let suspended_cb = Arc::clone(&suspended);

        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            if suspended_cb.load(Ordering::Relaxed) {
                return;
            }
            if let Ok(event) = res
                && event.paths.iter().any(|p| !is_ignored_path(p))
            {
                let _ = raw_tx.send(());
            }
        })?;

        // Watch working tree recursively.
        watcher.watch(repo_root, RecursiveMode::Recursive)?;

        // If `.git` is external (worktree / submodule), watch it explicitly too.
        if !git_dir.starts_with(repo_root) && git_dir.exists() {
            let _ = watcher.watch(git_dir, RecursiveMode::Recursive);
        }

        let debounce_task = tokio::spawn(async move {
            while raw_rx.recv().await.is_some() {
                loop {
                    tokio::select! {
                        more = raw_rx.recv() => {
                            if more.is_none() {
                                return;
                            }
                        }
                        _ = tokio::time::sleep(WATCH_DEBOUNCE) => {
                            let _ = app_tx.send(AppEvent::RepoChanged);
                            break;
                        }
                    }
                }
            }
        });

        Ok(Self {
            _watcher: watcher,
            debounce_task,
        })
    }
}

pub fn is_ignored_path(path: &Path) -> bool {
    let mut prev_git = false;
    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy();
        if prev_git {
            if matches!(s.as_ref(), "objects" | "logs" | "hooks" | "info") {
                return true;
            }
            prev_git = false;
        }
        if s == ".git" {
            prev_git = true;
            continue;
        }
        if matches!(
            s.as_ref(),
            "target" | "node_modules" | ".venv" | "__pycache__"
        ) {
            return true;
        }
    }
    if let Some(name) = path.file_name().map(|n| n.to_string_lossy())
        && (name.ends_with(".lock") || name.ends_with(".swp") || name.ends_with('~'))
    {
        return true;
    }
    false
}
