use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Stdout, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;
use crossterm::event::{Event as CrosstermEvent, EventStream, KeyEventKind, MouseEventKind};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use futures::{FutureExt, StreamExt};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use gitx::app::App;
use gitx::config::Config;
use gitx::editor::open_file_in_editor;
use gitx::event::AppEvent;
use gitx::git::{GitService, RepoStatus};
use gitx::terminal::{disable_tui_modes, enable_tui_modes};
use gitx::ui;
use gitx::watcher::RepoWatcher;

struct EventLogger {
    file: File,
    started_at: Instant,
}

impl EventLogger {
    fn open(path: &std::path::Path) -> Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .with_context(|| format!("failed to open event log file: {}", path.display()))?;
        Ok(Self {
            file,
            started_at: Instant::now(),
        })
    }

    fn log(&mut self, ev: &CrosstermEvent) {
        let ms = self.started_at.elapsed().as_millis();
        let _ = writeln!(self.file, "[{ms:>8}ms] {ev:?}");
        let _ = self.file.flush();
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "gitx",
    version,
    about = "Responsive cross-platform terminal Git UI"
)]
struct Cli {
    /// Run gitx in the specified directory
    #[arg(short = 'C', long = "dir", value_name = "PATH")]
    dir: Option<PathBuf>,

    /// Log raw terminal input events to a file for debugging touch/mouse issues
    #[arg(long = "debug-events", value_name = "PATH")]
    debug_events: Option<PathBuf>,

    /// Keep the terminal cursor off the prompt input (overrides ~/.gitx.config)
    #[arg(long = "hide-prompt-cursor", conflicts_with = "show_prompt_cursor")]
    hide_prompt_cursor: bool,

    /// Place the terminal cursor in the prompt input (overrides ~/.gitx.config)
    #[arg(long = "show-prompt-cursor", conflicts_with = "hide_prompt_cursor")]
    show_prompt_cursor: bool,
}

fn apply_cli_overrides(mut config: Config, cli: &Cli) -> Config {
    if cli.hide_prompt_cursor {
        config.hide_prompt_cursor = true;
    } else if cli.show_prompt_cursor {
        config.hide_prompt_cursor = false;
    }
    config
}

struct TerminalCleanup;

impl Drop for TerminalCleanup {
    fn drop(&mut self) {
        restore_terminal_state();
    }
}

fn restore_terminal_state() {
    let _ = disable_raw_mode();
    let mut out = io::stdout();
    let _ = disable_tui_modes(&mut out);
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal_state();
        default_hook(info);
    }));
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let mut event_logger = match cli.debug_events {
        Some(ref path) => Some(EventLogger::open(path)?),
        None => None,
    };
    let cwd = match cli.dir {
        Some(ref dir) => std::fs::canonicalize(dir)
            .with_context(|| format!("failed to access directory: {}", dir.display()))?,
        None => std::env::current_dir().context("failed to determine current directory")?,
    };

    install_panic_hook();

    let (app_tx, mut app_rx) = mpsc::unbounded_channel::<AppEvent>();
    let git = GitService::discover(&cwd).await.ok().flatten();
    let initial_status = match &git {
        Some(svc) => svc
            .status()
            .await
            .unwrap_or_else(|_| RepoStatus::not_a_repo(svc.repo_name())),
        None => {
            let name = cwd
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| cwd.display().to_string());
            RepoStatus::not_a_repo(name)
        }
    };

    let mut watcher = start_watcher_if_repo(git.as_ref(), &app_tx);
    let config = apply_cli_overrides(Config::load_default(), &cli);
    let mut app = App::new(cwd, git, initial_status, app_tx.clone()).with_config(config);

    enable_raw_mode().context("failed to enable raw terminal mode")?;
    let mut stdout = io::stdout();
    enable_tui_modes(&mut stdout).context("failed to initialize alternate screen")?;
    let _cleanup = TerminalCleanup;

    let backend = CrosstermBackend::new(BufWriter::with_capacity(64 * 1024, stdout));
    let mut terminal = Terminal::new(backend).context("failed to create terminal")?;
    terminal.clear()?;

    run_loop(
        &mut terminal,
        &mut app,
        &mut app_rx,
        &mut watcher,
        &mut event_logger,
    )
    .await
}

async fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<BufWriter<Stdout>>>,
    app: &mut App,
    app_rx: &mut mpsc::UnboundedReceiver<AppEvent>,
    watcher: &mut Option<RepoWatcher>,
    event_logger: &mut Option<EventLogger>,
) -> Result<()> {
    let mut event_stream = EventStream::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(120));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut needs_redraw = true;

    while !app.should_quit {
        if app.watcher_dirty {
            app.watcher_dirty = false;
            *watcher = start_watcher_if_repo(app.git.as_ref(), &app.app_tx);
            needs_redraw = true;
        }

        if let Some(edit_path) = app.pending_editor_path.take() {
            drop(event_stream);
            if let Err(err) = open_file_in_editor(terminal, &edit_path) {
                app.status_message = Some(format!("Editor error: {err}"));
            }
            event_stream = EventStream::new();
            let _ = terminal.autoresize();
            app.trigger_live_refresh();
            needs_redraw = true;
        }

        if needs_redraw {
            terminal.draw(|frame| ui::render(frame, app))?;
            needs_redraw = false;
        }

        tokio::select! {
            maybe_term = event_stream.next() => {
                if let Some(Ok(ev)) = maybe_term
                    && handle_terminal_event_with_coalescing(terminal, app, ev, &mut event_stream, event_logger)
                {
                    needs_redraw = true;
                }
            }
            maybe_app = app_rx.recv() => {
                if let Some(ev) = maybe_app {
                    app.handle_event(ev);
                    while let Ok(more) = app_rx.try_recv() {
                        app.handle_event(more);
                    }
                    needs_redraw = true;
                }
            }
            _ = ticker.tick() => {
                if app.is_busy() {
                    app.handle_event(AppEvent::Tick);
                    needs_redraw = true;
                }
            }
        }
    }

    Ok(())
}

fn handle_terminal_event_with_coalescing(
    terminal: &mut Terminal<CrosstermBackend<BufWriter<Stdout>>>,
    app: &mut App,
    first: CrosstermEvent,
    event_stream: &mut EventStream,
    event_logger: &mut Option<EventLogger>,
) -> bool {
    let mut changed = process_single_term_event(terminal, app, first, event_logger);
    // Drain buffered terminal events (e.g. rapid touch-drag / wheel bursts / mouse moves / resize)
    for _ in 0..256 {
        if app.should_quit || app.pending_editor_path.is_some() {
            break;
        }
        let Some(Ok(next_ev)) = event_stream.next().now_or_never().flatten() else {
            break;
        };
        changed |= process_single_term_event(terminal, app, next_ev, event_logger);
    }
    changed
}

fn process_single_term_event(
    terminal: &mut Terminal<CrosstermBackend<BufWriter<Stdout>>>,
    app: &mut App,
    ev: CrosstermEvent,
    event_logger: &mut Option<EventLogger>,
) -> bool {
    if let Some(logger) = event_logger.as_mut() {
        logger.log(&ev);
    }
    match &ev {
        CrosstermEvent::Mouse(m) if matches!(m.kind, MouseEventKind::Moved) => return false,
        CrosstermEvent::Key(k) if k.kind == KeyEventKind::Release => return false,
        CrosstermEvent::Resize(_, _) => {
            let _ = terminal.autoresize();
        }
        _ => {}
    }
    app.handle_event(AppEvent::Terminal(ev));
    true
}

fn start_watcher_if_repo(
    git: Option<&GitService>,
    app_tx: &mpsc::UnboundedSender<AppEvent>,
) -> Option<RepoWatcher> {
    let svc = git?;
    RepoWatcher::start(svc.repo_root(), svc.git_dir(), app_tx.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::{Cli, apply_cli_overrides};
    use clap::Parser;
    use gitx::config::Config;

    #[test]
    fn cli_cursor_flags_override_config_and_conflict() {
        let none = Cli::try_parse_from(["gitx"]).unwrap();
        assert!(
            !apply_cli_overrides(
                Config {
                    hide_prompt_cursor: false
                },
                &none
            )
            .hide_prompt_cursor
        );
        assert!(
            apply_cli_overrides(
                Config {
                    hide_prompt_cursor: true
                },
                &none
            )
            .hide_prompt_cursor
        );

        let hide = Cli::try_parse_from(["gitx", "--hide-prompt-cursor"]).unwrap();
        assert!(
            apply_cli_overrides(
                Config {
                    hide_prompt_cursor: false
                },
                &hide
            )
            .hide_prompt_cursor
        );

        let show = Cli::try_parse_from(["gitx", "--show-prompt-cursor"]).unwrap();
        assert!(
            !apply_cli_overrides(
                Config {
                    hide_prompt_cursor: true
                },
                &show
            )
            .hide_prompt_cursor
        );

        assert!(
            Cli::try_parse_from(["gitx", "--hide-prompt-cursor", "--show-prompt-cursor"]).is_err()
        );
    }
}
