use std::path::PathBuf;

use anyhow::{anyhow, Context, Result};
use clap::Parser;

mod api;
mod dl;
mod fmt;
mod merge;
mod model;
mod plan;
mod util;

#[derive(Parser)]
#[command(
    name = "rst-ytdlp",
    version,
    about = "Download YouTube videos and audio, fast, in Rust",
    long_about = "rst-ytdlp is a YouTube-only downloader written in Rust.\nIt fetches video info through YouTube's InnerTube API and downloads the\nbest available streams, optionally merging them with ffmpeg."
)]
struct Cli {
    /// Video URL or ID
    url: String,

    /// Output file path (default: "<title>.<ext>" in the current directory)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Extract audio only
    #[arg(short = 'x', long)]
    extract_audio: bool,

    /// Target audio container: mp3, m4a, opus, flac, wav
    #[arg(long, default_value = "mp3")]
    audio_format: String,

    /// Preferred video height in pixels (e.g. 720, 1080). Default: highest available
    #[arg(short, long)]
    format: Option<u32>,

    /// Only list the available formats and exit
    #[arg(long)]
    list_formats: bool,

    /// Do not merge video and audio with ffmpeg; save the streams separately
    #[arg(long)]
    no_merge: bool,

    /// Print what would be downloaded without writing any files
    #[arg(long)]
    simulate: bool,

    /// Do not render a progress bar
    #[arg(short, long)]
    quiet: bool,

    /// Print extra diagnostics
    #[arg(short, long)]
    verbose: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    if cli.verbose {
        std::env::set_var("RUST_LOG", "info");
    }

    let video_id = util::parse_video_id(&cli.url)
        .ok_or_else(|| anyhow!("could not parse a video id from {:?}", cli.url))?;

    let client = api::http_client().context("failed to build HTTP client")?;

    if !cli.quiet {
        eprintln!("[rst-ytdlp] fetching info for {}", video_id);
    }
    let (player, details) = api::fetch_player_response(&client, &video_id).await?;

    if cli.list_formats {
        fmt::print_formats(&player);
        return Ok(());
    }

    if cli.simulate {
        let plan = plan::build_plan(
            cli.extract_audio,
            &cli.audio_format,
            cli.no_merge,
            cli.format,
            &player,
            &details,
            |ext| output_path(&cli, &details, ext),
        )?;
        plan.print();
        return Ok(());
    }

    let produced = run_download(&cli, &client, &player, &details, &video_id).await?;

    if !cli.quiet {
        for p in &produced {
            println!("[rst-ytdlp] saved {}", p.display());
        }
    }

    Ok(())
}

/// Resolve the final output path for a given extension.
fn output_path(cli: &Cli, details: &model::VideoDetails, ext: &str) -> PathBuf {
    match &cli.output {
        Some(p) if p.extension().is_some() => p.clone(),
        Some(p) => p.with_extension(ext),
        None => PathBuf::from(format!(
            "{}.{}",
            util::sanitize_filename(&details.title),
            ext
        )),
    }
}

/// Download the selected streams and assemble the final file(s).
async fn run_download(
    cli: &Cli,
    client: &reqwest::Client,
    player: &model::PlayerResponse,
    details: &model::VideoDetails,
    video_id: &str,
) -> Result<Vec<PathBuf>> {
    // --- audio only ---------------------------------------------------------
    if cli.extract_audio {
        let audio = fmt::pick_audio(player)
            .ok_or_else(|| anyhow!("no audio stream is available for this video"))?;
        let audio_fmt = cli.audio_format.trim_start_matches('.');
        let out = output_path(cli, details, audio_fmt);
        let tmp_audio = out.with_file_name(format!(".rst-{}.audio.{}", video_id, audio.ext()));

        let url = audio
            .url
            .as_deref()
            .ok_or_else(|| anyhow!("audio stream has no download url"))?;
        dl::download(client, url, &tmp_audio, cli.quiet).await?;
        merge::convert_audio(&tmp_audio, &out, audio_fmt).await?;
        let _ = tokio::fs::remove_file(&tmp_audio).await;
        return Ok(vec![out]);
    }

    // --- no merge: save separate streams, or a single progressive file -------
    if cli.no_merge {
        if let Some(prog) = fmt::pick_combined(player, cli.format) {
            let out = output_path(cli, details, prog.ext());
            let url = prog
                .url
                .as_deref()
                .ok_or_else(|| anyhow!("stream has no download url"))?;
            dl::download(client, url, &out, cli.quiet).await?;
            return Ok(vec![out]);
        }

        let v = fmt::pick_video(player, cli.format)
            .ok_or_else(|| anyhow!("no video stream is available for this video"))?;
        let a = fmt::pick_audio(player)
            .ok_or_else(|| anyhow!("no audio stream is available for this video"))?;
        let base = match &cli.output {
            Some(p) => p.clone(),
            None => PathBuf::from(util::sanitize_filename(&details.title)),
        };
        let vout = base.with_extension(v.ext());
        let aout = base.with_extension(a.ext());

        let vurl = v
            .url
            .as_deref()
            .ok_or_else(|| anyhow!("video stream has no download url"))?;
        let aurl = a
            .url
            .as_deref()
            .ok_or_else(|| anyhow!("audio stream has no download url"))?;
        dl::download(client, vurl, &vout, cli.quiet).await?;
        dl::download(client, aurl, &aout, cli.quiet).await?;
        return Ok(vec![vout, aout]);
    }

    // --- default: best video + best audio, merged with ffmpeg ----------------
    if let Some(v) = fmt::pick_video(player, cli.format) {
        if let Some(a) = fmt::pick_audio(player) {
            let out = output_path(cli, details, v.ext());
            let tmp_v = out.with_file_name(format!(".rst-{}.video.{}", video_id, v.ext()));
            let tmp_a = out.with_file_name(format!(".rst-{}.audio.{}", video_id, a.ext()));

            let vurl = v
                .url
                .as_deref()
                .ok_or_else(|| anyhow!("video stream has no download url"))?;
            let aurl = a
                .url
                .as_deref()
                .ok_or_else(|| anyhow!("audio stream has no download url"))?;
            dl::download(client, vurl, &tmp_v, cli.quiet).await?;
            dl::download(client, aurl, &tmp_a, cli.quiet).await?;

            merge::merge_video_audio(&tmp_v, &tmp_a, &out).await?;
            let _ = tokio::fs::remove_file(&tmp_v).await;
            let _ = tokio::fs::remove_file(&tmp_a).await;
            return Ok(vec![out]);
        }
    }

    // Fallback: a single progressive (combined) stream.
    if let Some(prog) = fmt::pick_combined(player, cli.format) {
        let out = output_path(cli, details, prog.ext());
        let url = prog
            .url
            .as_deref()
            .ok_or_else(|| anyhow!("stream has no download url"))?;
        dl::download(client, url, &out, cli.quiet).await?;
        return Ok(vec![out]);
    }

    Err(anyhow!("no suitable streams were found for this video"))
}
