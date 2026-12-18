use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::{FileDiffState, FileViewMode, RenderedLinesCache};
use crate::git::{DiffDocument, DiffLine, DiffLineKind, EditorFileDocument, EditorFileLine};
use crate::syntax::HighlightedSpan;
use crate::theme::{LayoutProfile, Palette, take_prefix_by_width};

use super::render_center_notice;

pub fn render(frame: &mut Frame, area: Rect, state: &mut FileDiffState, profile: LayoutProfile) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    match state.view_mode {
        FileViewMode::Diff => render_diff_mode(frame, area, state, profile),
        FileViewMode::Editor => render_editor_mode(frame, area, state, profile),
    }
}

fn render_diff_mode(
    frame: &mut Frame,
    area: Rect,
    state: &mut FileDiffState,
    profile: LayoutProfile,
) {
    if let Some(err) = &state.error {
        render_center_notice(frame, area, err, true);
        return;
    }
    if state.loading && state.document.is_none() {
        render_center_notice(frame, area, "Loading diff...", false);
        return;
    }
    let Some(doc) = &state.document else {
        render_center_notice(frame, area, "No diff available.", false);
        return;
    };

    if doc.hunks.is_empty() {
        let msg = doc.notice.as_deref().unwrap_or("No changes in this file.");
        render_center_notice(frame, area, msg, false);
        state.total_lines = 0;
        state.scroll_offset = 0;
        state.diff_cache = None;
        return;
    }

    let wrap = state.effective_wrap(profile);
    let compact = profile.is_compact();
    let cache_valid = state.diff_cache.as_ref().is_some_and(|c| {
        c.width == area.width
            && c.compact == compact
            && c.wrap == wrap
            && c.revision == state.doc_revision
    });

    if !cache_valid {
        let (lines, jump_anchors) = build_diff_lines(doc, area.width as usize, compact, wrap);
        state.diff_cache = Some(RenderedLinesCache {
            width: area.width,
            compact,
            wrap,
            revision: state.doc_revision,
            lines,
            jump_anchors,
        });
    }

    let Some(cache) = &state.diff_cache else {
        return;
    };
    state.total_lines = cache.lines.len();

    let view_h = area.height as usize;
    let max_scroll = state.total_lines.saturating_sub(view_h);
    state.scroll_offset = state.scroll_offset.min(max_scroll);

    let start = state.scroll_offset.min(cache.lines.len());
    let end = (start + view_h).min(cache.lines.len());
    let visible = cache.lines[start..end].to_vec();

    frame.render_widget(Paragraph::new(visible), area);
}

fn render_editor_mode(
    frame: &mut Frame,
    area: Rect,
    state: &mut FileDiffState,
    profile: LayoutProfile,
) {
    if let Some(err) = &state.editor_error {
        render_center_notice(frame, area, err, true);
        return;
    }
    if (state.editor_loading || state.loading) && state.editor_doc.is_none() {
        render_center_notice(frame, area, "Loading syntax-highlighted file...", false);
        return;
    }
    let Some(doc) = &state.editor_doc else {
        render_center_notice(frame, area, "File view unavailable.", false);
        return;
    };

    if doc.lines.is_empty() {
        let msg = doc.notice.as_deref().unwrap_or("Empty file.");
        render_center_notice(frame, area, msg, false);
        state.editor_total_lines = 0;
        state.editor_scroll_offset = 0;
        state.editor_cache = None;
        return;
    }

    let wrap = state.effective_wrap(profile);
    let compact = profile.is_compact();
    let cache_valid = state.editor_cache.as_ref().is_some_and(|c| {
        c.width == area.width
            && c.compact == compact
            && c.wrap == wrap
            && c.revision == state.doc_revision
    });

    if !cache_valid {
        let (lines, jump_anchors) = build_editor_lines(doc, area.width as usize, compact, wrap);
        state.editor_cache = Some(RenderedLinesCache {
            width: area.width,
            compact,
            wrap,
            revision: state.doc_revision,
            lines,
            jump_anchors,
        });
    }

    let Some(cache) = &state.editor_cache else {
        return;
    };
    state.editor_total_lines = cache.lines.len();

    let view_h = area.height as usize;
    let max_scroll = state.editor_total_lines.saturating_sub(view_h);
    state.editor_scroll_offset = state.editor_scroll_offset.min(max_scroll);

    let start = state.editor_scroll_offset.min(cache.lines.len());
    let end = (start + view_h).min(cache.lines.len());
    let visible = cache.lines[start..end].to_vec();

    frame.render_widget(Paragraph::new(visible), area);
}

fn build_diff_lines(
    doc: &DiffDocument,
    total_w: usize,
    compact: bool,
    wrap: bool,
) -> (Vec<Line<'static>>, Vec<usize>) {
    let mut out = Vec::new();
    let mut jump_anchors = Vec::new();

    for (hunk_idx, hunk) in doc.hunks.iter().enumerate() {
        if hunk_idx > 0 {
            out.push(Line::default());
        }
        jump_anchors.push(out.len());
        let header_pad = total_w.saturating_sub(hunk.header.width() + 1);
        out.push(Line::from(vec![
            Span::styled(" ", Style::default().bg(Palette::HEADER_BG)),
            Span::styled(
                hunk.header.clone(),
                Style::default()
                    .fg(Palette::ACCENT)
                    .bg(Palette::HEADER_BG)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " ".repeat(header_pad),
                Style::default().bg(Palette::HEADER_BG),
            ),
        ]));

        for diff_line in &hunk.lines {
            render_single_diff_line(diff_line, total_w, compact, wrap, &mut out);
        }
    }

    (out, jump_anchors)
}

fn render_single_diff_line(
    line: &DiffLine,
    total_w: usize,
    compact: bool,
    wrap: bool,
    out: &mut Vec<Line<'static>>,
) {
    let (sign, fg, bg, emph_bg) = match line.kind {
        DiffLineKind::Added => (
            '+',
            Palette::GREEN,
            Some(Palette::DIFF_ADD_BG),
            Some(Palette::DIFF_ADD_EMPH_BG),
        ),
        DiffLineKind::Removed => (
            '-',
            Palette::RED,
            Some(Palette::DIFF_DEL_BG),
            Some(Palette::DIFF_DEL_EMPH_BG),
        ),
        DiffLineKind::Context => (' ', Palette::TEXT, None, None),
        DiffLineKind::NoNewline => ('\\', Palette::MUTED, None, None),
    };

    let gutter_primary = format_gutter(line, sign, compact);
    let gutter_w = gutter_primary.width();
    let content_w = total_w.saturating_sub(gutter_w).max(1);

    let full_text_w: usize = line.segments.iter().map(|s| s.text.width()).sum();
    if !wrap || full_text_w <= content_w {
        let mut spans = vec![make_gutter_span(&gutter_primary, line.kind, bg)];
        for seg in &line.segments {
            let mut st = Style::default().fg(if line.kind == DiffLineKind::Context {
                Palette::SUBTLE
            } else {
                fg
            });
            if seg.emphasized {
                if let Some(ebg) = emph_bg {
                    st = st.bg(ebg).add_modifier(Modifier::BOLD);
                }
            } else if let Some(b) = bg {
                st = st.bg(b);
            }
            spans.push(Span::styled(seg.text.clone(), st));
        }
        pad_line_bg(&mut spans, total_w, bg);
        out.push(Line::from(spans));
        return;
    }

    // Soft-wrap long diff lines cleanly while keeping gutter & inline emphasis intact.
    let wrapped_chunks = wrap_diff_segments(&line.segments, content_w);
    let cont_gutter = format!("{:>width$}", "↪ ", width = gutter_w);

    for (chunk_idx, chunk_segs) in wrapped_chunks.into_iter().enumerate() {
        let g = if chunk_idx == 0 {
            &gutter_primary
        } else {
            &cont_gutter
        };
        let mut spans = vec![make_gutter_span(g, line.kind, bg)];
        for (text, emphasized) in chunk_segs {
            let mut st = Style::default().fg(if line.kind == DiffLineKind::Context {
                Palette::SUBTLE
            } else {
                fg
            });
            if emphasized {
                if let Some(ebg) = emph_bg {
                    st = st.bg(ebg).add_modifier(Modifier::BOLD);
                }
            } else if let Some(b) = bg {
                st = st.bg(b);
            }
            spans.push(Span::styled(text, st));
        }
        pad_line_bg(&mut spans, total_w, bg);
        out.push(Line::from(spans));
    }
}

fn build_editor_lines(
    doc: &EditorFileDocument,
    total_w: usize,
    compact: bool,
    wrap: bool,
) -> (Vec<Line<'static>>, Vec<usize>) {
    let max_digits = doc.lines.len().max(1).ilog10() as usize + 1;
    let num_w = max_digits.max(3);
    let mut out = Vec::with_capacity(doc.lines.len());
    let mut jump_anchors = Vec::new();
    let mut in_added_run = false;

    if let Some(notice) = &doc.notice {
        out.push(Line::from(Span::styled(
            format!("  ! {notice}"),
            Style::default().fg(Palette::YELLOW),
        )));
    }

    for line in &doc.lines {
        if line.is_added {
            if !in_added_run {
                jump_anchors.push(out.len());
                in_added_run = true;
            }
        } else {
            in_added_run = false;
        }
        render_single_editor_line(line, num_w, total_w, compact, wrap, &mut out);
    }

    (out, jump_anchors)
}

fn render_single_editor_line(
    line: &EditorFileLine,
    num_w: usize,
    total_w: usize,
    compact: bool,
    wrap: bool,
    out: &mut Vec<Line<'static>>,
) {
    let bg = if line.is_added {
        Some(Palette::DIFF_ADD_BG)
    } else {
        None
    };

    let (gutter_num, gutter_sep) = if compact {
        let num = format!("{:>width$}", line.line_no, width = num_w);
        let sep = if line.is_added { "+" } else { "│" };
        (num, sep)
    } else {
        let num = format!(" {:>width$}", line.line_no, width = num_w);
        let sep = if line.is_added { "+│ " } else { " │ " };
        (num, sep)
    };

    let gutter_w = gutter_num.width() + gutter_sep.width();
    let content_w = total_w.saturating_sub(gutter_w).max(1);
    let full_text_w: usize = line.spans.iter().map(|s| s.text.width()).sum();

    if !wrap || full_text_w <= content_w {
        let mut spans = make_editor_gutter(&gutter_num, gutter_sep, line.is_added, bg);
        if full_text_w > content_w {
            append_clipped_syntax_spans(&line.spans, content_w, bg, &mut spans);
        } else {
            for seg in &line.spans {
                spans.push(Span::styled(seg.text.clone(), syntax_style(seg, bg)));
            }
        }
        pad_line_bg(&mut spans, total_w, bg);
        out.push(Line::from(spans));
        return;
    }

    let wrapped_chunks = wrap_syntax_spans(&line.spans, content_w);
    let cont_num = " ".repeat(gutter_num.width());
    let cont_sep = if compact {
        "↪"
    } else if line.is_added {
        "↪│ "
    } else {
        " ↪ "
    };

    for (chunk_idx, chunk_spans) in wrapped_chunks.into_iter().enumerate() {
        let mut spans = if chunk_idx == 0 {
            make_editor_gutter(&gutter_num, gutter_sep, line.is_added, bg)
        } else {
            make_editor_gutter(&cont_num, cont_sep, line.is_added, bg)
        };
        for seg in chunk_spans {
            spans.push(Span::styled(seg.text.clone(), syntax_style(&seg, bg)));
        }
        pad_line_bg(&mut spans, total_w, bg);
        out.push(Line::from(spans));
    }
}

fn make_editor_gutter(
    num_text: &str,
    sep_text: &str,
    is_added: bool,
    bg: Option<Color>,
) -> Vec<Span<'static>> {
    let mut num_style = Style::default().fg(if is_added {
        Palette::GREEN
    } else {
        Palette::MUTED
    });
    let mut sep_style = Style::default().fg(if is_added {
        Palette::GREEN
    } else {
        Palette::BORDER_DIM
    });
    if let Some(b) = bg {
        num_style = num_style.bg(b);
        sep_style = sep_style.bg(b);
    }
    vec![
        Span::styled(num_text.to_string(), num_style),
        Span::styled(sep_text.to_string(), sep_style),
    ]
}

fn syntax_style(seg: &HighlightedSpan, bg: Option<Color>) -> Style {
    let mut st = Style::default();
    if let Some((r, g, b)) = seg.fg {
        st = st.fg(Color::Rgb(r, g, b));
    }
    if seg.bold {
        st = st.add_modifier(Modifier::BOLD);
    }
    if seg.italic {
        st = st.add_modifier(Modifier::ITALIC);
    }
    if seg.underline {
        st = st.add_modifier(Modifier::UNDERLINED);
    }
    if let Some(bg_color) = bg {
        st = st.bg(bg_color);
    }
    st
}

fn append_clipped_syntax_spans(
    spans_in: &[HighlightedSpan],
    max_w: usize,
    bg: Option<Color>,
    out: &mut Vec<Span<'static>>,
) {
    let mut remaining_w = max_w;
    for seg in spans_in {
        if remaining_w == 0 {
            break;
        }
        let seg_w = seg.text.width();
        if seg_w <= remaining_w {
            out.push(Span::styled(seg.text.clone(), syntax_style(seg, bg)));
            remaining_w -= seg_w;
        } else {
            let prefix = take_prefix_by_width(&seg.text, remaining_w);
            if !prefix.is_empty() {
                out.push(Span::styled(prefix.to_string(), syntax_style(seg, bg)));
            }
            break;
        }
    }
}

fn wrap_syntax_spans(spans: &[HighlightedSpan], max_w: usize) -> Vec<Vec<HighlightedSpan>> {
    let mut rows: Vec<Vec<HighlightedSpan>> = Vec::new();
    let mut current_row: Vec<HighlightedSpan> = Vec::new();
    let mut current_w = 0usize;

    for seg in spans {
        let mut remaining = seg.text.as_str();
        while !remaining.is_empty() {
            let avail = max_w.saturating_sub(current_w);
            if avail == 0 {
                rows.push(std::mem::take(&mut current_row));
                current_w = 0;
                continue;
            }
            let piece = take_prefix_by_width(remaining, avail);
            if piece.is_empty() {
                rows.push(std::mem::take(&mut current_row));
                current_w = 0;
                continue;
            }
            current_w += piece.width();
            current_row.push(HighlightedSpan {
                text: piece.to_string(),
                fg: seg.fg,
                bold: seg.bold,
                italic: seg.italic,
                underline: seg.underline,
            });
            remaining = &remaining[piece.len()..];
            if !remaining.is_empty() {
                rows.push(std::mem::take(&mut current_row));
                current_w = 0;
            }
        }
    }

    if !current_row.is_empty() || rows.is_empty() {
        rows.push(current_row);
    }
    rows
}

fn format_gutter(line: &DiffLine, sign: char, compact: bool) -> String {
    if compact {
        let num = line
            .new_line
            .or(line.old_line)
            .map(|n| format!("{n:>4}"))
            .unwrap_or_else(|| "    ".to_string());
        format!("{num}{sign} ")
    } else {
        let old_s = line
            .old_line
            .map(|n| format!("{n:>4}"))
            .unwrap_or_else(|| "    ".to_string());
        let new_s = line
            .new_line
            .map(|n| format!("{n:>4}"))
            .unwrap_or_else(|| "    ".to_string());
        format!("{old_s} {new_s} {sign} ")
    }
}

fn make_gutter_span(text: &str, kind: DiffLineKind, bg: Option<Color>) -> Span<'static> {
    let fg = match kind {
        DiffLineKind::Added => Palette::GREEN,
        DiffLineKind::Removed => Palette::RED,
        DiffLineKind::Context | DiffLineKind::NoNewline => Palette::MUTED,
    };
    let mut st = Style::default().fg(fg);
    if let Some(b) = bg {
        st = st.bg(b);
    }
    Span::styled(text.to_string(), st)
}

fn pad_line_bg(spans: &mut Vec<Span<'static>>, total_w: usize, bg: Option<Color>) {
    if let Some(b) = bg {
        let used: usize = spans.iter().map(|s| s.content.width()).sum();
        if used < total_w {
            spans.push(Span::styled(
                " ".repeat(total_w - used),
                Style::default().bg(b),
            ));
        }
    }
}

fn wrap_diff_segments(
    segments: &[crate::git::InlineSegment],
    max_w: usize,
) -> Vec<Vec<(String, bool)>> {
    let mut rows: Vec<Vec<(String, bool)>> = Vec::new();
    let mut current_row: Vec<(String, bool)> = Vec::new();
    let mut current_w = 0usize;

    for seg in segments {
        let mut remaining = seg.text.as_str();
        while !remaining.is_empty() {
            let avail = max_w.saturating_sub(current_w);
            if avail == 0 {
                rows.push(std::mem::take(&mut current_row));
                current_w = 0;
                continue;
            }
            let piece = take_prefix_by_width(remaining, avail);
            if piece.is_empty() {
                rows.push(std::mem::take(&mut current_row));
                current_w = 0;
                continue;
            }
            current_w += piece.width();
            current_row.push((piece.to_string(), seg.emphasized));
            remaining = &remaining[piece.len()..];
            if !remaining.is_empty() {
                rows.push(std::mem::take(&mut current_row));
                current_w = 0;
            }
        }
    }

    if !current_row.is_empty() || rows.is_empty() {
        rows.push(current_row);
    }
    rows
}
