pub mod branches;
pub mod commits;
pub mod diff;
pub mod explore;
pub mod files;
pub mod prs;
pub mod tree;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::git::{FileStatusKind, RefBadge, RefKind};
use crate::theme::Palette;

pub fn render_center_notice(frame: &mut Frame, area: Rect, message: &str, is_error: bool) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let color = if is_error {
        Palette::RED
    } else {
        Palette::MUTED
    };
    let top_pad = area.height / 3;
    let mut lines = vec![Line::default(); top_pad as usize];
    lines.push(Line::from(Span::styled(
        format!("  {message}"),
        Style::default().fg(color),
    )));
    frame.render_widget(Paragraph::new(lines), area);
}

pub fn ref_badge_span(badge: &RefBadge, bg: Option<ratatui::style::Color>) -> Span<'static> {
    let fg = match badge.kind {
        RefKind::Head => Palette::ACCENT,
        RefKind::LocalBranch => Palette::GREEN,
        RefKind::RemoteBranch => Palette::MAGENTA,
        RefKind::Tag => Palette::YELLOW,
    };
    let mut style = Style::default().fg(fg).add_modifier(Modifier::BOLD);
    if let Some(bg_c) = bg {
        style = style.bg(bg_c);
    }
    Span::styled(format!("[{}]", badge.label), style)
}

pub fn status_color(kind: FileStatusKind) -> ratatui::style::Color {
    match kind {
        FileStatusKind::Added => Palette::GREEN,
        FileStatusKind::Modified | FileStatusKind::TypeChanged => Palette::YELLOW,
        FileStatusKind::Deleted => Palette::RED,
        FileStatusKind::Renamed | FileStatusKind::Copied => Palette::ACCENT,
        FileStatusKind::Untracked => Palette::ACCENT_ALT,
        FileStatusKind::Conflicted => Palette::RED,
        FileStatusKind::Unknown(_) => Palette::SUBTLE,
    }
}
