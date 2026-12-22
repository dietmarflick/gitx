use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

pub const CONFIG_FILE_NAME: &str = ".gitx.conf";
pub const DEFAULT_FONT_SIZE: u16 = 14;
pub const MIN_FONT_SIZE: u16 = 10;
pub const MAX_FONT_SIZE: u16 = 28;
pub const DEFAULT_LIST_SPACING: u16 = 5;
pub const MIN_LIST_SPACING: u16 = 0;
pub const MAX_LIST_SPACING: u16 = 16;

fn default_font_size() -> u16 {
    DEFAULT_FONT_SIZE
}

fn default_list_spacing() -> u16 {
    DEFAULT_LIST_SPACING
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn from_config_str(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PullStrategy {
    #[default]
    FfOnly,
    Merge,
    Rebase,
}

impl PullStrategy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FfOnly => "ff-only",
            Self::Merge => "merge",
            Self::Rebase => "rebase",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FfOnly => "ff-only",
            Self::Merge => "merge",
            Self::Rebase => "rebase",
        }
    }

    pub fn git_flag(self) -> &'static str {
        match self {
            Self::FfOnly => "--ff-only",
            Self::Merge => "--no-rebase",
            Self::Rebase => "--rebase",
        }
    }

    pub fn from_config_str(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "ff-only" | "ff_only" | "ffonly" => Some(Self::FfOnly),
            "merge" | "no-rebase" => Some(Self::Merge),
            "rebase" => Some(Self::Rebase),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FontFamily {
    #[default]
    SystemMono,
    Cascadia,
    Jetbrains,
    FiraCode,
    Consolas,
    SystemSans,
}

impl FontFamily {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SystemMono => "system-mono",
            Self::Cascadia => "cascadia",
            Self::Jetbrains => "jetbrains",
            Self::FiraCode => "fira-code",
            Self::Consolas => "consolas",
            Self::SystemSans => "system-sans",
        }
    }

    pub fn from_config_str(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "system-mono" | "mono" | "default" => Some(Self::SystemMono),
            "cascadia" | "cascadia-mono" | "cascadia-code" => Some(Self::Cascadia),
            "jetbrains" | "jetbrains-mono" => Some(Self::Jetbrains),
            "fira-code" | "firacode" | "fira" => Some(Self::FiraCode),
            "consolas" => Some(Self::Consolas),
            "system-sans" | "sans" => Some(Self::SystemSans),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitxConfig {
    #[serde(default = "default_font_size")]
    pub font_size: u16,
    #[serde(default = "default_list_spacing")]
    pub list_spacing: u16,
    #[serde(default)]
    pub font_family: FontFamily,
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default)]
    pub pull_strategy: PullStrategy,
}

impl Default for GitxConfig {
    fn default() -> Self {
        Self {
            font_size: DEFAULT_FONT_SIZE,
            list_spacing: DEFAULT_LIST_SPACING,
            font_family: FontFamily::SystemMono,
            theme: ThemeMode::Dark,
            pull_strategy: PullStrategy::FfOnly,
        }
    }
}

impl GitxConfig {
    pub fn clamp_font_size(size: u16) -> u16 {
        size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
    }

    pub fn clamp_list_spacing(spacing: u16) -> u16 {
        spacing.clamp(MIN_LIST_SPACING, MAX_LIST_SPACING)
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
            if let Some((key, value)) = trimmed.split_once('=') {
                match key.trim() {
                    "font_size" => {
                        if let Ok(parsed) = value.trim().parse::<u16>() {
                            cfg.font_size = Self::clamp_font_size(parsed);
                        }
                    }
                    "list_spacing" => {
                        if let Ok(parsed) = value.trim().parse::<u16>() {
                            cfg.list_spacing = Self::clamp_list_spacing(parsed);
                        }
                    }
                    "font_family" => {
                        if let Some(font) = FontFamily::from_config_str(value) {
                            cfg.font_family = font;
                        }
                    }
                    "theme" => {
                        if let Some(theme) = ThemeMode::from_config_str(value) {
                            cfg.theme = theme;
                        }
                    }
                    "pull_strategy" => {
                        if let Some(strategy) = PullStrategy::from_config_str(value) {
                            cfg.pull_strategy = strategy;
                        }
                    }
                    _ => {}
                }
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
        let spacing = Self::clamp_list_spacing(self.list_spacing);
        let font = self.font_family.as_str();
        let theme = self.theme.as_str();
        let pull_strategy = self.pull_strategy.as_str();
        let content = format!(
            "# gitx configuration\nfont_size={size}\nlist_spacing={spacing}\nfont_family={font}\ntheme={theme}\npull_strategy={pull_strategy}\n"
        );
        std::fs::write(path, content)?;
        Ok(())
    }
}
