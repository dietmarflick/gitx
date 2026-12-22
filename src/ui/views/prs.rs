use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, PrDetailState, PrListState, ensure_visible};
use crate::theme::{LayoutProfile, Palette, WidthTier, truncate_to_width};

use super::render_center_notice;

pub fn render_list(
    frame: &mut Frame,
    area: Rect,
    state: &mut PrListState,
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
    if state.loading
        && state.prs.is_empty()
        && state.closed_prs.is_empty()
        && state.message.is_none()
    {
        render_center_notice(frame, area, "Loading pull requests...", false);
        return;
    }
    if let Some(msg) = &state.message {
        let is_err = state.error_kind.is_some();
        render_wrapped_notice(frame, area, msg, is_err);
        return;
    }
    let total_prs = state.total_count();
    if total_prs == 0 {
        render_center_notice(
            frame,
            area,
            "No open or recent closed pull requests. Press r to refresh.",
            false,
        );
        return;
    }

    enum DisplayRow<'a> {
        Header(&'static str, usize),
        Item(usize, &'a crate::git::PrEntry, bool),
    }

    let mut display_rows: Vec<DisplayRow<'_>> = Vec::with_capacity(total_prs + 2);
    state.selected = state.selected.min(total_prs - 1);
    let mut selected_display_row = 0usize;

    if !state.prs.is_empty() {
        display_rows.push(DisplayRow::Header("Open", state.prs.len()));
        for (idx, pr) in state.prs.iter().enumerate() {
            if idx == state.selected {
                selected_display_row = display_rows.len();
            }
            display_rows.push(DisplayRow::Item(idx, pr, false));
        }
    }
    if !state.closed_prs.is_empty() {
        display_rows.push(DisplayRow::Header(
            "Closed (last 10)",
            state.closed_prs.len(),
        ));
        for (offset, pr) in state.closed_prs.iter().enumerate() {
            let idx = state.prs.len() + offset;
            if idx == state.selected {
                selected_display_row = display_rows.len();
            }
            display_rows.push(DisplayRow::Item(idx, pr, true));
        }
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
        let (idx, pr, is_closed) = match drow {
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
                continue;
            }
            DisplayRow::Item(idx, pr, is_closed) => (*idx, *pr, *is_closed),
        };
        app.layout_rects.list_rows.push((y, idx));

        let is_sel = idx == state.selected;
        let bg = is_sel.then_some(Palette::SELECTION_BG);
        let mut base = Style::default();
        if let Some(bg_c) = bg {
            base = base.bg(bg_c);
        }

        let marker = if is_sel { "▸ " } else { "  " };
        let mut spans = vec![
            Span::styled(
                marker,
                base.fg(Palette::ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("#{}", pr.number),
                base.fg(if is_closed {
                    Palette::MUTED
                } else {
                    Palette::YELLOW
                })
                .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ", base),
        ];

        if is_closed {
            let label = match pr.state.as_str() {
                "merged" => "[merged] ",
                "completed" => "[completed] ",
                "abandoned" => "[abandoned] ",
                _ => "[closed] ",
            };
            spans.push(Span::styled(
                label,
                base.fg(Palette::MAGENTA).add_modifier(Modifier::BOLD),
            ));
        } else if pr.is_draft {
            spans.push(Span::styled(
                "[draft] ",
                base.fg(Palette::MUTED).add_modifier(Modifier::BOLD),
            ));
        }

        match profile.tier {
            WidthTier::Compact => {
                let used: usize = spans.iter().map(|s| s.content.width()).sum();
                let title = truncate_to_width(&pr.title, total_w.saturating_sub(used));
                spans.push(Span::styled(title, base.fg(Palette::TEXT)));
            }
            WidthTier::Medium => {
                let author = truncate_to_width(&pr.author, 14);
                let used_left: usize = spans.iter().map(|s| s.content.width()).sum();
                let right_reserve = author.width() + 2;
                let title =
                    truncate_to_width(&pr.title, total_w.saturating_sub(used_left + right_reserve));
                spans.push(Span::styled(title, base.fg(Palette::TEXT)));
                let used_now: usize = spans.iter().map(|s| s.content.width()).sum();
                let pad = total_w.saturating_sub(used_now + author.width() + 1);
                spans.push(Span::styled(" ".repeat(pad), base));
                spans.push(Span::styled(format!("{author} "), base.fg(Palette::MUTED)));
            }
            WidthTier::Wide => {
                let branch_pair = format!("{} → {}", pr.source_branch, pr.target_branch);
                let branch_clipped = truncate_to_width(&branch_pair, 32);
                let author = truncate_to_width(&pr.author, 16);
                let right_reserve = branch_clipped.width() + author.width() + 4;
                let used_left: usize = spans.iter().map(|s| s.content.width()).sum();
                let title =
                    truncate_to_width(&pr.title, total_w.saturating_sub(used_left + right_reserve));
                spans.push(Span::styled(title, base.fg(Palette::TEXT)));
                let used_now: usize = spans.iter().map(|s| s.content.width()).sum();
                let pad = total_w.saturating_sub(used_now + right_reserve - 1);
                spans.push(Span::styled(" ".repeat(pad), base));
                spans.push(Span::styled(branch_clipped, base.fg(Palette::ACCENT_ALT)));
                spans.push(Span::styled("  ", base));
                spans.push(Span::styled(format!("{author} "), base.fg(Palette::MUTED)));
            }
        }

        let used_final: usize = spans.iter().map(|s| s.content.width()).sum();
        if used_final < total_w {
            spans.push(Span::styled(" ".repeat(total_w - used_final), base));
        }

        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), area);
}

pub fn render_detail(
    frame: &mut Frame,
    area: Rect,
    state: &mut PrDetailState,
    _profile: LayoutProfile,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let pr = &state.pr;
    let mut lines: Vec<Line<'static>> = Vec::new();

    lines.push(Line::from(vec![
        Span::styled(
            format!("  #{} ", pr.number),
            Style::default()
                .fg(Palette::YELLOW)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            pr.title.clone(),
            Style::default()
                .fg(Palette::TEXT)
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    let state_label = if pr.is_draft {
        "draft"
    } else {
        pr.state.as_str()
    };
    let mut meta = vec![
        Span::styled("  Status: ", Style::default().fg(Palette::MUTED)),
        Span::styled(
            state_label.to_string(),
            Style::default()
                .fg(if pr.is_draft {
                    Palette::MUTED
                } else {
                    Palette::GREEN
                })
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("   Author: ", Style::default().fg(Palette::MUTED)),
        Span::styled(pr.author.clone(), Style::default().fg(Palette::TEXT)),
    ];
    if let Some(decision) = &pr.review_decision {
        meta.push(Span::styled(
            "   Review: ",
            Style::default().fg(Palette::MUTED),
        ));
        meta.push(Span::styled(
            decision.clone(),
            Style::default().fg(Palette::ACCENT_ALT),
        ));
    }
    lines.push(Line::from(meta));

    lines.push(Line::from(vec![
        Span::styled("  Branches: ", Style::default().fg(Palette::MUTED)),
        Span::styled(
            pr.source_branch.clone(),
            Style::default().fg(Palette::ACCENT_ALT),
        ),
        Span::styled(" → ", Style::default().fg(Palette::MUTED)),
        Span::styled(
            pr.target_branch.clone(),
            Style::default().fg(Palette::GREEN),
        ),
    ]));

    if !pr.updated_at.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("  Updated: ", Style::default().fg(Palette::MUTED)),
            Span::styled(pr.updated_at.clone(), Style::default().fg(Palette::TEXT)),
        ]));
    }

    if !pr.url.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("  Web URL: ", Style::default().fg(Palette::MUTED)),
            Span::styled(
                pr.url.clone(),
                Style::default()
                    .fg(Palette::ACCENT)
                    .add_modifier(Modifier::UNDERLINED),
            ),
            Span::styled("  (press o to open)", Style::default().fg(Palette::SUBTLE)),
        ]));
    }

    lines.push(Line::from(Span::styled(
        "  ".to_string() + &"─".repeat((area.width as usize).saturating_sub(4)),
        Style::default().fg(Palette::BORDER_DIM),
    )));

    if pr.body.trim().is_empty() {
        lines.push(Line::from(Span::styled(
            "  No description provided.",
            Style::default().fg(Palette::MUTED),
        )));
    } else {
        for body_line in pr.body.lines() {
            lines.push(Line::from(Span::styled(
                format!("  {body_line}"),
                Style::default().fg(Palette::TEXT),
            )));
        }
    }

    let max_scroll = lines.len().saturating_sub(area.height as usize);
    state.scroll_offset = state.scroll_offset.min(max_scroll);

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((state.scroll_offset as u16, 0)),
        area,
    );
}

fn render_wrapped_notice(frame: &mut Frame, area: Rect, message: &str, is_error: bool) {
    let color = if is_error {
        Palette::RED
    } else {
        Palette::MUTED
    };
    let top_pad = (area.height / 4) as usize;
    let mut lines = vec![Line::default(); top_pad];
    lines.push(Line::from(Span::styled(
        format!("  {message}"),
        Style::default().fg(color),
    )));
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        "  Press r or tap Refresh to try again.",
        Style::default().fg(Palette::SUBTLE),
    )));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}
