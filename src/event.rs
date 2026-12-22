use std::path::PathBuf;

use crossterm::event::Event as CrosstermEvent;

use crate::explore::ExploreFileEntry;
use crate::git::{
    BranchEntry, CommitEntry, CommitFileChange, DiffDocument, EditorFileDocument, GitService,
    PrListResponse, RepoStatus, TreeRow,
};
use crate::web::ServerHandle;

#[derive(Debug)]
pub enum AppEvent {
    Terminal(CrosstermEvent),
    RepoChanged,
    GitStatusLoaded(Result<RepoStatus, String>),
    RepoDiscovered {
        cwd: PathBuf,
        service: Option<GitService>,
    },
    CommitsLoaded {
        request_id: u64,
        append: bool,
        result: Result<Vec<CommitEntry>, String>,
    },
    TreeLoaded {
        request_id: u64,
        result: Result<Vec<TreeRow>, String>,
    },
    CommitFilesLoaded {
        request_id: u64,
        result: Result<Vec<CommitFileChange>, String>,
    },
    DiffLoaded {
        request_id: u64,
        result: Result<DiffDocument, String>,
    },
    EditorFileLoaded {
        request_id: u64,
        result: Result<EditorFileDocument, String>,
    },
    ExploreLoaded {
        request_id: u64,
        result: Result<Vec<ExploreFileEntry>, String>,
    },
    BranchesLoaded {
        request_id: u64,
        result: Result<Vec<BranchEntry>, String>,
    },
    GitActionFinished {
        label: String,
        result: Result<String, String>,
    },
    PrsLoaded {
        request_id: u64,
        result: PrListResponse,
    },
    ShellLine {
        block_id: usize,
        line: String,
        is_stderr: bool,
    },
    ShellExited {
        block_id: usize,
        exit_code: Option<i32>,
        cancelled: bool,
    },
    WebServerStarted(Box<ServerHandle>),
    WebServerFailed(String),
    Tick,
}
