use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::{
    App, CommandStatus, FileViewMode, FocusTarget, ShellRenderCache, ViewFrame, WorkspaceMode,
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

fn render_shell_stream(frame: &mut Frame, area: Rect, app: &mut App, profile: LayoutProfile) {
    app.layout_rects.workspace_body = area;

    let max_w = area.width.max(1) as usize;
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
        c.width == area.width
            && c.compact == compact
            && c.revision == app.shell.revision
            && c.block_count == block_count
            && c.block_lines_sum == block_lines_sum
            && c.spinner_idx == spinner_idx
            && c.in_repo == app.repo_status.in_repo
            && c.repo_name == app.repo_status.repo_name
            && c.branch_display == branch_display
    });

    if !cache_valid {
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
            width: area.width,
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

    let total = app.shell.render_cache.as_ref().map_or(0, |c| c.lines.len());
    let view_h = area.height as usize;
    app.shell.total_rendered_lines = total;
    app.shell.viewport_height = view_h;

    let max_scroll = total.saturating_sub(view_h);
    if app.shell.auto_follow {
        app.shell.scroll_offset = max_scroll;
    } else {
        app.shell.scroll_offset = app.shell.scroll_offset.min(max_scroll);
    }

    if let Some(cache) = &app.shell.render_cache {
        let start = app.shell.scroll_offset.min(cache.lines.len());
        let end = (start + view_h).min(cache.lines.len());
        let visible = cache.lines[start..end].to_vec();
        frame.render_widget(Paragraph::new(visible), area);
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

    let WorkspaceMode::Interactive(mut stack) =
        std::mem::replace(&mut app.workspace_mode, WorkspaceMode::ShellStream)
    else {
        return;
    };

    if let Some(top) = stack.last_mut() {
        match top {
            ViewFrame::Commits(state) => {
                views::commits::render(frame, body_area, state, app, profile);
            }
            ViewFrame::Tree(state) => {
                views::tree::render(frame, body_area, state, app, profile);
            }
            ViewFrame::CommitFiles(state) => {
                views::files::render_commit_files(frame, body_area, state, app, profile);
            }
            ViewFrame::WorkingChanges(state) => {
                views::files::render_working_changes(frame, body_area, state, app, profile);
            }
            ViewFrame::Explore(state) => {
                views::explore::render(frame, body_area, state, app, profile);
            }
            ViewFrame::Branches(state) => {
                views::branches::render(frame, body_area, state, app, profile);
            }
            ViewFrame::Prs(state) => {
                views::prs::render_list(frame, body_area, state, app, profile);
            }
            ViewFrame::PrDetail(state) => {
                views::prs::render_detail(frame, body_area, state, profile);
            }
            ViewFrame::FileDiff(state) => {
                views::diff::render(frame, body_area, state, profile);
            }
        }
    }

    app.workspace_mode = WorkspaceMode::Interactive(stack);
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

    let refresh_label = match top {
        ViewFrame::Prs(_) => Some(if profile.is_compact() {
            " ↻ "
        } else {
            " ↻ Refresh "
        }),
        _ => None,
    };
    let refresh_w = refresh_label.map(|l| l.width() as u16).unwrap_or(0);
    if let Some(lbl) = refresh_label {
        let rx = area.x + back_w + 1;
        if rx + lbl.width() as u16 <= area.x + area.width {
            app.layout_rects.pr_refresh_button = Some(Rect {
                x: rx,
                y: area.y,
                width: refresh_w,
                height: 1,
            });
        }
    }

    let open_label = match top {
        ViewFrame::PrDetail(s) if !s.pr.url.is_empty() => Some(if profile.is_compact() {
            " ↗ "
        } else {
            " ↗ Open "
        }),
        _ => None,
    };
    let open_w = open_label.map(|l| l.width() as u16).unwrap_or(0);
    if let Some(lbl) = open_label {
        let ox = area.x + back_w + 1;
        if ox + lbl.width() as u16 <= area.x + area.width {
            app.layout_rects.pr_open_button = Some(Rect {
                x: ox,
                y: area.y,
                width: open_w,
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
            let scope = if let Some(child) = &s.active_child_repo {
                format!("{} / {child}", app.root_name())
            } else if let Some(pfx) = &s.display_prefix {
                pfx.clone()
            } else {
                String::new()
            };
            let label = if scope.is_empty() {
                format!("Explore ({})", s.entries.len())
            } else {
                format!("Explore: {scope} ({})", s.entries.len())
            };
            let hint = if !s.child_repos.is_empty() {
                "o open repo • Enter view • ←→ fold • c fold all • Esc close"
            } else if s.active_child_repo.is_some() {
                "Enter view • ←→ fold • c fold all • /root back • Esc close"
            } else {
                "Enter view • ←→ fold • c fold all • e edit • Esc close"
            };
            (label, hint)
        }
        ViewFrame::Branches(s) => {
            let label = if s.action_in_flight {
                "Branches (working...)".to_string()
            } else {
                format!("Branches ({})", s.branches.len())
            };
            let hint_str = if app.repo_status.can_switch_or_sync().is_ok() {
                "Enter switch • f fetch • p pull • Esc close"
            } else {
                "clean tree required • Esc close"
            };
            (label, hint_str)
        }
        ViewFrame::Prs(s) => {
            let prov = s
                .provider
                .map(|p| format!(" — {}", p.label()))
                .unwrap_or_default();
            let label = if s.loading {
                format!("Pull Requests{prov} (loading...)")
            } else {
                format!("Pull Requests{prov} ({})", s.prs.len())
            };
            (label, "Enter details • r refresh • o open • Esc close")
        }
        ViewFrame::PrDetail(s) => (
            format!("PR #{} — {}", s.pr.number, s.pr.title),
            "o open web • ↑↓ scroll • Esc back",
        ),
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
        + if fold_w > 0 { fold_w as usize + 1 } else { 0 }
        + if refresh_w > 0 {
            refresh_w as usize + 1
        } else {
            0
        }
        + if open_w > 0 { open_w as usize + 1 } else { 0 };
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
    if let Some(lbl) = refresh_label {
        spans.push(Span::styled(
            lbl,
            Style::default()
                .fg(Palette::ACCENT)
                .bg(Palette::SELECTION_BG)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(" ", Style::default().bg(bg)));
    }
    if let Some(lbl) = open_label {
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
