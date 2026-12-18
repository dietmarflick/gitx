use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, FocusTarget};
use crate::theme::{LayoutProfile, Palette, truncate_to_width};

pub fn render_prompt(
    frame: &mut Frame,
    area: Rect,
    app: &mut App,
    profile: LayoutProfile,
) -> Option<(u16, u16)> {
    if area.width == 0 || area.height == 0 {
        return None;
    }

    let focused = app.focus == FocusTarget::Prompt;
    let border_style = if focused {
        Style::default().fg(Palette::BORDER_ACTIVE)
    } else {
        Style::default().fg(Palette::BORDER_DIM)
    };

    let inner = if profile.low_height {
        let block = Block::default()
            .borders(Borders::TOP)
            .border_style(border_style);
        let inner = block.inner(area);
        frame.render_widget(block, area);
        inner
    } else if profile.is_compact() {
        let block = Block::default()
            .borders(Borders::TOP | Borders::BOTTOM)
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

    if inner.width < 3 || inner.height == 0 {
        return None;
    }

    let prefix = "❯ ";
    let prefix_w = prefix.width() as u16;
    let text_area = Rect {
        x: inner.x + prefix_w,
        y: inner.y,
        width: inner.width.saturating_sub(prefix_w),
        height: 1,
    };
    app.layout_rects.prompt_text_area = text_area;

    let avail_w = text_area.width as usize;
    let cursor_col = app.prompt.cursor_display_col();
    let scroll_x = if avail_w > 1 && cursor_col >= avail_w {
        cursor_col - avail_w + 1
    } else {
        0
    };
    app.layout_rects.prompt_scroll_x = scroll_x;

    let line = if app.prompt.text.is_empty() {
        let placeholder = if profile.is_compact() {
            "cmd or /"
        } else if focused {
            "Run a shell command or type / for Git views..."
        } else {
            "Click or press / to focus prompt..."
        };
        Line::from(vec![
            Span::styled(
                prefix,
                Style::default()
                    .fg(if focused {
                        Palette::ACCENT
                    } else {
                        Palette::MUTED
                    })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                truncate_to_width(placeholder, avail_w),
                Style::default().fg(Palette::MUTED),
            ),
        ])
    } else {
        let visible_input = slice_display_window(&app.prompt.text, scroll_x, avail_w);
        let text_style = if app.prompt.text.trim_start().starts_with('/') {
            Style::default().fg(Palette::ACCENT)
        } else {
            Style::default().fg(Palette::TEXT)
        };
        Line::from(vec![
            Span::styled(
                prefix,
                Style::default()
                    .fg(if focused {
                        Palette::ACCENT
                    } else {
                        Palette::MUTED
                    })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(visible_input, text_style),
        ])
    };

    frame.render_widget(Paragraph::new(line), inner);

    if focused {
        let rel_x = cursor_col.saturating_sub(scroll_x) as u16;
        let cx = text_area.x + rel_x.min(text_area.width.saturating_sub(1));
        let cy = text_area.y;
        Some((cx, cy))
    } else {
        None
    }
}

pub fn render_slash_menu(
    frame: &mut Frame,
    workspace_area: Rect,
    prompt_area: Rect,
    app: &mut App,
    profile: LayoutProfile,
) {
    let matches = app.prompt.filtered_commands();
    if matches.is_empty() || workspace_area.height < 3 || workspace_area.width < 12 {
        return;
    }

    let selected = app.prompt.menu_selected.min(matches.len() - 1);
    app.prompt.menu_selected = selected;

    let max_popup_h = workspace_area.height.min(10);
    let inner_cap = max_popup_h.saturating_sub(2).max(1) as usize;
    let visible_count = matches.len().min(inner_cap);
    let popup_h = (visible_count as u16) + 2;

    let popup_w = if profile.is_compact() {
        workspace_area.width
    } else {
        workspace_area.width.min(64)
    };
    let popup_x = prompt_area.x;
    let popup_y = prompt_area.y.saturating_sub(popup_h);
    let popup_rect = Rect {
        x: popup_x,
        y: popup_y,
        width: popup_w,
        height: popup_h,
    };

    app.layout_rects.slash_menu = Some(popup_rect);
    app.layout_rects.slash_menu_rows.clear();

    frame.render_widget(Clear, popup_rect);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Palette::ACCENT))
        .style(Style::default().bg(Palette::MENU_BG))
        .title(Span::styled(
            " Commands ",
            Style::default()
                .fg(Palette::ACCENT)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(popup_rect);
    frame.render_widget(block, popup_rect);

    if inner.width == 0 || inner.height == 0 {
        return;
    }

    // Keep selected entry scrolled within visible menu window
    let scroll_top = if selected >= visible_count {
        selected + 1 - visible_count
    } else {
        0
    };

    let mut lines = Vec::with_capacity(visible_count);
    for (row_offset, (idx, cmd)) in matches
        .iter()
        .enumerate()
        .skip(scroll_top)
        .take(visible_count)
        .enumerate()
    {
        let is_sel = idx == selected;
        let y = inner.y + row_offset as u16;
        app.layout_rects.slash_menu_rows.push((y, idx));

        let row_bg = if is_sel {
            Palette::SELECTION_BG
        } else {
            Palette::MENU_BG
        };
        let marker = if is_sel { "▸ " } else { "  " };
        let name_col_w = 11usize;
        let name_padded = format!("{:<width$}", cmd.name, width = name_col_w);
        let desc = if profile.is_compact() {
            cmd.short_desc
        } else {
            cmd.description
        };
        let avail_desc = (inner.width as usize).saturating_sub(marker.width() + name_col_w + 1);
        let desc_text = truncate_to_width(desc, avail_desc);

        let used_w = marker.width() + name_col_w + 1 + desc_text.width();
        let pad_w = (inner.width as usize).saturating_sub(used_w);

        lines.push(Line::from(vec![
            Span::styled(
                marker,
                Style::default()
                    .fg(Palette::ACCENT)
                    .bg(row_bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                name_padded,
                Style::default()
                    .fg(if is_sel {
                        Palette::TEXT
                    } else {
                        Palette::ACCENT
                    })
                    .bg(row_bg)
                    .add_modifier(if is_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled(" ", Style::default().bg(row_bg)),
            Span::styled(
                desc_text,
                Style::default()
                    .fg(if is_sel {
                        Palette::SUBTLE
                    } else {
                        Palette::MUTED
                    })
                    .bg(row_bg),
            ),
            Span::styled(" ".repeat(pad_w), Style::default().bg(row_bg)),
        ]));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn slice_display_window(text: &str, skip_cols: usize, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut col = 0usize;
    let mut taken = 0usize;

    for g in text.graphemes(true) {
        let w = g.width();
        if col + w <= skip_cols {
            col += w;
            continue;
        }
        if taken + w > max_cols {
            break;
        }
        out.push_str(g);
        taken += w;
        col += w;
    }
    out
}
