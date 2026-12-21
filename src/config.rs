use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

pub const CONFIG_FILE_NAME: &str = ".gitx.conf";
pub const DEFAULT_FONT_SIZE: u16 = 14;
pub const MIN_FONT_SIZE: u16 = 10;
pub const MAX_FONT_SIZE: u16 = 28;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitxConfig {
    pub font_size: u16,
}

impl Default for GitxConfig {
    fn default() -> Self {
        Self {
            font_size: DEFAULT_FONT_SIZE,
        }
    }
}

impl GitxConfig {
    pub fn clamp_font_size(size: u16) -> u16 {
        size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
    }

    pub fn config_path() -> Option<PathBuf> {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(|home| PathBuf::from(home).join(CONFIG_FILE_NAME))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(content) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse(&content)
    }

    pub fn parse(content: &str) -> Self {
        let mut cfg = Self::default();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = trimmed.split_once('=')
                && key.trim() == "font_size"
                && let Ok(parsed) = value.trim().parse::<u16>()
            {
                cfg.font_size = Self::clamp_font_size(parsed);
            }
        }
        cfg
    }

    pub fn save(&self) -> Result<()> {
        let Some(path) = Self::config_path() else {
            return Ok(());
        };
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        let size = Self::clamp_font_size(self.font_size);
        let content = format!("# gitx configuration\nfont_size={size}\n");
        std::fs::write(path, content)?;
        Ok(())
    }
}
