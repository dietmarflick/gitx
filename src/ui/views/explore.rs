use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, ExploreState, ensure_visible};
use crate::explore::{ExploreRow, ExploreStatus};
use crate::theme::{LayoutProfile, Palette, truncate_to_width};

use super::render_center_notice;

pub fn render(
    frame: &mut Frame,
    area: Rect,
    state: &mut ExploreState,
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
        render_center_notice(frame, area, "Scanning folder files...", false);
        return;
    }
    if state.rows.is_empty() {
        render_center_notice(frame, area, "No files found in this folder.", false);
        return;
    }

    let body_h = area.height as usize;
    state.selected = state.selected.min(state.rows.len() - 1);
    ensure_visible(state.selected, &mut state.scroll_offset, body_h);

    let total_w = area.width as usize;
    let compact = profile.is_compact();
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
        let mut spans = vec![Span::styled(
            marker,
            base.fg(Palette::ACCENT).add_modifier(Modifier::BOLD),
        )];

        // Tree indentation & branch connectors
        let prefix = build_tree_prefix(row, compact);
        if !prefix.is_empty() {
            spans.push(Span::styled(prefix, base.fg(Palette::MUTED)));
        }

        let name_color = explore_item_color(row.status, row.is_dir);
        let mut name_style = base.fg(name_color);
        if row.is_dir {
            name_style = name_style.add_modifier(Modifier::BOLD);
        }

        let icon = if row.is_dir {
            if row.is_expanded { "▾ " } else { "▸ " }
        } else if compact {
            ""
        } else {
            "· "
        };

        let is_child_repo = row.is_dir && row.depth == 0 && state.child_repos.contains(&row.name);
        let badge = if row.is_dir {
            if is_child_repo {
                if compact { " git" } else { " [git] " }
            } else if row.status != ExploreStatus::Clean {
                " • "
            } else {
                ""
            }
        } else if let Some(b) = row.status.badge() {
            if compact {
                // Single-char indicator on narrow screens
                match b {
                    "M" => " M",
                    "D" => " D",
                    "A" => " A",
                    "?" => " ?",
                    "U" => " U",
                    _ => "",
                }
            } else {
                match b {
                    "M" => "  M ",
                    "D" => "  D ",
                    "A" => "  A ",
                    "?" => "  ? ",
                    "U" => "  U ",
                    _ => "",
                }
            }
        } else {
            ""
        };

        if !icon.is_empty() {
            spans.push(Span::styled(
                icon,
                base.fg(if row.is_dir {
                    name_color
                } else {
                    Palette::MUTED
                }),
            ));
        }

        let used_left: usize = spans.iter().map(|s| s.content.width()).sum();
        let name_budget = total_w.saturating_sub(used_left + badge.width());
        let display_name = if row.is_dir && !compact {
            format!("{}/", row.name)
        } else {
            row.name.clone()
        };
        let clipped_name = truncate_to_width(&display_name, name_budget);
        spans.push(Span::styled(clipped_name, name_style));

        let used_now: usize = spans.iter().map(|s| s.content.width()).sum();
        let pad = total_w.saturating_sub(used_now + badge.width());
        if pad > 0 {
            spans.push(Span::styled(" ".repeat(pad), base));
        }
        if !badge.is_empty() {
            let badge_color = if is_child_repo {
                Palette::GREEN
            } else {
                name_color
            };
            spans.push(Span::styled(
                badge,
                base.fg(badge_color).add_modifier(Modifier::BOLD),
            ));
        }

        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), area);
}

fn build_tree_prefix(row: &ExploreRow, compact: bool) -> String {
    if row.depth == 0 {
        return String::new();
    }
    let mut s = String::new();
    if compact {
        for &has_next in &row.ancestor_has_next {
            s.push(if has_next { '│' } else { ' ' });
        }
        s.push(if row.is_last_sibling { '└' } else { '├' });
    } else {
        for &has_next in &row.ancestor_has_next {
            s.push_str(if has_next { "│ " } else { "  " });
        }
        s.push_str(if row.is_last_sibling {
            "└─"
        } else {
            "├─"
        });
    }
    s
}

pub fn explore_item_color(status: ExploreStatus, is_dir: bool) -> Color {
    match status {
        ExploreStatus::Clean => {
            if is_dir {
                Palette::ACCENT_ALT
            } else {
                Palette::TEXT
            }
        }
        ExploreStatus::Modified => Palette::YELLOW,
        ExploreStatus::Deleted => Palette::RED,
        ExploreStatus::Untracked => Palette::ACCENT,
        ExploreStatus::Added => Palette::GREEN,
        ExploreStatus::Conflicted => Palette::RED,
    }
}
