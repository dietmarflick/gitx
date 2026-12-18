pub mod prompt;
pub mod status_bar;
pub mod views;
pub mod workspace;

use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout};

use crate::app::{App, FocusTarget, LayoutRects};
use crate::theme::LayoutProfile;

pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let profile = LayoutProfile::from_size(area.width, area.height);
    app.viewport_width = area.width;
    app.viewport_height = area.height;
    app.layout_rects = LayoutRects::default();

    let prompt_height = if profile.low_height { 2 } else { 3 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),
            Constraint::Length(prompt_height),
            Constraint::Length(1),
        ])
        .split(area);

    let workspace_area = chunks[0];
    let prompt_area = chunks[1];
    let status_area = chunks[2];

    app.layout_rects.workspace = workspace_area;
    app.layout_rects.prompt = prompt_area;
    app.layout_rects.status_bar = status_area;

    workspace::render_workspace(frame, workspace_area, app, profile);
    let cursor_pos = prompt::render_prompt(frame, prompt_area, app, profile);
    status_bar::render_status_bar(frame, status_area, app, profile);

    if app.focus == FocusTarget::Prompt && app.prompt.is_menu_open() {
        prompt::render_slash_menu(frame, workspace_area, prompt_area, app, profile);
    }

    if let Some((cx, cy)) = cursor_pos
        && app.focus == FocusTarget::Prompt
        && !app.config.hide_prompt_cursor
    {
        frame.set_cursor_position((cx, cy));
    }
}
