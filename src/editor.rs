use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::Backend;

/// Resolves the user's preferred editor (`$VISUAL` -> `$EDITOR` -> safe OS fallback).
pub fn resolve_editor_command() -> Vec<String> {
    if let Ok(visual) = std::env::var("VISUAL") {
        let parts = split_command_args(&visual);
        if !parts.is_empty() {
            return parts;
        }
    }
    if let Ok(editor) = std::env::var("EDITOR") {
        let parts = split_command_args(&editor);
        if !parts.is_empty() {
            return parts;
        }
    }

    #[cfg(target_os = "windows")]
    {
        vec!["notepad.exe".to_string()]
    }
    #[cfg(target_os = "macos")]
    {
        if std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some() {
            vec!["vi".to_string()]
        } else {
            vec!["open".to_string(), "-W".to_string(), "-t".to_string()]
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        vec!["vi".to_string()]
    }
}

/// Splits an editor command string such as `code --wait` or `"C:\Program Files\...\nvim.exe" -u NONE`.
pub fn split_command_args(raw: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;

    for ch in raw.chars() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
            }
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
            }
            None if ch.is_whitespace() => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            None => current.push(ch),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

struct TuiRestoreGuard;

impl TuiRestoreGuard {
    fn suspend() -> Result<Self> {
        let mut out = io::stdout();
        execute!(out, DisableMouseCapture, LeaveAlternateScreen)?;
        disable_raw_mode()?;
        out.flush()?;
        Ok(Self)
    }
}

impl Drop for TuiRestoreGuard {
    fn drop(&mut self) {
        let _ = enable_raw_mode();
        let mut out = io::stdout();
        let _ = execute!(out, EnterAlternateScreen, EnableMouseCapture);
        let _ = out.flush();
    }
}

/// Suspends the TUI terminal state (raw mode, alternate screen, mouse capture), runs the resolved
/// external editor synchronously on `file_path`, and guarantees full TUI restoration afterward.
/// Callers must drop any active `crossterm::event::EventStream` before calling this function.
pub fn open_file_in_editor<B: Backend>(terminal: &mut Terminal<B>, file_path: &Path) -> Result<()> {
    let cmd_parts = resolve_editor_command();
    let Some((program, args)) = cmd_parts.split_first() else {
        bail!("No editor configured");
    };

    let run_result = {
        let _guard = TuiRestoreGuard::suspend().context("failed to suspend terminal")?;
        let status = Command::new(program)
            .args(args)
            .arg(file_path)
            .status()
            .with_context(|| format!("failed to launch editor '{program}'"))?;
        if !status.success() {
            bail!("editor '{program}' exited with status {status}");
        }
        Ok(())
    };

    // `_guard` has dropped here and restored raw mode, alt screen, and mouse capture.
    terminal
        .clear()
        .map_err(|e| anyhow::anyhow!("failed to clear terminal after editor: {e}"))?;
    run_result
}
