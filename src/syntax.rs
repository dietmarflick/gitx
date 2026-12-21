use std::path::Path;
use std::sync::OnceLock;

use serde::Serialize;

use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Theme, ThemeSet};
use syntect::parsing::{SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

use crate::theme::expand_tabs_from_col;

const TAB_WIDTH: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HighlightedSpan {
    pub text: String,
    pub fg: Option<(u8, u8, u8)>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

fn syntax_set() -> &'static SyntaxSet {
    static SS: OnceLock<SyntaxSet> = OnceLock::new();
    SS.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn highlight_theme() -> &'static Theme {
    static THEME: OnceLock<Theme> = OnceLock::new();
    THEME.get_or_init(|| {
        let ts = ThemeSet::load_defaults();
        ts.themes
            .get("base16-ocean.dark")
            .or_else(|| ts.themes.values().next())
            .cloned()
            .expect("syntect default themes should not be empty")
    })
}

fn resolve_syntax<'a>(ss: &'a SyntaxSet, path: &str) -> &'a SyntaxReference {
    let p = Path::new(path);
    if let Some(file_name) = p.file_name().and_then(|n| n.to_str()) {
        if let Some(syn) = ss.find_syntax_by_name(file_name) {
            return syn;
        }
        if file_name.eq_ignore_ascii_case("Cargo.lock") {
            return ss
                .find_syntax_by_extension("toml")
                .or_else(|| ss.find_syntax_by_extension("ini"))
                .unwrap_or_else(|| ss.find_syntax_plain_text());
        }
    }

    if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
        if let Some(syn) = ss.find_syntax_by_extension(ext) {
            return syn;
        }
        let lower = ext.to_ascii_lowercase();
        let fallback_ext = match lower.as_str() {
            "ts" | "tsx" | "mts" | "cts" | "jsx" | "mjs" | "cjs" => Some("js"),
            "toml" => Some("ini"),
            "ps1" | "psm1" | "psd1" | "zsh" | "fish" => Some("sh"),
            "mdx" => Some("md"),
            "jsonc" | "jsonl" => Some("json"),
            "yml" => Some("yaml"),
            _ => None,
        };
        if let Some(fb) = fallback_ext
            && let Some(syn) = ss.find_syntax_by_extension(fb)
        {
            return syn;
        }
    }

    ss.find_syntax_plain_text()
}

/// Highlights `content` line-by-line for the file at `path`.
/// Omits background colors so caller backgrounds (default or green added-line tint) apply cleanly.
pub fn highlight_code(path: &str, content: &str) -> Vec<Vec<HighlightedSpan>> {
    if content.is_empty() {
        return Vec::new();
    }

    let ss = syntax_set();
    let theme = highlight_theme();
    let syntax = resolve_syntax(ss, path);
    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut out = Vec::new();

    for line in LinesWithEndings::from(content) {
        let mut row: Vec<HighlightedSpan> = Vec::new();
        let mut col = 0usize;
        match highlighter.highlight_line(line, ss) {
            Ok(ranges) => {
                for (style, text) in ranges {
                    let clean = text.trim_end_matches(['\r', '\n']);
                    if clean.is_empty() {
                        continue;
                    }
                    let expanded = expand_tabs_from_col(clean, &mut col, TAB_WIDTH);
                    let fg = Some((style.foreground.r, style.foreground.g, style.foreground.b));
                    let bold = style.font_style.contains(FontStyle::BOLD);
                    let italic = style.font_style.contains(FontStyle::ITALIC);
                    let underline = style.font_style.contains(FontStyle::UNDERLINE);

                    if let Some(last) = row.last_mut()
                        && last.fg == fg
                        && last.bold == bold
                        && last.italic == italic
                        && last.underline == underline
                    {
                        last.text.push_str(&expanded);
                    } else {
                        row.push(HighlightedSpan {
                            text: expanded,
                            fg,
                            bold,
                            italic,
                            underline,
                        });
                    }
                }
            }
            Err(_) => {
                let clean = line.trim_end_matches(['\r', '\n']);
                if !clean.is_empty() {
                    let expanded = expand_tabs_from_col(clean, &mut col, TAB_WIDTH);
                    row.push(HighlightedSpan {
                        text: expanded,
                        fg: None,
                        bold: false,
                        italic: false,
                        underline: false,
                    });
                }
            }
        }
        out.push(row);
    }

    out
}
