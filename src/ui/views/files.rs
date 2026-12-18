use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, CommitFilesState, WorkingChangesState, ensure_visible};
use crate::git::WorkingChangeGroup;
use crate::theme::{LayoutProfile, Palette, truncate_to_width};

use super::{render_center_notice, status_color};

pub fn render_working_changes(
    frame: &mut Frame,
    area: Rect,
    state: &mut WorkingChangesState,
    app: &mut App,
    profile: LayoutProfile,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    if !app.repo_status.in_repo {
        render_center_notice(frame, area, "Not inside a Git repository.", true);
        return;
    }
    if app.repo_status.changes.is_empty() {
        render_center_notice(frame, area, "Working tree is clean.", false);
        return;
    }

    let changes = &app.repo_status.changes;
    state.selected = state.selected.min(changes.len() - 1);

    // Build visual rows interleaved with section headers so grouping is crystal clear.
    enum DisplayRow {
        Header(WorkingChangeGroup, usize),
        Item(usize),
    }

    let mut display_rows: Vec<DisplayRow> = Vec::with_capacity(changes.len() + 3);
    let mut prev_group: Option<WorkingChangeGroup> = None;
    let mut selected_display_row = 0usize;

    for (idx, item) in changes.iter().enumerate() {
        if prev_group != Some(item.group) {
            let count = match item.group {
                WorkingChangeGroup::Staged => app.repo_status.staged_count,
                WorkingChangeGroup::Unstaged => {
                    app.repo_status.unstaged_count + app.repo_status.conflicted_count
                }
                WorkingChangeGroup::Untracked => app.repo_status.untracked_count,
            };
            display_rows.push(DisplayRow::Header(item.group, count));
            prev_group = Some(item.group);
        }
        if idx == state.selected {
            selected_display_row = display_rows.len();
        }
        display_rows.push(DisplayRow::Item(idx));
    }

    let body_h = area.height as usize;
    ensure_visible(selected_display_row, &mut state.scroll_offset, body_h);

    let total_w = area.width as usize;
    let mut lines = Vec::with_capacity(body_h);

    for (row_offset, drow) in display_rows
        .iter()
        .skip(state.scroll_offset)
        .take(body_h)
        .enumerate()
    {
        let y = area.y + row_offset as u16;
        match drow {
            DisplayRow::Header(group, count) => {
                let color = match group {
                    WorkingChangeGroup::Staged => Palette::GREEN,
                    WorkingChangeGroup::Unstaged => Palette::YELLOW,
                    WorkingChangeGroup::Untracked => Palette::ACCENT_ALT,
                };
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {} ", group.label()),
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format!("({count})"), Style::default().fg(Palette::MUTED)),
                ]));
            }
            DisplayRow::Item(idx) => {
                app.layout_rects.list_rows.push((y, *idx));
                let item = &changes[*idx];
                let is_sel = *idx == state.selected;
                let bg = if is_sel {
                    Some(Palette::SELECTION_BG)
                } else {
                    None
                };
                let mut base = Style::default();
                if let Some(bg_c) = bg {
                    base = base.bg(bg_c);
                }

                let marker = if is_sel { "▸ " } else { "  " };
                let code = item.status.code();
                let st_col = status_color(item.status);
                let display_path = if let Some(old) = &item.old_path {
                    if profile.is_compact() {
                        item.path.clone()
                    } else {
                        format!("{old} → {}", item.path)
                    }
                } else {
                    item.path.clone()
                };

                let suffix = if item.is_conflicted {
                    " [conflict]"
                } else {
                    ""
                };
                let prefix_w = marker.width() + 2;
                let path_budget = total_w.saturating_sub(prefix_w + suffix.width());
                let clipped_path = truncate_to_width(&display_path, path_budget);

                let mut spans = vec![
                    Span::styled(
                        marker,
                        base.fg(Palette::ACCENT).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{code} "),
                        base.fg(st_col).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(clipped_path, base.fg(Palette::TEXT)),
                ];
                if !suffix.is_empty() {
                    spans.push(Span::styled(
                        suffix,
                        base.fg(Palette::RED).add_modifier(Modifier::BOLD),
                    ));
                }

                let used: usize = spans.iter().map(|s| s.content.width()).sum();
                if used < total_w {
                    spans.push(Span::styled(" ".repeat(total_w - used), base));
                }
                lines.push(Line::from(spans));
            }
        }
    }

    frame.render_widget(Paragraph::new(lines), area);
}

pub fn render_commit_files(
    frame: &mut Frame,
    area: Rect,
    state: &mut CommitFilesState,
    app: &mut App,
    profile: LayoutProfile,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    if let Some(err) = &state.error {
        render_center_notice(frame, area, err, true);
        return;
    }
    if state.loading && state.files.is_empty() {
        render_center_notice(frame, area, "Loading changed files...", false);
        return;
    }
    if state.files.is_empty() {
        render_center_notice(frame, area, "No changed files in this commit.", false);
        return;
    }

    let body_h = area.height as usize;
    state.selected = state.selected.min(state.files.len() - 1);
    ensure_visible(state.selected, &mut state.scroll_offset, body_h);

    let total_w = area.width as usize;
    let mut lines = Vec::with_capacity(body_h);

    for (row_offset, (idx, file)) in state
        .files
        .iter()
        .enumerate()
        .skip(state.scroll_offset)
        .take(body_h)
        .enumerate()
    {
        let y = area.y + row_offset as u16;
        app.layout_rects.list_rows.push((y, idx));

        let is_sel = idx == state.selected;
        let bg = if is_sel {
            Some(Palette::SELECTION_BG)
        } else {
            None
        };
        let mut base = Style::default();
        if let Some(bg_c) = bg {
            base = base.bg(bg_c);
        }

        let marker = if is_sel { "▸ " } else { "  " };
        let st_col = status_color(file.status);

        let stat_text = if file.is_binary {
            " bin ".to_string()
        } else if !profile.is_compact() {
            match (file.additions, file.deletions) {
                (Some(a), Some(d)) => format!(" +{a} -{d} "),
                _ => String::new(),
            }
        } else {
            String::new()
        };

        let display_path = if let Some(old) = &file.old_path {
            if profile.is_compact() {
                file.path.clone()
            } else {
                format!("{old} → {}", file.path)
            }
        } else {
            file.path.clone()
        };

        let prefix_w = marker.width() + 2;
        let path_budget = total_w.saturating_sub(prefix_w + stat_text.width());
        let clipped_path = truncate_to_width(&display_path, path_budget);

        let mut spans = vec![
            Span::styled(
                marker,
                base.fg(Palette::ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{} ", file.status.code()),
                base.fg(st_col).add_modifier(Modifier::BOLD),
            ),
            Span::styled(clipped_path, base.fg(Palette::TEXT)),
        ];

        let used: usize = spans.iter().map(|s| s.content.width()).sum();
        let pad = total_w.saturating_sub(used + stat_text.width());
        if pad > 0 {
            spans.push(Span::styled(" ".repeat(pad), base));
        }

        if !stat_text.is_empty() {
            if file.is_binary {
                spans.push(Span::styled(stat_text, base.fg(Palette::MAGENTA)));
            } else if let (Some(a), Some(d)) = (file.additions, file.deletions) {
                spans.push(Span::styled(format!(" +{a}"), base.fg(Palette::GREEN)));
                spans.push(Span::styled(format!(" -{d} "), base.fg(Palette::RED)));
            }
        }

        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), area);
}
