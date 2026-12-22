use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, BranchListState, ensure_visible};
use crate::theme::{LayoutProfile, Palette, WidthTier, truncate_to_width};

use super::render_center_notice;

pub fn render(
    frame: &mut Frame,
    area: Rect,
    state: &mut BranchListState,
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
    if let Some(err) = &state.error {
        render_center_notice(frame, area, err, true);
        return;
    }
    if state.loading && state.branches.is_empty() {
        render_center_notice(frame, area, "Loading branches...", false);
        return;
    }
    if state.branches.is_empty() {
        render_center_notice(frame, area, "No branches found.", false);
        return;
    }

    let blocked = app.repo_status.can_switch_or_sync().err();
    let mut y_offset = 0u16;
    if let Some(reason) = &blocked
        && area.height >= 2
    {
        let banner_area = Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: 1,
        };
        let text = truncate_to_width(
            &format!(" ! {reason} "),
            area.width as usize,
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                text,
                Style::default()
                    .fg(Palette::YELLOW)
                    .bg(Palette::STATUS_BG)
                    .add_modifier(Modifier::BOLD),
            ))),
            banner_area,
        );
        y_offset = 1;
    }

    let list_area = Rect {
        x: area.x,
        y: area.y + y_offset,
        width: area.width,
        height: area.height.saturating_sub(y_offset),
    };
    if list_area.height == 0 {
        return;
    }

    enum DisplayRow {
        Header(&'static str, usize),
        Item(usize),
    }

    let local_count = state
        .branches
        .iter()
        .filter(|b| !b.is_remote && !b.is_tag)
        .count();
    let remote_count = state.branches.iter().filter(|b| b.is_remote).count();
    let tag_count = state.branches.iter().filter(|b| b.is_tag).count();
    let mut display_rows = Vec::with_capacity(state.branches.len() + 3);
    let mut prev_section: Option<u8> = None;
    let mut selected_display_row = 0usize;

    state.selected = state.selected.min(state.branches.len() - 1);
    for (idx, br) in state.branches.iter().enumerate() {
        let section = if br.is_tag {
            2
        } else if br.is_remote {
            1
        } else {
            0
        };
        if prev_section != Some(section) {
            match section {
                0 => display_rows.push(DisplayRow::Header("Local Branches", local_count)),
                1 => display_rows.push(DisplayRow::Header("Remote Branches", remote_count)),
                _ => display_rows.push(DisplayRow::Header("Tags", tag_count)),
            }
            prev_section = Some(section);
        }
        if idx == state.selected {
            selected_display_row = display_rows.len();
        }
        display_rows.push(DisplayRow::Item(idx));
    }

    let body_h = list_area.height as usize;
    ensure_visible(selected_display_row, &mut state.scroll_offset, body_h);

    let total_w = list_area.width as usize;
    let mut lines = Vec::with_capacity(body_h);

    for (row_offset, drow) in display_rows
        .iter()
        .skip(state.scroll_offset)
        .take(body_h)
        .enumerate()
    {
        let y = list_area.y + row_offset as u16;
        match drow {
            DisplayRow::Header(label, count) => {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {label} "),
                        Style::default()
                            .fg(Palette::ACCENT)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format!("({count})"), Style::default().fg(Palette::MUTED)),
                ]));
            }
            DisplayRow::Item(idx) => {
                app.layout_rects.list_rows.push((y, *idx));
                let br = &state.branches[*idx];
                let is_sel = *idx == state.selected;
                let bg = is_sel.then_some(Palette::SELECTION_BG);
                let mut base = Style::default();
                if let Some(bg_c) = bg {
                    base = base.bg(bg_c);
                }

                let marker = if is_sel { "▸ " } else { "  " };
                let current_dot = if br.is_current { "● " } else { "  " };
                let name_color = if br.is_current {
                    Palette::GREEN
                } else if br.is_tag {
                    Palette::YELLOW
                } else if br.is_remote {
                    Palette::MAGENTA
                } else {
                    Palette::TEXT
                };
                let mut name_style = base.fg(name_color);
                if br.is_current || is_sel {
                    name_style = name_style.add_modifier(Modifier::BOLD);
                }

                let mut spans = vec![
                    Span::styled(
                        marker,
                        base.fg(Palette::ACCENT).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(current_dot, base.fg(Palette::GREEN)),
                    Span::styled(
                        truncate_to_width(
                            &br.name,
                            match profile.tier {
                                WidthTier::Compact => total_w.saturating_sub(12),
                                WidthTier::Medium => 30,
                                WidthTier::Wide => 38,
                            },
                        ),
                        name_style,
                    ),
                ];

                if br.ahead > 0 || br.behind > 0 {
                    let mut ab = String::from(" ");
                    if br.ahead > 0 {
                        ab.push_str(&format!("↑{}", br.ahead));
                    }
                    if br.behind > 0 {
                        ab.push_str(&format!("↓{}", br.behind));
                    }
                    spans.push(Span::styled(ab, base.fg(Palette::ACCENT_ALT)));
                }

                if profile.tier != WidthTier::Compact {
                    spans.push(Span::styled(
                        format!(" {}", br.short_oid),
                        base.fg(Palette::YELLOW),
                    ));
                    let age = truncate_to_width(&br.relative_date, 14);
                    let used_left: usize = spans.iter().map(|s| s.content.width()).sum();
                    if profile.tier == WidthTier::Wide && !br.subject.is_empty() {
                        let right_reserve = age.width() + 3;
                        let subj_budget = total_w.saturating_sub(used_left + right_reserve + 1);
                        if subj_budget > 6 {
                            spans.push(Span::styled("  ", base));
                            spans.push(Span::styled(
                                truncate_to_width(&br.subject, subj_budget),
                                base.fg(Palette::MUTED),
                            ));
                        }
                    }
                    let used_now: usize = spans.iter().map(|s| s.content.width()).sum();
                    let pad = total_w.saturating_sub(used_now + age.width() + 1);
                    if pad > 0 {
                        spans.push(Span::styled(" ".repeat(pad), base));
                    }
                    spans.push(Span::styled(format!("{age} "), base.fg(Palette::SUBTLE)));
                } else {
                    let used_now: usize = spans.iter().map(|s| s.content.width()).sum();
                    if used_now < total_w {
                        spans.push(Span::styled(" ".repeat(total_w - used_now), base));
                    }
                }

                lines.push(Line::from(spans));
            }
        }
    }

    frame.render_widget(Paragraph::new(lines), list_area);
}
