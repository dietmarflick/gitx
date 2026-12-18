use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidthTier {
    Compact, // < 60 columns (narrow phone)
    Medium,  // 60..110 columns (tablet / narrow split)
    Wide,    // >= 110 columns (desktop)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutProfile {
    pub width: u16,
    pub height: u16,
    pub tier: WidthTier,
    pub low_height: bool,
}

impl LayoutProfile {
    pub fn from_size(width: u16, height: u16) -> Self {
        let tier = if width < 60 {
            WidthTier::Compact
        } else if width < 110 {
            WidthTier::Medium
        } else {
            WidthTier::Wide
        };
        Self {
            width,
            height,
            tier,
            low_height: height < 14,
        }
    }

    pub fn is_compact(self) -> bool {
        self.tier == WidthTier::Compact
    }
}

pub struct Palette;

impl Palette {
    pub const ACCENT: Color = Color::Cyan;
    pub const ACCENT_ALT: Color = Color::LightBlue;
    pub const BORDER_ACTIVE: Color = Color::Cyan;
    pub const BORDER_DIM: Color = Color::DarkGray;
    pub const TEXT: Color = Color::Reset;
    pub const MUTED: Color = Color::DarkGray;
    pub const SUBTLE: Color = Color::Gray;
    pub const GREEN: Color = Color::Green;
    pub const YELLOW: Color = Color::Yellow;
    pub const RED: Color = Color::Red;
    pub const MAGENTA: Color = Color::Magenta;

    pub const DIFF_ADD_BG: Color = Color::Rgb(16, 52, 28);
    pub const DIFF_ADD_EMPH_BG: Color = Color::Rgb(28, 92, 46);
    pub const DIFF_DEL_BG: Color = Color::Rgb(62, 20, 24);
    pub const DIFF_DEL_EMPH_BG: Color = Color::Rgb(108, 32, 38);
    pub const SELECTION_BG: Color = Color::Rgb(34, 52, 74);
    pub const MENU_BG: Color = Color::Rgb(22, 26, 36);
    pub const STATUS_BG: Color = Color::Rgb(24, 28, 38);
    pub const HEADER_BG: Color = Color::Rgb(28, 34, 46);

    pub const GRAPH_LANES: [Color; 6] = [
        Color::Cyan,
        Color::Green,
        Color::Magenta,
        Color::Yellow,
        Color::LightBlue,
        Color::LightRed,
    ];

    pub fn lane_color(lane: usize) -> Color {
        Self::GRAPH_LANES[lane % Self::GRAPH_LANES.len()]
    }
}

pub fn render_startup_logo(
    profile: LayoutProfile,
    repo_name: &str,
    branch_label: &str,
    in_repo: bool,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let version = env!("CARGO_PKG_VERSION");

    if profile.is_compact() {
        lines.push(Line::from(vec![
            Span::styled(
                " ▄▀▀ █ ▀█▀ ▀▄▀",
                Style::default()
                    .fg(Palette::ACCENT)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("  v{version}"), Style::default().fg(Palette::MUTED)),
        ]));
        lines.push(Line::from(vec![Span::styled(
            " ▀▄█ █  █  █ █",
            Style::default()
                .fg(Palette::ACCENT_ALT)
                .add_modifier(Modifier::BOLD),
        )]));
        let ctx = if in_repo {
            format!(" {repo_name} • {branch_label}")
        } else {
            format!(" {repo_name} (no git repo)")
        };
        lines.push(Line::from(Span::styled(
            truncate_to_width(&ctx, profile.width as usize),
            Style::default().fg(Palette::SUBTLE),
        )));
        lines.push(Line::from(Span::styled(
            truncate_to_width(
                " Run shell cmds or type / for Git views",
                profile.width as usize,
            ),
            Style::default().fg(Palette::MUTED),
        )));
        lines.push(Line::default());
        return lines;
    }

    lines.push(Line::default());
    let art = [
        ("   ██████╗ ██╗████████╗██╗  ██╗", Palette::ACCENT),
        ("  ██╔════╝ ██║╚══██╔══╝╚██╗██╔╝", Palette::ACCENT),
        ("  ██║  ███╗██║   ██║    ╚███╔╝ ", Palette::ACCENT_ALT),
        ("  ██║   ██║██║   ██║    ██╔██╗ ", Palette::ACCENT_ALT),
        ("  ╚██████╔╝██║   ██║   ██╔╝ ██╗", Color::Blue),
        ("   ╚═════╝ ╚═╝   ╚═╝   ╚═╝  ╚═╝", Color::Blue),
    ];
    for (idx, (row, color)) in art.iter().enumerate() {
        let mut spans = vec![Span::styled(
            (*row).to_string(),
            Style::default().fg(*color).add_modifier(Modifier::BOLD),
        )];
        if idx == 1 {
            spans.push(Span::styled(
                format!("   v{version}"),
                Style::default().fg(Palette::MUTED),
            ));
        } else if idx == 3 {
            spans.push(Span::styled(
                "   Terminal Git Agent UI",
                Style::default().fg(Palette::SUBTLE),
            ));
        }
        lines.push(Line::from(spans));
    }

    lines.push(Line::default());
    let repo_span = if in_repo {
        vec![
            Span::styled("  repo ", Style::default().fg(Palette::MUTED)),
            Span::styled(
                repo_name.to_string(),
                Style::default()
                    .fg(Palette::TEXT)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ⎇ ", Style::default().fg(Palette::ACCENT)),
            Span::styled(
                branch_label.to_string(),
                Style::default().fg(Palette::GREEN),
            ),
        ]
    } else {
        vec![
            Span::styled("  dir ", Style::default().fg(Palette::MUTED)),
            Span::styled(repo_name.to_string(), Style::default().fg(Palette::TEXT)),
            Span::styled(
                "  (outside git repository)",
                Style::default().fg(Palette::YELLOW),
            ),
        ]
    };
    lines.push(Line::from(repo_span));

    lines.push(Line::from(vec![
        Span::styled(
            "  Type any shell command or ",
            Style::default().fg(Palette::MUTED),
        ),
        Span::styled(
            "/",
            Style::default()
                .fg(Palette::ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" for ", Style::default().fg(Palette::MUTED)),
        Span::styled("/commits", Style::default().fg(Palette::SUBTLE)),
        Span::styled(", ", Style::default().fg(Palette::MUTED)),
        Span::styled("/tree", Style::default().fg(Palette::SUBTLE)),
        Span::styled(", ", Style::default().fg(Palette::MUTED)),
        Span::styled("/changes", Style::default().fg(Palette::SUBTLE)),
    ]));
    lines.push(Line::default());
    lines
}

/// Truncate `text` cleanly to at most `max_width` display columns, appending `…` if truncated.
pub fn truncate_to_width(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if text.width() <= max_width {
        return text.to_string();
    }
    if max_width == 1 {
        return "…".to_string();
    }

    let mut out = String::new();
    let mut used = 0;
    let limit = max_width - 1;
    for ch in text.chars() {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w > limit {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

/// Expands tab characters (`\t`) to spaces aligned to `tab_width`-column tab stops,
/// updating `col` so multiple spans on the same line stay aligned.
pub fn expand_tabs_from_col(text: &str, col: &mut usize, tab_width: usize) -> String {
    let tab_w = tab_width.max(1);
    if !text.contains('\t') {
        *col += text.width();
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        if ch == '\t' {
            let spaces = tab_w - (*col % tab_w);
            for _ in 0..spaces {
                out.push(' ');
            }
            *col += spaces;
        } else {
            out.push(ch);
            *col += unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        }
    }
    out
}

/// Returns the longest prefix of `text` whose display width is at most `max_width`.
/// If `text` is non-empty and the first character alone exceeds `max_width`, advances by that
/// single character so callers always make forward progress without allocating.
pub fn take_prefix_by_width(text: &str, max_width: usize) -> &str {
    if max_width == 0 || text.is_empty() {
        return "";
    }
    let mut used = 0usize;
    let mut end_byte = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w > max_width && byte_idx > 0 {
            break;
        }
        used += w;
        end_byte = byte_idx + ch.len_utf8();
        if used >= max_width {
            break;
        }
    }
    &text[..end_byte]
}

/// Wrap `text` into chunks fitting within `max_width` display columns.
pub fn wrap_to_width(text: &str, max_width: usize) -> Vec<String> {
    if max_width == 0 {
        return vec![String::new()];
    }
    if text.is_empty() {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut used = 0usize;

    for ch in text.chars() {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w > max_width && !current.is_empty() {
            lines.push(std::mem::take(&mut current));
            used = 0;
        }
        current.push(ch);
        used += w;
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}
