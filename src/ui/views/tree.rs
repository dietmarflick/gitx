use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, CommitTreeState, ensure_visible};
use crate::theme::{LayoutProfile, Palette, WidthTier, truncate_to_width};

use super::{ref_badge_span, render_center_notice};

pub fn render(
    frame: &mut Frame,
    area: Rect,
    state: &mut CommitTreeState,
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
    if state.loading && state.rows.is_empty() {
        render_center_notice(frame, area, "Loading commit graph...", false);
        return;
    }
    if state.rows.is_empty() {
        let msg = if app.repo_status.is_unborn {
            "No commits yet on this unborn branch."
        } else {
            "No commit graph history."
        };
        render_center_notice(frame, area, msg, false);
        return;
    }

    let body_h = area.height as usize;
    state.selected = state.selected.min(state.rows.len() - 1);
    ensure_visible(state.selected, &mut state.scroll_offset, body_h);

    let total_w = area.width as usize;
    let max_graph_cols = match profile.tier {
        WidthTier::Compact => (total_w / 3).max(4),
        WidthTier::Medium => (total_w / 3).max(8),
        WidthTier::Wide => (total_w / 3).max(16),
    };

    let mut lines = Vec::with_capacity(body_h);

    for (row_offset, (idx, row)) in state
        .rows
        .iter()
        .enumerate()
        .skip(state.scroll_offset)
        .take(body_h)
        .enumerate()
    {
        let y = area.y + row_offset as u16;
        if row.commit.is_some() {
            app.layout_rects.list_rows.push((y, idx));
        }

        let is_sel = idx == state.selected && row.commit.is_some();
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
        let mut spans = vec![Span::styled(
            marker,
            base.fg(Palette::ACCENT).add_modifier(Modifier::BOLD),
        )];

        for cell in row.graph.iter().take(max_graph_cols) {
            let color = Palette::lane_color(cell.lane);
            spans.push(Span::styled(
                cell.glyph().to_string(),
                base.fg(color).add_modifier(Modifier::BOLD),
            ));
        }

        if let Some(commit) = &row.commit {
            spans.push(Span::styled(" ", base));
            spans.push(Span::styled(
                commit.short_oid.clone(),
                base.fg(Palette::YELLOW),
            ));
            spans.push(Span::styled(" ", base));

            let ref_cap = match profile.tier {
                WidthTier::Compact => 1,
                WidthTier::Medium => 2,
                WidthTier::Wide => 3,
            };
            for badge in commit.refs.iter().take(ref_cap) {
                let mut b = badge.clone();
                if profile.is_compact() {
                    b.label = truncate_to_width(&b.label, 10);
                }
                spans.push(ref_badge_span(&b, bg));
                spans.push(Span::styled(" ", base));
            }

            let right_meta = if profile.tier == WidthTier::Wide {
                format!(" {} ", truncate_to_width(&commit.relative_date, 14))
            } else {
                String::new()
            };

            let used: usize = spans.iter().map(|s| s.content.width()).sum();
            let subj_budget = total_w.saturating_sub(used + right_meta.width());
            let subj = truncate_to_width(&commit.subject, subj_budget);
            spans.push(Span::styled(subj, base.fg(Palette::TEXT)));

            if !right_meta.is_empty() {
                let used_now: usize = spans.iter().map(|s| s.content.width()).sum();
                let pad = total_w.saturating_sub(used_now + right_meta.width());
                spans.push(Span::styled(" ".repeat(pad), base));
                spans.push(Span::styled(right_meta, base.fg(Palette::MUTED)));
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
