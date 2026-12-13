//! Format selection and pretty-printing.

use crate::model::{Format, PlayerResponse};
use crate::util;

impl PlayerResponse {
    pub fn all_formats(&self) -> impl Iterator<Item = &Format> {
        self.streaming_data
            .formats
            .iter()
            .chain(self.streaming_data.adaptive_formats.iter())
    }
}

/// Pick the best separate (adaptive) video stream. `preferred` is the max
/// height in pixels; when set, the tallest stream at or below it wins, and
/// if none qualifies, the smallest available stream is used as fallback.
pub fn pick_video(pr: &PlayerResponse, preferred: Option<u32>) -> Option<&Format> {
    let videos: Vec<&Format> = pr
        .all_formats()
        .filter(|f| f.is_video() && !f.is_combined() && f.has_url())
        .collect();
    if videos.is_empty() {
        return None;
    }

    match preferred {
        None => videos
            .into_iter()
            .max_by_key(|f| (f.height.unwrap_or(0), f.bitrate.unwrap_or(0))),
        Some(h) => {
            let below: Vec<&Format> = videos
                .iter()
                .copied()
                .filter(|f| f.height.unwrap_or(0) <= h)
                .collect();
            if !below.is_empty() {
                below
                    .into_iter()
                    .max_by_key(|f| (f.height.unwrap_or(0), f.bitrate.unwrap_or(0)))
            } else {
                videos.into_iter().min_by_key(|f| f.height.unwrap_or(0))
            }
        }
    }
}

/// Pick the best audio stream (highest bitrate).
pub fn pick_audio(pr: &PlayerResponse) -> Option<&Format> {
    pr.all_formats()
        .filter(|f| f.is_audio_stream() && f.has_url())
        .max_by_key(|f| f.bitrate.unwrap_or(0))
}

/// Pick the best progressive (combined video+audio) stream.
pub fn pick_combined(pr: &PlayerResponse, preferred: Option<u32>) -> Option<&Format> {
    let combined: Vec<&Format> = pr
        .all_formats()
        .filter(|f| f.is_combined() && f.has_url())
        .collect();
    if combined.is_empty() {
        return None;
    }

    match preferred {
        None => combined
            .into_iter()
            .max_by_key(|f| (f.height.unwrap_or(0), f.bitrate.unwrap_or(0))),
        Some(h) => {
            let below: Vec<&Format> = combined
                .iter()
                .copied()
                .filter(|f| f.height.unwrap_or(0) <= h)
                .collect();
            if !below.is_empty() {
                below
                    .into_iter()
                    .max_by_key(|f| (f.height.unwrap_or(0), f.bitrate.unwrap_or(0)))
            } else {
                combined.into_iter().min_by_key(|f| f.height.unwrap_or(0))
            }
        }
    }
}

/// Print a human-readable list of every available format.
pub fn print_formats(pr: &PlayerResponse) {
    println!("Title: {}", pr.video_details.title);
    println!("Author: {}", pr.video_details.author);
    println!(
        "Duration: {}",
        util::format_duration(pr.video_details.length_seconds.parse().unwrap_or(0))
    );
    println!(
        "{:<6}{:<7}{:<12}{:<5}{:<24}{:<10}{:<10}",
        "ITAG", "EXT", "RESOLUTION", "FPS", "CODEC", "BITRATE", "SIZE"
    );

    for f in pr.all_formats() {
        let res = if f.is_video() {
            format!("{}p", f.height.unwrap_or(0))
        } else if f.is_audio_stream() {
            "audio".to_string()
        } else {
            "-".to_string()
        };

        let codec = f
            .mime_type
            .as_deref()
            .and_then(|m| {
                m.split("codecs=\"")
                    .nth(1)
                    .and_then(|s| s.split('"').next())
            })
            .unwrap_or("unknown")
            .to_string();

        let size = f
            .content_length
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .map(util::format_bytes)
            .unwrap_or_else(|| "-".to_string());

        let br = f
            .bitrate
            .map(|b| format!("{}k", b / 1000))
            .unwrap_or_else(|| "-".to_string());

        let note = if f.has_url() { "" } else { " (no url)" };

        println!(
            "{:<6}{:<7}{:<12}{:<5}{:<24}{:<10}{:<10}{}",
            f.itag.unwrap_or(0),
            f.ext(),
            res,
            f.fps.unwrap_or(0),
            codec,
            br,
            size,
            note
        );
    }
}
