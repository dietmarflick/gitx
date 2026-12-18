use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::{
    App, CommandStatus, FileViewMode, FocusTarget, LayoutRects, ShellRenderCache, ViewFrame,
    WorkspaceMode, working_changes_display_row_count,
};
use crate::theme::{
    LayoutProfile, Palette, render_startup_logo, take_prefix_by_width, truncate_to_width,
};

use super::views;

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn render_workspace(frame: &mut Frame, area: Rect, app: &mut App, profile: LayoutProfile) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    match &app.workspace_mode {
        WorkspaceMode::ShellStream => render_shell_stream(frame, area, app, profile),
        WorkspaceMode::Interactive(_) => render_interactive_workspace(frame, area, app, profile),
    }
}

fn ensure_shell_render_cache(app: &mut App, width: u16, profile: LayoutProfile) {
    let max_w = width.max(1) as usize;
    let compact = profile.is_compact();
    let spinner_idx = if app.shell.running_block_id.is_some() {
        Some(app.spinner_tick % SPINNER.len())
    } else {
        None
    };
    let branch_display = app.repo_status.branch_display();
    let block_count = app.shell.blocks.len();
    let block_lines_sum: usize = app.shell.blocks.iter().map(|b| b.lines.len()).sum();

    let cache_valid = app.shell.render_cache.as_ref().is_some_and(|c| {
        c.width == width
            && c.compact == compact
            && c.revision == app.shell.revision
            && c.block_count == block_count
            && c.block_lines_sum == block_lines_sum
            && c.spinner_idx == spinner_idx
            && c.in_repo == app.repo_status.in_repo
            && c.repo_name == app.repo_status.repo_name
            && c.branch_display == branch_display
    });

    if cache_valid {
        return;
    }

    let mut lines: Vec<Line<'static>> = Vec::new();
    if app.shell.show_logo {
        lines.extend(render_startup_logo(
            profile,
            &app.repo_status.repo_name,
            &branch_display,
            app.repo_status.in_repo,
        ));
    }

    let spinner_char = SPINNER[spinner_idx.unwrap_or(0)];

    for block in &app.shell.blocks {
        let mut header_spans = vec![
            Span::styled(
                "❯ ",
                Style::default()
                    .fg(Palette::ACCENT)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                truncate_to_width(&block.command, max_w.saturating_sub(14)),
                Style::default()
                    .fg(Palette::TEXT)
                    .add_modifier(Modifier::BOLD),
            ),
        ];
        match block.status {
            CommandStatus::Running => {
                header_spans.push(Span::styled(
                    format!("  {spinner_char}"),
                    Style::default().fg(Palette::YELLOW),
                ));
            }
            CommandStatus::Exited(Some(0)) => {
                header_spans.push(Span::styled("  ✓", Style::default().fg(Palette::GREEN)));
            }
            CommandStatus::Exited(Some(code)) => {
                header_spans.push(Span::styled(
                    format!("  ✗ {code}"),
                    Style::default().fg(Palette::RED),
                ));
            }
            CommandStatus::Exited(None) => {}
            CommandStatus::Cancelled => {
                header_spans.push(Span::styled(
                    "  ■ stopped",
                    Style::default().fg(Palette::YELLOW),
                ));
            }
        }
        lines.push(Line::from(header_spans));

        for raw_line in &block.lines {
            wrap_styled_line(raw_line, max_w, &mut lines);
        }
        lines.push(Line::default());
    }

    app.shell.render_cache = Some(ShellRenderCache {
        width,
        compact,
        revision: app.shell.revision,
        block_count,
        block_lines_sum,
        spinner_idx,
        repo_name: app.repo_status.repo_name.clone(),
        branch_display,
        in_repo: app.repo_status.in_repo,
        lines,
    });
}

fn render_shell_stream(frame: &mut Frame, area: Rect, app: &mut App, profile: LayoutProfile) {
    app.layout_rects.workspace_body = area;

    let view_h = area.height as usize;
    let can_show_sb = area.width >= 12 && area.height >= 2;
    let prev_overflow = app.shell.total_rendered_lines > view_h && can_show_sb;
    let mut content_w = if prev_overflow {
        area.width - 1
    } else {
        area.width
    };

    ensure_shell_render_cache(app, content_w, profile);
    let mut total = app.shell.render_cache.as_ref().map_or(0, |c| c.lines.len());
    if total > view_h && can_show_sb && content_w == area.width {
        content_w = area.width - 1;
        ensure_shell_render_cache(app, content_w, profile);
        total = app.shell.render_cache.as_ref().map_or(0, |c| c.lines.len());
    }

    app.shell.total_rendered_lines = total;
    app.shell.viewport_height = view_h;

    let max_scroll = total.saturating_sub(view_h);
    if app.shell.auto_follow {
        app.shell.scroll_offset = max_scroll;
    } else {
        app.shell.scroll_offset = app.shell.scroll_offset.min(max_scroll);
    }

    let show_sb = total > view_h && can_show_sb;
    let content_area = if show_sb {
        Rect {
            width: area.width - 1,
            ..area
        }
    } else {
        area
    };

    if let Some(cache) = &app.shell.render_cache {
        let start = app.shell.scroll_offset.min(cache.lines.len());
        let end = (start + view_h).min(cache.lines.len());
        let visible = cache.lines[start..end].to_vec();
        frame.render_widget(Paragraph::new(visible), content_area);
    }

    if show_sb {
        let sb_area = Rect {
            x: area.x + area.width - 1,
            y: area.y,
            width: 1,
            height: area.height,
        };
        render_scrollbar(
            frame,
            sb_area,
            app.shell.scroll_offset,
            view_h,
            total,
            app.focus == FocusTarget::Workspace,
            &mut app.layout_rects,
        );
    } else {
        app.layout_rects.scrollbar = None;
        app.layout_rects.scroll_thumb_y = None;
    }
}

fn render_interactive_workspace(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    profile: LayoutProfile,
) {
    let focused = app.focus == FocusTarget::Workspace;
    let border_style = if focused {
        Style::default().fg(Palette::BORDER_ACTIVE)
    } else {
        Style::default().fg(Palette::BORDER_DIM)
    };

    let inner = if profile.is_compact() {
        let block = Block::default()
            .borders(Borders::TOP)
            .border_style(border_style);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        inner
    } else {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(border_style);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        inner
    };

    if inner.width == 0 || inner.height < 2 {
        return;
    }

    let header_h = 1u16;
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(header_h), Constraint::Min(1)])
        .split(inner);

    let header_area = chunks[0];
    let body_area = chunks[1];
    app.layout_rects.workspace_body = body_area;

    render_interactive_header(frame, header_area, app, profile);

    let body_h = body_area.height as usize;
    let can_show_sb = body_area.width >= 12 && body_area.height >= 2;
    let show_sb_hint = can_show_sb
        && match &app.workspace_mode {
            WorkspaceMode::Interactive(stack) => match stack.last() {
                Some(ViewFrame::Commits(s)) => s.commits.len() > body_h,
                Some(ViewFrame::Tree(s)) => s.rows.len() > body_h,
                Some(ViewFrame::CommitFiles(s)) => s.files.len() > body_h,
                Some(ViewFrame::WorkingChanges(_)) => {
                    working_changes_display_row_count(&app.repo_status.changes) > body_h
                }
                Some(ViewFrame::Explore(s)) => s.rows.len() > body_h,
                Some(ViewFrame::FileDiff(s)) => match s.view_mode {
                    FileViewMode::Diff => {
                        s.total_lines > body_h
                            || (s.diff_cache.is_none()
                                && s.document.as_ref().is_some_and(|d| {
                                    d.hunks.iter().map(|h| h.lines.len() + 1).sum::<usize>()
                                        > body_h
                                }))
                    }
                    FileViewMode::Editor => {
                        s.editor_total_lines > body_h
                            || (s.editor_cache.is_none()
                                && s.editor_doc
                                    .as_ref()
                                    .is_some_and(|d| d.lines.len() > body_h))
                    }
                },
                None => false,
            },
            WorkspaceMode::ShellStream => false,
        };

    let content_area = if show_sb_hint {
        Rect {
            width: body_area.width - 1,
            ..body_area
        }
    } else {
        body_area
    };

    let WorkspaceMode::Interactive(mut stack) =
        std::mem::replace(&mut app.workspace_mode, WorkspaceMode::ShellStream)
    else {
        return;
    };

    let mut scroll_info: Option<(usize, usize)> = None;
    if let Some(top) = stack.last_mut() {
        match top {
            ViewFrame::Commits(state) => {
                views::commits::render(frame, content_area, state, app, profile);
                scroll_info = Some((state.scroll_offset, state.commits.len()));
            }
            ViewFrame::Tree(state) => {
                views::tree::render(frame, content_area, state, app, profile);
                scroll_info = Some((state.scroll_offset, state.rows.len()));
            }
            ViewFrame::CommitFiles(state) => {
                views::files::render_commit_files(frame, content_area, state, app, profile);
                scroll_info = Some((state.scroll_offset, state.files.len()));
            }
            ViewFrame::WorkingChanges(state) => {
                views::files::render_working_changes(frame, content_area, state, app, profile);
                scroll_info = Some((state.scroll_offset, state.total_display_rows));
            }
            ViewFrame::Explore(state) => {
                views::explore::render(frame, content_area, state, app, profile);
                scroll_info = Some((state.scroll_offset, state.rows.len()));
            }
            ViewFrame::FileDiff(state) => {
                views::diff::render(frame, content_area, state, profile);
                scroll_info = Some(match state.view_mode {
                    FileViewMode::Diff => (state.scroll_offset, state.total_lines),
                    FileViewMode::Editor => (state.editor_scroll_offset, state.editor_total_lines),
                });
            }
        }
    }

    if show_sb_hint
        && let Some((offset, total)) = scroll_info
        && total > body_h
    {
        let sb_area = Rect {
            x: body_area.x + body_area.width - 1,
            y: body_area.y,
            width: 1,
            height: body_area.height,
        };
        render_scrollbar(
            frame,
            sb_area,
            offset,
            body_h,
            total,
            focused,
            &mut app.layout_rects,
        );
    } else {
        app.layout_rects.scrollbar = None;
        app.layout_rects.scroll_thumb_y = None;
    }

    app.workspace_mode = WorkspaceMode::Interactive(stack);
}

fn render_scrollbar(
    frame: &mut Frame,
    area: Rect,
    offset: usize,
    view_h: usize,
    total: usize,
    focused: bool,
    layout_rects: &mut LayoutRects,
) {
    if area.width == 0 || area.height == 0 || total <= view_h || view_h == 0 {
        layout_rects.scrollbar = None;
        layout_rects.scroll_thumb_y = None;
        return;
    }

    let sb_h = area.height as usize;
    let thumb_h = ((view_h * sb_h) / total).clamp(1, sb_h);
    let max_scroll = total.saturating_sub(view_h);
    let track_travel = sb_h.saturating_sub(thumb_h);
    let thumb_top = if max_scroll == 0 || track_travel == 0 {
        0
    } else {
        ((offset.min(max_scroll) * track_travel) + max_scroll / 2) / max_scroll
    };
    let thumb_end = thumb_top + thumb_h;

    let track_style = Style::default().fg(Palette::BORDER_DIM);
    let thumb_style = Style::default().fg(if focused {
        Palette::ACCENT
    } else {
        Palette::SUBTLE
    });

    let mut lines = Vec::with_capacity(sb_h);
    for row in 0..sb_h {
        if row >= thumb_top && row < thumb_end {
            lines.push(Line::from(Span::styled("█", thumb_style)));
        } else {
            lines.push(Line::from(Span::styled("│", track_style)));
        }
    }

    frame.render_widget(Paragraph::new(lines), area);
    layout_rects.scrollbar = Some(area);
    layout_rects.scroll_thumb_y = Some((area.y + thumb_top as u16, area.y + thumb_end as u16));
}

fn render_interactive_header(frame: &mut Frame, area: Rect, app: &mut App, profile: LayoutProfile) {
    let WorkspaceMode::Interactive(stack) = &app.workspace_mode else {
        return;
    };
    let Some(top) = stack.last() else {
        return;
    };

    let back_label = if profile.is_compact() {
        if stack.len() > 1 { " ← " } else { " ✕ " }
    } else if stack.len() > 1 {
        " ← Back "
    } else {
        " ✕ Close "
    };
    let back_w = back_label.width() as u16;
    app.layout_rects.back_button = Some(Rect {
        x: area.x,
        y: area.y,
        width: back_w.min(area.width),
        height: 1,
    });

    let mode_label = match top {
        ViewFrame::FileDiff(s) => match s.view_mode {
            FileViewMode::Diff => Some(" Diff "),
            FileViewMode::Editor => Some(" File "),
        },
        _ => None,
    };
    let mode_w = mode_label.map(|l| l.width() as u16).unwrap_or(0);
    if let Some(lbl) = mode_label
        && area.x + back_w + 1 + lbl.width() as u16 <= area.x + area.width
    {
        app.layout_rects.view_mode_button = Some(Rect {
            x: area.x + back_w + 1,
            y: area.y,
            width: mode_w,
            height: 1,
        });
    }

    let next_label = match top {
        ViewFrame::FileDiff(_) => Some(" ↓ "),
        _ => None,
    };
    let next_w = next_label.map(|l| l.width() as u16).unwrap_or(0);
    if let Some(lbl) = next_label {
        let next_x = area.x + back_w + 1 + mode_w + 1;
        if next_x + lbl.width() as u16 <= area.x + area.width {
            app.layout_rects.next_change_button = Some(Rect {
                x: next_x,
                y: area.y,
                width: next_w,
                height: 1,
            });
        }
    }

    let fold_label = match top {
        ViewFrame::Explore(s) => {
            if s.expanded_dirs.is_empty() {
                Some(if profile.is_compact() {
                    " ⊞ "
                } else {
                    " ⊞ All "
                })
            } else {
                Some(if profile.is_compact() {
                    " ⊟ "
                } else {
                    " ⊟ Fold "
                })
            }
        }
        _ => None,
    };
    let fold_w = fold_label.map(|l| l.width() as u16).unwrap_or(0);
    if let Some(lbl) = fold_label {
        let fold_x = area.x + back_w + 1;
        if fold_x + lbl.width() as u16 <= area.x + area.width {
            app.layout_rects.fold_all_button = Some(Rect {
                x: fold_x,
                y: area.y,
                width: fold_w,
                height: 1,
            });
        }
    }

    let (title, hint): (String, &str) = match top {
        ViewFrame::Commits(s) => match &s.file_filter {
            Some(path) => (format!("Log: {path}"), "Enter diff • Esc back"),
            None => ("Commits".to_string(), "Enter files • Esc close"),
        },
        ViewFrame::Tree(_) => ("Commit Tree".to_string(), "Enter files • Esc close"),
        ViewFrame::CommitFiles(s) => (
            format!("Commit {} — {}", s.commit.short_oid, s.commit.subject),
            "Enter diff • v file • e edit • l log • Esc back",
        ),
        ViewFrame::WorkingChanges(_) => (
            "Working Changes".to_string(),
            "Enter diff • v file • e edit • l log • Esc close",
        ),
        ViewFrame::Explore(s) => {
            let label = match &s.display_prefix {
                Some(pfx) => format!("Explore: {pfx} ({})", s.entries.len()),
                None => format!("Explore ({})", s.entries.len()),
            };
            (
                label,
                "Enter view • ←→ fold • c fold all • e edit • Esc close",
            )
        }
        ViewFrame::FileDiff(s) => {
            let wrap_label = if s.effective_wrap(profile) {
                "w unwrap"
            } else {
                "w wrap"
            };
            let stats = match s.view_mode {
                FileViewMode::Diff => s
                    .document
                    .as_ref()
                    .map(|d| format!(" +{} -{}", d.additions, d.deletions))
                    .unwrap_or_default(),
                FileViewMode::Editor => s
                    .editor_doc
                    .as_ref()
                    .map(|d| format!(" {}L +{}", d.lines.len(), d.added_line_count))
                    .unwrap_or_default(),
            };
            let hint_str = if s.view_mode == FileViewMode::Diff {
                if wrap_label == "w unwrap" {
                    "v file • n/p hunk • w unwrap • 2xTap back"
                } else {
                    "v file • n/p hunk • w wrap • 2xTap back"
                }
            } else if wrap_label == "w unwrap" {
                "v diff • n/p add • w unwrap • 2xTap back"
            } else {
                "v diff • n/p add • w wrap • 2xTap back"
            };
            (
                format!("{} ({}){}", s.source.path(), s.source.label(), stats),
                hint_str,
            )
        }
    };

    let bg = Palette::HEADER_BG;
    let total_w = area.width as usize;
    let show_hint = !profile.is_compact() && total_w > 78;
    let hint_w = if show_hint { hint.width() + 3 } else { 0 };
    let left_buttons_w = back_w as usize
        + 1
        + if mode_w > 0 { mode_w as usize + 1 } else { 0 }
        + if next_w > 0 { next_w as usize + 1 } else { 0 }
        + if fold_w > 0 { fold_w as usize + 1 } else { 0 };
    let title_budget = total_w.saturating_sub(left_buttons_w + hint_w);
    let title_clipped = truncate_to_width(&title, title_budget);
    let used = left_buttons_w + title_clipped.width() + hint_w;
    let pad = total_w.saturating_sub(used) + if show_hint { 2 } else { 0 };

    let mut spans = vec![
        Span::styled(
            back_label,
            Style::default()
                .fg(Palette::ACCENT)
                .bg(Palette::SELECTION_BG)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ", Style::default().bg(bg)),
    ];
    if let Some(lbl) = mode_label {
        let pill_fg = if matches!(
            top,
            ViewFrame::FileDiff(s) if s.view_mode == FileViewMode::Editor
        ) {
            Palette::GREEN
        } else {
            Palette::ACCENT_ALT
        };
        spans.push(Span::styled(
            lbl,
            Style::default()
                .fg(pill_fg)
                .bg(Palette::SELECTION_BG)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(" ", Style::default().bg(bg)));
    }
    if let Some(lbl) = next_label {
        spans.push(Span::styled(
            lbl,
            Style::default()
                .fg(Palette::ACCENT)
                .bg(Palette::SELECTION_BG)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(" ", Style::default().bg(bg)));
    }
    if let Some(lbl) = fold_label {
        spans.push(Span::styled(
            lbl,
            Style::default()
                .fg(Palette::ACCENT)
                .bg(Palette::SELECTION_BG)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(" ", Style::default().bg(bg)));
    }
    spans.push(Span::styled(
        title_clipped,
        Style::default()
            .fg(Palette::TEXT)
            .bg(bg)
            .add_modifier(Modifier::BOLD),
    ));
    spans.push(Span::styled(" ".repeat(pad), Style::default().bg(bg)));

    if show_hint {
        spans.push(Span::styled(
            format!("{hint} "),
            Style::default().fg(Palette::MUTED).bg(bg),
        ));
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(bg)),
        area,
    );
}

fn wrap_styled_line(line: &Line<'static>, max_w: usize, out: &mut Vec<Line<'static>>) {
    let total_w = line.width();
    if total_w <= max_w || max_w == 0 {
        out.push(line.clone());
        return;
    }

    // Flatten styled spans cleanly into wrapped lines
    let mut current_spans: Vec<Span<'static>> = Vec::new();
    let mut current_w = 0usize;

    for span in &line.spans {
        let style = span.style;
        let mut remaining = span.content.as_ref();
        while !remaining.is_empty() {
            let space = max_w.saturating_sub(current_w);
            if space == 0 {
                out.push(Line::from(std::mem::take(&mut current_spans)));
                current_w = 0;
                continue;
            }
            let first = take_prefix_by_width(remaining, space);
            if first.is_empty() {
                out.push(Line::from(std::mem::take(&mut current_spans)));
                current_w = 0;
                continue;
            }
            let first_len = first.len();
            current_w += first.width();
            current_spans.push(Span::styled(first.to_string(), style));
            remaining = &remaining[first_len..];
            if !remaining.is_empty() {
                out.push(Line::from(std::mem::take(&mut current_spans)));
                current_w = 0;
            }
        }
    }

    if !current_spans.is_empty() {
        out.push(Line::from(current_spans));
    }
}
