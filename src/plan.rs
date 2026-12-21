//! Download plan construction for `--simulate`.
//!
//! The plan reproduces the stream decisions made by `main::run_download`
//! but stops before any network request or ffmpeg invocation, so users can
//! preview exactly what a run would write to disk.

use std::path::PathBuf;

use anyhow::{anyhow, bail, Result};

use crate::fmt;
use crate::model::{Format, PlayerResponse, VideoDetails};
use crate::util;

/// Audio containers accepted by the merge module.
const SUPPORTED_AUDIO: &[&str] = &["mp3", "m4a", "opus", "flac", "wav"];

/// What a download would produce.
#[derive(Debug)]
pub enum PlanKind {
    /// Extract audio and transcode it to the requested container.
    AudioOnly {
        audio: Format,
        out: PathBuf,
        target: String,
    },
    /// Save the best video and audio as two separate files.
    Separate {
        video: Format,
        audio: Format,
        vout: PathBuf,
        aout: PathBuf,
    },
    /// Merge the best video and audio into a single file with ffmpeg.
    Merged {
        video: Format,
        audio: Format,
        out: PathBuf,
    },
    /// Write a single progressive (combined) stream unchanged.
    Progressive { stream: Format, out: PathBuf },
}

/// A complete description of a simulated download.
#[derive(Debug)]
pub struct DownloadPlan {
    pub kind: PlanKind,
    pub title: String,
    pub author: String,
    pub duration_secs: u64,
}

/// Build the plan for a run with the given options.
///
/// `resolve_output` maps a file extension to the final output path, the
/// same way the real download path resolves it.
pub fn build_plan(
    extract_audio: bool,
    audio_format: &str,
    no_merge: bool,
    preferred: Option<u32>,
    player: &PlayerResponse,
    details: &VideoDetails,
    resolve_output: impl Fn(&str) -> PathBuf,
) -> Result<DownloadPlan> {
    let kind = if extract_audio {
        let audio = fmt::pick_audio(player)
            .ok_or_else(|| anyhow!("no audio stream is available for this video"))?;
        let target = audio_format.trim_start_matches('.');
        if !SUPPORTED_AUDIO.contains(&target) {
            bail!("unsupported audio format: {}", target);
        }
        PlanKind::AudioOnly {
            audio: audio.clone(),
            out: resolve_output(target),
            target: target.to_string(),
        }
    } else if no_merge {
        if let Some(prog) = fmt::pick_combined(player, preferred) {
            PlanKind::Progressive {
                stream: prog.clone(),
                out: resolve_output(prog.ext()),
            }
        } else {
            let video = fmt::pick_video(player, preferred)
                .ok_or_else(|| anyhow!("no video stream is available for this video"))?;
            let audio = fmt::pick_audio(player)
                .ok_or_else(|| anyhow!("no audio stream is available for this video"))?;
            PlanKind::Separate {
                video: video.clone(),
                audio: audio.clone(),
                vout: resolve_output(video.ext()),
                aout: resolve_output(audio.ext()),
            }
        }
    } else if let (Some(v), Some(a)) = (fmt::pick_video(player, preferred), fmt::pick_audio(player))
    {
        PlanKind::Merged {
            video: v.clone(),
            audio: a.clone(),
            out: resolve_output(v.ext()),
        }
    } else if let Some(prog) = fmt::pick_combined(player, preferred) {
        PlanKind::Progressive {
            stream: prog.clone(),
            out: resolve_output(prog.ext()),
        }
    } else {
        bail!("no suitable streams were found for this video");
    };

    Ok(DownloadPlan {
        kind,
        title: details.title.clone(),
        author: details.author.clone(),
        duration_secs: details.length_seconds.parse().unwrap_or(0),
    })
}

impl DownloadPlan {
    /// The combined size in bytes that the download would write to disk,
    /// based on the selected streams' advertised content lengths.
    ///
    /// Returns None when any involved stream omits its size. Callers
    /// treat an unknown estimate as "don't filter", so videos without
    /// a reported size pass through both bounds.
    pub fn estimated_bytes(&self) -> Option<u64> {
        let bytes = |f: &Format| f.content_length.as_deref()?.parse::<u64>().ok();
        match &self.kind {
            PlanKind::AudioOnly { audio, .. } => bytes(audio),
            PlanKind::Separate { video, audio, .. } => Some(bytes(video)? + bytes(audio)?),
            PlanKind::Merged { video, audio, .. } => Some(bytes(video)? + bytes(audio)?),
            PlanKind::Progressive { stream, .. } => bytes(stream),
        }
    }

    /// Render the plan to stdout.
    pub fn print(&self) {
        println!("[rst-ytdlp] simulating download, no files will be written");
        println!("Title: {}", self.title);
        println!("Author: {}", self.author);
        println!("Duration: {}", util::format_duration(self.duration_secs));

        match &self.kind {
            PlanKind::AudioOnly { audio, out, target } => {
                println!("Mode: audio only, converted to {}", target);
                print_stream("Audio", audio);
                println!("Output: {}", out.display());
            }
            PlanKind::Separate {
                video,
                audio,
                vout,
                aout,
            } => {
                println!("Mode: separate video and audio streams, no merge");
                print_stream("Video", video);
                print_stream("Audio", audio);
                println!("Video output: {}", vout.display());
                println!("Audio output: {}", aout.display());
            }
            PlanKind::Merged { video, audio, out } => {
                println!("Mode: best video and audio merged with ffmpeg");
                print_stream("Video", video);
                print_stream("Audio", audio);
                println!("Output: {}", out.display());
            }
            PlanKind::Progressive { stream, out } => {
                println!("Mode: single progressive stream");
                print_stream("Stream", stream);
                println!("Output: {}", out.display());
            }
        }
    }
}

fn print_stream(label: &str, f: &Format) {
    let resolution = if f.is_video() {
        format!("{}p", f.height.unwrap_or(0))
    } else {
        "audio".to_string()
    };
    let bitrate = f
        .bitrate
        .map(|b| format!("{}k", b / 1000))
        .unwrap_or_else(|| "-".to_string());
    let size = f
        .content_length
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok())
        .map(util::format_bytes)
        .unwrap_or_else(|| "-".to_string());

    println!(
        "{}: itag {} {} {} [{}] {} ({})",
        label,
        f.itag.unwrap_or(0),
        resolution,
        f.ext(),
        bitrate,
        size,
        f.mime_type.as_deref().unwrap_or("unknown")
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model;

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

    fn video_format(mime: &str, height: u32) -> model::Format {
        model::Format {
            itag: Some(133),
            mime_type: Some(mime.to_string()),
            url: Some("https://example.com/v".to_string()),
            content_length: Some("1000".to_string()),
            width: Some(640),
            height: Some(height),
            fps: Some(30),
            quality_label: None,
            bitrate: Some(500_000),
            audio_channels: None,
            audio_sample_rate: None,
            approx_duration_ms: None,
        }
    }

    fn audio_format() -> model::Format {
        model::Format {
            itag: Some(251),
            mime_type: Some("audio/webm; codecs=\"opus\"".to_string()),
            url: Some("https://example.com/a".to_string()),
            content_length: Some("500".to_string()),
            width: None,
            height: None,
            fps: None,
            quality_label: None,
            bitrate: Some(128_000),
            audio_channels: Some(2),
            audio_sample_rate: Some("48000".to_string()),
            approx_duration_ms: None,
        }
    }

    fn combined_format() -> model::Format {
        model::Format {
            itag: Some(18),
            mime_type: Some("video/mp4; codecs=\"avc1.4d401f,mp4a.40.2\"".to_string()),
            url: Some("https://example.com/p".to_string()),
            content_length: Some("4000".to_string()),
            width: Some(640),
            height: Some(360),
            fps: Some(30),
            quality_label: None,
            bitrate: Some(700_000),
            audio_channels: None,
            audio_sample_rate: None,
            approx_duration_ms: None,
        }
    }

    fn out(ext: &str) -> PathBuf {
        PathBuf::from(format!("out.{ext}"))
    }

    #[test]
    fn estimated_bytes_sums_merged_streams() {
        let mut pr = model::PlayerResponse::default();
        pr.streaming_data
            .adaptive_formats
            .push(video_format("video/mp4; codecs=\"avc1.640028\"", 720));
        pr.streaming_data.adaptive_formats.push(audio_format());
        let plan = build_plan(false, "mp3", false, None, &pr, &sample_details(), out).unwrap();
        assert_eq!(plan.estimated_bytes(), Some(1500));
    }

    #[test]
    fn estimated_bytes_counts_audio_only() {
        let mut pr = model::PlayerResponse::default();
        pr.streaming_data.adaptive_formats.push(audio_format());
        let plan = build_plan(true, "mp3", false, None, &pr, &sample_details(), out).unwrap();
        assert_eq!(plan.estimated_bytes(), Some(500));
    }

    #[test]
    fn estimated_bytes_is_none_when_a_stream_size_is_missing() {
        let mut pr = model::PlayerResponse::default();
        let mut v = video_format("video/mp4; codecs=\"avc1.640028\"", 720);
        v.content_length = None;
        pr.streaming_data.adaptive_formats.push(v);
        pr.streaming_data.adaptive_formats.push(audio_format());
        let plan = build_plan(false, "mp3", false, None, &pr, &sample_details(), out).unwrap();
        assert_eq!(plan.estimated_bytes(), None);
    }

    #[test]
    fn estimated_bytes_uses_progressive_stream() {
        let mut pr = model::PlayerResponse::default();
        pr.streaming_data.formats.push(combined_format());
        let plan = build_plan(false, "mp3", true, None, &pr, &sample_details(), out).unwrap();
        assert_eq!(plan.estimated_bytes(), Some(4000));
    }
}
