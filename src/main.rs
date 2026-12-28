use std::io::{self, BufWriter, IsTerminal, Stdout, Write};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event as CrosstermEvent, EventStream, KeyEventKind,
    MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures::{FutureExt, StreamExt};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use tokio::sync::mpsc;

use gitx::app::App;
use gitx::editor::open_file_in_editor;
use gitx::event::AppEvent;
use gitx::git::{GitService, RepoStatus};
use gitx::ui;
use gitx::watcher::RepoWatcher;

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

    /// Start the web UI alongside the TUI (default port: 8787)
    #[arg(
        short = 'w',
        long = "web",
        value_name = "PORT",
        num_args = 0..=1,
        default_missing_value = "8787"
    )]
    web: Option<u16>,

    /// Launch the default web browser when starting with --web/-w
    #[arg(short = 'l', long = "launch")]
    launch: bool,

    /// Expose the web UI on all network interfaces (0.0.0.0) instead of loopback only
    #[arg(short = 'n', long = "network")]
    network: bool,

    /// Kill any existing gitx instance listening on the same port
    #[arg(short = 'k', long = "force-kill")]
    force_kill: bool,
}

fn expand_combined_web_flags(args: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    for arg in args {
        if let Some(chars) = arg.strip_prefix('-')
            && !chars.starts_with('-')
            && chars.len() >= 2
            && chars.contains('w')
            && chars.chars().all(|c| matches!(c, 'w' | 'l' | 'n' | 'k'))
        {
            // Place `-l`/`-n`/`-k` before `-w` so `-wln 9000` still binds `9000` as `-w`'s port.
            for c in chars.chars() {
                if c != 'w' {
                    out.push(format!("-{c}"));
                }
            }
            out.push("-w".to_string());
        } else {
            out.push(arg);
        }
    }
    out
}

use gitx::open_default_browser;

struct TerminalCleanup;

impl Drop for TerminalCleanup {
    fn drop(&mut self) {
        restore_terminal_state();
    }
}

fn restore_terminal_state() {
    let _ = disable_raw_mode();
    let mut out = io::stdout();
    let _ = execute!(out, DisableMouseCapture, LeaveAlternateScreen);
    let _ = out.flush();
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
    let cli = Cli::parse_from(expand_combined_web_flags(std::env::args()));
    let cwd = match cli.dir {
        Some(dir) => std::fs::canonicalize(&dir)
            .with_context(|| format!("failed to access directory: {}", dir.display()))?,
        None => std::env::current_dir().context("failed to determine current directory")?,
    };

    let git = GitService::discover(&cwd).await.ok().flatten();

    let mut startup_web: Option<gitx::web::ServerHandle> = None;
    let mut startup_warnings: Vec<String> = Vec::new();

    if let Some(port) = cli.web {
        if cli.force_kill
            && port != 0
            && let Err(err) = gitx::web::kill_existing_gitx_on_port(port).await
        {
            startup_warnings.push(format!(
                "Warning: failed to stop existing gitx on port {port}: {err}"
            ));
        }
        let mut handle =
            gitx::web::start_server(cwd.clone(), git.clone(), port, cli.network).await?;
        if cli.launch
            && let Err(err) = open_default_browser(handle.url())
        {
            startup_warnings.push(format!("Failed to launch browser: {err}"));
        }

        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            for warning in startup_warnings {
                eprintln!("{warning}");
            }
            println!("gitx web UI:");
            println!("{}", handle.url());
            if let Some(net_url) = &handle.network_url {
                println!("Network: {net_url}");
            }
            if cli.network {
                println!(
                    "Listening on {} (network accessible, HTTP without TLS — press Ctrl+C to stop)",
                    handle.addr
                );
            } else {
                println!("Listening on 127.0.0.1 only (press Ctrl+C to stop)");
            }
            let _ = tokio::signal::ctrl_c().await;
            handle.stop();
            return Ok(());
        }

        startup_web = Some(handle);
    }

    install_panic_hook();

    let (app_tx, mut app_rx) = mpsc::unbounded_channel::<AppEvent>();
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
    let opens_explore = git.is_none();
    let mut app = App::new(cwd, git, initial_status, app_tx.clone());
    if opens_explore {
        app.open_explore();
    }
    if let Some(handle) = startup_web {
        app.handle_event(AppEvent::WebServerStarted(Box::new(handle)));
    }
    for warning in startup_warnings {
        app.handle_event(AppEvent::WebServerFailed(warning));
    }

    enable_raw_mode().context("failed to enable raw terminal mode")?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)
        .context("failed to initialize alternate screen")?;
    let _cleanup = TerminalCleanup;

    let backend = CrosstermBackend::new(BufWriter::with_capacity(64 * 1024, stdout));
    let mut terminal = Terminal::new(backend).context("failed to create terminal")?;
    terminal.clear()?;

    run_loop(&mut terminal, &mut app, &mut app_rx, &mut watcher).await
}

async fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<BufWriter<Stdout>>>,
    app: &mut App,
    app_rx: &mut mpsc::UnboundedReceiver<AppEvent>,
    watcher: &mut Option<RepoWatcher>,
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
                    && handle_terminal_event_with_coalescing(terminal, app, ev, &mut event_stream)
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
) -> bool {
    let mut changed = process_single_term_event(terminal, app, first);
    // Drain buffered terminal events (e.g. rapid touch-drag / wheel bursts / mouse moves / resize)
    for _ in 0..256 {
        if app.should_quit || app.pending_editor_path.is_some() {
            break;
        }
        let Some(Ok(next_ev)) = event_stream.next().now_or_never().flatten() else {
            break;
        };
        changed |= process_single_term_event(terminal, app, next_ev);
    }
    changed
}

fn process_single_term_event(
    terminal: &mut Terminal<CrosstermBackend<BufWriter<Stdout>>>,
    app: &mut App,
    ev: CrosstermEvent,
) -> bool {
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
