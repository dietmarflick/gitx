use std::path::PathBuf;

use crossterm::event::{
    Event as CrosstermEvent, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use gitx::app::{
    App, CommandBlock, CommandStatus, FileViewMode, FocusTarget, ViewFrame, WorkspaceMode,
};
use gitx::commands::SlashCommandId;
use gitx::config::{Config, parse_config};
use gitx::event::AppEvent;
use gitx::explore::{ExploreFileEntry, ExploreStatus, build_visible_rows, default_expanded_dirs};
use gitx::git::{
    CommitEntry, CommitFileChange, DiffDocument, DiffHunk, DiffLine, DiffLineKind, DiffSource,
    EditorFileDocument, EditorFileLine, FileStatusKind, GraphCell, GraphCellKind, RefBadge,
    RefKind, RepoOpState, RepoStatus, TreeRow, WorkingChange, WorkingChangeGroup,
};
use gitx::syntax::highlight_code;
use gitx::theme::Palette;
use gitx::ui;
use ratatui::Terminal;
use ratatui::backend::{Backend, TestBackend};
use ratatui::style::Color;
use ratatui::text::Line;
use tokio::sync::mpsc;

fn make_test_app() -> App {
    let (tx, _rx) = mpsc::unbounded_channel();
    let status = RepoStatus {
        in_repo: true,
        repo_name: "gitx".into(),
        branch: "main".into(),
        detached_head: None,
        is_unborn: false,
        upstream: Some("origin/main".into()),
        ahead: 2,
        behind: 1,
        staged_count: 1,
        unstaged_count: 1,
        untracked_count: 1,
        conflicted_count: 0,
        op_state: RepoOpState::Normal,
        changes: vec![
            WorkingChange {
                group: WorkingChangeGroup::Staged,
                status: FileStatusKind::Modified,
                path: "src/main.rs".into(),
                old_path: None,
                is_conflicted: false,
            },
            WorkingChange {
                group: WorkingChangeGroup::Unstaged,
                status: FileStatusKind::Modified,
                path: "src/app.rs".into(),
                old_path: None,
                is_conflicted: false,
            },
            WorkingChange {
                group: WorkingChangeGroup::Untracked,
                status: FileStatusKind::Untracked,
                path: "NOTES.md".into(),
                old_path: None,
                is_conflicted: false,
            },
        ],
    };
    App::new(PathBuf::from("."), None, status, tx)
}

fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn send_key(app: &mut App, code: KeyCode) {
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Key(KeyEvent::new(
        code,
        KeyModifiers::NONE,
    ))));
}

#[test]
fn renders_across_mobile_and_desktop_sizes_without_panic() {
    let mut app = make_test_app();
    for (w, h) in [(40, 12), (48, 30), (80, 24), (160, 48)] {
        let backend = TestBackend::new(w, h);
        let mut terminal = Terminal::new(backend).unwrap();
        app.handle_event(AppEvent::Terminal(CrosstermEvent::Resize(w, h)));
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("main"), "missing branch at {w}x{h}");
    }
}

#[test]
fn startup_logo_scrolls_upward_when_command_output_accumulates() {
    let mut app = make_test_app();
    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).unwrap();

    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let initial = buffer_text(&terminal);
    assert!(initial.contains("Terminal Git Agent UI"));

    let lines: Vec<Line<'static>> = (1..=35)
        .map(|i| Line::raw(format!("output line {i}")))
        .collect();
    app.shell.blocks.push(CommandBlock {
        id: 1,
        command: "cargo test".into(),
        lines,
        status: CommandStatus::Exited(Some(0)),
    });
    app.shell.auto_follow = true;

    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let after = buffer_text(&terminal);
    assert!(!after.contains("Terminal Git Agent UI"));
    assert!(after.contains("output line 35"));
    assert!(app.shell.scroll_offset > 0);
}

#[test]
fn slash_menu_filters_navigates_tabs_and_escapes() {
    let mut app = make_test_app();
    let backend = TestBackend::new(60, 24);
    let mut terminal = Terminal::new(backend).unwrap();

    send_key(&mut app, KeyCode::Char('/'));
    assert!(app.prompt.is_menu_open());
    assert_eq!(app.prompt.filtered_commands().len(), 7);

    send_key(&mut app, KeyCode::Char('c'));
    let filtered = app.prompt.filtered_commands();
    assert!(filtered.iter().any(|c| c.id == SlashCommandId::Commits));
    assert!(filtered.iter().any(|c| c.id == SlashCommandId::Changes));
    assert!(filtered.iter().any(|c| c.id == SlashCommandId::Clear));

    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let rendered = buffer_text(&terminal);
    assert!(rendered.contains("/commits"));
    assert!(rendered.contains("/changes"));

    send_key(&mut app, KeyCode::Char('o'));
    assert_eq!(
        app.prompt.filtered_commands()[0].id,
        SlashCommandId::Commits
    );

    send_key(&mut app, KeyCode::Tab);
    assert_eq!(app.prompt.text, "/commits");

    send_key(&mut app, KeyCode::Esc);
    assert!(!app.prompt.is_menu_open());
}

#[test]
fn navigation_stack_and_mouse_interactions_work() {
    let mut app = make_test_app();
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();

    // Open /changes
    app.execute_slash_command(SlashCommandId::Changes);
    assert_eq!(app.focus, FocusTarget::Workspace);
    assert!(matches!(app.workspace_mode, WorkspaceMode::Interactive(ref s) if s.len() == 1));
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();

    // Click second item row in WorkingChanges, then click again to open FileDiff
    let second_row_y = app.layout_rects.list_rows[1].0;
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 5,
        row: second_row_y,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: 5,
        row: second_row_y,
        modifiers: KeyModifiers::NONE,
    })));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s) if matches!(s.last(), Some(ViewFrame::WorkingChanges(w)) if w.selected == 1)
    ));

    // Second tap drills down into FileDiff
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 5,
        row: second_row_y,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: 5,
        row: second_row_y,
        modifiers: KeyModifiers::NONE,
    })));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s) if s.len() == 2 && matches!(s.last(), Some(ViewFrame::FileDiff(_)))
    ));

    // Populate mock diff and render at compact mobile width 42x14
    if let WorkspaceMode::Interactive(ref mut stack) = app.workspace_mode
        && let Some(ViewFrame::FileDiff(diff)) = stack.last_mut()
    {
        diff.loading = false;
        diff.document = Some(DiffDocument {
            path: "src/app.rs".into(),
            source_label: "unstaged".into(),
            additions: 1,
            deletions: 1,
            is_binary: false,
            notice: None,
            hunks: vec![DiffHunk {
                header: "@@ -10,2 +10,2 @@".into(),
                old_start: 10,
                new_start: 10,
                lines: vec![
                    DiffLine::plain(
                        DiffLineKind::Removed,
                        Some(10),
                        None,
                        "let very_long_identifier_name_that_should_soft_wrap = old_value();".into(),
                    ),
                    DiffLine::plain(
                        DiffLineKind::Added,
                        None,
                        Some(10),
                        "let very_long_identifier_name_that_should_soft_wrap = new_value();".into(),
                    ),
                ],
            }],
        });
    }
    let mobile = TestBackend::new(42, 14);
    let mut mob_term = Terminal::new(mobile).unwrap();
    mob_term.draw(|f| ui::render(f, &mut app)).unwrap();
    let mob_txt = buffer_text(&mob_term);
    assert!(
        mob_txt.contains("↪"),
        "expected soft-wrap continuation marker on compact width"
    );

    // Click [← Back] button to unwind back to WorkingChanges
    let back = app.layout_rects.back_button.expect("back button rect");
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: back.x + 1,
        row: back.y,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: back.x + 1,
        row: back.y,
        modifiers: KeyModifiers::NONE,
    })));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s) if s.len() == 1 && matches!(s.last(), Some(ViewFrame::WorkingChanges(_)))
    ));

    // Esc from top-level view returns to ShellStream + Prompt focus
    send_key(&mut app, KeyCode::Esc);
    assert!(matches!(app.workspace_mode, WorkspaceMode::ShellStream));
    assert_eq!(app.focus, FocusTarget::Prompt);
}

#[test]
fn tree_and_commit_views_render_cleanly() {
    let mut app = make_test_app();
    app.execute_slash_command(SlashCommandId::Tree);
    let commit = CommitEntry {
        oid: "1234567890abcdef".into(),
        short_oid: "1234567".into(),
        author: "Dev".into(),
        relative_date: "2h ago".into(),
        refs: vec![RefBadge {
            kind: RefKind::Head,
            label: "main".into(),
        }],
        subject: "feat: initial tree".into(),
    };
    if let WorkspaceMode::Interactive(ref mut stack) = app.workspace_mode
        && let Some(ViewFrame::Tree(tree)) = stack.last_mut()
    {
        tree.loading = false;
        tree.error = None;
        tree.rows = vec![
            TreeRow {
                graph: vec![GraphCell {
                    kind: GraphCellKind::Commit,
                    lane: 0,
                }],
                commit: Some(commit.clone()),
            },
            TreeRow {
                graph: vec![
                    GraphCell {
                        kind: GraphCellKind::Vertical,
                        lane: 0,
                    },
                    GraphCell {
                        kind: GraphCellKind::Slash,
                        lane: 1,
                    },
                ],
                commit: None,
            },
        ];
    }

    let backend = TestBackend::new(48, 20);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let txt = buffer_text(&terminal);
    assert!(txt.contains("●"));
    assert!(txt.contains("1234567"));

    // Drill down to CommitFiles -> populate -> press 'l' for file log
    send_key(&mut app, KeyCode::Enter);
    if let WorkspaceMode::Interactive(ref mut stack) = app.workspace_mode
        && let Some(ViewFrame::CommitFiles(cf)) = stack.last_mut()
    {
        cf.loading = false;
        cf.files = vec![CommitFileChange {
            status: FileStatusKind::Modified,
            path: "src/app.rs".into(),
            old_path: None,
            additions: Some(12),
            deletions: Some(3),
            is_binary: false,
        }];
    }
    send_key(&mut app, KeyCode::Char('l'));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if s.len() == 3 && matches!(s.last(), Some(ViewFrame::Commits(c)) if c.file_filter.as_deref() == Some("src/app.rs"))
    ));

    // Also verify DiffSource construction compiles cleanly
    let _ = DiffSource::CommitFile {
        oid: commit.oid,
        path: "src/app.rs".into(),
    };
}

#[test]
fn touch_drag_scrolls_shell_stream_and_resize_clamps() {
    let mut app = make_test_app();
    let lines: Vec<Line<'static>> = (1..=40).map(|i| Line::raw(format!("line {i}"))).collect();
    app.shell.blocks.push(CommandBlock {
        id: 1,
        command: "git log".into(),
        lines,
        status: CommandStatus::Exited(Some(0)),
    });

    let backend = TestBackend::new(60, 20);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let bottom_scroll = app.shell.scroll_offset;
    assert!(bottom_scroll > 0);

    // Touch drag downward (finger moves down -> scroll offset decreases toward top)
    let ws = app.layout_rects.workspace;
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: ws.x + 2,
        row: ws.y + 4,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: ws.x + 2,
        row: ws.y + 9,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: ws.x + 2,
        row: ws.y + 9,
        modifiers: KeyModifiers::NONE,
    })));
    assert!(!app.shell.auto_follow);
    assert!(app.shell.scroll_offset < bottom_scroll);

    // Simulate mobile keyboard popping up (height drops from 20 -> 10)
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Resize(45, 10)));
    let small_backend = TestBackend::new(45, 10);
    let mut small_term = Terminal::new(small_backend).unwrap();
    small_term.draw(|f| ui::render(f, &mut app)).unwrap();
    let max_expected = app
        .shell
        .total_rendered_lines
        .saturating_sub(app.shell.viewport_height);
    assert!(app.shell.scroll_offset <= max_expected);
}

#[test]
fn editor_file_view_highlights_syntax_and_green_added_lines() {
    let mut app = make_test_app();
    app.execute_slash_command(SlashCommandId::Changes);

    // Open highlighted file directly in Editor view via `v`
    send_key(&mut app, KeyCode::Char('v'));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if matches!(s.last(), Some(ViewFrame::FileDiff(d)) if d.view_mode == FileViewMode::Editor)
    ));

    let code = "fn greet() {\n    let added = \"hello\";\n}\n";
    let highlighted = highlight_code("src/main.rs", code);

    if let WorkspaceMode::Interactive(ref mut stack) = app.workspace_mode
        && let Some(ViewFrame::FileDiff(diff)) = stack.last_mut()
    {
        diff.loading = false;
        diff.editor_loading = false;
        diff.editor_doc = Some(EditorFileDocument {
            path: "src/main.rs".into(),
            source_label: "staged".into(),
            lines: vec![
                EditorFileLine {
                    line_no: 1,
                    is_added: false,
                    spans: highlighted[0].clone(),
                },
                EditorFileLine {
                    line_no: 2,
                    is_added: true,
                    spans: highlighted[1].clone(),
                },
                EditorFileLine {
                    line_no: 3,
                    is_added: false,
                    spans: highlighted[2].clone(),
                },
            ],
            added_line_count: 1,
            is_binary: false,
            notice: None,
        });
        diff.doc_revision += 1;
    }

    // Desktop render (100x24)
    let backend = TestBackend::new(100, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let txt = buffer_text(&terminal);
    assert!(txt.contains("File"));
    assert!(txt.contains("greet"));
    assert!(txt.contains("added"));

    // Verify added line row has green background (Palette::DIFF_ADD_BG) and unchanged row does not
    let body = app.layout_rects.workspace_body;
    let buf = terminal.backend().buffer();
    assert_ne!(buf[(body.x + 10, body.y)].bg, Palette::DIFF_ADD_BG);
    assert_eq!(buf[(body.x + 10, body.y + 1)].bg, Palette::DIFF_ADD_BG);
    assert_ne!(buf[(body.x + 10, body.y + 2)].bg, Palette::DIFF_ADD_BG);
    // Syntax highlighting should set an RGB foreground color on code tokens
    assert!(matches!(
        buf[(body.x + 10, body.y + 1)].fg,
        Color::Rgb(_, _, _)
    ));

    // Compact mobile render (42x14) also succeeds cleanly
    let mobile = TestBackend::new(42, 14);
    let mut mob_term = Terminal::new(mobile).unwrap();
    mob_term.draw(|f| ui::render(f, &mut app)).unwrap();
    let mob_txt = buffer_text(&mob_term);
    assert!(mob_txt.contains("2+"));

    // Scrolling reuses cache without changing revision
    let rev_before = if let WorkspaceMode::Interactive(ref stack) = app.workspace_mode
        && let Some(ViewFrame::FileDiff(d)) = stack.last()
    {
        d.editor_cache.as_ref().map(|c| c.revision)
    } else {
        None
    };
    assert_eq!(rev_before, Some(1));

    // Clicking [ File ] mode button switches back to Diff mode
    let mode_btn = app.layout_rects.view_mode_button.expect("view mode button");
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: mode_btn.x + 1,
        row: mode_btn.y,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: mode_btn.x + 1,
        row: mode_btn.y,
        modifiers: KeyModifiers::NONE,
    })));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if matches!(s.last(), Some(ViewFrame::FileDiff(d)) if d.view_mode == FileViewMode::Diff)
    ));
}

#[test]
fn explore_tree_colors_folders_and_opens_editor_view() {
    let mut app = make_test_app();
    app.execute_slash_command(SlashCommandId::Explore);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s) if matches!(s.last(), Some(ViewFrame::Explore(_)))
    ));

    let entries = vec![
        ExploreFileEntry {
            rel_path: "src/added.rs".into(),
            status: ExploreStatus::Added,
            working_group: Some(WorkingChangeGroup::Staged),
        },
        ExploreFileEntry {
            rel_path: "src/deleted.rs".into(),
            status: ExploreStatus::Deleted,
            working_group: Some(WorkingChangeGroup::Unstaged),
        },
        ExploreFileEntry {
            rel_path: "src/modified.rs".into(),
            status: ExploreStatus::Modified,
            working_group: Some(WorkingChangeGroup::Unstaged),
        },
        ExploreFileEntry {
            rel_path: "notes.md".into(),
            status: ExploreStatus::Untracked,
            working_group: Some(WorkingChangeGroup::Untracked),
        },
        ExploreFileEntry {
            rel_path: "README.md".into(),
            status: ExploreStatus::Clean,
            working_group: None,
        },
    ];

    let expanded = default_expanded_dirs(&entries, None);
    let rows = build_visible_rows(&entries, &expanded, None);
    let req_id = if let WorkspaceMode::Interactive(ref stack) = app.workspace_mode
        && let Some(ViewFrame::Explore(e)) = stack.last()
    {
        e.request_id
    } else {
        0
    };
    app.handle_event(AppEvent::ExploreLoaded {
        request_id: req_id,
        result: Ok(entries),
    });

    // Rows order: src/ (dir), src/added.rs, src/deleted.rs, src/modified.rs, notes.md, README.md
    assert_eq!(rows.len(), 6);

    let backend = TestBackend::new(90, 20);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();

    let body = app.layout_rects.workspace_body;
    let buf = terminal.backend().buffer();
    let txt = buffer_text(&terminal);
    assert!(txt.contains("src/"));
    assert!(txt.contains("modified.rs"));
    assert!(txt.contains("deleted.rs"));
    assert!(txt.contains("notes.md"));

    // Distinct status colors in the rendered buffer
    assert_eq!(buf[(body.x + 8, body.y + 1)].fg, Palette::GREEN); // added.rs
    assert_eq!(buf[(body.x + 8, body.y + 2)].fg, Palette::RED); // deleted.rs
    assert_eq!(buf[(body.x + 8, body.y + 3)].fg, Palette::YELLOW); // modified.rs
    assert_eq!(buf[(body.x + 5, body.y + 4)].fg, Palette::ACCENT); // notes.md (untracked)

    // Collapse src/ via Left key, then expand via Right key
    send_key(&mut app, KeyCode::Left);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s) if matches!(s.last(), Some(ViewFrame::Explore(e)) if e.rows.len() == 3)
    ));
    send_key(&mut app, KeyCode::Right);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s) if matches!(s.last(), Some(ViewFrame::Explore(e)) if e.rows.len() == 6)
    ));

    // Move to src/added.rs (row 1) and press Enter -> opens FileDiff in Editor mode
    send_key(&mut app, KeyCode::Down);
    send_key(&mut app, KeyCode::Enter);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if s.len() == 2
                && matches!(s.last(), Some(ViewFrame::FileDiff(d)) if d.view_mode == FileViewMode::Editor && d.source.path() == "src/added.rs")
    ));

    // Esc returns to Explore
    send_key(&mut app, KeyCode::Esc);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s) if s.len() == 1 && matches!(s.last(), Some(ViewFrame::Explore(_)))
    ));

    // Compact mobile render (42x14) succeeds cleanly
    let mobile = TestBackend::new(42, 14);
    let mut mob_term = Terminal::new(mobile).unwrap();
    mob_term.draw(|f| ui::render(f, &mut app)).unwrap();
}

fn tap_at(app: &mut App, x: u16, y: u16) {
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    })));
}

#[test]
fn mobile_touch_gestures_double_tap_swipe_and_menu_button() {
    let mut app = make_test_app();
    let backend = TestBackend::new(46, 20);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();

    // 1. Tap [ / ] pill in status bar to open slash menu without touching keyboard
    let menu_btn = app.layout_rects.menu_button.expect("menu button rect");
    tap_at(&mut app, menu_btn.x + 1, menu_btn.y);
    assert!(app.prompt.is_menu_open());
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();

    // Tap /explore row in slash menu
    let explore_idx = app
        .prompt
        .filtered_commands()
        .iter()
        .position(|c| c.id == SlashCommandId::Explore)
        .unwrap();
    let explore_y = app
        .layout_rects
        .slash_menu_rows
        .iter()
        .find(|(_, idx)| *idx == explore_idx)
        .map(|(y, _)| *y)
        .unwrap();
    let menu_x = app.layout_rects.slash_menu.unwrap().x + 2;
    tap_at(&mut app, menu_x, explore_y);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s) if matches!(s.last(), Some(ViewFrame::Explore(_)))
    ));

    // Seed Explore entries and open a file into Editor mode
    let req_id = if let WorkspaceMode::Interactive(ref stack) = app.workspace_mode
        && let Some(ViewFrame::Explore(e)) = stack.last()
    {
        e.request_id
    } else {
        0
    };
    app.handle_event(AppEvent::ExploreLoaded {
        request_id: req_id,
        result: Ok(vec![ExploreFileEntry {
            rel_path: "src/main.rs".into(),
            status: ExploreStatus::Modified,
            working_group: Some(WorkingChangeGroup::Unstaged),
        }]),
    });
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let file_row_y = app.layout_rects.list_rows[1].0;
    tap_at(&mut app, 4, file_row_y); // select src/main.rs
    tap_at(&mut app, 4, file_row_y); // second tap drills down to FileDiff(Editor)
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if s.len() == 2 && matches!(s.last(), Some(ViewFrame::FileDiff(d)) if d.view_mode == FileViewMode::Editor)
    ));

    // Populate a tall Editor document with an added line near line 30 to test [ ↓ ] and gestures
    let mut lines = Vec::new();
    for i in 1..=35 {
        lines.push(EditorFileLine {
            line_no: i,
            is_added: i == 25,
            spans: vec![gitx::syntax::HighlightedSpan {
                text: format!("let line_{i} = {i};"),
                fg: Some((200, 200, 200)),
                bold: false,
                italic: false,
                underline: false,
            }],
        });
    }
    if let WorkspaceMode::Interactive(ref mut stack) = app.workspace_mode
        && let Some(ViewFrame::FileDiff(d)) = stack.last_mut()
    {
        d.loading = false;
        d.editor_loading = false;
        d.editor_doc = Some(EditorFileDocument {
            path: "src/main.rs".into(),
            source_label: "working".into(),
            lines,
            added_line_count: 1,
            is_binary: false,
            notice: None,
        });
        d.doc_revision += 1;
    }
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();

    // 2. Tap [ ↓ ] button in FileDiff header -> jumps to added line near row 25
    let next_btn = app
        .layout_rects
        .next_change_button
        .expect("next change button");
    tap_at(&mut app, next_btn.x + 1, next_btn.y);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if matches!(s.last(), Some(ViewFrame::FileDiff(d)) if d.editor_scroll_offset > 0)
    ));

    // 3. Double-tap inside FileDiff body -> returns to Explore (and clears click state)
    let body = app.layout_rects.workspace_body;
    tap_at(&mut app, body.x + 8, body.y + 4);
    tap_at(&mut app, body.x + 8, body.y + 4);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if s.len() == 1 && matches!(s.last(), Some(ViewFrame::Explore(_)))
    ));

    // A third immediate tap in empty space does NOT accidentally exit Explore
    tap_at(&mut app, body.x + 8, body.y + 10);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if s.len() == 1 && matches!(s.last(), Some(ViewFrame::Explore(_)))
    ));

    // 4. Open FileDiff again, then swipe right -> returns to Explore
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let file_row_y2 = app.layout_rects.list_rows[1].0;
    tap_at(&mut app, 4, file_row_y2);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s) if s.len() == 2
    ));
    let ws = app.layout_rects.workspace;
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: ws.x + 2,
        row: ws.y + 6,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: ws.x + 12,
        row: ws.y + 6,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: ws.x + 12,
        row: ws.y + 6,
        modifiers: KeyModifiers::NONE,
    })));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if s.len() == 1 && matches!(s.last(), Some(ViewFrame::Explore(_)))
    ));

    // 5. Double-tap empty space below Explore list -> closes back to ShellStream
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let empty_y = app.layout_rects.workspace_body.y + 8;
    tap_at(&mut app, 10, empty_y);
    tap_at(&mut app, 10, empty_y);
    assert!(matches!(app.workspace_mode, WorkspaceMode::ShellStream));
}

#[test]
fn tab_indented_go_file_preserves_indentation_in_editor_and_diff() {
    let go_src = "func f() {\n\tif x {\n\t\treturn\n\t}\n}\n";
    let highlighted = highlight_code("backend/drive_linux.go", go_src);
    assert_eq!(highlighted.len(), 5);

    let mut app = make_test_app();
    app.execute_slash_command(SlashCommandId::Changes);
    send_key(&mut app, KeyCode::Char('v'));

    let raw_diff = "@@ -1,4 +1,5 @@\n func f() {\n \tif x {\n+\t\treturn\n \t}\n }\n";
    let diff_doc =
        gitx::git::diff::parse_unified_diff("backend/drive_linux.go", "working", raw_diff);

    if let WorkspaceMode::Interactive(ref mut stack) = app.workspace_mode
        && let Some(ViewFrame::FileDiff(d)) = stack.last_mut()
    {
        d.loading = false;
        d.editor_loading = false;
        d.document = Some(diff_doc);
        d.editor_doc = Some(EditorFileDocument {
            path: "backend/drive_linux.go".into(),
            source_label: "working".into(),
            lines: highlighted
                .into_iter()
                .enumerate()
                .map(|(i, spans)| EditorFileLine {
                    line_no: i + 1,
                    is_added: i == 2,
                    spans,
                })
                .collect(),
            added_line_count: 1,
            is_binary: false,
            notice: None,
        });
        d.doc_revision += 1;
    }

    let backend = TestBackend::new(80, 14);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let editor_txt = buffer_text(&terminal);
    assert!(!editor_txt.contains('\t'));
    assert!(editor_txt.contains("    if x {"));
    assert!(editor_txt.contains("        return"));

    send_key(&mut app, KeyCode::Char('v'));
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let diff_txt = buffer_text(&terminal);
    assert!(!diff_txt.contains('\t'));
    assert!(diff_txt.contains("    if x {"));
    assert!(diff_txt.contains("        return"));
}

#[test]
fn explore_collapse_and_expand_all_shortcut_and_button() {
    let mut app = make_test_app();
    app.execute_slash_command(SlashCommandId::Explore);
    let req_id = if let WorkspaceMode::Interactive(ref stack) = app.workspace_mode
        && let Some(ViewFrame::Explore(e)) = stack.last()
    {
        e.request_id
    } else {
        0
    };

    let entries = vec![
        ExploreFileEntry {
            rel_path: "src/ui/mod.rs".into(),
            status: ExploreStatus::Modified,
            working_group: Some(WorkingChangeGroup::Unstaged),
        },
        ExploreFileEntry {
            rel_path: "src/main.rs".into(),
            status: ExploreStatus::Clean,
            working_group: None,
        },
        ExploreFileEntry {
            rel_path: "README.md".into(),
            status: ExploreStatus::Clean,
            working_group: None,
        },
    ];
    app.handle_event(AppEvent::ExploreLoaded {
        request_id: req_id,
        result: Ok(entries),
    });

    // Initially expanded: src/, src/ui/, mod.rs, main.rs, README.md => 5 rows
    // Move selection to deeply nested src/ui/mod.rs (index 2)
    send_key(&mut app, KeyCode::Down);
    send_key(&mut app, KeyCode::Down);

    // Press `c` -> collapses all directories (only src/ and README.md visible), selects src/
    send_key(&mut app, KeyCode::Char('c'));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if matches!(s.last(), Some(ViewFrame::Explore(e)) if e.rows.len() == 2 && e.selected == 0 && e.rows[0].rel_path == "src")
    ));

    // Press `c` again -> expands all directories back to 5 rows, keeping selection on src/
    send_key(&mut app, KeyCode::Char('c'));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if matches!(s.last(), Some(ViewFrame::Explore(e)) if e.rows.len() == 5 && e.selected == 0)
    ));

    // Render and tap the header [ ⊟ Fold ] pill to collapse all
    let backend = TestBackend::new(80, 20);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let fold_btn = app
        .layout_rects
        .fold_all_button
        .expect("fold_all_button rect");
    tap_at(&mut app, fold_btn.x + 1, fold_btn.y);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if matches!(s.last(), Some(ViewFrame::Explore(e)) if e.rows.len() == 2)
    ));
}

#[test]
fn wheel_scroll_works_anywhere_and_moves_list_viewports_immediately() {
    let mut app = make_test_app();
    app.execute_slash_command(SlashCommandId::Explore);
    let req_id = if let WorkspaceMode::Interactive(ref stack) = app.workspace_mode
        && let Some(ViewFrame::Explore(e)) = stack.last()
    {
        e.request_id
    } else {
        0
    };
    let entries: Vec<ExploreFileEntry> = (0..40)
        .map(|i| ExploreFileEntry {
            rel_path: format!("file_{i:02}.rs"),
            status: ExploreStatus::Clean,
            working_group: None,
        })
        .collect();
    app.handle_event(AppEvent::ExploreLoaded {
        request_id: req_id,
        result: Ok(entries),
    });

    let backend = TestBackend::new(60, 14);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();

    // Wheel scroll down reported at (0, 0) (outside workspace body) still scrolls list viewport immediately
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    })));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if matches!(s.last(), Some(ViewFrame::Explore(e)) if e.scroll_offset == 3)
    ));

    // Wheel scroll down over status bar row also scrolls workspace
    let status_y = app.layout_rects.status_bar.y;
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: 5,
        row: status_y,
        modifiers: KeyModifiers::NONE,
    })));
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if matches!(s.last(), Some(ViewFrame::Explore(e)) if e.scroll_offset == 6)
    ));

    // Open slash menu in prompt -> wheel over open slash menu navigates menu items
    send_key(&mut app, KeyCode::Char('/'));
    assert!(app.prompt.is_menu_open());
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let menu_rect = app.layout_rects.slash_menu.expect("slash menu rect");
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::ScrollDown,
        column: menu_rect.x + 1,
        row: menu_rect.y + 1,
        modifiers: KeyModifiers::NONE,
    })));
    assert_eq!(app.prompt.menu_selected, 1);
}

#[test]
fn lazy_drag_without_prior_down_and_short_vertical_drag_scroll_workspace() {
    let mut app = make_test_app();
    let lines: Vec<Line<'static>> = (1..=50).map(|i| Line::raw(format!("line {i}"))).collect();
    app.shell.blocks.push(CommandBlock {
        id: 1,
        command: "seq 50".into(),
        lines,
        status: CommandStatus::Exited(Some(0)),
    });

    let backend = TestBackend::new(60, 16);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let bottom = app.shell.scroll_offset;
    assert!(bottom > 10);

    // Drag emitted without a preceding Down event lazily initializes drag tracking
    let ws = app.layout_rects.workspace;
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: ws.x + 4,
        row: ws.y + 3,
        modifiers: KeyModifiers::NONE,
    })));
    // 1-row downward finger drag immediately scrolls toward top (no 2-row deadzone)
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: ws.x + 4,
        row: ws.y + 4,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: ws.x + 4,
        row: ws.y + 4,
        modifiers: KeyModifiers::NONE,
    })));
    assert_eq!(app.shell.scroll_offset, bottom - 1);
}

#[test]
fn status_bar_scroll_pills_and_scrollbar_control_scrolling() {
    let mut app = make_test_app();
    app.execute_slash_command(SlashCommandId::Explore);
    let req_id = if let WorkspaceMode::Interactive(ref stack) = app.workspace_mode
        && let Some(ViewFrame::Explore(e)) = stack.last()
    {
        e.request_id
    } else {
        0
    };
    let entries: Vec<ExploreFileEntry> = (0..60)
        .map(|i| ExploreFileEntry {
            rel_path: format!("item_{i:02}.txt"),
            status: ExploreStatus::Clean,
            working_group: None,
        })
        .collect();
    app.handle_event(AppEvent::ExploreLoaded {
        request_id: req_id,
        result: Ok(entries),
    });

    // Narrow 42-col screen with overflow should show scrollbar and both ▲ / ▼ pills
    let backend = TestBackend::new(42, 16);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let rendered = buffer_text(&terminal);
    assert!(rendered.contains("▲"));
    assert!(rendered.contains("▼"));
    assert!(rendered.contains("█"));

    let sb = app.layout_rects.scrollbar.expect("scrollbar rect");
    let down_btn = app
        .layout_rects
        .scroll_down_button
        .expect("scroll down pill");
    let up_btn = app.layout_rects.scroll_up_button.expect("scroll up pill");

    // Repeated taps on ▼ pill page down without closing the view via double-tap
    tap_at(&mut app, down_btn.x + 1, down_btn.y);
    tap_at(&mut app, down_btn.x + 1, down_btn.y);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if matches!(s.last(), Some(ViewFrame::Explore(e)) if e.scroll_offset >= 8)
    ));

    // Tapping ▲ pill scrolls back up
    tap_at(&mut app, up_btn.x + 1, up_btn.y);
    let after_up = if let WorkspaceMode::Interactive(ref stack) = app.workspace_mode
        && let Some(ViewFrame::Explore(e)) = stack.last()
    {
        e.scroll_offset
    } else {
        999
    };
    assert!(after_up < 8);

    // Tapping track below thumb pages down, and dragging thumb to bottom hits max scroll
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let (_, thumb_end) = app.layout_rects.scroll_thumb_y.expect("thumb coords");
    let below_thumb_y = thumb_end.min(sb.y + sb.height - 1);
    tap_at(&mut app, sb.x, below_thumb_y);
    let after_track = if let WorkspaceMode::Interactive(ref stack) = app.workspace_mode
        && let Some(ViewFrame::Explore(e)) = stack.last()
    {
        e.scroll_offset
    } else {
        0
    };
    assert!(after_track > after_up);

    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: sb.x,
        row: sb.y + 1,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: sb.x,
        row: sb.y + sb.height - 1,
        modifiers: KeyModifiers::NONE,
    })));
    app.handle_event(AppEvent::Terminal(CrosstermEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: sb.x,
        row: sb.y + sb.height - 1,
        modifiers: KeyModifiers::NONE,
    })));
    let body_h = app.layout_rects.workspace_body.height as usize;
    let at_bottom = if let WorkspaceMode::Interactive(ref stack) = app.workspace_mode
        && let Some(ViewFrame::Explore(e)) = stack.last()
    {
        e.scroll_offset
    } else {
        0
    };
    assert_eq!(at_bottom, 60usize.saturating_sub(body_h));
}

#[test]
fn alternate_scroll_arrow_keys_while_prompt_focused_scroll_when_applicable() {
    let mut app = make_test_app();
    let lines: Vec<Line<'static>> = (1..=40).map(|i| Line::raw(format!("out {i}"))).collect();
    app.shell.blocks.push(CommandBlock {
        id: 1,
        command: "cmd".into(),
        lines,
        status: CommandStatus::Exited(Some(0)),
    });
    let backend = TestBackend::new(60, 14);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    let initial = app.shell.scroll_offset;

    // Empty shell history + empty prompt -> Up arrow scrolls shell output
    assert_eq!(app.focus, FocusTarget::Prompt);
    send_key(&mut app, KeyCode::Up);
    assert_eq!(app.shell.scroll_offset, initial - 1);

    // Non-empty shell history still lets Up/Down browse history on ShellStream
    app.prompt.history.push("git status".into());
    send_key(&mut app, KeyCode::Up);
    assert_eq!(app.prompt.text, "git status");
    app.prompt.clear();

    // Open interactive view, focus prompt -> Up/Down scrolls interactive viewport when prompt empty
    app.execute_slash_command(SlashCommandId::Explore);
    let req_id = if let WorkspaceMode::Interactive(ref stack) = app.workspace_mode
        && let Some(ViewFrame::Explore(e)) = stack.last()
    {
        e.request_id
    } else {
        0
    };
    let entries: Vec<ExploreFileEntry> = (0..30)
        .map(|i| ExploreFileEntry {
            rel_path: format!("f{i:02}.rs"),
            status: ExploreStatus::Clean,
            working_group: None,
        })
        .collect();
    app.handle_event(AppEvent::ExploreLoaded {
        request_id: req_id,
        result: Ok(entries),
    });
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    app.focus = FocusTarget::Prompt;
    send_key(&mut app, KeyCode::Down);
    send_key(&mut app, KeyCode::Down);
    assert!(matches!(
        app.workspace_mode,
        WorkspaceMode::Interactive(ref s)
            if matches!(s.last(), Some(ViewFrame::Explore(e)) if e.scroll_offset == 2)
    ));
}

#[test]
fn config_parser_handles_hide_prompt_cursor_comments_bom_and_defaults() {
    assert!(!Config::default().hide_prompt_cursor);

    let default_template = "\
# gitx configuration (~/.gitx.config)
hide_prompt_cursor = false
";
    assert!(!parse_config(default_template).hide_prompt_cursor);

    let enabled = "\u{feff}# Mobile setting\nhide-prompt-cursor = \"TRUE\" # inline comment\n";
    assert!(parse_config(enabled).hide_prompt_cursor);

    let quoted_off = "HIDE_PROMPT_CURSOR = 'off'\n";
    assert!(!parse_config(quoted_off).hide_prompt_cursor);

    let yes_one = "hide_prompt_cursor = yes\n";
    assert!(parse_config(yes_one).hide_prompt_cursor);

    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join(".gitx.config");
    assert!(!Config::load_from_path(&missing).hide_prompt_cursor);

    std::fs::write(&missing, "hide_prompt_cursor = true\n").unwrap();
    assert!(Config::load_from_path(&missing).hide_prompt_cursor);
}

#[test]
fn hide_prompt_cursor_keeps_cursor_hidden_and_avoids_prompt_focus() {
    // Baseline: with default config, cursor is placed inside prompt_text_area when focused.
    let mut default_app = make_test_app();
    let mut term_default = Terminal::new(TestBackend::new(60, 16)).unwrap();
    term_default
        .draw(|f| ui::render(f, &mut default_app))
        .unwrap();
    let pos_default = term_default.backend_mut().get_cursor_position().unwrap();
    assert_eq!(pos_default.y, default_app.layout_rects.prompt_text_area.y);

    // With hide_prompt_cursor = true, initial focus starts on Workspace and cursor stays at (0, 0).
    let mut app = make_test_app().with_config(Config {
        hide_prompt_cursor: true,
    });
    assert_eq!(app.focus, FocusTarget::Workspace);

    let mut terminal = Terminal::new(TestBackend::new(60, 16)).unwrap();
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    assert_eq!(
        terminal.backend_mut().get_cursor_position().unwrap(),
        (0, 0).into()
    );

    // Even when tapping [ / ] opens the prompt slash menu, set_cursor_position is NOT called.
    let menu_btn = app.layout_rects.menu_button.expect("menu button");
    tap_at(&mut app, menu_btn.x + 1, menu_btn.y);
    assert_eq!(app.focus, FocusTarget::Prompt);
    assert!(app.prompt.is_menu_open());
    terminal.draw(|f| ui::render(f, &mut app)).unwrap();
    assert_eq!(
        terminal.backend_mut().get_cursor_position().unwrap(),
        (0, 0).into()
    );

    // Navigating back from an interactive view keeps focus on Workspace instead of Prompt.
    app.execute_slash_command(SlashCommandId::Changes);
    app.navigate_back();
    assert!(matches!(app.workspace_mode, WorkspaceMode::ShellStream));
    assert_eq!(app.focus, FocusTarget::Workspace);
}
