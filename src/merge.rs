//! ffmpeg-based merging and audio conversion.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{anyhow, bail, Context, Result};

/// Locate ffmpeg: first $FFMPEG_PATH, then the system PATH.
pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("FFMPEG_PATH") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths).find_map(|dir| {
            let candidate = dir.join("ffmpeg");
            if candidate.is_file() {
                Some(candidate)
            } else {
                None
            }
        })
    })
}

fn ffmpeg_or_err() -> Result<PathBuf> {
    find_ffmpeg().ok_or_else(|| {
        anyhow!("ffmpeg not found. Install it and put it on PATH, or set FFMPEG_PATH.")
    })
}

/// Merge a video stream and an audio stream into one file.
///
/// Stream-copies both tracks when the containers are compatible; otherwise
/// transcodes the audio into the output container's native codec.
pub async fn merge_video_audio(video: &Path, audio: &Path, out: &Path) -> Result<()> {
    let ff = ffmpeg_or_err()?;
    let container = out.extension().and_then(|s| s.to_str()).unwrap_or("mp4");
    let audio_container = audio.extension().and_then(|s| s.to_str()).unwrap_or("");

    let mut cmd = Command::new(&ff);
    cmd.arg("-y")
        .arg("-i")
        .arg(video)
        .arg("-i")
        .arg(audio)
        .arg("-c:v")
        .arg("copy");

    let audio_copyable = (container == "mp4"
        && (audio_container == "m4a" || audio_container == "mp4"))
        || (container == "webm" && audio_container == "webm");
    if audio_copyable {
        cmd.arg("-c:a").arg("copy");
    } else if container == "webm" {
        cmd.arg("-c:a").arg("libopus").arg("-b:a").arg("160k");
    } else {
        cmd.arg("-c:a").arg("aac").arg("-b:a").arg("192k");
    }

    cmd.arg(out);
    let status = cmd.status().context("failed to start ffmpeg")?;
    if !status.success() {
        bail!("ffmpeg merge failed with status {}", status);
    }
    Ok(())
}

/// Transcode an audio file into the requested container.
/// Supported targets: mp3, m4a, opus, flac, wav.
pub async fn convert_audio(input: &Path, out: &Path, target: &str) -> Result<()> {
    let ff = ffmpeg_or_err()?;

    let codec_args: &[&str] = match target {
        "mp3" => &["-c:a", "libmp3lame", "-q:a", "2"],
        "m4a" => &["-c:a", "aac", "-b:a", "192k"],
        "opus" => &["-c:a", "libopus", "-b:a", "160k"],
        "flac" => &["-c:a", "flac"],
        "wav" => &["-c:a", "pcm_s16le"],
        other => return Err(anyhow!("unsupported audio format: {}", other)),
    };

    let status = Command::new(&ff)
        .arg("-y")
        .arg("-i")
        .arg(input)
        .args(codec_args)
        .arg(out)
        .status()
        .context("failed to start ffmpeg")?;
    if !status.success() {
        bail!("ffmpeg conversion failed with status {}", status);
    }
    Ok(())
}
