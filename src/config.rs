use std::path::{Path, PathBuf};

pub const CONFIG_FILE_NAME: &str = ".gitx.config";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub hide_prompt_cursor: bool,
}

impl Config {
    /// Loads configuration from `~/.gitx.config` (`%USERPROFILE%\.gitx.config` on Windows).
    /// Returns [`Config::default`] when the file is missing or unreadable.
    pub fn load_default() -> Self {
        match default_config_path() {
            Some(path) => Self::load_from_path(&path),
            None => Self::default(),
        }
    }

    /// Loads configuration from `path`, returning [`Config::default`] if missing or unreadable.
    pub fn load_from_path(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(raw) => parse_config(&raw),
            Err(_) => Self::default(),
        }
    }
}

/// Returns the default path to `.gitx.config` in the user's home directory.
pub fn default_config_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(|h| PathBuf::from(h).join(CONFIG_FILE_NAME))
    }

    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(CONFIG_FILE_NAME))
    }
}

/// Parses `key = value` settings from `.gitx.config` content.
pub fn parse_config(raw: &str) -> Config {
    let mut cfg = Config::default();
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(raw);

    for line in stripped.lines() {
        let no_comment = strip_comment(line).trim();
        if no_comment.is_empty() {
            continue;
        }
        let Some((raw_key, raw_val)) = no_comment.split_once('=') else {
            continue;
        };

        let key = raw_key.trim().to_ascii_lowercase().replace('-', "_");
        let val = unquote(raw_val.trim());

        if key == "hide_prompt_cursor"
            && let Some(parsed) = parse_bool(val)
        {
            cfg.hide_prompt_cursor = parsed;
        }
    }

    cfg
}

fn strip_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '#' if !in_single && !in_double => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn unquote(val: &str) -> &str {
    if val.len() >= 2
        && ((val.starts_with('"') && val.ends_with('"'))
            || (val.starts_with('\'') && val.ends_with('\'')))
    {
        &val[1..val.len() - 1]
    } else {
        val
    }
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}
