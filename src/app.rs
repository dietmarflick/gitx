use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{
    Event as CrosstermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton,
    MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::text::Line;
use tokio::sync::{mpsc, oneshot};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::commands::{
    SlashCommand, SlashCommandId, filter_commands_for_context, match_exact_command,
};
use crate::config::GitxConfig;
use crate::event::AppEvent;
use crate::explore::{
    ChildRepo, ExploreFileEntry, ExploreRow, ExploreStatus, all_dir_paths, build_visible_rows,
    compute_display_prefix, default_expanded_dirs, discover_child_repos, load_explore_entries,
};
use crate::git::{
    BranchEntry, CommitEntry, CommitFileChange, DiffDocument, DiffSource, EditorFileDocument,
    GitService, PrEntry, PrErrorKind, PrListResponse, PrProvider, RepoStatus, TreeRow,
    WorkingChange, WorkingChangeGroup, is_safe_http_url, load_local_editor_file,
};
use crate::shell::{ansi_line_to_owned, parse_cd_command, resolve_cd_path, spawn_shell_command};
use crate::theme::LayoutProfile;

const COMMITS_PAGE_SIZE: usize = 80;
const TREE_LIMIT: usize = 120;
const DOUBLE_TAP_MS: u64 = 450;
const WHEEL_SCROLL_LINES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusTarget {
    Prompt,
    Workspace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceMode {
    ShellStream,
    Interactive(Vec<ViewFrame>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewFrame {
    Commits(CommitListState),
    Tree(CommitTreeState),
    CommitFiles(CommitFilesState),
    WorkingChanges(WorkingChangesState),
    Explore(Box<ExploreState>),
    Branches(BranchListState),
    Prs(PrListState),
    PrDetail(Box<PrDetailState>),
    FileDiff(Box<FileDiffState>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchListState {
    pub branches: Vec<BranchEntry>,
    pub selected: usize,
    pub scroll_offset: usize,
    pub loading: bool,
    pub action_in_flight: bool,
    pub error: Option<String>,
    pub request_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrListState {
    pub provider: Option<PrProvider>,
    pub prs: Vec<PrEntry>,
    pub closed_prs: Vec<PrEntry>,
    pub error_kind: Option<PrErrorKind>,
    pub message: Option<String>,
    pub selected: usize,
    pub scroll_offset: usize,
    pub loading: bool,
    pub request_id: u64,
}

impl PrListState {
    pub fn total_count(&self) -> usize {
        self.prs.len() + self.closed_prs.len()
    }

    pub fn get_pr(&self, idx: usize) -> Option<&PrEntry> {
        if idx < self.prs.len() {
            self.prs.get(idx)
        } else {
            self.closed_prs.get(idx - self.prs.len())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrDetailState {
    pub pr: PrEntry,
    pub scroll_offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExploreState {
    pub entries: Vec<ExploreFileEntry>,
    pub expanded_dirs: HashSet<String>,
    pub rows: Vec<ExploreRow>,
    pub display_prefix: Option<String>,
    pub child_repos: HashSet<String>,
    pub active_child_repo: Option<String>,
    pub selected: usize,
    pub scroll_offset: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub request_id: u64,
    pub initialized_expansion: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitListState {
    pub file_filter: Option<String>,
    pub commits: Vec<CommitEntry>,
    pub selected: usize,
    pub scroll_offset: usize,
    pub loading: bool,
    pub has_more: bool,
    pub error: Option<String>,
    pub request_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitTreeState {
    pub rows: Vec<TreeRow>,
    pub selected: usize,
    pub scroll_offset: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub request_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitFilesState {
    pub commit: CommitEntry,
    pub files: Vec<CommitFileChange>,
    pub selected: usize,
    pub scroll_offset: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub request_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingChangesState {
    pub selected: usize,
    pub scroll_offset: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileViewMode {
    Diff,
    Editor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedLinesCache {
    pub width: u16,
    pub compact: bool,
    pub wrap: bool,
    pub revision: u64,
    pub lines: Vec<Line<'static>>,
    /// 0-based line indices in `lines` where each hunk or added-line block starts (for n/p jumps).
    pub jump_anchors: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiffState {
    pub source: DiffSource,
    pub view_mode: FileViewMode,
    pub document: Option<DiffDocument>,
    pub scroll_offset: usize,
    pub total_lines: usize,
    pub wrap_override: Option<bool>,
    pub loading: bool,
    pub error: Option<String>,
    pub request_id: u64,
    pub editor_doc: Option<EditorFileDocument>,
    pub editor_loading: bool,
    pub editor_error: Option<String>,
    pub editor_scroll_offset: usize,
    pub editor_total_lines: usize,
    pub editor_request_id: u64,
    pub doc_revision: u64,
    pub diff_cache: Option<RenderedLinesCache>,
    pub editor_cache: Option<RenderedLinesCache>,
}

impl FileDiffState {
    pub fn effective_wrap(&self, profile: LayoutProfile) -> bool {
        self.wrap_override.unwrap_or_else(|| profile.is_compact())
    }
}

#[derive(Debug, Clone)]
pub struct ShellRenderCache {
    pub width: u16,
    pub compact: bool,
    pub revision: u64,
    pub block_count: usize,
    pub block_lines_sum: usize,
    pub spinner_idx: Option<usize>,
    pub repo_name: String,
    pub branch_display: String,
    pub in_repo: bool,
    pub lines: Vec<Line<'static>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandStatus {
    Running,
    Exited(Option<i32>),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct CommandBlock {
    pub id: usize,
    pub command: String,
    pub lines: Vec<Line<'static>>,
    pub status: CommandStatus,
}

#[derive(Debug)]
pub struct ShellStreamState {
    pub show_logo: bool,
    pub blocks: Vec<CommandBlock>,
    pub scroll_offset: usize,
    pub auto_follow: bool,
    pub total_rendered_lines: usize,
    pub viewport_height: usize,
    pub next_block_id: usize,
    pub running_block_id: Option<usize>,
    pub cancel_tx: Option<oneshot::Sender<()>>,
    pub revision: u64,
    pub render_cache: Option<ShellRenderCache>,
}

impl Default for ShellStreamState {
    fn default() -> Self {
        Self {
            show_logo: true,
            blocks: Vec::new(),
            scroll_offset: 0,
            auto_follow: true,
            total_rendered_lines: 0,
            viewport_height: 10,
            next_block_id: 1,
            running_block_id: None,
            cancel_tx: None,
            revision: 0,
            render_cache: None,
        }
    }
}

#[derive(Debug)]
pub struct PromptState {
    pub text: String,
    pub cursor_bytes: usize,
    pub history: Vec<String>,
    pub history_idx: Option<usize>,
    pub draft_before_history: String,
    pub menu_selected: usize,
    pub menu_dismissed: bool,
    pub in_repo: bool,
}

impl Default for PromptState {
    fn default() -> Self {
        Self {
            text: String::new(),
            cursor_bytes: 0,
            history: Vec::new(),
            history_idx: None,
            draft_before_history: String::new(),
            menu_selected: 0,
            menu_dismissed: false,
            in_repo: true,
        }
    }
}

impl PromptState {
    pub fn filtered_commands(&self) -> Vec<&'static SlashCommand> {
        filter_commands_for_context(&self.text, self.in_repo)
    }

    pub fn is_menu_open(&self) -> bool {
        !self.menu_dismissed && !self.filtered_commands().is_empty()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor_bytes = 0;
        self.history_idx = None;
        self.menu_selected = 0;
        self.menu_dismissed = false;
    }

    pub fn set_text(&mut self, text: String) {
        self.cursor_bytes = text.len();
        self.text = text;
        self.menu_selected = 0;
        self.menu_dismissed = false;
    }

    pub fn insert_char(&mut self, ch: char) {
        self.text.insert(self.cursor_bytes, ch);
        self.cursor_bytes += ch.len_utf8();
        self.history_idx = None;
        self.menu_selected = 0;
        self.menu_dismissed = false;
    }

    pub fn backspace(&mut self) {
        if self.cursor_bytes == 0 {
            return;
        }
        let prev = prev_grapheme_boundary(&self.text, self.cursor_bytes);
        self.text.drain(prev..self.cursor_bytes);
        self.cursor_bytes = prev;
        self.history_idx = None;
        self.menu_selected = 0;
        self.menu_dismissed = false;
    }

    pub fn delete_forward(&mut self) {
        if self.cursor_bytes >= self.text.len() {
            return;
        }
        let next = next_grapheme_boundary(&self.text, self.cursor_bytes);
        self.text.drain(self.cursor_bytes..next);
        self.history_idx = None;
        self.menu_selected = 0;
        self.menu_dismissed = false;
    }

    pub fn move_left(&mut self) {
        self.cursor_bytes = prev_grapheme_boundary(&self.text, self.cursor_bytes);
    }

    pub fn move_right(&mut self) {
        self.cursor_bytes = next_grapheme_boundary(&self.text, self.cursor_bytes);
    }

    pub fn move_home(&mut self) {
        self.cursor_bytes = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor_bytes = self.text.len();
    }

    pub fn cursor_display_col(&self) -> usize {
        self.text[..self.cursor_bytes].width()
    }

    pub fn set_cursor_from_display_col(&mut self, target_col: usize) {
        let mut acc = 0usize;
        for (idx, g) in self.text.grapheme_indices(true) {
            let gw = g.width();
            if acc + gw / 2 >= target_col {
                self.cursor_bytes = idx;
                return;
            }
            acc += gw;
        }
        self.cursor_bytes = self.text.len();
    }

    pub fn history_up(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next_idx = match self.history_idx {
            None => {
                self.draft_before_history = self.text.clone();
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(idx) => idx - 1,
        };
        self.history_idx = Some(next_idx);
        let cmd = self.history[next_idx].clone();
        self.text = cmd;
        self.cursor_bytes = self.text.len();
        self.menu_dismissed = true;
    }

    pub fn history_down(&mut self) {
        let Some(idx) = self.history_idx else {
            return;
        };
        if idx + 1 >= self.history.len() {
            self.history_idx = None;
            let draft = std::mem::take(&mut self.draft_before_history);
            self.text = draft;
            self.cursor_bytes = self.text.len();
            self.menu_dismissed = false;
        } else {
            let next_idx = idx + 1;
            self.history_idx = Some(next_idx);
            self.text = self.history[next_idx].clone();
            self.cursor_bytes = self.text.len();
            self.menu_dismissed = true;
        }
    }
}

fn prev_grapheme_boundary(s: &str, byte_idx: usize) -> usize {
    if byte_idx == 0 {
        return 0;
    }
    s[..byte_idx]
        .grapheme_indices(true)
        .next_back()
        .map(|(i, _)| i)
        .unwrap_or(0)
}

fn next_grapheme_boundary(s: &str, byte_idx: usize) -> usize {
    if byte_idx >= s.len() {
        return s.len();
    }
    s[byte_idx..]
        .grapheme_indices(true)
        .nth(1)
        .map(|(offset, _)| byte_idx + offset)
        .unwrap_or(s.len())
}

#[derive(Debug, Default, Clone)]
pub struct LayoutRects {
    pub workspace: Rect,
    pub workspace_body: Rect,
    pub back_button: Option<Rect>,
    pub view_mode_button: Option<Rect>,
    pub next_change_button: Option<Rect>,
    pub fold_all_button: Option<Rect>,
    pub pr_refresh_button: Option<Rect>,
    pub pr_open_button: Option<Rect>,
    pub menu_button: Option<Rect>,
    pub slash_menu: Option<Rect>,
    pub slash_menu_rows: Vec<(u16, usize)>,
    pub prompt: Rect,
    pub prompt_text_area: Rect,
    pub prompt_scroll_x: usize,
    pub status_bar: Rect,
    pub list_rows: Vec<(u16, usize)>,
}

#[derive(Debug, Clone, Copy)]
struct DragState {
    start_x: u16,
    start_y: u16,
    last_y: u16,
    scrolled_vertically: bool,
    moved_horizontally: bool,
}

#[derive(Debug, Clone, Copy)]
struct ClickRecord {
    when: Instant,
    x: u16,
    y: u16,
}

pub struct App {
    pub cwd: PathBuf,
    pub prev_cwd: Option<PathBuf>,
    pub root_cwd: PathBuf,
    pub root_is_repo: bool,
    pub active_child_repo: Option<String>,
    pub child_repos: Vec<ChildRepo>,
    pub git: Option<GitService>,
    pub repo_status: RepoStatus,
    pub workspace_mode: WorkspaceMode,
    pub focus: FocusTarget,
    pub prompt: PromptState,
    pub shell: ShellStreamState,
    pub layout_rects: LayoutRects,
    pub should_quit: bool,
    pub pending_editor_path: Option<PathBuf>,
    pub watcher_dirty: bool,
    pub spinner_tick: usize,
    pub viewport_width: u16,
    pub viewport_height: u16,
    pub status_message: Option<String>,
    pub app_tx: mpsc::UnboundedSender<AppEvent>,
    pub web_server: Option<crate::web::ServerHandle>,

    next_request_id: u64,
    refresh_in_flight: bool,
    refresh_pending: bool,
    pub action_in_flight: bool,
    touch_drag: Option<DragState>,
    last_click: Option<ClickRecord>,
}

impl App {
    pub fn new(
        cwd: PathBuf,
        git: Option<GitService>,
        repo_status: RepoStatus,
        app_tx: mpsc::UnboundedSender<AppEvent>,
    ) -> Self {
        let root_is_repo = git.is_some();
        let child_repos = if root_is_repo {
            Vec::new()
        } else {
            discover_child_repos(&cwd)
        };
        let prompt = PromptState {
            in_repo: repo_status.in_repo,
            ..PromptState::default()
        };
        Self {
            root_cwd: cwd.clone(),
            cwd,
            prev_cwd: None,
            root_is_repo,
            active_child_repo: None,
            child_repos,
            git,
            repo_status,
            workspace_mode: WorkspaceMode::ShellStream,
            focus: FocusTarget::Prompt,
            prompt,
            shell: ShellStreamState::default(),
            layout_rects: LayoutRects::default(),
            should_quit: false,
            pending_editor_path: None,
            watcher_dirty: false,
            spinner_tick: 0,
            viewport_width: 80,
            viewport_height: 24,
            status_message: None,
            app_tx,
            web_server: None,
            next_request_id: 1,
            refresh_in_flight: false,
            refresh_pending: false,
            action_in_flight: false,
            touch_drag: None,
            last_click: None,
        }
    }

    pub fn root_name(&self) -> String {
        self.root_cwd
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.root_cwd.display().to_string())
    }

    pub fn display_repo_label(&self) -> String {
        if let Some(child) = &self.active_child_repo {
            format!("{} / {child}", self.root_name())
        } else {
            self.repo_status.repo_name.clone()
        }
    }

    pub fn switch_to_child_repo(&mut self, name: &str) {
        if self.root_is_repo {
            return;
        }
        let Some(child) = self.child_repos.iter().find(|r| r.name == name).cloned() else {
            self.status_message = Some(format!("Repository '{name}' not found."));
            return;
        };
        self.prev_cwd = Some(self.cwd.clone());
        self.cwd = child.path.clone();
        self.active_child_repo = Some(child.name.clone());
        self.git = None;
        self.status_message = Some(format!("Opening {}...", child.name));

        if tokio::runtime::Handle::try_current().is_ok() {
            let tx = self.app_tx.clone();
            let path = child.path;
            tokio::spawn(async move {
                let service = GitService::discover(&path).await.ok().flatten();
                let _ = tx.send(AppEvent::RepoDiscovered { cwd: path, service });
            });
        }
    }

    pub fn switch_back_to_root(&mut self) {
        if self.root_is_repo || self.active_child_repo.is_none() {
            return;
        }
        self.prev_cwd = Some(self.cwd.clone());
        self.cwd = self.root_cwd.clone();
        self.active_child_repo = None;
        self.git = None;
        self.child_repos = discover_child_repos(&self.root_cwd);
        let status = RepoStatus::not_a_repo(self.root_name());
        self.prompt.in_repo = false;
        self.apply_updated_status(status);
        self.watcher_dirty = true;
        self.status_message = Some(format!("Back to {}", self.root_name()));
        self.open_explore();
    }

    pub fn is_busy(&self) -> bool {
        if self.shell.running_block_id.is_some() {
            return true;
        }
        if let WorkspaceMode::Interactive(stack) = &self.workspace_mode
            && let Some(top) = stack.last()
        {
            return match top {
                ViewFrame::Commits(s) => s.loading,
                ViewFrame::Tree(s) => s.loading,
                ViewFrame::CommitFiles(s) => s.loading,
                ViewFrame::FileDiff(s) => match s.view_mode {
                    FileViewMode::Diff => s.loading,
                    FileViewMode::Editor => s.loading || s.editor_loading,
                },
                ViewFrame::Explore(s) => s.loading,
                ViewFrame::Branches(s) => s.loading || s.action_in_flight,
                ViewFrame::Prs(s) => s.loading,
                ViewFrame::PrDetail(_) => false,
                ViewFrame::WorkingChanges(_) => false,
            };
        }
        false
    }

    fn alloc_request_id(&mut self) -> u64 {
        let id = self.next_request_id;
        self.next_request_id += 1;
        id
    }

    pub fn handle_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Terminal(term_ev) => match term_ev {
                CrosstermEvent::Key(key) => {
                    if key.kind != KeyEventKind::Release {
                        self.handle_key(key);
                    }
                }
                CrosstermEvent::Mouse(mouse) => self.handle_mouse(mouse),
                CrosstermEvent::Resize(w, h) => self.on_resize(w, h),
                _ => {}
            },
            AppEvent::RepoChanged => {
                self.trigger_live_refresh();
            }
            AppEvent::GitStatusLoaded(result) => {
                self.refresh_in_flight = false;
                if let Ok(status) = result {
                    self.apply_updated_status(status);
                }
                if self.refresh_pending {
                    self.refresh_pending = false;
                    self.trigger_live_refresh();
                }
            }
            AppEvent::RepoDiscovered { cwd, service } => {
                if self.cwd == cwd {
                    let in_repo = service.is_some();
                    self.git = service;
                    self.prompt.in_repo = in_repo;
                    self.watcher_dirty = true;
                    if self.active_child_repo.is_some() && in_repo {
                        self.open_explore();
                    }
                    self.trigger_live_refresh();
                }
            }
            AppEvent::CommitsLoaded {
                request_id,
                append,
                result,
            } => {
                self.apply_commits_loaded(request_id, append, result);
            }
            AppEvent::TreeLoaded { request_id, result } => {
                self.apply_tree_loaded(request_id, result);
            }
            AppEvent::CommitFilesLoaded { request_id, result } => {
                self.apply_commit_files_loaded(request_id, result);
            }
            AppEvent::DiffLoaded { request_id, result } => {
                self.apply_diff_loaded(request_id, result);
            }
            AppEvent::EditorFileLoaded { request_id, result } => {
                self.apply_editor_file_loaded(request_id, result);
            }
            AppEvent::ExploreLoaded { request_id, result } => {
                self.apply_explore_loaded(request_id, result);
            }
            AppEvent::BranchesLoaded { request_id, result } => {
                self.apply_branches_loaded(request_id, result);
            }
            AppEvent::GitActionFinished { label, result } => {
                self.action_in_flight = false;
                if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode {
                    for frame in stack.iter_mut() {
                        if let ViewFrame::Branches(s) = frame {
                            s.action_in_flight = false;
                        }
                    }
                }
                match result {
                    Ok(msg) => {
                        self.status_message = Some(msg);
                    }
                    Err(err) => {
                        self.status_message = Some(format!("{label} failed: {err}"));
                    }
                }
                self.trigger_live_refresh();
            }
            AppEvent::PrsLoaded { request_id, result } => {
                self.apply_prs_loaded(request_id, result);
            }
            AppEvent::ShellLine {
                block_id,
                line,
                is_stderr,
            } => {
                if let Some(block) = self.shell.blocks.iter_mut().find(|b| b.id == block_id) {
                    block.lines.push(ansi_line_to_owned(&line, is_stderr));
                    self.shell.revision = self.shell.revision.wrapping_add(1);
                }
            }
            AppEvent::ShellExited {
                block_id,
                exit_code,
                cancelled,
            } => {
                if let Some(block) = self.shell.blocks.iter_mut().find(|b| b.id == block_id) {
                    block.status = if cancelled {
                        CommandStatus::Cancelled
                    } else {
                        CommandStatus::Exited(exit_code)
                    };
                    self.shell.revision = self.shell.revision.wrapping_add(1);
                }
                if self.shell.running_block_id == Some(block_id) {
                    self.shell.running_block_id = None;
                    self.shell.cancel_tx = None;
                }
                self.trigger_live_refresh();
            }
            AppEvent::WebServerStarted(handle) => {
                let url = handle.url().to_string();
                let addr = handle.addr;
                let mut lines = vec![Line::raw("gitx web UI:"), Line::raw(url.clone())];
                if let Some(net_url) = &handle.network_url {
                    lines.push(Line::raw(format!("Network: {net_url}")));
                }
                let listen_note = if handle.allow_network {
                    format!(
                        "Listening on {addr} (network accessible, HTTP without TLS). Stops on /quit."
                    )
                } else {
                    format!("Listening on {addr} (loopback only). Stops on /quit.")
                };
                lines.push(Line::raw(listen_note));
                if handle.allow_network {
                    let qr_url = handle.network_url.as_deref().unwrap_or(&url);
                    if handle.network_url.is_none() {
                        lines.push(Line::raw(format!(
                            "Could not detect a LAN IP; showing loopback URL (server listening on {addr})."
                        )));
                    }
                    match crate::web::render_qr_lines(qr_url) {
                        Ok(qr_lines) => {
                            lines.push(Line::raw(String::new()));
                            lines.extend(qr_lines);
                            lines.push(Line::raw(String::new()));
                            if handle.network_url.is_some() {
                                lines.push(Line::raw(
                                    "Scan with your phone on the same network (HTTP without TLS)."
                                        .to_string(),
                                ));
                            }
                        }
                        Err(err) => {
                            lines.push(Line::raw(format!("Failed to generate QR code: {err}")));
                        }
                    }
                }
                self.web_server = Some(*handle);
                self.push_info_block("/web".to_string(), lines, 0);
            }
            AppEvent::WebServerFailed(err) => {
                self.push_info_block("/web".to_string(), vec![ansi_line_to_owned(&err, true)], 1);
            }
            AppEvent::Tick => {
                if self.is_busy() {
                    self.spinner_tick = self.spinner_tick.wrapping_add(1);
                }
            }
        }
    }

    pub fn on_resize(&mut self, width: u16, height: u16) {
        self.viewport_width = width;
        self.viewport_height = height;
        let approx_body_h = height.saturating_sub(5).max(1) as usize;
        self.clamp_scroll_and_selection(approx_body_h);
    }

    pub fn clamp_scroll_and_selection(&mut self, body_height: usize) {
        match &mut self.workspace_mode {
            WorkspaceMode::ShellStream => {
                let max_scroll = self.shell.total_rendered_lines.saturating_sub(body_height);
                if self.shell.auto_follow {
                    self.shell.scroll_offset = max_scroll;
                } else {
                    self.shell.scroll_offset = self.shell.scroll_offset.min(max_scroll);
                }
            }
            WorkspaceMode::Interactive(stack) => {
                let total_changes = self.repo_status.changes.len();
                if let Some(top) = stack.last_mut() {
                    match top {
                        ViewFrame::Commits(s) => {
                            if !s.commits.is_empty() {
                                s.selected = s.selected.min(s.commits.len() - 1);
                            } else {
                                s.selected = 0;
                            }
                            ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                        }
                        ViewFrame::Tree(s) => {
                            if !s.rows.is_empty() {
                                s.selected = s.selected.min(s.rows.len() - 1);
                            } else {
                                s.selected = 0;
                            }
                            ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                        }
                        ViewFrame::CommitFiles(s) => {
                            if !s.files.is_empty() {
                                s.selected = s.selected.min(s.files.len() - 1);
                            } else {
                                s.selected = 0;
                            }
                            ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                        }
                        ViewFrame::WorkingChanges(s) => {
                            if total_changes > 0 {
                                s.selected = s.selected.min(total_changes - 1);
                            } else {
                                s.selected = 0;
                            }
                            ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                        }
                        ViewFrame::Explore(s) => {
                            if !s.rows.is_empty() {
                                s.selected = s.selected.min(s.rows.len() - 1);
                            } else {
                                s.selected = 0;
                            }
                            ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                        }
                        ViewFrame::Branches(s) => {
                            if !s.branches.is_empty() {
                                s.selected = s.selected.min(s.branches.len() - 1);
                            } else {
                                s.selected = 0;
                            }
                            ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                        }
                        ViewFrame::Prs(s) => {
                            let total = s.total_count();
                            if total > 0 {
                                s.selected = s.selected.min(total - 1);
                            } else {
                                s.selected = 0;
                            }
                            ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                        }
                        ViewFrame::PrDetail(_) => {}
                        ViewFrame::FileDiff(s) => {
                            let max_diff = s.total_lines.saturating_sub(body_height);
                            s.scroll_offset = s.scroll_offset.min(max_diff);
                            let max_ed = s.editor_total_lines.saturating_sub(body_height);
                            s.editor_scroll_offset = s.editor_scroll_offset.min(max_ed);
                        }
                    }
                }
            }
        }
    }

    pub fn trigger_live_refresh(&mut self) {
        if self.refresh_in_flight {
            self.refresh_pending = true;
            return;
        }
        let Some(git) = self.git.clone() else {
            let name = self
                .cwd
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| self.cwd.display().to_string());
            self.repo_status = RepoStatus::not_a_repo(name);
            return;
        };

        self.refresh_in_flight = true;
        let tx = self.app_tx.clone();
        tokio::spawn(async move {
            let res = git.status().await.map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::GitStatusLoaded(res));
        });

        // Silently refresh active interactive view if appropriate.
        let Some(git2) = self.git.clone() else {
            return;
        };
        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
            && let Some(top) = stack.last_mut()
        {
            match top {
                ViewFrame::Commits(s) if !s.loading => {
                    let req = self.next_request_id;
                    self.next_request_id += 1;
                    s.request_id = req;
                    let filter = s.file_filter.clone();
                    let limit = s.commits.len().max(COMMITS_PAGE_SIZE);
                    let tx = self.app_tx.clone();
                    tokio::spawn(async move {
                        let res = git2
                            .list_commits(limit, 0, filter.as_deref())
                            .await
                            .map_err(|e| e.to_string());
                        let _ = tx.send(AppEvent::CommitsLoaded {
                            request_id: req,
                            append: false,
                            result: res,
                        });
                    });
                }
                ViewFrame::Tree(s) if !s.loading => {
                    let req = self.next_request_id;
                    self.next_request_id += 1;
                    s.request_id = req;
                    let tx = self.app_tx.clone();
                    tokio::spawn(async move {
                        let res = git2.list_tree(TREE_LIMIT).await.map_err(|e| e.to_string());
                        let _ = tx.send(AppEvent::TreeLoaded {
                            request_id: req,
                            result: res,
                        });
                    });
                }
                ViewFrame::FileDiff(s)
                    if !s.loading && !matches!(s.source, DiffSource::CommitFile { .. }) =>
                {
                    let req = self.next_request_id;
                    self.next_request_id += 1;
                    s.request_id = req;
                    let src = s.source.clone();
                    let tx = self.app_tx.clone();
                    tokio::spawn(async move {
                        let res = git2.load_diff(&src).await.map_err(|e| e.to_string());
                        let _ = tx.send(AppEvent::DiffLoaded {
                            request_id: req,
                            result: res,
                        });
                    });
                }
                _ => {}
            }
        }
    }

    fn apply_updated_status(&mut self, new_status: RepoStatus) {
        let prev_key: Option<(WorkingChangeGroup, String)> =
            if let WorkspaceMode::Interactive(stack) = &self.workspace_mode
                && let Some(ViewFrame::WorkingChanges(s)) = stack.last()
            {
                self.repo_status
                    .changes
                    .get(s.selected)
                    .map(|c| (c.group, c.path.clone()))
            } else {
                None
            };

        self.repo_status = new_status;
        self.prompt.in_repo = self.repo_status.in_repo;

        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
            && let Some(top) = stack.last_mut()
        {
            match top {
                ViewFrame::WorkingChanges(s) => {
                    if self.repo_status.changes.is_empty() {
                        s.selected = 0;
                        s.scroll_offset = 0;
                    } else if let Some((grp, path)) = prev_key {
                        if let Some(new_idx) = self
                            .repo_status
                            .changes
                            .iter()
                            .position(|c| c.group == grp && c.path == path)
                        {
                            s.selected = new_idx;
                        } else if let Some(new_idx) =
                            self.repo_status.changes.iter().position(|c| c.path == path)
                        {
                            s.selected = new_idx;
                        } else {
                            s.selected = s.selected.min(self.repo_status.changes.len() - 1);
                        }
                    } else {
                        s.selected = s.selected.min(self.repo_status.changes.len() - 1);
                    }
                }
                ViewFrame::Explore(s) if !s.loading => {
                    let req = self.next_request_id;
                    self.next_request_id += 1;
                    s.request_id = req;
                    let cwd = self.cwd.clone();
                    let git = self.git.clone();
                    let changes = self.repo_status.changes.clone();
                    let tx = self.app_tx.clone();
                    tokio::spawn(async move {
                        let res = load_explore_entries(&cwd, git.as_ref(), &changes)
                            .await
                            .map_err(|e| e.to_string());
                        let _ = tx.send(AppEvent::ExploreLoaded {
                            request_id: req,
                            result: res,
                        });
                    });
                }
                ViewFrame::Branches(s) if !s.loading => {
                    if let Some(git) = self.git.clone() {
                        let req = self.next_request_id;
                        self.next_request_id += 1;
                        s.request_id = req;
                        let tx = self.app_tx.clone();
                        tokio::spawn(async move {
                            let res = git.list_branches().await.map_err(|e| e.to_string());
                            let _ = tx.send(AppEvent::BranchesLoaded {
                                request_id: req,
                                result: res,
                            });
                        });
                    }
                }
                // Deliberately do NOT reload ViewFrame::Prs or ViewFrame::PrDetail on RepoChanged.
                _ => {}
            }
        }
    }

    fn apply_commits_loaded(
        &mut self,
        request_id: u64,
        append: bool,
        result: Result<Vec<CommitEntry>, String>,
    ) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(frame) = stack
            .iter_mut()
            .rev()
            .find(|f| matches!(f, ViewFrame::Commits(s) if s.request_id == request_id))
        else {
            return;
        };
        let ViewFrame::Commits(s) = frame else {
            return;
        };

        s.loading = false;
        match result {
            Ok(entries) => {
                s.error = None;
                let fetched_len = entries.len();
                if append {
                    s.commits.extend(entries);
                    s.has_more = fetched_len >= COMMITS_PAGE_SIZE;
                } else {
                    let prev_oid = s.commits.get(s.selected).map(|c| c.oid.clone());
                    s.commits = entries;
                    s.has_more = fetched_len >= COMMITS_PAGE_SIZE;
                    if let Some(oid) = prev_oid
                        && let Some(idx) = s.commits.iter().position(|c| c.oid == oid)
                    {
                        s.selected = idx;
                    } else if !s.commits.is_empty() {
                        s.selected = s.selected.min(s.commits.len() - 1);
                    } else {
                        s.selected = 0;
                    }
                }
            }
            Err(err) => {
                s.error = Some(err);
            }
        }
    }

    fn apply_tree_loaded(&mut self, request_id: u64, result: Result<Vec<TreeRow>, String>) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(frame) = stack
            .iter_mut()
            .rev()
            .find(|f| matches!(f, ViewFrame::Tree(s) if s.request_id == request_id))
        else {
            return;
        };
        let ViewFrame::Tree(s) = frame else {
            return;
        };

        s.loading = false;
        match result {
            Ok(rows) => {
                s.error = None;
                let prev_oid = s
                    .rows
                    .get(s.selected)
                    .and_then(|r| r.commit.as_ref())
                    .map(|c| c.oid.clone());
                s.rows = rows;
                if let Some(oid) = prev_oid
                    && let Some(idx) = s
                        .rows
                        .iter()
                        .position(|r| r.commit.as_ref().is_some_and(|c| c.oid == oid))
                {
                    s.selected = idx;
                } else if let Some(first_commit) = s.rows.iter().position(|r| r.commit.is_some()) {
                    if s.rows.get(s.selected).is_none_or(|r| r.commit.is_none()) {
                        s.selected = first_commit;
                    }
                } else {
                    s.selected = 0;
                }
            }
            Err(err) => {
                s.error = Some(err);
            }
        }
    }

    fn apply_commit_files_loaded(
        &mut self,
        request_id: u64,
        result: Result<Vec<CommitFileChange>, String>,
    ) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(frame) = stack
            .iter_mut()
            .rev()
            .find(|f| matches!(f, ViewFrame::CommitFiles(s) if s.request_id == request_id))
        else {
            return;
        };
        let ViewFrame::CommitFiles(s) = frame else {
            return;
        };

        s.loading = false;
        match result {
            Ok(files) => {
                s.error = None;
                s.files = files;
                if !s.files.is_empty() {
                    s.selected = s.selected.min(s.files.len() - 1);
                } else {
                    s.selected = 0;
                }
            }
            Err(err) => {
                s.error = Some(err);
            }
        }
    }

    fn apply_diff_loaded(&mut self, request_id: u64, result: Result<DiffDocument, String>) {
        let mut editor_spawn: Option<(u64, DiffSource, std::collections::HashSet<usize>)> = None;

        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
            && let Some(ViewFrame::FileDiff(s)) = stack
                .iter_mut()
                .rev()
                .find(|f| matches!(f, ViewFrame::FileDiff(s) if s.request_id == request_id))
        {
            s.loading = false;
            match result {
                Ok(doc) => {
                    s.error = None;
                    let added_lines = doc.added_line_numbers();
                    s.document = Some(doc);
                    s.doc_revision = s.doc_revision.wrapping_add(1);
                    if (s.view_mode == FileViewMode::Editor || s.editor_doc.is_some())
                        && !s.editor_loading
                        && self.git.is_some()
                    {
                        let req = self.next_request_id;
                        self.next_request_id += 1;
                        s.editor_loading = true;
                        s.editor_request_id = req;
                        editor_spawn = Some((req, s.source.clone(), added_lines));
                    }
                }
                Err(err) => {
                    s.error = Some(err);
                }
            }
        }

        if let Some((req_id, src, added)) = editor_spawn
            && let Some(git) = self.git.clone()
        {
            let tx = self.app_tx.clone();
            tokio::spawn(async move {
                let res = git
                    .load_editor_file(&src, added)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::EditorFileLoaded {
                    request_id: req_id,
                    result: res,
                });
            });
        }
    }

    fn apply_editor_file_loaded(
        &mut self,
        request_id: u64,
        result: Result<EditorFileDocument, String>,
    ) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(frame) = stack
            .iter_mut()
            .rev()
            .find(|f| matches!(f, ViewFrame::FileDiff(s) if s.editor_request_id == request_id))
        else {
            return;
        };
        let ViewFrame::FileDiff(s) = frame else {
            return;
        };

        s.editor_loading = false;
        match result {
            Ok(doc) => {
                let first_load = s.editor_doc.is_none();
                let first_added_idx = doc.lines.iter().position(|l| l.is_added);
                s.editor_error = None;
                s.editor_doc = Some(doc);
                s.doc_revision = s.doc_revision.wrapping_add(1);
                if first_load
                    && s.editor_scroll_offset == 0
                    && let Some(idx) = first_added_idx
                    && idx > 3
                {
                    s.editor_scroll_offset = idx.saturating_sub(3);
                }
            }
            Err(err) => {
                s.editor_error = Some(err);
            }
        }
    }

    fn apply_explore_loaded(
        &mut self,
        request_id: u64,
        result: Result<Vec<ExploreFileEntry>, String>,
    ) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(frame) = stack
            .iter_mut()
            .rev()
            .find(|f| matches!(f, ViewFrame::Explore(s) if s.request_id == request_id))
        else {
            return;
        };
        let ViewFrame::Explore(s) = frame else {
            return;
        };

        s.loading = false;
        match result {
            Ok(entries) => {
                s.error = None;
                let prev_selected = s
                    .rows
                    .get(s.selected)
                    .map(|r| (r.is_dir, r.rel_path.clone()));
                if !s.initialized_expansion {
                    s.expanded_dirs = default_expanded_dirs(&entries, s.display_prefix.as_deref());
                    s.initialized_expansion = true;
                }
                s.entries = entries;
                s.rows =
                    build_visible_rows(&s.entries, &s.expanded_dirs, s.display_prefix.as_deref());
                if s.rows.is_empty() {
                    s.selected = 0;
                    s.scroll_offset = 0;
                } else if let Some((was_dir, path)) = prev_selected {
                    if let Some(idx) = s
                        .rows
                        .iter()
                        .position(|r| r.is_dir == was_dir && r.rel_path == path)
                    {
                        s.selected = idx;
                    } else {
                        s.selected = s.selected.min(s.rows.len() - 1);
                    }
                } else {
                    s.selected = s.selected.min(s.rows.len() - 1);
                }
            }
            Err(err) => {
                s.error = Some(err);
            }
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        self.status_message = None;

        // Global Ctrl shortcuts
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('c') => {
                    if let Some(cancel) = self.shell.cancel_tx.take() {
                        let _ = cancel.send(());
                        return;
                    }
                    if self.focus == FocusTarget::Prompt && !self.prompt.text.is_empty() {
                        self.prompt.clear();
                        return;
                    }
                    self.should_quit = true;
                    return;
                }
                KeyCode::Char('q') => {
                    self.should_quit = true;
                    return;
                }
                _ => {}
            }
        }

        match self.focus {
            FocusTarget::Prompt => self.handle_prompt_key(key),
            FocusTarget::Workspace => self.handle_workspace_key(key),
        }
    }

    fn handle_prompt_key(&mut self, key: KeyEvent) {
        let menu_open = self.prompt.is_menu_open();
        let filtered = if menu_open {
            self.prompt.filtered_commands()
        } else {
            Vec::new()
        };

        if menu_open {
            match key.code {
                KeyCode::Up => {
                    if !filtered.is_empty() {
                        self.prompt.menu_selected = if self.prompt.menu_selected == 0 {
                            filtered.len() - 1
                        } else {
                            self.prompt.menu_selected - 1
                        };
                    }
                    return;
                }
                KeyCode::Down => {
                    if !filtered.is_empty() {
                        self.prompt.menu_selected =
                            (self.prompt.menu_selected + 1) % filtered.len();
                    }
                    return;
                }
                KeyCode::Tab => {
                    if let Some(cmd) = filtered.get(self.prompt.menu_selected) {
                        self.prompt.set_text(cmd.name.to_string());
                    }
                    return;
                }
                KeyCode::Enter => {
                    if let Some(cmd) = filtered.get(self.prompt.menu_selected) {
                        let id = cmd.id;
                        self.prompt.clear();
                        self.execute_slash_command(id);
                    }
                    return;
                }
                KeyCode::Esc => {
                    self.prompt.menu_dismissed = true;
                    return;
                }
                _ => {}
            }
        }

        match key.code {
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.prompt.insert_char(c);
            }
            KeyCode::Backspace => self.prompt.backspace(),
            KeyCode::Delete => self.prompt.delete_forward(),
            KeyCode::Left => self.prompt.move_left(),
            KeyCode::Right => self.prompt.move_right(),
            KeyCode::Home => self.prompt.move_home(),
            KeyCode::End => self.prompt.move_end(),
            KeyCode::Up => self.prompt.history_up(),
            KeyCode::Down => self.prompt.history_down(),
            KeyCode::PageUp => self.scroll_shell_by(-(self.shell.viewport_height.max(4) as isize)),
            KeyCode::PageDown => self.scroll_shell_by(self.shell.viewport_height.max(4) as isize),
            KeyCode::Esc => {
                if !self.prompt.text.is_empty() {
                    self.prompt.clear();
                } else if matches!(self.workspace_mode, WorkspaceMode::Interactive(_)) {
                    self.focus = FocusTarget::Workspace;
                }
            }
            KeyCode::Enter => {
                let raw = self.prompt.text.trim().to_string();
                if raw.is_empty() {
                    return;
                }
                self.prompt.clear();
                self.submit_prompt_input(raw);
            }
            _ => {}
        }
    }

    fn handle_workspace_key(&mut self, key: KeyEvent) {
        if matches!(self.workspace_mode, WorkspaceMode::ShellStream) {
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => self.scroll_shell_by(-1),
                KeyCode::Down | KeyCode::Char('j') => self.scroll_shell_by(1),
                KeyCode::PageUp => {
                    self.scroll_shell_by(-(self.shell.viewport_height.max(4) as isize));
                }
                KeyCode::PageDown => {
                    self.scroll_shell_by(self.shell.viewport_height.max(4) as isize);
                }
                KeyCode::Esc | KeyCode::Char('/') => {
                    self.focus = FocusTarget::Prompt;
                    if key.code == KeyCode::Char('/') {
                        self.prompt.insert_char('/');
                    }
                }
                _ => {}
            }
            return;
        }

        let body_h = self.layout_rects.workspace_body.height.max(1) as usize;
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_interactive_selection(-1, body_h),
            KeyCode::Down | KeyCode::Char('j') => self.move_interactive_selection(1, body_h),
            KeyCode::PageUp => {
                let step = -(body_h.saturating_sub(2).max(1) as isize);
                self.move_interactive_selection(step, body_h);
            }
            KeyCode::PageDown => {
                let step = body_h.saturating_sub(2).max(1) as isize;
                self.move_interactive_selection(step, body_h);
            }
            KeyCode::Home | KeyCode::Char('g') => self.jump_interactive_boundary(true, body_h),
            KeyCode::End | KeyCode::Char('G') => self.jump_interactive_boundary(false, body_h),
            KeyCode::Enter => self.drill_down(),
            KeyCode::Right => self.handle_explore_right(body_h),
            KeyCode::Left => self.handle_explore_left(body_h),
            KeyCode::Esc | KeyCode::Backspace => self.navigate_back(),
            KeyCode::Char('e') => self.trigger_edit_highlighted_file(),
            KeyCode::Char('l') => self.trigger_file_log_for_highlighted(),
            KeyCode::Char('v') => self.handle_v_key(),
            KeyCode::Char('c') => self.toggle_explore_fold_all(body_h),
            KeyCode::Char('n') => self.jump_change_anchor(true),
            KeyCode::Char('p') => self.handle_p_key(),
            KeyCode::Char('f') => self.handle_f_key(),
            KeyCode::Char('r') => self.handle_r_key(),
            KeyCode::Char('o') => self.handle_o_key(),
            KeyCode::Char('w') => self.toggle_diff_wrap(),
            KeyCode::Char('/') => {
                self.focus = FocusTarget::Prompt;
                self.prompt.clear();
                self.prompt.insert_char('/');
            }
            _ => {}
        }
    }

    pub fn submit_prompt_input(&mut self, raw: String) {
        let trimmed_lower = raw.trim().to_ascii_lowercase();
        if trimmed_lower == "/root" && self.active_child_repo.is_some() {
            self.switch_back_to_root();
            return;
        }

        if let Some(cmd) = match_exact_command(&raw) {
            if cmd.requires_repo && !self.repo_status.in_repo {
                let msg = format!("{} requires a Git repository.", cmd.name);
                self.status_message = Some(msg.clone());
                self.push_info_block(raw, vec![Line::raw(msg)], 1);
                return;
            }
            self.execute_slash_command(cmd.id);
            return;
        }

        // Support `/web <port>` with an optional port argument.
        if let Some(rest) = raw.trim().strip_prefix("/web")
            && rest.starts_with(char::is_whitespace)
        {
            let arg = rest.trim();
            match arg.parse::<u16>() {
                Ok(port) => self.start_web_server(port),
                Err(_) => {
                    let msg = format!(
                        "Invalid port '{arg}'. Usage: /web [port] (default: {})",
                        crate::web::DEFAULT_PORT
                    );
                    self.push_info_block(raw, vec![Line::raw(msg)], 1);
                }
            }
            return;
        }

        if raw.starts_with('/') {
            let matches = filter_commands_for_context(&raw, self.repo_status.in_repo);
            if matches.len() == 1 {
                self.execute_slash_command(matches[0].id);
                return;
            }
        }

        if self.prompt.history.last().is_none_or(|last| last != &raw) {
            self.prompt.history.push(raw.clone());
        }

        self.workspace_mode = WorkspaceMode::ShellStream;
        self.focus = FocusTarget::Prompt;
        self.shell.auto_follow = true;

        if let Some(cd_target) = parse_cd_command(&raw) {
            let id = self.shell.next_block_id;
            self.shell.next_block_id += 1;
            match resolve_cd_path(cd_target, &self.cwd, self.prev_cwd.as_deref()) {
                Ok(new_cwd) => {
                    self.prev_cwd = Some(self.cwd.clone());
                    self.cwd = new_cwd.clone();
                    let label = new_cwd.display().to_string();
                    self.shell.blocks.push(CommandBlock {
                        id,
                        command: raw,
                        lines: vec![Line::raw(format!("→ {label}"))],
                        status: CommandStatus::Exited(Some(0)),
                    });
                    self.shell.revision = self.shell.revision.wrapping_add(1);
                    let tx = self.app_tx.clone();
                    tokio::spawn(async move {
                        let service = GitService::discover(&new_cwd).await.ok().flatten();
                        let _ = tx.send(AppEvent::RepoDiscovered {
                            cwd: new_cwd,
                            service,
                        });
                    });
                }
                Err(err) => {
                    self.shell.blocks.push(CommandBlock {
                        id,
                        command: raw,
                        lines: vec![ansi_line_to_owned(&err, true)],
                        status: CommandStatus::Exited(Some(1)),
                    });
                    self.shell.revision = self.shell.revision.wrapping_add(1);
                }
            }
            return;
        }

        if let Some(prev_cancel) = self.shell.cancel_tx.take() {
            let _ = prev_cancel.send(());
        }

        let block_id = self.shell.next_block_id;
        self.shell.next_block_id += 1;
        self.shell.blocks.push(CommandBlock {
            id: block_id,
            command: raw.clone(),
            lines: Vec::new(),
            status: CommandStatus::Running,
        });
        self.shell.running_block_id = Some(block_id);
        self.shell.revision = self.shell.revision.wrapping_add(1);
        let cancel_tx = spawn_shell_command(block_id, raw, self.cwd.clone(), self.app_tx.clone());
        self.shell.cancel_tx = Some(cancel_tx);
    }

    pub fn execute_slash_command(&mut self, id: SlashCommandId) {
        match id {
            SlashCommandId::Commits => self.open_commits(None),
            SlashCommandId::Tree => self.open_tree(),
            SlashCommandId::Changes => self.open_changes(),
            SlashCommandId::Branches => self.open_branches(),
            SlashCommandId::Fetch => self.trigger_fetch(),
            SlashCommandId::Pull => self.trigger_pull(),
            SlashCommandId::Prs => self.open_prs(),
            SlashCommandId::Explore => self.open_explore(),
            SlashCommandId::Web => self.start_web_server(crate::web::DEFAULT_PORT),
            SlashCommandId::Clear => {
                self.shell.blocks.clear();
                self.shell.show_logo = false;
                self.shell.scroll_offset = 0;
                self.shell.auto_follow = true;
                self.shell.revision = self.shell.revision.wrapping_add(1);
                self.workspace_mode = WorkspaceMode::ShellStream;
                self.focus = FocusTarget::Prompt;
            }
            SlashCommandId::Help => {
                let id = self.shell.next_block_id;
                self.shell.next_block_id += 1;
                let help_lines = vec![
                    Line::raw(
                        "Slash commands: /commits, /tree, /changes, /branches, /fetch, /pull, /prs, /explore, /web [port], /clear, /help, /quit",
                    ),
                    Line::raw(
                        "Navigation:     Up/Down move | Enter open | Left/Right fold | c fold all | Esc back",
                    ),
                    Line::raw(
                        "File actions:   e edit | l file log | v Diff/Editor | n/p next/prev | w wrap",
                    ),
                    Line::raw("Pointer/Touch:  Tap select/open | 2xTap or Swipe→ back | [/] menu"),
                ];
                self.shell.blocks.push(CommandBlock {
                    id,
                    command: "/help".to_string(),
                    lines: help_lines,
                    status: CommandStatus::Exited(Some(0)),
                });
                self.shell.revision = self.shell.revision.wrapping_add(1);
                self.workspace_mode = WorkspaceMode::ShellStream;
                self.focus = FocusTarget::Prompt;
                self.shell.auto_follow = true;
            }
            SlashCommandId::Quit => {
                if let Some(mut handle) = self.web_server.take() {
                    handle.stop();
                }
                self.should_quit = true;
            }
        }
    }

    fn push_info_block(&mut self, command: String, lines: Vec<Line<'static>>, exit_code: i32) {
        let id = self.shell.next_block_id;
        self.shell.next_block_id += 1;
        self.shell.blocks.push(CommandBlock {
            id,
            command,
            lines,
            status: CommandStatus::Exited(Some(exit_code)),
        });
        self.shell.revision = self.shell.revision.wrapping_add(1);
        self.workspace_mode = WorkspaceMode::ShellStream;
        self.focus = FocusTarget::Prompt;
        self.shell.auto_follow = true;
    }

    fn start_web_server(&mut self, port: u16) {
        if let Some(handle) = &self.web_server {
            let url = handle.url().to_string();
            let addr = handle.addr;
            self.push_info_block(
                "/web".to_string(),
                vec![
                    Line::raw("gitx web UI already running:"),
                    Line::raw(url),
                    Line::raw(format!("Listening on {addr} (loopback only, read-only).")),
                ],
                0,
            );
            return;
        }
        let cwd = self.cwd.clone();
        let git = self.git.clone();
        let tx = self.app_tx.clone();
        tokio::spawn(async move {
            match crate::web::start_server(cwd, git, port, false).await {
                Ok(handle) => {
                    let _ = tx.send(AppEvent::WebServerStarted(Box::new(handle)));
                }
                Err(err) => {
                    let _ = tx.send(AppEvent::WebServerFailed(err.to_string()));
                }
            }
        });
    }

    fn handle_p_key(&mut self) {
        if let WorkspaceMode::Interactive(stack) = &self.workspace_mode
            && matches!(stack.last(), Some(ViewFrame::Branches(_)))
        {
            self.trigger_pull();
            return;
        }
        self.jump_change_anchor(false);
    }

    fn handle_f_key(&mut self) {
        if let WorkspaceMode::Interactive(stack) = &self.workspace_mode
            && matches!(stack.last(), Some(ViewFrame::Branches(_)))
        {
            self.trigger_fetch();
        }
    }

    fn handle_r_key(&mut self) {
        if let WorkspaceMode::Interactive(stack) = &self.workspace_mode
            && matches!(stack.last(), Some(ViewFrame::Prs(_)))
        {
            self.refresh_prs();
        }
    }

    fn handle_o_key(&mut self) {
        let child_repo_to_open = match &self.workspace_mode {
            WorkspaceMode::Interactive(stack) => match stack.last() {
                Some(ViewFrame::Explore(s)) if s.active_child_repo.is_none() => s
                    .rows
                    .get(s.selected)
                    .filter(|r| r.is_dir && r.depth == 0 && s.child_repos.contains(&r.name))
                    .map(|r| r.name.clone()),
                _ => None,
            },
            WorkspaceMode::ShellStream => None,
        };
        if let Some(repo_name) = child_repo_to_open {
            self.switch_to_child_repo(&repo_name);
            return;
        }

        let url = match &self.workspace_mode {
            WorkspaceMode::Interactive(stack) => match stack.last() {
                Some(ViewFrame::PrDetail(s)) => Some(s.pr.url.clone()),
                Some(ViewFrame::Prs(s)) => s.get_pr(s.selected).map(|p| p.url.clone()),
                _ => None,
            },
            WorkspaceMode::ShellStream => None,
        };
        let Some(url) = url else {
            return;
        };
        if !is_safe_http_url(&url) {
            self.status_message = Some("No valid web URL for this PR.".to_string());
            return;
        }
        match crate::open_default_browser(&url) {
            Ok(()) => self.status_message = Some("Opened PR in browser.".to_string()),
            Err(err) => self.status_message = Some(format!("Failed to open browser: {err}")),
        }
    }

    pub fn open_branches(&mut self) {
        let req_id = self.alloc_request_id();
        let frame = ViewFrame::Branches(BranchListState {
            branches: Vec::new(),
            selected: 0,
            scroll_offset: 0,
            loading: self.git.is_some(),
            action_in_flight: false,
            error: if self.git.is_none() {
                Some("Not inside a Git repository.".to_string())
            } else {
                None
            },
            request_id: req_id,
        });
        self.workspace_mode = WorkspaceMode::Interactive(vec![frame]);
        self.focus = FocusTarget::Workspace;

        let Some(git) = self.git.clone() else {
            return;
        };
        let tx = self.app_tx.clone();
        tokio::spawn(async move {
            let res = git.list_branches().await.map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::BranchesLoaded {
                request_id: req_id,
                result: res,
            });
        });
    }

    fn apply_branches_loaded(&mut self, request_id: u64, result: Result<Vec<BranchEntry>, String>) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(frame) = stack
            .iter_mut()
            .find(|f| matches!(f, ViewFrame::Branches(s) if s.request_id == request_id))
        else {
            return;
        };
        let ViewFrame::Branches(s) = frame else {
            return;
        };
        s.loading = false;
        match result {
            Ok(branches) => {
                let prev_name = s.branches.get(s.selected).map(|b| b.name.clone());
                s.branches = branches;
                s.error = None;
                if let Some(name) = prev_name
                    && let Some(pos) = s.branches.iter().position(|b| b.name == name)
                {
                    s.selected = pos;
                } else if !s.branches.is_empty() {
                    s.selected = s.selected.min(s.branches.len() - 1);
                } else {
                    s.selected = 0;
                }
            }
            Err(err) => {
                s.error = Some(err);
            }
        }
    }

    pub fn trigger_switch_branch(&mut self, name: String, is_remote: bool) {
        if self.action_in_flight {
            return;
        }
        if let Err(reason) = self.repo_status.can_switch_or_sync() {
            self.status_message = Some(reason);
            return;
        }
        let Some(git) = self.git.clone() else {
            self.status_message = Some("Not inside a Git repository.".to_string());
            return;
        };
        self.action_in_flight = true;
        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
            && let Some(ViewFrame::Branches(s)) = stack.last_mut()
        {
            s.action_in_flight = true;
        }
        self.status_message = Some(format!("Switching to {name}..."));
        let tx = self.app_tx.clone();
        tokio::spawn(async move {
            let res = git.switch_branch(&name, is_remote).await;
            let _ = tx.send(AppEvent::GitActionFinished {
                label: "Switch".to_string(),
                result: res,
            });
        });
    }

    pub fn trigger_fetch(&mut self) {
        if self.action_in_flight {
            return;
        }
        if let Err(reason) = self.repo_status.can_switch_or_sync() {
            self.status_message = Some(reason);
            return;
        }
        let Some(git) = self.git.clone() else {
            self.status_message = Some("Not inside a Git repository.".to_string());
            return;
        };
        self.action_in_flight = true;
        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
            && let Some(ViewFrame::Branches(s)) = stack.last_mut()
        {
            s.action_in_flight = true;
        }
        self.status_message = Some("Fetching updates...".to_string());
        let tx = self.app_tx.clone();
        tokio::spawn(async move {
            let res = git.fetch().await;
            let _ = tx.send(AppEvent::GitActionFinished {
                label: "Fetch".to_string(),
                result: res,
            });
        });
    }

    pub fn trigger_pull(&mut self) {
        if self.action_in_flight {
            return;
        }
        if let Err(reason) = self.repo_status.can_switch_or_sync() {
            self.status_message = Some(reason);
            return;
        }
        let Some(git) = self.git.clone() else {
            self.status_message = Some("Not inside a Git repository.".to_string());
            return;
        };
        let strategy = GitxConfig::load().pull_strategy;
        self.action_in_flight = true;
        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
            && let Some(ViewFrame::Branches(s)) = stack.last_mut()
        {
            s.action_in_flight = true;
        }
        self.status_message = Some(format!("Pulling ({})...", strategy.label()));
        let tx = self.app_tx.clone();
        tokio::spawn(async move {
            let res = git.pull(strategy).await;
            let _ = tx.send(AppEvent::GitActionFinished {
                label: "Pull".to_string(),
                result: res,
            });
        });
    }

    pub fn open_prs(&mut self) {
        let req_id = self.alloc_request_id();
        let frame = ViewFrame::Prs(PrListState {
            provider: None,
            prs: Vec::new(),
            closed_prs: Vec::new(),
            error_kind: None,
            message: if self.git.is_none() {
                Some("Not inside a Git repository.".to_string())
            } else {
                None
            },
            selected: 0,
            scroll_offset: 0,
            loading: self.git.is_some(),
            request_id: req_id,
        });
        self.workspace_mode = WorkspaceMode::Interactive(vec![frame]);
        self.focus = FocusTarget::Workspace;

        let Some(git) = self.git.clone() else {
            return;
        };
        let tx = self.app_tx.clone();
        tokio::spawn(async move {
            let res = git.list_open_prs().await;
            let _ = tx.send(AppEvent::PrsLoaded {
                request_id: req_id,
                result: res,
            });
        });
    }

    pub fn refresh_prs(&mut self) {
        let Some(git) = self.git.clone() else {
            return;
        };
        let req_id = self.alloc_request_id();
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(frame) = stack.iter_mut().find(|f| matches!(f, ViewFrame::Prs(_))) else {
            return;
        };
        let ViewFrame::Prs(s) = frame else {
            return;
        };
        s.loading = true;
        s.message = None;
        s.error_kind = None;
        s.request_id = req_id;
        let tx = self.app_tx.clone();
        tokio::spawn(async move {
            let res = git.list_open_prs().await;
            let _ = tx.send(AppEvent::PrsLoaded {
                request_id: req_id,
                result: res,
            });
        });
    }

    fn apply_prs_loaded(&mut self, request_id: u64, result: PrListResponse) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(frame) = stack
            .iter_mut()
            .find(|f| matches!(f, ViewFrame::Prs(s) if s.request_id == request_id))
        else {
            return;
        };
        let ViewFrame::Prs(s) = frame else {
            return;
        };
        s.loading = false;
        s.provider = result.provider;
        s.error_kind = result.error_kind;
        s.message = result.message;
        s.prs = result.prs;
        s.closed_prs = result.closed_prs;
        let total = s.total_count();
        if total == 0 {
            s.selected = 0;
            s.scroll_offset = 0;
        } else {
            s.selected = s.selected.min(total - 1);
        }
    }

    pub fn open_pr_detail(&mut self, pr: PrEntry) {
        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode {
            stack.push(ViewFrame::PrDetail(Box::new(PrDetailState {
                pr,
                scroll_offset: 0,
            })));
            self.focus = FocusTarget::Workspace;
        }
    }

    fn open_commits(&mut self, file_filter: Option<String>) {
        let req_id = self.alloc_request_id();
        let frame = ViewFrame::Commits(CommitListState {
            file_filter: file_filter.clone(),
            commits: Vec::new(),
            selected: 0,
            scroll_offset: 0,
            loading: self.git.is_some(),
            has_more: false,
            error: if self.git.is_none() {
                Some("Not inside a Git repository.".to_string())
            } else {
                None
            },
            request_id: req_id,
        });
        if file_filter.is_some()
            && let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
        {
            stack.push(frame);
        } else {
            self.workspace_mode = WorkspaceMode::Interactive(vec![frame]);
        }
        self.focus = FocusTarget::Workspace;

        if let Some(git) = self.git.clone() {
            let tx = self.app_tx.clone();
            tokio::spawn(async move {
                let res = git
                    .list_commits(COMMITS_PAGE_SIZE, 0, file_filter.as_deref())
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::CommitsLoaded {
                    request_id: req_id,
                    append: false,
                    result: res,
                });
            });
        }
    }

    fn open_tree(&mut self) {
        let req_id = self.alloc_request_id();
        let frame = ViewFrame::Tree(CommitTreeState {
            rows: Vec::new(),
            selected: 0,
            scroll_offset: 0,
            loading: self.git.is_some(),
            error: if self.git.is_none() {
                Some("Not inside a Git repository.".to_string())
            } else {
                None
            },
            request_id: req_id,
        });
        self.workspace_mode = WorkspaceMode::Interactive(vec![frame]);
        self.focus = FocusTarget::Workspace;

        if let Some(git) = self.git.clone() {
            let tx = self.app_tx.clone();
            tokio::spawn(async move {
                let res = git.list_tree(TREE_LIMIT).await.map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::TreeLoaded {
                    request_id: req_id,
                    result: res,
                });
            });
        }
    }

    fn open_changes(&mut self) {
        let frame = ViewFrame::WorkingChanges(WorkingChangesState {
            selected: 0,
            scroll_offset: 0,
        });
        self.workspace_mode = WorkspaceMode::Interactive(vec![frame]);
        self.focus = FocusTarget::Workspace;
        if self.git.is_some() {
            self.trigger_live_refresh();
        }
    }

    pub fn open_explore(&mut self) {
        let req_id = self.alloc_request_id();
        let prefix = compute_display_prefix(&self.cwd, self.git.as_ref());
        let child_repo_names: HashSet<String> =
            if !self.root_is_repo && self.active_child_repo.is_none() {
                self.child_repos = discover_child_repos(&self.root_cwd);
                self.child_repos.iter().map(|r| r.name.clone()).collect()
            } else {
                HashSet::new()
            };
        let frame = ViewFrame::Explore(Box::new(ExploreState {
            entries: Vec::new(),
            expanded_dirs: HashSet::new(),
            rows: Vec::new(),
            display_prefix: prefix,
            child_repos: child_repo_names,
            active_child_repo: self.active_child_repo.clone(),
            selected: 0,
            scroll_offset: 0,
            loading: true,
            error: None,
            request_id: req_id,
            initialized_expansion: false,
        }));
        self.workspace_mode = WorkspaceMode::Interactive(vec![frame]);
        self.focus = FocusTarget::Workspace;

        if tokio::runtime::Handle::try_current().is_ok() {
            let cwd = self.cwd.clone();
            let git = self.git.clone();
            let changes = self.repo_status.changes.clone();
            let tx = self.app_tx.clone();
            tokio::spawn(async move {
                let res = load_explore_entries(&cwd, git.as_ref(), &changes)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::ExploreLoaded {
                    request_id: req_id,
                    result: res,
                });
            });
        }
    }

    fn open_commit_files(&mut self, commit: CommitEntry) {
        let req_id = self.alloc_request_id();
        let oid = commit.oid.clone();
        let frame = ViewFrame::CommitFiles(CommitFilesState {
            commit,
            files: Vec::new(),
            selected: 0,
            scroll_offset: 0,
            loading: self.git.is_some(),
            error: None,
            request_id: req_id,
        });
        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode {
            stack.push(frame);
        }
        self.focus = FocusTarget::Workspace;

        if let Some(git) = self.git.clone() {
            let tx = self.app_tx.clone();
            tokio::spawn(async move {
                let res = git.commit_files(&oid).await.map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::CommitFilesLoaded {
                    request_id: req_id,
                    result: res,
                });
            });
        }
    }

    fn open_diff(&mut self, source: DiffSource, initial_mode: FileViewMode) {
        let req_id = self.alloc_request_id();
        let non_git_editor = initial_mode == FileViewMode::Editor && self.git.is_none();
        let eager_editor = non_git_editor
            || (initial_mode == FileViewMode::Editor
                && matches!(source, DiffSource::WorkingUntracked { .. })
                && self.git.is_some());
        let editor_req_id = if eager_editor {
            self.alloc_request_id()
        } else {
            0
        };

        let frame = ViewFrame::FileDiff(Box::new(FileDiffState {
            source: source.clone(),
            view_mode: initial_mode,
            document: None,
            scroll_offset: 0,
            total_lines: 0,
            wrap_override: None,
            loading: self.git.is_some(),
            error: None,
            request_id: req_id,
            editor_doc: None,
            editor_loading: eager_editor,
            editor_error: None,
            editor_scroll_offset: 0,
            editor_total_lines: 0,
            editor_request_id: editor_req_id,
            doc_revision: 0,
            diff_cache: None,
            editor_cache: None,
        }));
        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode {
            stack.push(frame);
        }
        self.focus = FocusTarget::Workspace;

        if let Some(git) = self.git.clone() {
            let tx = self.app_tx.clone();
            let diff_source = source.clone();
            tokio::spawn(async move {
                let res = git.load_diff(&diff_source).await.map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::DiffLoaded {
                    request_id: req_id,
                    result: res,
                });
            });

            if eager_editor && let Some(git2) = self.git.clone() {
                let tx2 = self.app_tx.clone();
                tokio::spawn(async move {
                    let res = git2
                        .load_editor_file(&source, std::collections::HashSet::new())
                        .await
                        .map_err(|e| e.to_string());
                    let _ = tx2.send(AppEvent::EditorFileLoaded {
                        request_id: editor_req_id,
                        result: res,
                    });
                });
            }
        } else if non_git_editor && tokio::runtime::Handle::try_current().is_ok() {
            let cwd = self.cwd.clone();
            let rel = source.path().to_string();
            let tx = self.app_tx.clone();
            tokio::spawn(async move {
                let res = load_local_editor_file(&cwd, &rel)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::EditorFileLoaded {
                    request_id: editor_req_id,
                    result: res,
                });
            });
        }
    }

    pub fn drill_down(&mut self) {
        let in_explore = matches!(
            &self.workspace_mode,
            WorkspaceMode::Interactive(stack) if matches!(stack.last(), Some(ViewFrame::Explore(_)))
        );
        let mode = if in_explore {
            FileViewMode::Editor
        } else {
            FileViewMode::Diff
        };
        self.drill_down_with_mode(mode);
    }

    fn drill_down_with_mode(&mut self, file_mode: FileViewMode) {
        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
            && let Some(ViewFrame::Explore(s)) = stack.last_mut()
            && let Some(row) = s.rows.get(s.selected).cloned()
            && row.is_dir
        {
            Self::toggle_explore_dir(s, &row.rel_path);
            return;
        }

        let action = match &self.workspace_mode {
            WorkspaceMode::Interactive(stack) => match stack.last() {
                Some(ViewFrame::Commits(s)) => s.commits.get(s.selected).cloned().map(|c| match &s
                    .file_filter
                {
                    Some(path) => DrillAction::OpenDiff(DiffSource::CommitFile {
                        oid: c.oid,
                        path: path.clone(),
                    }),
                    None => DrillAction::OpenCommitFiles(c),
                }),
                Some(ViewFrame::Tree(s)) => s
                    .rows
                    .get(s.selected)
                    .and_then(|r| r.commit.clone())
                    .map(DrillAction::OpenCommitFiles),
                Some(ViewFrame::CommitFiles(s)) => s.files.get(s.selected).map(|f| {
                    DrillAction::OpenDiff(DiffSource::CommitFile {
                        oid: s.commit.oid.clone(),
                        path: f.path.clone(),
                    })
                }),
                Some(ViewFrame::WorkingChanges(s)) => self
                    .repo_status
                    .changes
                    .get(s.selected)
                    .map(|c| DrillAction::OpenDiff(diff_source_for_working_change(c))),
                Some(ViewFrame::Explore(s)) => {
                    s.rows.get(s.selected).filter(|r| !r.is_dir).map(|r| {
                        let src = match (r.status, r.working_group) {
                            (ExploreStatus::Untracked, _) => DiffSource::WorkingUntracked {
                                path: r.rel_path.clone(),
                            },
                            (ExploreStatus::Deleted, Some(WorkingChangeGroup::Staged)) => {
                                DiffSource::WorkingStaged {
                                    path: r.rel_path.clone(),
                                }
                            }
                            (ExploreStatus::Deleted, _) => DiffSource::WorkingUnstaged {
                                path: r.rel_path.clone(),
                            },
                            _ => DiffSource::WorkingFile {
                                path: r.rel_path.clone(),
                            },
                        };
                        DrillAction::OpenDiff(src)
                    })
                }
                Some(ViewFrame::Branches(s)) => s
                    .branches
                    .get(s.selected)
                    .filter(|b| !b.is_current && !b.is_tag)
                    .map(|b| DrillAction::SwitchBranch {
                        name: b.name.clone(),
                        is_remote: b.is_remote,
                    }),
                Some(ViewFrame::Prs(s)) => {
                    s.get_pr(s.selected).cloned().map(DrillAction::OpenPrDetail)
                }
                _ => None,
            },
            WorkspaceMode::ShellStream => None,
        };

        match action {
            Some(DrillAction::OpenCommitFiles(c)) => self.open_commit_files(c),
            Some(DrillAction::OpenDiff(src)) => self.open_diff(src, file_mode),
            Some(DrillAction::SwitchBranch { name, is_remote }) => {
                self.trigger_switch_branch(name, is_remote);
            }
            Some(DrillAction::OpenPrDetail(pr)) => self.open_pr_detail(pr),
            None => {}
        }
    }

    fn toggle_explore_dir(s: &mut ExploreState, dir_rel_path: &str) {
        if s.expanded_dirs.contains(dir_rel_path) {
            s.expanded_dirs.remove(dir_rel_path);
        } else {
            s.expanded_dirs.insert(dir_rel_path.to_string());
        }
        s.rows = build_visible_rows(&s.entries, &s.expanded_dirs, s.display_prefix.as_deref());
        if let Some(idx) = s
            .rows
            .iter()
            .position(|r| r.is_dir && r.rel_path == dir_rel_path)
        {
            s.selected = idx;
        } else if !s.rows.is_empty() {
            s.selected = s.selected.min(s.rows.len() - 1);
        } else {
            s.selected = 0;
        }
    }

    fn handle_explore_right(&mut self, body_height: usize) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(ViewFrame::Explore(s)) = stack.last_mut() else {
            return;
        };
        let Some(row) = s.rows.get(s.selected).cloned() else {
            return;
        };
        if row.is_dir {
            if !row.is_expanded {
                Self::toggle_explore_dir(s, &row.rel_path);
                ensure_visible(s.selected, &mut s.scroll_offset, body_height);
            } else if s.selected + 1 < s.rows.len() && s.rows[s.selected + 1].depth > row.depth {
                s.selected += 1;
                ensure_visible(s.selected, &mut s.scroll_offset, body_height);
            }
        }
    }

    fn handle_explore_left(&mut self, body_height: usize) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(ViewFrame::Explore(s)) = stack.last_mut() else {
            return;
        };
        let Some(row) = s.rows.get(s.selected).cloned() else {
            return;
        };
        if row.is_dir && row.is_expanded {
            Self::toggle_explore_dir(s, &row.rel_path);
            ensure_visible(s.selected, &mut s.scroll_offset, body_height);
        } else if row.depth > 0 {
            for idx in (0..s.selected).rev() {
                if s.rows[idx].is_dir && s.rows[idx].depth < row.depth {
                    s.selected = idx;
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                    break;
                }
            }
        }
    }

    fn handle_v_key(&mut self) {
        let top_kind = match &self.workspace_mode {
            WorkspaceMode::Interactive(stack) => stack.last().map(|f| match f {
                ViewFrame::FileDiff(_) => 1,
                ViewFrame::Explore(_) => 2,
                _ => 0,
            }),
            WorkspaceMode::ShellStream => None,
        };
        match top_kind {
            Some(1) => self.toggle_file_view_mode(),
            Some(2) => self.drill_down_with_mode(FileViewMode::Diff),
            Some(_) => self.drill_down_with_mode(FileViewMode::Editor),
            None => {}
        }
    }

    pub fn toggle_explore_fold_all(&mut self, body_height: usize) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(ViewFrame::Explore(s)) = stack.last_mut() else {
            return;
        };

        let prev_sel = s
            .rows
            .get(s.selected)
            .map(|r| (r.is_dir, r.rel_path.clone()));

        if !s.expanded_dirs.is_empty() {
            s.expanded_dirs.clear();
        } else {
            s.expanded_dirs = all_dir_paths(&s.entries, s.display_prefix.as_deref());
        }

        s.rows = build_visible_rows(&s.entries, &s.expanded_dirs, s.display_prefix.as_deref());

        if s.rows.is_empty() {
            s.selected = 0;
            s.scroll_offset = 0;
            return;
        }

        if let Some((was_dir, path)) = prev_sel {
            if let Some(exact) = s
                .rows
                .iter()
                .position(|r| r.is_dir == was_dir && r.rel_path == path)
            {
                s.selected = exact;
            } else if let Some(ancestor) = s
                .rows
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    r.is_dir
                        && path
                            .strip_prefix(&r.rel_path)
                            .is_some_and(|rest| rest.starts_with('/'))
                })
                .max_by_key(|(_, r)| r.depth)
                .map(|(idx, _)| idx)
            {
                s.selected = ancestor;
            } else {
                s.selected = s.selected.min(s.rows.len() - 1);
            }
        } else {
            s.selected = s.selected.min(s.rows.len() - 1);
        }

        ensure_visible(s.selected, &mut s.scroll_offset, body_height);
    }

    pub fn toggle_file_view_mode(&mut self) {
        let mut spawn_editor: Option<(u64, DiffSource, std::collections::HashSet<usize>)> = None;

        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
            && let Some(ViewFrame::FileDiff(s)) = stack.last_mut()
        {
            s.view_mode = match s.view_mode {
                FileViewMode::Diff => {
                    if s.editor_doc.is_none() && !s.editor_loading && self.git.is_some() {
                        let req = self.next_request_id;
                        self.next_request_id += 1;
                        s.editor_loading = true;
                        s.editor_request_id = req;
                        let added = s
                            .document
                            .as_ref()
                            .map(DiffDocument::added_line_numbers)
                            .unwrap_or_default();
                        spawn_editor = Some((req, s.source.clone(), added));
                    }
                    FileViewMode::Editor
                }
                FileViewMode::Editor => FileViewMode::Diff,
            };
        }

        if let Some((req_id, src, added)) = spawn_editor
            && let Some(git) = self.git.clone()
        {
            let tx = self.app_tx.clone();
            tokio::spawn(async move {
                let res = git
                    .load_editor_file(&src, added)
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::EditorFileLoaded {
                    request_id: req_id,
                    result: res,
                });
            });
        }
    }

    fn jump_change_anchor(&mut self, forward: bool) {
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(ViewFrame::FileDiff(s)) = stack.last_mut() else {
            return;
        };
        let (anchors, scroll, total) = match s.view_mode {
            FileViewMode::Diff => (
                s.diff_cache.as_ref().map(|c| c.jump_anchors.as_slice()),
                &mut s.scroll_offset,
                s.total_lines,
            ),
            FileViewMode::Editor => (
                s.editor_cache.as_ref().map(|c| c.jump_anchors.as_slice()),
                &mut s.editor_scroll_offset,
                s.editor_total_lines,
            ),
        };
        let Some(anchors) = anchors else {
            return;
        };
        if anchors.is_empty() {
            return;
        }
        let body_h = self.layout_rects.workspace_body.height.max(1) as usize;
        let max_scroll = total.saturating_sub(body_h);
        let cur = *scroll;
        let target = if forward {
            anchors
                .iter()
                .copied()
                .find(|&pos| pos > cur + 1)
                .unwrap_or(anchors[0])
        } else {
            anchors
                .iter()
                .copied()
                .rev()
                .find(|&pos| pos + 1 < cur)
                .unwrap_or(*anchors.last().unwrap_or(&0))
        };
        *scroll = target.saturating_sub(1).min(max_scroll);
    }

    pub fn navigate_back(&mut self) {
        let return_to_prompt = if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode {
            stack.pop();
            stack.is_empty()
        } else {
            true
        };

        if return_to_prompt {
            self.workspace_mode = WorkspaceMode::ShellStream;
            self.focus = FocusTarget::Prompt;
        }
    }

    fn highlighted_file_path(&self) -> Option<String> {
        let WorkspaceMode::Interactive(stack) = &self.workspace_mode else {
            return None;
        };
        match stack.last()? {
            ViewFrame::WorkingChanges(s) => self
                .repo_status
                .changes
                .get(s.selected)
                .map(|c| c.path.clone()),
            ViewFrame::CommitFiles(s) => s.files.get(s.selected).map(|f| f.path.clone()),
            ViewFrame::Explore(s) => s
                .rows
                .get(s.selected)
                .filter(|r| !r.is_dir)
                .map(|r| r.rel_path.clone()),
            _ => None,
        }
    }

    fn trigger_edit_highlighted_file(&mut self) {
        let Some(rel_path) = self.highlighted_file_path() else {
            return;
        };
        let base = self
            .git
            .as_ref()
            .map(|g| g.repo_root().to_path_buf())
            .unwrap_or_else(|| self.cwd.clone());
        let full = base.join(&rel_path);
        if !full.exists() {
            self.status_message = Some(format!("Cannot edit missing file: {rel_path}"));
            return;
        }
        self.pending_editor_path = Some(full);
    }

    fn trigger_file_log_for_highlighted(&mut self) {
        let Some(rel_path) = self.highlighted_file_path() else {
            return;
        };
        self.open_commits(Some(rel_path));
    }

    fn toggle_diff_wrap(&mut self) {
        let profile = LayoutProfile::from_size(self.viewport_width, self.viewport_height);
        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
            && let Some(ViewFrame::FileDiff(s)) = stack.last_mut()
        {
            let current = s.effective_wrap(profile);
            s.wrap_override = Some(!current);
        }
    }

    fn move_interactive_selection(&mut self, delta: isize, body_height: usize) {
        let total_changes = self.repo_status.changes.len();
        let mut load_more_req: Option<(u64, usize, Option<String>)> = None;

        if let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode
            && let Some(top) = stack.last_mut()
        {
            match top {
                ViewFrame::Commits(s) => {
                    if s.commits.is_empty() {
                        return;
                    }
                    s.selected = step_index(s.selected, delta, s.commits.len());
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                    if s.has_more && !s.loading && s.selected + 10 >= s.commits.len() {
                        let req = self.next_request_id;
                        self.next_request_id += 1;
                        s.loading = true;
                        s.request_id = req;
                        load_more_req = Some((req, s.commits.len(), s.file_filter.clone()));
                    }
                }
                ViewFrame::Tree(s) => {
                    if s.rows.is_empty() {
                        return;
                    }
                    if let Some(next_idx) = step_tree_commit(&s.rows, s.selected, delta) {
                        s.selected = next_idx;
                        ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                    }
                }
                ViewFrame::CommitFiles(s) => {
                    if s.files.is_empty() {
                        return;
                    }
                    s.selected = step_index(s.selected, delta, s.files.len());
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
                ViewFrame::WorkingChanges(s) => {
                    if total_changes == 0 {
                        return;
                    }
                    s.selected = step_index(s.selected, delta, total_changes);
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
                ViewFrame::Explore(s) => {
                    if s.rows.is_empty() {
                        return;
                    }
                    s.selected = step_index(s.selected, delta, s.rows.len());
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
                ViewFrame::Branches(s) => {
                    if s.branches.is_empty() {
                        return;
                    }
                    s.selected = step_index(s.selected, delta, s.branches.len());
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
                ViewFrame::Prs(s) => {
                    let total = s.total_count();
                    if total == 0 {
                        return;
                    }
                    s.selected = step_index(s.selected, delta, total);
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
                ViewFrame::PrDetail(s) => {
                    if delta < 0 {
                        s.scroll_offset = s.scroll_offset.saturating_sub(delta.unsigned_abs());
                    } else {
                        s.scroll_offset = s.scroll_offset.saturating_add(delta as usize);
                    }
                }
                ViewFrame::FileDiff(s) => {
                    let (scroll, total) = match s.view_mode {
                        FileViewMode::Diff => (&mut s.scroll_offset, s.total_lines),
                        FileViewMode::Editor => (&mut s.editor_scroll_offset, s.editor_total_lines),
                    };
                    let max_scroll = total.saturating_sub(body_height);
                    if delta < 0 {
                        *scroll = scroll.saturating_sub(delta.unsigned_abs());
                    } else {
                        *scroll = (*scroll + delta as usize).min(max_scroll);
                    }
                }
            }
        }

        if let Some((req_id, skip, filter)) = load_more_req
            && let Some(git) = self.git.clone()
        {
            let tx = self.app_tx.clone();
            tokio::spawn(async move {
                let res = git
                    .list_commits(COMMITS_PAGE_SIZE, skip, filter.as_deref())
                    .await
                    .map_err(|e| e.to_string());
                let _ = tx.send(AppEvent::CommitsLoaded {
                    request_id: req_id,
                    append: true,
                    result: res,
                });
            });
        }
    }

    fn jump_interactive_boundary(&mut self, to_start: bool, body_height: usize) {
        let total_changes = self.repo_status.changes.len();
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return;
        };
        let Some(top) = stack.last_mut() else {
            return;
        };
        match top {
            ViewFrame::Commits(s) => {
                if !s.commits.is_empty() {
                    s.selected = if to_start { 0 } else { s.commits.len() - 1 };
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
            }
            ViewFrame::Tree(s) => {
                let target = if to_start {
                    s.rows.iter().position(|r| r.commit.is_some())
                } else {
                    s.rows.iter().rposition(|r| r.commit.is_some())
                };
                if let Some(idx) = target {
                    s.selected = idx;
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
            }
            ViewFrame::CommitFiles(s) => {
                if !s.files.is_empty() {
                    s.selected = if to_start { 0 } else { s.files.len() - 1 };
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
            }
            ViewFrame::WorkingChanges(s) => {
                if total_changes > 0 {
                    s.selected = if to_start { 0 } else { total_changes - 1 };
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
            }
            ViewFrame::Explore(s) => {
                if !s.rows.is_empty() {
                    s.selected = if to_start { 0 } else { s.rows.len() - 1 };
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
            }
            ViewFrame::Branches(s) => {
                if !s.branches.is_empty() {
                    s.selected = if to_start { 0 } else { s.branches.len() - 1 };
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
            }
            ViewFrame::Prs(s) => {
                let total = s.total_count();
                if total > 0 {
                    s.selected = if to_start { 0 } else { total - 1 };
                    ensure_visible(s.selected, &mut s.scroll_offset, body_height);
                }
            }
            ViewFrame::PrDetail(s) => {
                s.scroll_offset = if to_start { 0 } else { usize::MAX / 2 };
            }
            ViewFrame::FileDiff(s) => {
                let (scroll, total) = match s.view_mode {
                    FileViewMode::Diff => (&mut s.scroll_offset, s.total_lines),
                    FileViewMode::Editor => (&mut s.editor_scroll_offset, s.editor_total_lines),
                };
                *scroll = if to_start {
                    0
                } else {
                    total.saturating_sub(body_height)
                };
            }
        }
    }

    fn scroll_shell_by(&mut self, delta: isize) {
        let max_scroll = self
            .shell
            .total_rendered_lines
            .saturating_sub(self.shell.viewport_height.max(1));
        if delta < 0 {
            self.shell.auto_follow = false;
            self.shell.scroll_offset = self
                .shell
                .scroll_offset
                .saturating_sub(delta.unsigned_abs());
        } else {
            let next = (self.shell.scroll_offset + delta as usize).min(max_scroll);
            self.shell.scroll_offset = next;
            if next >= max_scroll {
                self.shell.auto_follow = true;
            }
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) {
        let x = mouse.column;
        let y = mouse.row;
        let body_h = self.layout_rects.workspace_body.height.max(1) as usize;

        match mouse.kind {
            MouseEventKind::ScrollUp => {
                if rect_contains(self.layout_rects.workspace, x, y) {
                    self.scroll_workspace_lines(-(WHEEL_SCROLL_LINES as isize), body_h);
                }
            }
            MouseEventKind::ScrollDown => {
                if rect_contains(self.layout_rects.workspace, x, y) {
                    self.scroll_workspace_lines(WHEEL_SCROLL_LINES as isize, body_h);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // Check slash menu popup first (it overlays the bottom of the workspace)
                if let Some(menu_rect) = self.layout_rects.slash_menu
                    && rect_contains(menu_rect, x, y)
                {
                    if let Some((_, cmd_idx)) = self
                        .layout_rects
                        .slash_menu_rows
                        .iter()
                        .find(|(ry, _)| *ry == y)
                    {
                        let filtered = self.prompt.filtered_commands();
                        if let Some(cmd) = filtered.get(*cmd_idx) {
                            let id = cmd.id;
                            self.prompt.clear();
                            self.execute_slash_command(id);
                        }
                    }
                    return;
                }

                if let Some(menu_btn) = self.layout_rects.menu_button
                    && rect_contains(menu_btn, x, y)
                {
                    self.touch_drag = None;
                    if self.focus == FocusTarget::Prompt && self.prompt.is_menu_open() {
                        self.prompt.clear();
                    } else {
                        self.focus = FocusTarget::Prompt;
                        self.prompt.set_text("/".to_string());
                    }
                    return;
                }

                if rect_contains(self.layout_rects.workspace, x, y) {
                    self.touch_drag = Some(DragState {
                        start_x: x,
                        start_y: y,
                        last_y: y,
                        scrolled_vertically: false,
                        moved_horizontally: false,
                    });
                } else if rect_contains(self.layout_rects.prompt, x, y) {
                    self.touch_drag = None;
                    self.focus = FocusTarget::Prompt;
                    if rect_contains(self.layout_rects.prompt_text_area, x, y) {
                        let rel_col = x.saturating_sub(self.layout_rects.prompt_text_area.x)
                            as usize
                            + self.layout_rects.prompt_scroll_x;
                        self.prompt.set_cursor_from_display_col(rel_col);
                    }
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(mut drag) = self.touch_drag {
                    let total_dx = x.abs_diff(drag.start_x);
                    let total_dy = y.abs_diff(drag.start_y);
                    if total_dx >= 3 {
                        drag.moved_horizontally = true;
                    }
                    if drag.scrolled_vertically || (total_dy >= 2 && total_dy >= total_dx) {
                        drag.scrolled_vertically = true;
                        let dy = drag.last_y as isize - y as isize;
                        if dy != 0 {
                            // Dragging finger upward scrolls content down (positive offset)
                            self.scroll_workspace_lines(dy, body_h);
                            drag.last_y = y;
                        }
                    }
                    self.touch_drag = Some(drag);
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let Some(drag) = self.touch_drag.take() else {
                    return;
                };
                // Swipe right anywhere in an interactive workspace view goes back
                let is_swipe_right = !drag.scrolled_vertically
                    && x >= drag.start_x + 6
                    && (x - drag.start_x) >= 2 * y.abs_diff(drag.start_y)
                    && matches!(self.workspace_mode, WorkspaceMode::Interactive(_));
                if is_swipe_right {
                    self.last_click = None;
                    self.navigate_back();
                    return;
                }

                let was_tap = !drag.scrolled_vertically && !drag.moved_horizontally;
                if was_tap && rect_contains(self.layout_rects.workspace, x, y) {
                    self.handle_workspace_tap(x, y, body_h);
                }
            }
            _ => {}
        }
    }

    fn scroll_workspace_lines(&mut self, delta: isize, body_h: usize) {
        match &mut self.workspace_mode {
            WorkspaceMode::ShellStream => self.scroll_shell_by(delta),
            WorkspaceMode::Interactive(stack) => {
                let Some(top) = stack.last_mut() else {
                    return;
                };
                match top {
                    ViewFrame::FileDiff(s) => {
                        let (scroll, total) = match s.view_mode {
                            FileViewMode::Diff => (&mut s.scroll_offset, s.total_lines),
                            FileViewMode::Editor => {
                                (&mut s.editor_scroll_offset, s.editor_total_lines)
                            }
                        };
                        let max_scroll = total.saturating_sub(body_h);
                        if delta < 0 {
                            *scroll = scroll.saturating_sub(delta.unsigned_abs());
                        } else {
                            *scroll = (*scroll + delta as usize).min(max_scroll);
                        }
                    }
                    _ => self.move_interactive_selection(delta, body_h),
                }
            }
        }
    }

    fn handle_workspace_tap(&mut self, x: u16, y: u16, body_h: usize) {
        if let Some(back_rect) = self.layout_rects.back_button
            && rect_contains(back_rect, x, y)
        {
            self.last_click = None;
            self.navigate_back();
            return;
        }
        if let Some(mode_rect) = self.layout_rects.view_mode_button
            && rect_contains(mode_rect, x, y)
        {
            self.last_click = None;
            self.toggle_file_view_mode();
            return;
        }
        if let Some(next_rect) = self.layout_rects.next_change_button
            && rect_contains(next_rect, x, y)
        {
            self.last_click = None;
            self.jump_change_anchor(true);
            return;
        }
        if let Some(fold_rect) = self.layout_rects.fold_all_button
            && rect_contains(fold_rect, x, y)
        {
            self.last_click = None;
            self.toggle_explore_fold_all(body_h);
            return;
        }
        if let Some(refresh_rect) = self.layout_rects.pr_refresh_button
            && rect_contains(refresh_rect, x, y)
        {
            self.last_click = None;
            self.refresh_prs();
            return;
        }
        if let Some(open_rect) = self.layout_rects.pr_open_button
            && rect_contains(open_rect, x, y)
        {
            self.last_click = None;
            self.handle_o_key();
            return;
        }

        self.focus = FocusTarget::Workspace;

        let clicked_item = self
            .layout_rects
            .list_rows
            .iter()
            .find(|(ry, _)| *ry == y)
            .map(|(_, idx)| *idx);

        let now = Instant::now();
        let Some(item_idx) = clicked_item else {
            if matches!(self.workspace_mode, WorkspaceMode::Interactive(_)) {
                let is_double_tap = self.last_click.is_some_and(|prev| {
                    prev.x.abs_diff(x) <= 4
                        && prev.y.abs_diff(y) <= 2
                        && now.duration_since(prev.when) <= Duration::from_millis(DOUBLE_TAP_MS)
                });
                if is_double_tap {
                    self.last_click = None;
                    self.navigate_back();
                } else {
                    self.last_click = Some(ClickRecord { when: now, x, y });
                }
            }
            return;
        };

        let is_double_click = self.last_click.is_some_and(|prev| {
            prev.x.abs_diff(x) <= 4
                && prev.y == y
                && now.duration_since(prev.when) <= Duration::from_millis(DOUBLE_TAP_MS)
        });
        self.last_click = Some(ClickRecord { when: now, x, y });

        let already_selected = self.set_interactive_selection(item_idx, body_h);
        if already_selected || is_double_click {
            self.last_click = None;
            self.drill_down();
        }
    }

    fn set_interactive_selection(&mut self, idx: usize, body_h: usize) -> bool {
        let total_changes = self.repo_status.changes.len();
        let WorkspaceMode::Interactive(stack) = &mut self.workspace_mode else {
            return false;
        };
        let Some(top) = stack.last_mut() else {
            return false;
        };
        match top {
            ViewFrame::Commits(s) => {
                let same = s.selected == idx;
                if idx < s.commits.len() {
                    s.selected = idx;
                    ensure_visible(s.selected, &mut s.scroll_offset, body_h);
                }
                same
            }
            ViewFrame::Tree(s) => {
                let same = s.selected == idx;
                if idx < s.rows.len() && s.rows[idx].commit.is_some() {
                    s.selected = idx;
                    ensure_visible(s.selected, &mut s.scroll_offset, body_h);
                }
                same
            }
            ViewFrame::CommitFiles(s) => {
                let same = s.selected == idx;
                if idx < s.files.len() {
                    s.selected = idx;
                    ensure_visible(s.selected, &mut s.scroll_offset, body_h);
                }
                same
            }
            ViewFrame::WorkingChanges(s) => {
                let same = s.selected == idx;
                if idx < total_changes {
                    s.selected = idx;
                    ensure_visible(s.selected, &mut s.scroll_offset, body_h);
                }
                same
            }
            ViewFrame::Explore(s) => {
                let same = s.selected == idx;
                let is_dir = s.rows.get(idx).is_some_and(|r| r.is_dir);
                if idx < s.rows.len() {
                    s.selected = idx;
                    ensure_visible(s.selected, &mut s.scroll_offset, body_h);
                }
                // Tapping a directory immediately toggles expand/collapse
                same || is_dir
            }
            ViewFrame::Branches(s) => {
                let same = s.selected == idx;
                if idx < s.branches.len() {
                    s.selected = idx;
                    ensure_visible(s.selected, &mut s.scroll_offset, body_h);
                }
                same
            }
            ViewFrame::Prs(s) => {
                let same = s.selected == idx;
                if idx < s.total_count() {
                    s.selected = idx;
                    ensure_visible(s.selected, &mut s.scroll_offset, body_h);
                }
                same
            }
            ViewFrame::PrDetail(_) => false,
            ViewFrame::FileDiff(_) => false,
        }
    }
}

enum DrillAction {
    OpenCommitFiles(CommitEntry),
    OpenDiff(DiffSource),
    SwitchBranch { name: String, is_remote: bool },
    OpenPrDetail(PrEntry),
}

fn diff_source_for_working_change(c: &WorkingChange) -> DiffSource {
    match c.group {
        WorkingChangeGroup::Staged => DiffSource::WorkingStaged {
            path: c.path.clone(),
        },
        WorkingChangeGroup::Unstaged => DiffSource::WorkingUnstaged {
            path: c.path.clone(),
        },
        WorkingChangeGroup::Untracked => DiffSource::WorkingUntracked {
            path: c.path.clone(),
        },
    }
}

fn rect_contains(rect: Rect, x: u16, y: u16) -> bool {
    x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
}

fn step_index(current: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    if delta < 0 {
        current.saturating_sub(delta.unsigned_abs())
    } else {
        (current + delta as usize).min(len - 1)
    }
}

fn step_tree_commit(rows: &[TreeRow], current: usize, delta: isize) -> Option<usize> {
    if rows.is_empty() || delta == 0 {
        return None;
    }
    let dir: isize = if delta < 0 { -1 } else { 1 };
    let steps = delta.unsigned_abs();
    let mut pos = current.min(rows.len() - 1);
    let mut moved = 0usize;

    let mut scan = pos as isize + dir;
    while scan >= 0 && (scan as usize) < rows.len() {
        let u = scan as usize;
        if rows[u].commit.is_some() {
            pos = u;
            moved += 1;
            if moved >= steps {
                return Some(pos);
            }
        }
        scan += dir;
    }

    if rows.get(pos).is_some_and(|r| r.commit.is_some()) && pos != current {
        Some(pos)
    } else {
        None
    }
}

pub fn ensure_visible(selected: usize, scroll_offset: &mut usize, viewport_height: usize) {
    if viewport_height == 0 {
        return;
    }
    if selected < *scroll_offset {
        *scroll_offset = selected;
    } else if selected >= *scroll_offset + viewport_height {
        *scroll_offset = selected + 1 - viewport_height;
    }
}
