//! Small helpers shared across the crate.

use anyhow::{bail, Context, Result};
use std::path::Path;

/// Accepts a full YouTube URL or a bare 11-character video id.
pub fn parse_video_id(input: &str) -> Option<String> {
    let input = input.trim();

    // Path-style urls: youtu.be/ID, shorts/ID, embed/ID, live/ID.
    const PATH_MARKERS: [&str; 4] = ["youtu.be/", "shorts/", "embed/", "live/"];
    for marker in PATH_MARKERS {
        if let Some(pos) = input.find(marker) {
            if let Some(id) = take_video_id(&input[pos + marker.len()..]) {
                return Some(id);
            }
        }
    }

    // Query-style url: watch?v=ID.
    if let Some(pos) = input.find("v=") {
        if let Some(id) = take_video_id(&input[pos + 2..]) {
            return Some(id);
        }
    }

    // Bare id.
    if is_video_id(input) {
        return Some(input.to_string());
    }

    None
}

/// Take the leading run of video-id characters, returning it when it is
/// exactly 11 characters long.
fn take_video_id(s: &str) -> Option<String> {
    let id: String = s
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if id.len() == 11 {
        Some(id)
    } else {
        None
    }
}

/// True when the string is exactly an 11-character video id.
fn is_video_id(s: &str) -> bool {
    s.len() == 11
        && s.chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// Replace characters that are invalid in filenames.
pub fn sanitize_filename(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();

    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
    if s.is_empty() {
        s = "video".to_string();
    }
    if s.chars().count() > 120 {
        s = s.chars().take(120).collect();
    }
    s
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KiB", "MiB", "GiB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{} {}", bytes, UNITS[u])
    } else {
        format!("{:.1} {}", v, UNITS[u])
    }
}

pub fn format_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{}:{:02}:{:02}", h, m, s)
    } else {
        format!("{}:{:02}", m, s)
    }
}

/// Read a batch file into a list of video URLs or IDs.
///
/// Blank lines and lines starting with '#' are ignored. Each line is
/// trimmed, and at least one entry must remain.
pub fn read_batch_file(path: &Path) -> Result<Vec<String>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read batch file {}", path.display()))?;
    let entries: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect();
    if entries.is_empty() {
        bail!("batch file {} contains no entries", path.display());
    }
    Ok(entries)
}
