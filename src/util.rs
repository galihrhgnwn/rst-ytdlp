//! Small helpers shared across the crate.

use crate::model::VideoDetails;
use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashSet;
use std::io::Write;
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

/// Parse a human-readable size such as "500K", "2M", or "1048576".
///
/// A bare number is taken as bytes; the K, M, and G suffixes multiply by
/// 1024, 1024^2, and 1024^3 respectively. Empty, zero, or malformed values
/// are rejected so a typo fails loudly at startup.
pub fn parse_size(input: &str) -> Result<u64> {
    let input = input.trim();
    if input.is_empty() {
        bail!("size must not be empty");
    }
    let (num, mult) = match input.as_bytes()[input.len() - 1] {
        b'k' | b'K' => (&input[..input.len() - 1], 1u64 << 10),
        b'm' | b'M' => (&input[..input.len() - 1], 1u64 << 20),
        b'g' | b'G' => (&input[..input.len() - 1], 1u64 << 30),
        _ => (input, 1u64),
    };
    if num.is_empty() {
        bail!("size suffix must follow a number");
    }
    let base: u64 = num
        .parse()
        .map_err(|_| anyhow!("invalid size: {input:?}"))?;
    if base == 0 {
        bail!("size must be greater than zero");
    }
    Ok(base.saturating_mul(mult))
}

/// Create the parent directory of `path`, if any.
///
/// Output paths such as `--output videos/%(title)s.%(ext)s` may point into
/// folders that do not exist yet. This helper makes those folders so the
/// actual file write succeeds. A bare file name without a directory
/// component is left untouched.
pub fn ensure_parent_dir(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("cannot create output directory {}", parent.display()))?;
        }
    }
    Ok(())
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

/// Read a download archive file into a set of recorded video ids.
///
/// The archive lists one video id per line; blank lines and lines starting
/// with '#' are ignored. A missing file is treated as an empty archive.
pub fn load_archive(path: &Path) -> Result<HashSet<String>> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashSet::new()),
        Err(e) => {
            return Err(e).with_context(|| format!("cannot read archive file {}", path.display()));
        }
    };
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect())
}

/// Append a video id to the download archive file.
///
/// The file is opened in append mode so parallel runs do not clobber each
/// other's records.
pub fn append_to_archive(path: &Path, video_id: &str) -> Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("cannot open archive file {}", path.display()))?;
    writeln!(f, "{}", video_id)
        .with_context(|| format!("cannot write archive file {}", path.display()))
}

/// True when the string contains an output template placeholder such as
/// `%(title)s`.
pub fn has_template_placeholder(template: &str) -> bool {
    template.contains("%(") && template.contains(")s")
}

/// Expand an output template against video details.
///
/// Supported fields are `%(title)s`, `%(id)s`, `%(uploader)s`,
/// `%(duration)s` (seconds), `%(duration_string)s` (HH:MM:SS),
/// `%(view_count)s`, `%(webpage_url)s`, and `%(ext)s`. Unknown
/// placeholders are left untouched.
///
/// When `sanitize` is true, substituted values are scrubbed for
/// filename safety, as required for `--output` paths. Pass false to
/// insert raw values, which is what `--print` needs for scripting.
pub fn expand_output_template(
    template: &str,
    details: &VideoDetails,
    ext: &str,
    sanitize: bool,
) -> String {
    let clean = |v: &str| {
        if sanitize {
            sanitize_filename(v)
        } else {
            v.to_string()
        }
    };
    let mut out = template.to_string();
    out = out.replace("%(title)s", &clean(&details.title));
    out = out.replace("%(id)s", &clean(&details.video_id));
    out = out.replace("%(uploader)s", &clean(&details.author));
    match details.length_seconds.parse::<u64>() {
        Ok(secs) => {
            out = out.replace("%(duration)s", &secs.to_string());
            out = out.replace("%(duration_string)s", &format_duration(secs));
        }
        Err(_) => {
            out = out.replace("%(duration)s", "");
            out = out.replace("%(duration_string)s", "");
        }
    }
    match details.view_count.as_deref() {
        Some(v) => out = out.replace("%(view_count)s", &clean(v)),
        None => out = out.replace("%(view_count)s", ""),
    }
    let webpage = format!("https://www.youtube.com/watch?v={}", details.video_id);
    out = out.replace("%(webpage_url)s", &clean(&webpage));
    out = out.replace("%(ext)s", ext);
    out
}

/// Accepts a playlist URL or a bare playlist id.
pub fn parse_playlist_id(input: &str) -> Option<String> {
    let input = input.trim();

    // Playlist page URL: https://www.youtube.com/playlist?list=<id>
    const MARKER: &str = "playlist?list=";
    if let Some(pos) = input.find(MARKER) {
        return take_list_id(&input[pos + MARKER.len()..]);
    }

    // Bare playlist ids. User playlists start with PL and channel uploads
    // with UU; mixed playlists use the OLAK5uy_ prefix.
    if (input.starts_with("PL") || input.starts_with("UU"))
        && input.len() >= 13
        && is_list_id_chars(input)
    {
        return Some(input.to_string());
    }
    if input.starts_with("OLAK5uy_") && input.len() == 34 && is_list_id_chars(input) {
        return Some(input.to_string());
    }

    None
}

/// Take the leading run of playlist-id characters.
fn take_list_id(s: &str) -> Option<String> {
    let id: String = s
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

/// True when the string consists only of playlist-id characters.
fn is_list_id_chars(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// Parse a `--playlist-items` spec into 1-based inclusive ranges.
///
/// The spec is a comma-separated list of positions or ranges: `5`,
/// `1-3`, `2-` (to the end), and `-3` (from the start). Whitespace is
/// allowed around separators. An error is returned for empty or malformed
/// entries so bad specs fail loudly before any network request is made.
pub fn parse_index_ranges(spec: &str) -> Result<Vec<(usize, usize)>> {
    let parse_number = |s: &str| -> Result<usize> {
        let v: usize = s
            .parse()
            .map_err(|_| anyhow!("invalid playlist item number: {s:?}"))?;
        if v == 0 {
            bail!("playlist item numbers start at 1");
        }
        Ok(v)
    };

    let mut ranges = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            bail!("empty entry in playlist items spec");
        }
        let (start, end) = if let Some((a, b)) = part.split_once('-') {
            let a = a.trim();
            let b = b.trim();
            if a.is_empty() && b.is_empty() {
                bail!("playlist item range '-' is not valid");
            }
            let start = if a.is_empty() { 1 } else { parse_number(a)? };
            let end = if b.is_empty() {
                usize::MAX
            } else {
                parse_number(b)?
            };
            if start > end && end != usize::MAX {
                bail!("playlist item range {part} is reversed");
            }
            (start, end)
        } else {
            let v = parse_number(part)?;
            (v, v)
        };
        ranges.push((start, end));
    }
    Ok(ranges)
}

/// Keep only the entries whose 1-based position falls inside one of the
/// parsed ranges, preserving the original order.
pub fn filter_by_index_ranges(ids: Vec<String>, ranges: &[(usize, usize)]) -> Vec<String> {
    ids.into_iter()
        .enumerate()
        .filter(|(i, _)| {
            let pos = i + 1;
            ranges.iter().any(|&(s, e)| pos >= s && pos <= e)
        })
        .map(|(_, id)| id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model;

    #[test]
    fn parse_playlist_id_accepts_supported_ids() {
        assert_eq!(
            parse_playlist_id(
                "https://www.youtube.com/playlist?list=PLsPm3MvV0rh7kEAtiZAOxjs3TAhSCYzRb"
            ),
            Some("PLsPm3MvV0rh7kEAtiZAOxjs3TAhSCYzRb".to_string())
        );
        assert_eq!(
            parse_playlist_id("PLsPm3MvV0rh7kEAtiZAOxjs3TAhSCYzRb"),
            Some("PLsPm3MvV0rh7kEAtiZAOxjs3TAhSCYzRb".to_string())
        );
        assert_eq!(
            parse_playlist_id("UUcJo-2sLZkVlIpX6hFXQmQ"),
            Some("UUcJo-2sLZkVlIpX6hFXQmQ".to_string())
        );
    }

    #[test]
    fn parse_playlist_id_rejects_videos_and_garbage() {
        assert!(parse_playlist_id("https://youtu.be/jNQXAC9IVRw").is_none());
        assert!(parse_playlist_id("https://www.youtube.com/watch?v=jNQXAC9IVRw").is_none());
        assert!(parse_playlist_id("jNQXAC9IVRw").is_none());
        assert!(parse_playlist_id("PLshort").is_none());
        assert!(parse_playlist_id("").is_none());
        assert!(parse_playlist_id("PLsPm3MvV0rh7kEAtiZAOxjs3TAhSCYzRb!bad").is_none());
    }

    #[test]
    fn load_archive_reads_recorded_ids() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.txt");
        std::fs::write(&path, "# downloaded\n\njNQXAC9IVRw\nabcABC123XYZ \n").unwrap();
        let set = load_archive(&path).unwrap();
        assert!(set.contains("jNQXAC9IVRw"));
        assert!(set.contains("abcABC123XYZ"));
        assert_eq!(set.len(), 2);
    }

    #[test]
    fn load_archive_missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nope.txt");
        assert!(load_archive(&path).unwrap().is_empty());
    }

    #[test]
    fn append_to_archive_records_ids() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.txt");
        append_to_archive(&path, "jNQXAC9IVRw").unwrap();
        append_to_archive(&path, "abcABC123XYZ").unwrap();
        let set = load_archive(&path).unwrap();
        assert!(set.contains("jNQXAC9IVRw"));
        assert!(set.contains("abcABC123XYZ"));
    }

    #[test]
    fn parse_index_ranges_handles_single_positions() {
        assert_eq!(parse_index_ranges("5").unwrap(), vec![(5, 5)]);
        assert_eq!(
            parse_index_ranges("1,3,7").unwrap(),
            vec![(1, 1), (3, 3), (7, 7)]
        );
    }

    #[test]
    fn parse_index_ranges_handles_explicit_ranges() {
        assert_eq!(parse_index_ranges("1-3").unwrap(), vec![(1, 3)]);
        assert_eq!(
            parse_index_ranges("2-5,8-10").unwrap(),
            vec![(2, 5), (8, 10)]
        );
    }

    #[test]
    fn parse_index_ranges_handles_open_ended_ranges() {
        assert_eq!(parse_index_ranges("2-").unwrap(), vec![(2, usize::MAX)]);
        assert_eq!(parse_index_ranges("-3").unwrap(), vec![(1, 3)]);
    }

    #[test]
    fn parse_index_ranges_allows_padding_whitespace() {
        assert_eq!(
            parse_index_ranges(" 1 - 3 , 5 ").unwrap(),
            vec![(1, 3), (5, 5)]
        );
    }

    #[test]
    fn parse_index_ranges_rejects_malformed_specs() {
        assert!(parse_index_ranges("").is_err());
        assert!(parse_index_ranges(",").is_err());
        assert!(parse_index_ranges("0").is_err());
        assert!(parse_index_ranges("abc").is_err());
        assert!(parse_index_ranges("-").is_err());
        assert!(parse_index_ranges("3-1").is_err());
        assert!(parse_index_ranges("1-").is_ok());
    }

    #[test]
    fn ensure_parent_dir_creates_nested_directories() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a").join("b").join("video.mp4");
        ensure_parent_dir(&nested).unwrap();
        assert!(nested.parent().unwrap().is_dir());
    }

    #[test]
    fn ensure_parent_dir_skips_plain_filenames() {
        assert!(ensure_parent_dir(Path::new("video.mp4")).is_ok());
    }

    #[test]
    fn filter_by_index_ranges_keeps_only_matching_positions() {
        let ids = vec![
            "a".to_string(),
            "b".to_string(),
            "c".to_string(),
            "d".to_string(),
            "e".to_string(),
        ];
        let ranges = parse_index_ranges("2-3,5").unwrap();
        assert_eq!(
            filter_by_index_ranges(ids, &ranges),
            vec!["b".to_string(), "c".to_string(), "e".to_string()]
        );
    }

    #[test]
    fn filter_by_index_ranges_open_end_keeps_tail() {
        let ids = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let ranges = parse_index_ranges("2-").unwrap();
        assert_eq!(
            filter_by_index_ranges(ids, &ranges),
            vec!["b".to_string(), "c".to_string()]
        );
    }

    fn sample_details() -> model::VideoDetails {
        model::VideoDetails {
            video_id: "jNQXAC9IVRw".to_string(),
            title: "Me at the zoo".to_string(),
            author: "jawed".to_string(),
            length_seconds: "19".to_string(),
            view_count: None,
            thumbnail: Default::default(),
        }
    }

    #[test]
    fn expand_output_template_expands_all_supported_fields() {
        let mut details = sample_details();
        details.view_count = Some("1234567".to_string());
        let out = expand_output_template(
            "%(title)s|%(id)s|%(uploader)s|%(duration)s|%(duration_string)s|%(view_count)s|%(webpage_url)s|%(ext)s",
            &details,
            "mp4",
            true,
        );
        assert_eq!(
            out,
            "Me at the zoo|jNQXAC9IVRw|jawed|19|0:19|1234567|https___www.youtube.com_watch_v=jNQXAC9IVRw|mp4"
        );
    }

    #[test]
    fn expand_output_template_sanitizes_for_filenames() {
        let details = model::VideoDetails {
            video_id: "jNQXAC9IVRw".to_string(),
            title: "a/b:c*? quark".to_string(),
            author: "some uploader".to_string(),
            length_seconds: "65".to_string(),
            view_count: None,
            thumbnail: Default::default(),
        };
        assert_eq!(
            expand_output_template("%(title)s", &details, "mp4", true),
            "a_b_c__ quark"
        );
    }

    #[test]
    fn expand_output_template_raw_mode_preserves_values() {
        let details = model::VideoDetails {
            video_id: "jNQXAC9IVRw".to_string(),
            title: "a/b:c*? quark".to_string(),
            author: "some uploader".to_string(),
            length_seconds: "65".to_string(),
            view_count: None,
            thumbnail: Default::default(),
        };
        assert_eq!(
            expand_output_template("%(title)s %(duration_string)s", &details, "mp4", false),
            "a/b:c*? quark 1:05"
        );
    }

    #[test]
    fn expand_output_template_leaves_unknown_placeholders() {
        assert_eq!(
            expand_output_template("%(foo)s %(title)s", &sample_details(), "mp4", true),
            "%(foo)s Me at the zoo"
        );
    }

    #[test]
    fn expand_output_template_handles_missing_view_count() {
        assert_eq!(
            expand_output_template("%(view_count)s-x", &sample_details(), "mp4", true),
            "-x"
        );
    }
}
