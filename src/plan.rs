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
