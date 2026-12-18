# gitx

A lightweight, responsive, cross-platform terminal Git UI written in Rust, inspired by modern CLI coding agents.

Designed to work seamlessly across **Linux**, **Windows 10+**, and **macOS**—from narrow mobile phone terminals (40–60 columns with virtual keyboard resize handling and touch gestures) up to wide desktop monitors.

![gitx screenshot](screenshot.png)

## Installation

### Linux (x64 & arm64)

```sh
curl -fsSL https://raw.githubusercontent.com/dietmarflick/gitx/main/install.sh | sh
```

### Windows (x64 & arm64, PowerShell)

```powershell
irm https://raw.githubusercontent.com/dietmarflick/gitx/main/install.ps1 | iex
```

Optional environment variable overrides:
- `GITX_VERSION` — install a specific release tag (default: `latest`, e.g. `v0.1.0`)
- `GITX_INSTALL_DIR` — override target bin directory (defaults to `$PREFIX/bin` on Termux or `~/.local/bin` on Linux, and `%LOCALAPPDATA%\Programs\gitx\bin` on Windows)

Run `gitx` in any repository:

```sh
gitx
gitx -C /path/to/repo
```

### Configuration (`~/.gitx.config`)

Both installers create a default `~/.gitx.config` (`%USERPROFILE%\.gitx.config` on Windows) if one does not already exist, leaving existing configs untouched on updates:

```ini
# Set to true to keep the terminal cursor off the prompt input (useful on mobile
# terminals like Pixel Terminal to avoid triggering the virtual keyboard).
hide_prompt_cursor = false
```

You can also override this per run from the command line with `--hide-prompt-cursor` or `--show-prompt-cursor`.

## Features

- **Responsive Layout & Live Resize**: Adapts automatically across compact mobile (`< 60` cols), medium (`60–109` cols), wide desktop (`≥ 110` cols), and low-height (`< 14` rows, e.g. on-screen keyboard open) viewports.
- **Agent-Style Workspace**:
  - Scrollable startup banner that naturally scrolls upward as shell command output accumulates.
  - Streaming shell execution with ANSI color support, `cd` directory tracking, and `Ctrl+C` cancellation.
  - Live bottom status bar showing current branch, ahead/behind counts, and staged/unstaged/untracked/conflict indicators.
- **Live Repository Watching**: Debounced filesystem watcher updates the status bar and open views automatically when external tools or agents modify the repository.
- **Interactive Git Views**:
  - `/explore` — Color-coded folder file tree (clean, modified, added, deleted, untracked, conflicted) with folder folding and `Enter` opening files directly in the syntax-highlighted viewer.
  - `/changes` — Working tree changes grouped by staged, unstaged, and untracked files.
  - `/commits` — Paginated repository commit log with drill-down to changed files and diffs.
  - `/tree` — Visual Unicode commit graph with per-branch lane colors.
- **Dual File Viewer (Diff & Syntax-Highlighted Editor View)**:
  - **Unified Diff** with intra-line word-diff emphasis and soft-wrapping (`↪` continuation gutter).
  - **Editor File View** (`v` or header `File`/`Diff` pill) with pure-Rust `syntect` syntax highlighting, line numbers, and full-width green background highlighting on added lines.
- **Mobile Touch & Mouse Friendly**: Tap/click selection, wheel & touch-drag scrolling, tappable `[ / ]` slash-menu pill on the status bar, double-tap or swipe-right to go back without opening an on-screen keyboard.

## Slash Commands

Type `/` in the prompt (or tap the **` / `** pill at the bottom-right) to open and live-filter the command menu:

| Command | Description |
| :--- | :--- |
| `/explore` | Browse folder files as a color-coded tree |
| `/changes` | View staged, unstaged, and untracked changes |
| `/commits` | Browse repository commit history |
| `/tree` | Visual Git commit graph & branch topology |
| `/clear` | Clear shell output stream |
| `/help` | Show keyboard, mouse & touch shortcut guide |
| `/quit` | Exit `gitx` |

## Controls

### Keyboard

| Context | Key | Action |
| :--- | :--- | :--- |
| **Prompt** | `/` | Open live-filtering slash-command menu |
| **Prompt** | `Up` / `Down` | Cycle command history (or menu items when open) |
| **Prompt** | `Tab` / `Enter` | Autocomplete / execute command |
| **Lists & Views** | `Up` / `Down` (`j` / `k`) | Navigate items or scroll |
| **Lists & Views** | `Enter` | Open selected item (`Editor` view from `/explore`, `Diff` from `/changes` or commits) |
| **Lists & Views** | `Esc` / `Backspace` | Go back one screen (or close view back to prompt) |
| **`/explore`** | `Left` / `Right` | Collapse/expand folder or jump to parent folder |
| **`/explore`** | `c` | Collapse all / expand all folders |
| **Files** | `e` | Open highlighted file in `$VISUAL` / `$EDITOR` (suspends & restores TUI) |
| **Files** | `l` | Open commit log scoped to the highlighted file |
| **File Viewer** | `v` | Toggle between `File` (syntax-highlighted editor) and `Diff` views |
| **File Viewer** | `n` / `p` | Jump to next / previous added block or diff hunk |
| **File Viewer** | `w` | Toggle soft-wrapping |
| **Global** | `Ctrl+C` | Stop running shell command, clear prompt, or exit |

### Mouse & Mobile Touch

- **Tap / Click**: Select rows, toggle folders, or activate header/status pills (` / `, `▲`, `▼`, `←`, `File`/`Diff`, `↓`, `⊟ Fold` / `⊞ All`), and tap or drag the right-edge scrollbar.
- **Second Tap / Double-Tap on a file row**: Open the file.
- **Double-Tap** (in file viewer or empty space) or **Swipe Right**: Navigate back one screen.
- **Scroll Wheel / Vertical Drag**: Scroll shell output, lists, and file views smoothly.

## Requirements & Building from Source

- **Git** installed and available on `PATH`
- **Rust toolchain** (edition 2024, tested with Rust `1.99.1`)

```bash
git clone https://github.com/dietmarflick/gitx.git
cd gitx
cargo build --release
```

Run `gitx` in the current directory or point it at any repository with `-C`:

```bash
./target/release/gitx
./target/release/gitx -C /path/to/repo
```

## Releases

Pushing a version tag triggers `.github/workflows/release.yml` to build and publish `linux-x64`, `linux-arm64`, `windows-x64`, and `windows-arm64` archives along with `checksums.txt`:

```bash
git tag v0.1.0
git push origin v0.1.0
```

## License

Licensed under the [MIT License](LICENSE).
