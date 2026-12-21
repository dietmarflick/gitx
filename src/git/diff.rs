use std::collections::HashSet;

use anyhow::{Result, bail};
use serde::Serialize;
use similar::{ChangeTag, TextDiff};

use crate::syntax::{HighlightedSpan, highlight_code};
use crate::theme::expand_tabs_from_col;

use super::GitService;

const MAX_UNTRACKED_PREVIEW_BYTES: usize = 512 * 1024;
const MAX_EDITOR_PREVIEW_BYTES: usize = 512 * 1024;
const MAX_INLINE_BLOCK_LINES: usize = 64;
const TAB_WIDTH: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffSource {
    WorkingStaged { path: String },
    WorkingUnstaged { path: String },
    WorkingUntracked { path: String },
    WorkingFile { path: String },
    CommitFile { oid: String, path: String },
}

impl DiffSource {
    pub fn path(&self) -> &str {
        match self {
            Self::WorkingStaged { path }
            | Self::WorkingUnstaged { path }
            | Self::WorkingUntracked { path }
            | Self::WorkingFile { path }
            | Self::CommitFile { path, .. } => path,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::WorkingStaged { .. } => "staged",
            Self::WorkingUnstaged { .. } => "unstaged",
            Self::WorkingUntracked { .. } => "untracked",
            Self::WorkingFile { .. } => "working",
            Self::CommitFile { .. } => "commit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
    NoNewline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InlineSegment {
    pub text: String,
    pub emphasized: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub segments: Vec<InlineSegment>,
}

impl DiffLine {
    pub fn plain(
        kind: DiffLineKind,
        old_line: Option<usize>,
        new_line: Option<usize>,
        text: String,
    ) -> Self {
        Self {
            kind,
            old_line,
            new_line,
            segments: vec![InlineSegment {
                text,
                emphasized: false,
            }],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffHunk {
    pub header: String,
    pub old_start: usize,
    pub new_start: usize,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiffDocument {
    pub path: String,
    pub source_label: String,
    pub additions: usize,
    pub deletions: usize,
    pub is_binary: bool,
    pub notice: Option<String>,
    pub hunks: Vec<DiffHunk>,
}

impl DiffDocument {
    /// Returns the set of 1-based line numbers in the target file that were added or modified.
    pub fn added_line_numbers(&self) -> HashSet<usize> {
        let mut set = HashSet::new();
        for hunk in &self.hunks {
            for line in &hunk.lines {
                if line.kind == DiffLineKind::Added
                    && let Some(ln) = line.new_line
                {
                    set.insert(ln);
                }
            }
        }
        set
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EditorFileLine {
    pub line_no: usize,
    pub is_added: bool,
    pub spans: Vec<HighlightedSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EditorFileDocument {
    pub path: String,
    pub source_label: String,
    pub lines: Vec<EditorFileLine>,
    pub added_line_count: usize,
    pub is_binary: bool,
    pub notice: Option<String>,
}

pub async fn query_editor_file(
    git: &GitService,
    source: &DiffSource,
    added_lines: HashSet<usize>,
) -> Result<EditorFileDocument> {
    let path = source.path().to_string();
    let label = source.label().to_string();

    let raw_bytes: Option<Vec<u8>> = match source {
        DiffSource::WorkingUnstaged { path }
        | DiffSource::WorkingUntracked { path }
        | DiffSource::WorkingFile { path } => {
            let full_path = git.repo_root().join(path);
            tokio::task::spawn_blocking(move || read_limited_file(&full_path)).await??
        }
        DiffSource::WorkingStaged { path } => {
            let spec = format!(":{path}");
            let out = git.run_git_raw(&["show", &spec]).await?;
            if out.status.success() {
                Some(out.stdout)
            } else {
                None
            }
        }
        DiffSource::CommitFile { oid, path } => {
            let spec = format!("{oid}:{path}");
            let out = git.run_git_raw(&["show", &spec]).await?;
            if out.status.success() {
                Some(out.stdout)
            } else {
                None
            }
        }
    };

    let Some(bytes) = raw_bytes else {
        let notice = match source {
            DiffSource::WorkingUnstaged { .. }
            | DiffSource::WorkingUntracked { .. }
            | DiffSource::WorkingFile { .. } => {
                "File deleted or missing in working tree — press v for Diff view.".to_string()
            }
            DiffSource::WorkingStaged { .. } => {
                "File deleted in staged index — press v for Diff view.".to_string()
            }
            DiffSource::CommitFile { .. } => {
                "File deleted in this commit — press v for Diff view.".to_string()
            }
        };
        return Ok(EditorFileDocument {
            path,
            source_label: label,
            lines: Vec::new(),
            added_line_count: 0,
            is_binary: false,
            notice: Some(notice),
        });
    };

    let is_untracked = matches!(source, DiffSource::WorkingUntracked { .. });
    tokio::task::spawn_blocking(move || {
        build_editor_document(&path, &label, &bytes, is_untracked, &added_lines)
    })
    .await?
}

/// Loads and syntax-highlights a local file without requiring a Git repository.
pub async fn load_local_editor_file(
    base_dir: &std::path::Path,
    rel_path: &str,
) -> Result<EditorFileDocument> {
    let full_path = base_dir.join(rel_path);
    let path_str = rel_path.to_string();
    tokio::task::spawn_blocking(move || {
        let Some(bytes) = read_limited_file(&full_path)? else {
            return Ok(EditorFileDocument {
                path: path_str,
                source_label: "local".to_string(),
                lines: Vec::new(),
                added_line_count: 0,
                is_binary: false,
                notice: Some("File not found on disk.".to_string()),
            });
        };
        build_editor_document(&path_str, "local", &bytes, false, &HashSet::new())
    })
    .await?
}

fn read_limited_file(full_path: &std::path::Path) -> Result<Option<Vec<u8>>> {
    use std::io::Read as _;

    let Ok(meta) = std::fs::metadata(full_path) else {
        return Ok(None);
    };
    if meta.is_dir() {
        return Ok(None);
    }
    let file = std::fs::File::open(full_path)?;
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(MAX_EDITOR_PREVIEW_BYTES + 1));
    file.take((MAX_EDITOR_PREVIEW_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

fn build_editor_document(
    path: &str,
    source_label: &str,
    bytes: &[u8],
    all_added: bool,
    added_lines: &HashSet<usize>,
) -> Result<EditorFileDocument> {
    let truncated = bytes.len() > MAX_EDITOR_PREVIEW_BYTES;
    let slice = if truncated {
        &bytes[..MAX_EDITOR_PREVIEW_BYTES]
    } else {
        bytes
    };

    if slice.contains(&0) {
        return Ok(EditorFileDocument {
            path: path.to_string(),
            source_label: source_label.to_string(),
            lines: Vec::new(),
            added_line_count: 0,
            is_binary: true,
            notice: Some(format!("Binary file ({} bytes)", bytes.len())),
        });
    }

    let text = String::from_utf8_lossy(slice).replace("\r\n", "\n");
    if text.is_empty() {
        return Ok(EditorFileDocument {
            path: path.to_string(),
            source_label: source_label.to_string(),
            lines: Vec::new(),
            added_line_count: 0,
            is_binary: false,
            notice: Some("Empty file.".to_string()),
        });
    }

    let highlighted = highlight_code(path, &text);
    let mut added_count = 0usize;
    let lines: Vec<EditorFileLine> = highlighted
        .into_iter()
        .enumerate()
        .map(|(idx, spans)| {
            let line_no = idx + 1;
            let is_added = all_added || added_lines.contains(&line_no);
            if is_added {
                added_count += 1;
            }
            EditorFileLine {
                line_no,
                is_added,
                spans,
            }
        })
        .collect();

    let notice = if truncated {
        Some("File preview truncated at 512 KB.".to_string())
    } else {
        None
    };

    Ok(EditorFileDocument {
        path: path.to_string(),
        source_label: source_label.to_string(),
        lines,
        added_line_count: added_count,
        is_binary: false,
        notice,
    })
}

pub async fn query_diff(git: &GitService, source: &DiffSource) -> Result<DiffDocument> {
    match source {
        DiffSource::WorkingUntracked { path } => load_untracked_diff(git, path).await,
        DiffSource::WorkingStaged { path } => {
            let out = git
                .run_git_text(&["diff", "--cached", "-M", "--no-color", "--", path])
                .await?;
            if out.status_code != 0 {
                bail!("git diff --cached failed: {}", out.stderr.trim());
            }
            Ok(parse_unified_diff(path, source.label(), &out.stdout))
        }
        DiffSource::WorkingUnstaged { path } => {
            let out = git
                .run_git_text(&["diff", "-M", "--no-color", "--", path])
                .await?;
            if out.status_code != 0 {
                bail!("git diff failed: {}", out.stderr.trim());
            }
            Ok(parse_unified_diff(path, source.label(), &out.stdout))
        }
        DiffSource::WorkingFile { path } => {
            let head_out = git
                .run_git_text(&["diff", "HEAD", "-M", "--no-color", "--", path])
                .await?;
            if head_out.status_code == 0 {
                Ok(parse_unified_diff(path, source.label(), &head_out.stdout))
            } else {
                // Unborn branch (no HEAD yet): fall back to staged diff
                let cached_out = git
                    .run_git_text(&["diff", "--cached", "-M", "--no-color", "--", path])
                    .await?;
                if cached_out.status_code == 0 {
                    Ok(parse_unified_diff(path, source.label(), &cached_out.stdout))
                } else {
                    Ok(parse_unified_diff(path, source.label(), ""))
                }
            }
        }
        DiffSource::CommitFile { oid, path } => {
            let out = git
                .run_git_text(&[
                    "show",
                    "--patch",
                    "-M",
                    "--no-color",
                    "--format=",
                    oid,
                    "--",
                    path,
                ])
                .await?;
            if out.status_code != 0 {
                bail!("git show failed: {}", out.stderr.trim());
            }
            Ok(parse_unified_diff(
                path,
                &oid.chars().take(7).collect::<String>(),
                &out.stdout,
            ))
        }
    }
}

async fn load_untracked_diff(git: &GitService, rel_path: &str) -> Result<DiffDocument> {
    let full_path = git.repo_root().join(rel_path);
    let rel = rel_path.to_string();

    tokio::task::spawn_blocking(move || load_untracked_diff_sync(&full_path, &rel)).await?
}

fn load_untracked_diff_sync(full_path: &std::path::Path, rel_path: &str) -> Result<DiffDocument> {
    use std::io::Read as _;

    let Ok(meta) = std::fs::metadata(full_path) else {
        return Ok(DiffDocument {
            path: rel_path.to_string(),
            source_label: "untracked".to_string(),
            additions: 0,
            deletions: 0,
            is_binary: false,
            notice: Some("File no longer exists on disk.".to_string()),
            hunks: Vec::new(),
        });
    };
    if meta.is_dir() {
        return Ok(DiffDocument {
            path: rel_path.to_string(),
            source_label: "untracked".to_string(),
            additions: 0,
            deletions: 0,
            is_binary: false,
            notice: Some("Untracked directory.".to_string()),
            hunks: Vec::new(),
        });
    }

    let file = std::fs::File::open(full_path)?;
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(MAX_UNTRACKED_PREVIEW_BYTES + 1));
    file.take((MAX_UNTRACKED_PREVIEW_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;

    let truncated = bytes.len() > MAX_UNTRACKED_PREVIEW_BYTES;
    let slice = if truncated {
        &bytes[..MAX_UNTRACKED_PREVIEW_BYTES]
    } else {
        &bytes[..]
    };

    if slice.contains(&0) {
        return Ok(DiffDocument {
            path: rel_path.to_string(),
            source_label: "untracked".to_string(),
            additions: 0,
            deletions: 0,
            is_binary: true,
            notice: Some(format!("Binary untracked file ({} bytes)", meta.len())),
            hunks: Vec::new(),
        });
    }

    let text = String::from_utf8_lossy(slice).replace("\r\n", "\n");
    let raw_lines: Vec<&str> = if text.is_empty() {
        Vec::new()
    } else {
        text.lines().collect()
    };

    let count = raw_lines.len();
    let lines = raw_lines
        .into_iter()
        .enumerate()
        .map(|(idx, line)| {
            let mut col = 0usize;
            let expanded = expand_tabs_from_col(line, &mut col, TAB_WIDTH);
            DiffLine::plain(DiffLineKind::Added, None, Some(idx + 1), expanded)
        })
        .collect();

    let hunks = if count > 0 {
        vec![DiffHunk {
            header: format!("@@ -0,0 +1,{count} @@ (new file)"),
            old_start: 0,
            new_start: 1,
            lines,
        }]
    } else {
        Vec::new()
    };

    let notice = if truncated {
        Some("Preview truncated at 512 KB.".to_string())
    } else if count == 0 {
        Some("Empty untracked file.".to_string())
    } else {
        None
    };

    Ok(DiffDocument {
        path: rel_path.to_string(),
        source_label: "untracked".to_string(),
        additions: count,
        deletions: 0,
        is_binary: false,
        notice,
        hunks,
    })
}

pub fn parse_unified_diff(path: &str, source_label: &str, raw: &str) -> DiffDocument {
    let mut doc = DiffDocument {
        path: path.to_string(),
        source_label: source_label.to_string(),
        additions: 0,
        deletions: 0,
        is_binary: false,
        notice: None,
        hunks: Vec::new(),
    };

    let mut current_hunk: Option<DiffHunk> = None;
    let mut old_ln: usize = 0;
    let mut new_ln: usize = 0;
    let mut meta_notes: Vec<String> = Vec::new();

    for line in raw.lines() {
        if line.starts_with("Binary files ") || line == "GIT binary patch" {
            doc.is_binary = true;
            meta_notes.push(line.to_string());
            continue;
        }
        if line.starts_with("@@ ") {
            if let Some(mut hunk) = current_hunk.take() {
                apply_inline_highlights(&mut hunk);
                doc.hunks.push(hunk);
            }
            let (o_start, n_start) = parse_hunk_header_starts(line);
            old_ln = o_start;
            new_ln = n_start;
            current_hunk = Some(DiffHunk {
                header: line.to_string(),
                old_start: o_start,
                new_start: n_start,
                lines: Vec::new(),
            });
            continue;
        }

        if let Some(hunk) = current_hunk.as_mut() {
            let mut col = 0usize;
            if let Some(rest) = line.strip_prefix('+') {
                doc.additions += 1;
                hunk.lines.push(DiffLine::plain(
                    DiffLineKind::Added,
                    None,
                    Some(new_ln),
                    expand_tabs_from_col(rest, &mut col, TAB_WIDTH),
                ));
                new_ln += 1;
            } else if let Some(rest) = line.strip_prefix('-') {
                doc.deletions += 1;
                hunk.lines.push(DiffLine::plain(
                    DiffLineKind::Removed,
                    Some(old_ln),
                    None,
                    expand_tabs_from_col(rest, &mut col, TAB_WIDTH),
                ));
                old_ln += 1;
            } else if let Some(rest) = line.strip_prefix(' ') {
                hunk.lines.push(DiffLine::plain(
                    DiffLineKind::Context,
                    Some(old_ln),
                    Some(new_ln),
                    expand_tabs_from_col(rest, &mut col, TAB_WIDTH),
                ));
                old_ln += 1;
                new_ln += 1;
            } else if line.starts_with('\\') {
                hunk.lines.push(DiffLine::plain(
                    DiffLineKind::NoNewline,
                    None,
                    None,
                    line.to_string(),
                ));
            }
        } else if line.starts_with("rename from ")
            || line.starts_with("rename to ")
            || line.starts_with("old mode ")
            || line.starts_with("new mode ")
            || line.starts_with("new file mode ")
            || line.starts_with("deleted file mode ")
        {
            meta_notes.push(line.to_string());
        }
    }

    if let Some(mut hunk) = current_hunk.take() {
        apply_inline_highlights(&mut hunk);
        doc.hunks.push(hunk);
    }

    if doc.hunks.is_empty() {
        if doc.is_binary {
            doc.notice = Some(
                meta_notes
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "Binary file differs.".to_string()),
            );
        } else if !meta_notes.is_empty() {
            doc.notice = Some(meta_notes.join(" | "));
        } else {
            doc.notice = Some("No textual diff for this file.".to_string());
        }
    }

    doc
}

fn parse_hunk_header_starts(header: &str) -> (usize, usize) {
    // Format: @@ -old_start[,old_count] +new_start[,new_count] @@ ...
    let mut old_start = 1usize;
    let mut new_start = 1usize;
    for part in header.split_whitespace() {
        if let Some(old_spec) = part.strip_prefix('-')
            && let Some(num) = old_spec.split(',').next()
            && let Ok(parsed) = num.parse::<usize>()
        {
            old_start = parsed;
        } else if let Some(new_spec) = part.strip_prefix('+')
            && let Some(num) = new_spec.split(',').next()
            && let Ok(parsed) = num.parse::<usize>()
        {
            new_start = parsed;
        }
    }
    (old_start, new_start)
}

fn apply_inline_highlights(hunk: &mut DiffHunk) {
    let len = hunk.lines.len();
    let mut i = 0;
    while i < len {
        if hunk.lines[i].kind != DiffLineKind::Removed {
            i += 1;
            continue;
        }
        let rem_start = i;
        while i < len && hunk.lines[i].kind == DiffLineKind::Removed {
            i += 1;
        }
        let rem_end = i;
        let add_start = i;
        while i < len && hunk.lines[i].kind == DiffLineKind::Added {
            i += 1;
        }
        let add_end = i;

        let rem_count = rem_end - rem_start;
        let add_count = add_end - add_start;
        if add_count == 0 || rem_count.max(add_count) > MAX_INLINE_BLOCK_LINES {
            continue;
        }

        let pairs = rem_count.min(add_count);
        for offset in 0..pairs {
            let old_text = hunk.lines[rem_start + offset]
                .segments
                .first()
                .map(|s| s.text.as_str())
                .unwrap_or("");
            let new_text = hunk.lines[add_start + offset]
                .segments
                .first()
                .map(|s| s.text.as_str())
                .unwrap_or("");

            if old_text == new_text {
                continue;
            }
            let (old_segs, new_segs) = compute_word_diff_segments(old_text, new_text);
            hunk.lines[rem_start + offset].segments = old_segs;
            hunk.lines[add_start + offset].segments = new_segs;
        }
    }
}

fn compute_word_diff_segments(
    old_text: &str,
    new_text: &str,
) -> (Vec<InlineSegment>, Vec<InlineSegment>) {
    let diff = TextDiff::from_words(old_text, new_text);
    let mut old_segs: Vec<InlineSegment> = Vec::new();
    let mut new_segs: Vec<InlineSegment> = Vec::new();

    for change in diff.iter_all_changes() {
        let val = change.value();
        match change.tag() {
            ChangeTag::Equal => {
                push_segment(&mut old_segs, val, false);
                push_segment(&mut new_segs, val, false);
            }
            ChangeTag::Delete => {
                push_segment(&mut old_segs, val, true);
            }
            ChangeTag::Insert => {
                push_segment(&mut new_segs, val, true);
            }
        }
    }

    if old_segs.is_empty() {
        old_segs.push(InlineSegment {
            text: old_text.to_string(),
            emphasized: false,
        });
    }
    if new_segs.is_empty() {
        new_segs.push(InlineSegment {
            text: new_text.to_string(),
            emphasized: false,
        });
    }

    (old_segs, new_segs)
}

fn push_segment(segs: &mut Vec<InlineSegment>, text: &str, emphasized: bool) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = segs.last_mut()
        && last.emphasized == emphasized
    {
        last.text.push_str(text);
        return;
    }
    segs.push(InlineSegment {
        text: text.to_string(),
        emphasized,
    });
}
