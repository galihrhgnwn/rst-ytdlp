//! Caption (subtitle) support for downloaded videos.
//!
//! YouTube exposes timed text as an XML document on each caption track's
//! base URL. This module converts that XML into WebVTT and picks which
//! track to save based on the requested language.

use anyhow::Result;

use crate::model::{CaptionTrack, PlayerResponse};

/// Choose the caption track to save.
///
/// A track whose language exactly matches the preferred code wins; if none
/// matches, the first advertised track is used as a fallback.
pub fn pick_caption_track<'a>(pr: &'a PlayerResponse, preferred: &str) -> Option<&'a CaptionTrack> {
    let tracks = &pr
        .captions
        .player_captions_tracklist_renderer
        .caption_tracks;
    tracks
        .iter()
        .find(|t| t.language_code.as_deref() == Some(preferred))
        .or_else(|| tracks.first())
}

/// Return the available caption tracks as (language code, track name)
/// pairs, ready for display. The track name is best-effort; tracks
/// without a parseable name yield an empty string.
pub fn list_caption_tracks(pr: &PlayerResponse) -> Vec<(String, String)> {
    pr.captions
        .player_captions_tracklist_renderer
        .caption_tracks
        .iter()
        .map(|t| {
            let lang = t
                .language_code
                .clone()
                .unwrap_or_else(|| "unknown".to_string());
            let name = t
                .name
                .as_ref()
                .and_then(|v| v.get("simpleText"))
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .to_string();
            (lang, name)
        })
        .collect()
}

/// Convert a YouTube timedtext XML document into WebVTT.
///
/// Segment timing may arrive either as millisecond attributes `t`/`d` or
/// as the older second-based `start`/`dur` attributes. Segments without a
/// start time are dropped, and a missing duration is inferred from the
/// next segment's start.
pub fn xml_to_vtt(xml: &str) -> Result<String> {
    let mut out = String::with_capacity(xml.len() + 64);
    out.push_str("WEBVTT\n\n");

    let mut segments: Vec<(u64, Option<u64>, String)> = Vec::new();

    let mut pos = 0usize;
    while let Some((start, kind)) = find_segment_open(xml, pos) {
        let Some(gt) = find_from(xml, start, ">") else {
            break;
        };
        let tag = &xml[start..=gt];
        let after = gt + 1;

        let self_closing = tag.ends_with("/>");
        let (content, next) = if self_closing {
            ("", after)
        } else {
            let close_tag = if kind == 'p' { "</p>" } else { "</text>" };
            match find_from(xml, after, close_tag) {
                Some(close) => (&xml[after..close], close + close_tag.len()),
                None => ("", xml.len()),
            }
        };

        let start_ms = attr_u64(tag, "t=").or_else(|| attr_f64_ms(tag, "start="));
        if let Some(start_ms) = start_ms {
            let dur = attr_u64(tag, "d=").or_else(|| attr_f64_ms(tag, "dur="));
            let text = decode_entities(content.trim());
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.is_empty() {
                segments.push((start_ms, dur, text));
            }
        }

        pos = next;
    }

    for (i, (start, dur, text)) in segments.iter().enumerate() {
        let end = dur.unwrap_or_else(|| {
            let next_start = segments.get(i + 1).map(|n| n.0).unwrap_or(*start);
            next_start.saturating_sub(*start).max(250)
        });
        out.push_str(&(i + 1).to_string());
        out.push('\n');
        out.push_str(&ts(*start));
        out.push_str(" --> ");
        out.push_str(&ts(start.saturating_add(end)));
        out.push('\n');
        out.push_str(text);
        out.push_str("\n\n");
    }

    Ok(out)
}

/// Format milliseconds as an SRT/WebVTT timestamp.
fn ts(total_ms: u64) -> String {
    let h = total_ms / 3_600_000;
    let m = (total_ms % 3_600_000) / 60_000;
    let s = (total_ms % 60_000) / 1000;
    let ms = total_ms % 1000;
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

/// Read an attribute value from a tag string such as `<p t="0" d="3000">`.
fn attr_value<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let mut from = 0usize;
    while let Some(rel) = find_from(tag, from, key) {
        // An attribute match must sit on its own word boundary: keys like
        // "d=" appear inside longer names such as "id=", and that suffix
        // must not be mistaken for a real attribute.
        let at_boundary = match tag.as_bytes().get(rel.wrapping_sub(1)) {
            None => true,
            Some(c) => !c.is_ascii_alphanumeric() && *c != b'_',
        };
        if at_boundary {
            if let Some(q @ (b'"' | b'\'')) = tag.as_bytes().get(rel + key.len()).copied() {
                let open = rel + key.len();
                let close = tag[open + 1..].find(q as char).map(|r| open + 1 + r)?;
                return Some(&tag[open + 1..close]);
            }
        }
        from = rel + key.len();
    }
    None
}

/// Parse an integer attribute value in milliseconds.
fn attr_u64(tag: &str, key: &str) -> Option<u64> {
    attr_value(tag, key).and_then(|v| v.trim().parse().ok())
}

/// Parse a fractional-seconds attribute value and convert it to milliseconds.
fn attr_f64_ms(tag: &str, key: &str) -> Option<u64> {
    attr_value(tag, key)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|secs| (secs * 1000.0) as u64)
}

/// Decode the XML entities used in caption text.
fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp + 1..];
        if let Some(semi) = tail.find(';') {
            let entity = &tail[..semi];
            let ch = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => {
                    if let Some(num) = entity.strip_prefix('#') {
                        let code = if let Some(hex) = num.strip_prefix('x') {
                            u32::from_str_radix(hex, 16).ok()
                        } else {
                            num.parse::<u32>().ok()
                        };
                        code.and_then(char::from_u32)
                    } else {
                        None
                    }
                }
            };
            match ch {
                Some(c) => {
                    out.push(c);
                    rest = &tail[semi + 1..];
                }
                None => {
                    out.push('&');
                    rest = tail;
                }
            }
        } else {
            out.push('&');
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

/// Locate the next caption segment opening tag, which may be either a
/// `<p>` or `<text>` element depending on the API's XML flavor.
fn find_segment_open(haystack: &str, from: usize) -> Option<(usize, char)> {
    let p = find_from(haystack, from, "<p");
    let t = find_from(haystack, from, "<text");
    match (p, t) {
        (Some(a), Some(b)) => Some(if a <= b { (a, 'p') } else { (b, 't') }),
        (Some(a), None) => Some((a, 'p')),
        (None, Some(b)) => Some((b, 't')),
        (None, None) => None,
    }
}

/// Find `needle` starting at byte offset `from` within `haystack`.
fn find_from(haystack: &str, from: usize, needle: &str) -> Option<usize> {
    haystack.get(from..)?.find(needle).map(|rel| from + rel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_caption_track_prefers_requested_language() {
        let pr: PlayerResponse = serde_json::from_str(
            r#"{
              "captions": {"playerCaptionsTracklistRenderer": {"captionTracks": [
                {"baseUrl": "https://x/cc?id=1", "languageCode": "id"},
                {"baseUrl": "https://x/cc?id=2", "languageCode": "en"}
              ]}},
              "playabilityStatus": {"status": "OK"},
              "streamingData": {},
              "videoDetails": {"videoId":"jNQXAC9IVRw","title":"t","author":"a","lengthSeconds":"19"}
            }"#,
        )
        .unwrap();
        let track = pick_caption_track(&pr, "en").unwrap();
        assert_eq!(track.language_code.as_deref(), Some("en"));
    }

    #[test]
    fn pick_caption_track_falls_back_to_first_track() {
        let pr: PlayerResponse = serde_json::from_str(
            r#"{
              "captions": {"playerCaptionsTracklistRenderer": {"captionTracks": [
                {"baseUrl": "https://x/cc?id=1", "languageCode": "id"},
                {"baseUrl": "https://x/cc?id=2", "languageCode": "en"}
              ]}},
              "playabilityStatus": {"status": "OK"},
              "streamingData": {},
              "videoDetails": {"videoId":"jNQXAC9IVRw","title":"t","author":"a","lengthSeconds":"19"}
            }"#,
        )
        .unwrap();
        let track = pick_caption_track(&pr, "fr").unwrap();
        assert_eq!(track.language_code.as_deref(), Some("id"));
    }

    #[test]
    fn pick_caption_track_is_none_without_tracks() {
        let pr: PlayerResponse = serde_json::from_str(
            r#"{
              "captions": {"playerCaptionsTracklistRenderer": {"captionTracks": []}},
              "playabilityStatus": {"status": "OK"},
              "streamingData": {},
              "videoDetails": {"videoId":"jNQXAC9IVRw","title":"t","author":"a","lengthSeconds":"19"}
            }"#,
        )
        .unwrap();
        assert!(pick_caption_track(&pr, "en").is_none());
    }

    #[test]
    fn list_caption_tracks_returns_language_and_name() {
        let pr: PlayerResponse = serde_json::from_str(
            r#"{
              "captions": {"playerCaptionsTracklistRenderer": {"captionTracks": [
                {"baseUrl": "https://x/cc?id=1", "languageCode": "id", "name": {"simpleText": "Indonesian"}},
                {"baseUrl": "https://x/cc?id=2", "languageCode": "en"}
              ]}},
              "playabilityStatus": {"status": "OK"},
              "streamingData": {},
              "videoDetails": {"videoId":"jNQXAC9IVRw","title":"t","author":"a","lengthSeconds":"19"}
            }"#,
        )
        .unwrap();
        let tracks = list_caption_tracks(&pr);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0], ("id".to_string(), "Indonesian".to_string()));
        assert_eq!(tracks[1], ("en".to_string(), String::new()));
    }

    #[test]
    fn list_caption_tracks_is_empty_without_tracks() {
        let pr: PlayerResponse = serde_json::from_str(
            r#"{
              "captions": {"playerCaptionsTracklistRenderer": {"captionTracks": []}},
              "playabilityStatus": {"status": "OK"},
              "streamingData": {},
              "videoDetails": {"videoId":"jNQXAC9IVRw","title":"t","author":"a","lengthSeconds":"19"}
            }"#,
        )
        .unwrap();
        assert!(list_caption_tracks(&pr).is_empty());
    }

    #[test]
    fn xml_to_vtt_converts_millisecond_timestamps() {
        let xml = r#"<timedtext><body>
        <p t="0" d="3000" id="0">Hello</p>
        <p t="3000" d="2000" id="1">world</p>
        </body></timedtext>"#;
        let vtt = xml_to_vtt(xml).unwrap();
        assert!(vtt.contains("00:00:00.000 --> 00:00:03.000\nHello"));
        assert!(vtt.contains("00:00:03.000 --> 00:00:05.000\nworld"));
        assert!(vtt.starts_with("WEBVTT"));
    }

    #[test]
    fn xml_to_vtt_accepts_second_based_timestamps() {
        let xml = r#"<transcript>
        <text start="0.5" dur="2.0">A</text>
        <text start="2.5" dur="1.0">B</text>
        </transcript>"#;
        let vtt = xml_to_vtt(xml).unwrap();
        assert!(vtt.contains("00:00:00.500 --> 00:00:02.500\nA"));
        assert!(vtt.contains("00:00:02.500 --> 00:00:03.500\nB"));
    }

    #[test]
    fn xml_to_vtt_decodes_html_entities() {
        let xml = r#"<p t="0" d="1000">&amp;&lt;tag&gt; &quot;hi&quot;</p>"#;
        let vtt = xml_to_vtt(xml).unwrap();
        assert!(vtt.contains("&<tag> \"hi\""));
    }

    #[test]
    fn xml_to_vtt_skips_segments_without_timing() {
        let xml = r#"<body>
        <p d="1000">orphan</p>
        <p t="0" d="1000">ok</p>
        </body>"#;
        let vtt = xml_to_vtt(xml).unwrap();
        assert!(!vtt.contains("orphan"));
        assert!(vtt.contains("ok"));
    }

    #[test]
    fn xml_to_vtt_infers_missing_duration_from_next_segment() {
        let xml = r#"<body>
        <p t="0">first</p>
        <p t="1000" d="1000">second</p>
        </body>"#;
        let vtt = xml_to_vtt(xml).unwrap();
        assert!(vtt.contains("00:00:00.000 --> 00:00:01.000\nfirst"));
    }
}
