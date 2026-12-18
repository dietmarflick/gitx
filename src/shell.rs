use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;

use ansi_to_tui::IntoText as _;
use anyhow::Result;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};

use crate::event::AppEvent;
use crate::theme::{Palette, expand_tabs_from_col};

#[derive(Debug, Clone)]
pub enum ShellProgram {
    PowerShell { exe: String },
    Cmd,
    Posix { exe: String },
}

impl ShellProgram {
    pub fn detect() -> &'static Self {
        static SHELL: OnceLock<ShellProgram> = OnceLock::new();
        SHELL.get_or_init(|| {
            #[cfg(target_os = "windows")]
            {
                if command_exists("pwsh") {
                    return ShellProgram::PowerShell {
                        exe: "pwsh".to_string(),
                    };
                }
                if command_exists("powershell") {
                    return ShellProgram::PowerShell {
                        exe: "powershell".to_string(),
                    };
                }
                ShellProgram::Cmd
            }
            #[cfg(not(target_os = "windows"))]
            {
                let exe = std::env::var("SHELL")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "/bin/sh".to_string());
                ShellProgram::Posix { exe }
            }
        })
    }

    pub fn build_command(&self, command: &str, cwd: &Path) -> Command {
        match self {
            ShellProgram::PowerShell { exe } => {
                let mut cmd = Command::new(exe);
                cmd.args(["-NoLogo", "-NoProfile", "-Command", command]);
                cmd.current_dir(cwd);
                cmd
            }
            ShellProgram::Cmd => {
                let mut cmd = Command::new("cmd");
                cmd.args(["/C", command]);
                cmd.current_dir(cwd);
                cmd
            }
            ShellProgram::Posix { exe } => {
                let mut cmd = Command::new(exe);
                cmd.args(["-c", command]);
                cmd.current_dir(cwd);
                cmd
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn command_exists(name: &str) -> bool {
    std::process::Command::new("where")
        .arg(name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CdTarget {
    Home,
    Previous,
    Path(String),
}

/// If `input` is a standalone `cd` invocation (no `&&`, `;`, `|` chaining), returns the target.
pub fn parse_cd_command(input: &str) -> Option<CdTarget> {
    let trimmed = input.trim();
    if trimmed == "cd" {
        return Some(CdTarget::Home);
    }
    let rest = trimmed
        .strip_prefix("cd")?
        .strip_prefix(char::is_whitespace)?;
    let arg = rest.trim();
    if arg.is_empty() {
        return Some(CdTarget::Home);
    }
    // Let compound shell lines like `cd foo && cargo test` run in the shell subprocess.
    if arg.contains("&&") || arg.contains("||") || arg.contains(';') || arg.contains('|') {
        return None;
    }
    let unquoted = strip_matching_quotes(arg);
    if unquoted == "~" {
        Some(CdTarget::Home)
    } else if unquoted == "-" {
        Some(CdTarget::Previous)
    } else {
        Some(CdTarget::Path(unquoted.to_string()))
    }
}

fn strip_matching_quotes(s: &str) -> &str {
    let bytes = s.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

pub fn resolve_cd_path(
    target: CdTarget,
    cwd: &Path,
    prev_cwd: Option<&Path>,
) -> Result<PathBuf, String> {
    let candidate = match target {
        CdTarget::Home => {
            home_dir().ok_or_else(|| "Could not determine home directory".to_string())?
        }
        CdTarget::Previous => prev_cwd
            .map(Path::to_path_buf)
            .ok_or_else(|| "OLDPWD not set".to_string())?,
        CdTarget::Path(raw) => {
            if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
                let home =
                    home_dir().ok_or_else(|| "Could not determine home directory".to_string())?;
                home.join(rest)
            } else {
                let p = PathBuf::from(&raw);
                if p.is_absolute() { p } else { cwd.join(p) }
            }
        }
    };

    if !candidate.exists() {
        return Err(format!("cd: no such directory: {}", candidate.display()));
    }
    if !candidate.is_dir() {
        return Err(format!("cd: not a directory: {}", candidate.display()));
    }
    Ok(std::fs::canonicalize(&candidate).unwrap_or(candidate))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Spawns `command` in `cwd`, streaming stdout/stderr lines to `tx`.
/// Returns a `oneshot::Sender<()>` that kills the running child process when triggered.
pub fn spawn_shell_command(
    block_id: usize,
    command: String,
    cwd: PathBuf,
    tx: mpsc::UnboundedSender<AppEvent>,
) -> oneshot::Sender<()> {
    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        let shell = ShellProgram::detect();
        let mut cmd = shell.build_command(&command, &cwd);
        cmd.stdin(Stdio::null());
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
        cmd.kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                let _ = tx.send(AppEvent::ShellLine {
                    block_id,
                    line: format!("Failed to spawn command: {err}"),
                    is_stderr: true,
                });
                let _ = tx.send(AppEvent::ShellExited {
                    block_id,
                    exit_code: Some(127),
                    cancelled: false,
                });
                return;
            }
        };

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let out_handle = stdout.map(|out| {
            let tx_out = tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(out).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let _ = tx_out.send(AppEvent::ShellLine {
                        block_id,
                        line,
                        is_stderr: false,
                    });
                }
            })
        });

        let err_handle = stderr.map(|err| {
            let tx_err = tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let _ = tx_err.send(AppEvent::ShellLine {
                        block_id,
                        line,
                        is_stderr: true,
                    });
                }
            })
        });

        let mut cancelled = false;
        let exit_code = tokio::select! {
            status = child.wait() => {
                status.ok().and_then(|s| s.code())
            }
            _ = &mut cancel_rx => {
                cancelled = true;
                let _ = child.kill().await;
                let _ = child.wait().await;
                None
            }
        };

        if let Some(h) = out_handle {
            let _ = h.await;
        }
        if let Some(h) = err_handle {
            let _ = h.await;
        }

        let _ = tx.send(AppEvent::ShellExited {
            block_id,
            exit_code,
            cancelled,
        });
    });

    cancel_tx
}

pub fn ansi_line_to_owned(raw: &str, is_stderr: bool) -> Line<'static> {
    let cleaned = raw.trim_end_matches('\r');
    let mut col = 0usize;
    if let Ok(parsed) = cleaned.as_bytes().into_text()
        && let Some(first_line) = parsed.lines.into_iter().next()
    {
        let spans: Vec<Span<'static>> = first_line
            .spans
            .into_iter()
            .map(|s| {
                let text = expand_tabs_from_col(&s.content, &mut col, 4);
                Span::styled(text, s.style)
            })
            .collect();
        return Line::from(spans);
    }

    let style = if is_stderr {
        Style::default().fg(Palette::RED)
    } else {
        Style::default()
    };
    Line::from(Span::styled(
        expand_tabs_from_col(cleaned, &mut col, 4),
        style,
    ))
}
