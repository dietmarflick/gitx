use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, CommitListState, ensure_visible};
use crate::theme::{LayoutProfile, Palette, WidthTier, truncate_to_width};

use super::{ref_badge_span, render_center_notice};

pub fn render(
    frame: &mut Frame,
    area: Rect,
    state: &mut CommitListState,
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
    if state.loading && state.commits.is_empty() {
        render_center_notice(frame, area, "Loading commits...", false);
        return;
    }
    if state.commits.is_empty() {
        let msg = if app.repo_status.is_unborn {
            "No commits yet on this unborn branch."
        } else {
            "No commits found."
        };
        render_center_notice(frame, area, msg, false);
        return;
    }

    let body_h = area.height as usize;
    state.selected = state.selected.min(state.commits.len() - 1);
    ensure_visible(state.selected, &mut state.scroll_offset, body_h);

    let total_w = area.width as usize;
    let mut lines = Vec::with_capacity(body_h);

    for (row_offset, (idx, commit)) in state
        .commits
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
        let mut spans = vec![
            Span::styled(
                marker,
                base.fg(Palette::ACCENT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                commit.short_oid.clone(),
                base.fg(Palette::YELLOW).add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ", base),
        ];

        match profile.tier {
            WidthTier::Compact => {
                if let Some(first_ref) = commit.refs.first() {
                    let badge_txt = truncate_to_width(&first_ref.label, 10);
                    let mut badge = first_ref.clone();
                    badge.label = badge_txt;
                    spans.push(ref_badge_span(&badge, bg));
                    spans.push(Span::styled(" ", base));
                }
                let used: usize = spans.iter().map(|s| s.content.width()).sum();
                let subj = truncate_to_width(&commit.subject, total_w.saturating_sub(used));
                spans.push(Span::styled(subj, base.fg(Palette::TEXT)));
            }
            WidthTier::Medium => {
                for badge in commit.refs.iter().take(2) {
                    spans.push(ref_badge_span(badge, bg));
                    spans.push(Span::styled(" ", base));
                }
                let age = truncate_to_width(&commit.relative_date, 14);
                let used_left: usize = spans.iter().map(|s| s.content.width()).sum();
                let right_reserve = age.width() + 2;
                let subj_budget = total_w.saturating_sub(used_left + right_reserve);
                let subj = truncate_to_width(&commit.subject, subj_budget);
                spans.push(Span::styled(subj, base.fg(Palette::TEXT)));

                let used_now: usize = spans.iter().map(|s| s.content.width()).sum();
                let pad = total_w.saturating_sub(used_now + age.width() + 1);
                spans.push(Span::styled(" ".repeat(pad), base));
                spans.push(Span::styled(format!("{age} "), base.fg(Palette::MUTED)));
            }
            WidthTier::Wide => {
                for badge in commit.refs.iter().take(3) {
                    spans.push(ref_badge_span(badge, bg));
                    spans.push(Span::styled(" ", base));
                }
                let author = truncate_to_width(&commit.author, 18);
                let age = truncate_to_width(&commit.relative_date, 16);
                let right_meta = format!("{author}  {age} ");
                let used_left: usize = spans.iter().map(|s| s.content.width()).sum();
                let subj_budget = total_w.saturating_sub(used_left + right_meta.width() + 1);
                let subj = truncate_to_width(&commit.subject, subj_budget);
                spans.push(Span::styled(subj, base.fg(Palette::TEXT)));

                let used_now: usize = spans.iter().map(|s| s.content.width()).sum();
                let pad = total_w.saturating_sub(used_now + right_meta.width());
                spans.push(Span::styled(" ".repeat(pad), base));
                spans.push(Span::styled(
                    format!("{author}  "),
                    base.fg(Palette::SUBTLE),
                ));
                spans.push(Span::styled(format!("{age} "), base.fg(Palette::MUTED)));
            }
        }

        let final_used: usize = spans.iter().map(|s| s.content.width()).sum();
        if final_used < total_w {
            spans.push(Span::styled(" ".repeat(total_w - final_used), base));
        }

        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), area);
}
