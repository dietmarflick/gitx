use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, FocusTarget};
use crate::git::RepoOpState;
use crate::theme::{LayoutProfile, Palette, WidthTier, truncate_to_width};

pub fn render_status_bar(frame: &mut Frame, area: Rect, app: &mut App, profile: LayoutProfile) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let bg_style = Style::default().bg(Palette::STATUS_BG);
    let menu_pill = " / ";
    let menu_pill_w = menu_pill.width() as u16;
    let show_menu_pill = area.width >= menu_pill_w + 4;

    let scroll_metrics = app
        .workspace_scroll_metrics()
        .filter(|(_, view_h, total)| *total > *view_h);
    let up_pill = " ▲ ";
    let down_pill = " ▼ ";
    let scroll_pills_w = (up_pill.width() + down_pill.width()) as u16;
    let show_scroll_pills = show_menu_pill && scroll_metrics.is_some() && area.width >= 20;

    let total_w = area.width as usize;
    let reserved_pill_w = if show_menu_pill {
        menu_pill_w as usize
            + if show_scroll_pills {
                scroll_pills_w as usize
            } else {
                0
            }
    } else {
        0
    };
    let content_budget = total_w.saturating_sub(reserved_pill_w);

    if show_menu_pill {
        let menu_x = area.x + area.width - menu_pill_w;
        app.layout_rects.menu_button = Some(Rect {
            x: menu_x,
            y: area.y,
            width: menu_pill_w,
            height: 1,
        });
        if show_scroll_pills {
            let up_w = up_pill.width() as u16;
            let down_w = down_pill.width() as u16;
            let down_x = menu_x - down_w;
            let up_x = down_x - up_w;
            app.layout_rects.scroll_up_button = Some(Rect {
                x: up_x,
                y: area.y,
                width: up_w,
                height: 1,
            });
            app.layout_rects.scroll_down_button = Some(Rect {
                x: down_x,
                y: area.y,
                width: down_w,
                height: 1,
            });
        }
    }

    let st = &app.repo_status;
    let mut left_spans: Vec<Span<'static>> = Vec::new();

    if !st.in_repo {
        left_spans.push(Span::styled(
            " ◌ no git repo ",
            Style::default().fg(Palette::YELLOW).bg(Palette::STATUS_BG),
        ));
        left_spans.push(Span::styled(
            truncate_to_width(&st.repo_name, area.width.saturating_sub(16) as usize),
            Style::default().fg(Palette::MUTED).bg(Palette::STATUS_BG),
        ));
    } else {
        let max_branch = match profile.tier {
            WidthTier::Compact => 14,
            WidthTier::Medium => 24,
            WidthTier::Wide => 36,
        };
        let branch_text = truncate_to_width(&st.branch_display(), max_branch);
        left_spans.push(Span::styled(
            " ⎇ ",
            Style::default()
                .fg(Palette::ACCENT)
                .bg(Palette::STATUS_BG)
                .add_modifier(Modifier::BOLD),
        ));
        left_spans.push(Span::styled(
            branch_text,
            Style::default()
                .fg(Palette::TEXT)
                .bg(Palette::STATUS_BG)
                .add_modifier(Modifier::BOLD),
        ));

        if st.is_unborn {
            left_spans.push(Span::styled(
                " (unborn)",
                Style::default().fg(Palette::YELLOW).bg(Palette::STATUS_BG),
            ));
        }

        match st.op_state {
            RepoOpState::Normal => {}
            RepoOpState::Merging => left_spans.push(Span::styled(
                " MERGING",
                Style::default()
                    .fg(Palette::RED)
                    .bg(Palette::STATUS_BG)
                    .add_modifier(Modifier::BOLD),
            )),
            RepoOpState::Rebasing => left_spans.push(Span::styled(
                " REBASING",
                Style::default()
                    .fg(Palette::YELLOW)
                    .bg(Palette::STATUS_BG)
                    .add_modifier(Modifier::BOLD),
            )),
            RepoOpState::CherryPicking => left_spans.push(Span::styled(
                " CHERRY-PICK",
                Style::default()
                    .fg(Palette::MAGENTA)
                    .bg(Palette::STATUS_BG)
                    .add_modifier(Modifier::BOLD),
            )),
        }

        if st.ahead > 0 || st.behind > 0 {
            let mut ab = String::from(" ");
            if st.ahead > 0 {
                ab.push_str(&format!("↑{}", st.ahead));
            }
            if st.behind > 0 {
                ab.push_str(&format!("↓{}", st.behind));
            }
            left_spans.push(Span::styled(
                ab,
                Style::default()
                    .fg(Palette::ACCENT_ALT)
                    .bg(Palette::STATUS_BG),
            ));
        }

        if st.is_clean() {
            let clean_label = if profile.is_compact() {
                " ✓"
            } else {
                "  ✓ clean"
            };
            left_spans.push(Span::styled(
                clean_label,
                Style::default().fg(Palette::GREEN).bg(Palette::STATUS_BG),
            ));
        } else {
            left_spans.push(Span::styled(" ", bg_style));
            if st.staged_count > 0 {
                left_spans.push(Span::styled(
                    format!("+{}", st.staged_count),
                    Style::default().fg(Palette::GREEN).bg(Palette::STATUS_BG),
                ));
            }
            if st.unstaged_count > 0 {
                left_spans.push(Span::styled(
                    format!(" ~{}", st.unstaged_count),
                    Style::default().fg(Palette::YELLOW).bg(Palette::STATUS_BG),
                ));
            }
            if st.untracked_count > 0 {
                left_spans.push(Span::styled(
                    format!(" ?{}", st.untracked_count),
                    Style::default()
                        .fg(Palette::ACCENT_ALT)
                        .bg(Palette::STATUS_BG),
                ));
            }
            if st.conflicted_count > 0 {
                left_spans.push(Span::styled(
                    format!(" !{}", st.conflicted_count),
                    Style::default()
                        .fg(Palette::RED)
                        .bg(Palette::STATUS_BG)
                        .add_modifier(Modifier::BOLD),
                ));
            }
        }
    }

    if let Some(msg) = &app.status_message {
        left_spans.push(Span::styled(
            format!("  • {msg}"),
            Style::default().fg(Palette::YELLOW).bg(Palette::STATUS_BG),
        ));
    }

    // Right-side contextual hint on Medium/Wide terminals + tappable [ / ] menu button
    let right_hint: String = if profile.is_compact() {
        String::new()
    } else if app.focus == FocusTarget::Prompt {
        "/ commands • ↑↓ history • Ctrl+C quit ".to_string()
    } else {
        "↑↓ move • Enter open • 2xTap/Esc back ".to_string()
    };

    let left_width: usize = left_spans.iter().map(|s| s.content.width()).sum();
    let right_width = right_hint.width();

    if !right_hint.is_empty() && left_width + right_width + 2 <= content_budget {
        let pad = content_budget - left_width - right_width;
        left_spans.push(Span::styled(" ".repeat(pad), bg_style));
        left_spans.push(Span::styled(
            right_hint,
            Style::default().fg(Palette::MUTED).bg(Palette::STATUS_BG),
        ));
    } else if left_width < content_budget {
        left_spans.push(Span::styled(
            " ".repeat(content_budget - left_width),
            bg_style,
        ));
    }

    let left_area = Rect {
        width: content_budget as u16,
        ..area
    };
    frame.render_widget(
        Paragraph::new(Line::from(left_spans)).style(bg_style),
        left_area,
    );

    if show_menu_pill && reserved_pill_w > 0 {
        let mut pill_spans: Vec<Span<'static>> = Vec::new();
        if show_scroll_pills && let Some((offset, view_h, total)) = scroll_metrics {
            let can_up = offset > 0;
            let can_down = offset + view_h < total;
            let up_fg = if can_up {
                Palette::ACCENT
            } else {
                Palette::MUTED
            };
            let down_fg = if can_down {
                Palette::ACCENT
            } else {
                Palette::MUTED
            };
            let mut up_style = Style::default().fg(up_fg).bg(Palette::HEADER_BG);
            if can_up {
                up_style = up_style.add_modifier(Modifier::BOLD);
            }
            let mut down_style = Style::default().fg(down_fg).bg(Palette::HEADER_BG);
            if can_down {
                down_style = down_style.add_modifier(Modifier::BOLD);
            }
            pill_spans.push(Span::styled(up_pill, up_style));
            pill_spans.push(Span::styled(down_pill, down_style));
        }

        let menu_active = app.focus == FocusTarget::Prompt && app.prompt.is_menu_open();
        let pill_fg = if menu_active {
            Palette::TEXT
        } else {
            Palette::ACCENT
        };
        pill_spans.push(Span::styled(
            menu_pill,
            Style::default()
                .fg(pill_fg)
                .bg(Palette::SELECTION_BG)
                .add_modifier(Modifier::BOLD),
        ));

        let pills_area = Rect {
            x: area.x + content_budget as u16,
            y: area.y,
            width: reserved_pill_w as u16,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(Line::from(pill_spans)).style(bg_style),
            pills_area,
        );
    }
}
