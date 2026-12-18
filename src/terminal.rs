use std::io::{self, Write};

use crossterm::execute;
use crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen};

/// Enables alternate screen, touch-friendly mouse reporting, and Alternate Scroll Mode (`?1007h`).
///
/// On Unix we intentionally omit `?1003h` (Any-Event hover tracking) and `?1015h` because `?1003h`
/// floods web/mobile terminals (`ttyd`/`xterm.js`) and interferes with touch scrolling while `?1006h`
/// + `?1002h` + `?1000h` already delivers clicks, drags, and wheel/scroll gestures cleanly.
pub fn enable_tui_modes(out: &mut impl Write) -> io::Result<()> {
    execute!(out, EnterAlternateScreen)?;

    #[cfg(unix)]
    {
        out.write_all(b"\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[?1007h")?;
    }

    #[cfg(windows)]
    {
        use crossterm::event::EnableMouseCapture;
        execute!(out, EnableMouseCapture)?;
        out.write_all(b"\x1b[?1007h")?;
    }

    out.flush()
}

/// Restores terminal modes enabled by [`enable_tui_modes`] and leaves the alternate screen.
pub fn disable_tui_modes(out: &mut impl Write) -> io::Result<()> {
    #[cfg(unix)]
    {
        out.write_all(b"\x1b[?1007l\x1b[?1006l\x1b[?1002l\x1b[?1000l")?;
    }

    #[cfg(windows)]
    {
        use crossterm::event::DisableMouseCapture;
        out.write_all(b"\x1b[?1007l")?;
        execute!(out, DisableMouseCapture)?;
    }

    execute!(out, LeaveAlternateScreen)?;
    out.flush()
}
