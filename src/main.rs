use std::cell::RefCell;
use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use clap::{CommandFactory, Parser, ValueEnum};
use futures_util::stream::{FuturesUnordered, StreamExt};

mod api;
mod captions;
mod cookies;
mod dl;
mod fmt;
mod merge;
mod model;
mod plan;
mod playlist;
mod search;
mod sig;
mod util;

#[derive(Parser, Debug)]
#[command(
    name = "rst-ytdlp",
    version,
    about = "Download YouTube videos and audio, fast, in Rust",
    long_about = "rst-ytdlp is a YouTube-only downloader written in Rust.\nIt fetches video info through YouTube's InnerTube API and downloads the\nbest available streams, optionally merging them with ffmpeg."
)]
struct Cli {
    /// One or more video URLs or IDs. Playlists are expanded to their
    /// videos automatically. Leave out when using --batch-file.
    urls: Vec<String>,

    /// Read video URLs or IDs from a file, one per line. Blank lines
    /// and lines starting with '#' are ignored.
    #[arg(long, value_name = "FILE")]
    batch_file: Option<PathBuf>,

    /// Output file path or template (default: "<title>.<ext>" in the current directory).
    /// Supports %(title)s, %(id)s, %(uploader)s, %(duration)s,
    /// %(duration_string)s, %(view_count)s, %(webpage_url)s, and %(ext)s.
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

    /// Generate shell completions for the given shell and exit
    #[arg(long, value_name = "SHELL")]
    completions: Option<Shell>,

    /// Print the raw InnerTube player response as JSON and exit
    #[arg(long)]
    dump_json: bool,

    /// Save the video thumbnail image next to the download
    #[arg(long)]
    write_thumbnail: bool,

    /// Route all HTTP traffic through a proxy (e.g. http://proxy:8080)
    #[arg(long, value_name = "URL")]
    proxy: Option<String>,

    /// Save the video's caption track as a WebVTT file next to the download
    #[arg(long)]
    write_subs: bool,

    /// Language code of the caption track to save (default: en)
    #[arg(long, value_name = "LANG", default_value = "en")]
    sub_lang: String,

    /// List the available caption tracks for the video and exit
    #[arg(long)]
    list_subs: bool,

    /// Skip videos already recorded in the given archive file
    #[arg(long, value_name = "FILE")]
    download_archive: Option<PathBuf>,

    /// Download only the playlist items at the given 1-based positions.
    /// Accepts comma-separated positions and ranges such as 1-3,5,8-
    #[arg(long, value_name = "SPEC")]
    playlist_items: Option<String>,

    /// Stop expanding the playlist at the given 1-based position.
    /// Combined with --playlist-start this selects a single window.
    #[arg(long, value_name = "N")]
    playlist_end: Option<usize>,

    /// Start expanding the playlist at the given 1-based position.
    #[arg(long, value_name = "N")]
    playlist_start: Option<usize>,

    /// Number of attempts for each network request, including the first
    #[arg(long, default_value_t = 3)]
    retries: u32,

    /// Continue with the remaining inputs when one fails
    #[arg(long)]
    ignore_errors: bool,

    /// Stop after handling at most N inputs (combined with playlists/batch)
    #[arg(long, value_name = "N")]
    max_downloads: Option<usize>,

    /// Wait this many seconds between handled inputs (rate limiting)
    #[arg(long, value_name = "SECONDS")]
    sleep_interval: Option<u64>,

    /// Number of videos to download at the same time (default: 1)
    #[arg(long, value_name = "N", default_value_t = 1)]
    concurrent_downloads: usize,

    /// Cap the download speed at RATE bytes/second (K/M/G suffixes supported)
    #[arg(long, value_name = "RATE")]
    limit_rate: Option<String>,

    /// Load cookies from a Netscape-format cookie file
    #[arg(long, value_name = "FILE")]
    cookies: Option<PathBuf>,

    /// Skip videos whose estimated download size exceeds this size.
    /// Accepts K/M/G suffixes (for example 500M). The size is the
    /// combined size of the files a download would produce.
    #[arg(long, value_name = "SIZE")]
    max_filesize: Option<String>,

    /// Skip videos whose estimated download size falls below this size.
    /// Accepts K/M/G suffixes (for example 100M).
    #[arg(long, value_name = "SIZE")]
    min_filesize: Option<String>,

    /// Fetch metadata and sidecars without downloading the media streams
    #[arg(long)]
    skip_download: bool,

    /// Save the video metadata as a .info.json file next to the download
    #[arg(long)]
    write_info_json: bool,

    /// Print a template field such as %(title)s after fetching info, then exit
    #[arg(long, value_name = "TEMPLATE")]
    print: Option<String>,

    /// Search YouTube and print the top matching videos without downloading
    #[arg(long, value_name = "QUERY")]
    search: Option<String>,

    /// Maximum number of search results to print with --search
    #[arg(long, value_name = "N", default_value_t = 10)]
    search_limit: usize,
}

/// Shell for which to generate completion scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Shell {
    Bash,
    Zsh,
    Fish,
    Powershell,
    Elvish,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    dl::set_max_attempts(cli.retries as usize);
    if let Some(rate) = &cli.limit_rate {
        dl::set_rate_limit(dl::parse_rate_limit(rate)?);
    }
    let cookie_jar = match &cli.cookies {
        Some(path) => Some(cookies::load_cookies_file(path)?),
        None => None,
    };
    if cli.verbose {
        std::env::set_var("RUST_LOG", "info");
    }

    // Remove partial downloads if the user interrupts the process.
    tokio::spawn(async {
        let _ = tokio::signal::ctrl_c().await;
        sig::cleanup_temp_files();
        std::process::exit(130);
    });

    if let Some(shell) = cli.completions {
        let mut cmd = Cli::command();
        match shell {
            Shell::Bash => clap_complete::generate(
                clap_complete::shells::Bash,
                &mut cmd,
                "rst-ytdlp",
                &mut std::io::stdout(),
            ),
            Shell::Zsh => clap_complete::generate(
                clap_complete::shells::Zsh,
                &mut cmd,
                "rst-ytdlp",
                &mut std::io::stdout(),
            ),
            Shell::Fish => clap_complete::generate(
                clap_complete::shells::Fish,
                &mut cmd,
                "rst-ytdlp",
                &mut std::io::stdout(),
            ),
            Shell::Powershell => clap_complete::generate(
                clap_complete::shells::PowerShell,
                &mut cmd,
                "rst-ytdlp",
                &mut std::io::stdout(),
            ),
            Shell::Elvish => clap_complete::generate(
                clap_complete::shells::Elvish,
                &mut cmd,
                "rst-ytdlp",
                &mut std::io::stdout(),
            ),
        }
        return Ok(());
    }

    // A literal --output path would make every download overwrite the same
    // file, so template output is required whenever more than one video is
    // handled in a single run.
    validate_target_output(&cli)?;

    let client = api::http_client(cli.proxy.as_deref(), cookie_jar)
        .context("failed to build HTTP client")?;

    // Search mode does not require a video input; it prints matching
    // videos and exits before any download planning starts.
    if let Some(query) = &cli.search {
        let results = search::search(&client, query, cli.search_limit).await?;
        print!("{}", render_search_results(&results));
        return Ok(());
    }

    let inputs = resolve_inputs(&cli.urls, cli.batch_file.as_deref())?;
    let archive = match &cli.download_archive {
        Some(path) => Some(util::load_archive(path)?),
        None => None,
    };
    let inputs = expand_playlists(&client, inputs).await?;
    let spec = build_playlist_spec(
        cli.playlist_items.as_deref(),
        cli.playlist_start,
        cli.playlist_end,
    );
    let inputs = apply_playlist_items(inputs, spec.as_deref())?;

    let failed = run_all_videos(&cli, &client, &inputs, archive.as_ref()).await?;
    if failed > 0 && !cli.quiet {
        eprintln!("[rst-ytdlp] {} input(s) failed", failed);
    }

    Ok(())
}

/// Resolve the list of video inputs to process.
fn resolve_inputs(urls: &[String], batch_file: Option<&Path>) -> Result<Vec<String>> {
    match (urls.is_empty(), batch_file) {
        (false, Some(_)) => bail!("give either video URLs or --batch-file, not both"),
        (true, None) => bail!("a video URL or --batch-file is required"),
        (false, None) => Ok(urls.to_vec()),
        (true, Some(path)) => util::read_batch_file(path),
    }
}

/// True when more than one video may be handled in a single run. A literal
/// --output path would make every download overwrite the same file, so
/// template output is required in this case.
fn require_template_output(cli: &Cli) -> bool {
    cli.batch_file.is_some() || cli.urls.len() > 1
}

/// Validate the resolved output target before the run starts.
///
/// When several videos are handled in one run, `--output` must be a
/// template so each download gets its own filename; a literal path would
/// make every video overwrite the same file.
fn validate_target_output(cli: &Cli) -> Result<()> {
    if require_template_output(cli) {
        if let Some(p) = &cli.output {
            if !util::has_template_placeholder(&p.to_string_lossy()) {
                bail!("--output must contain a template placeholder (such as %(id)s) when used with multiple videos");
            }
        }
    }
    Ok(())
}

/// True when the download archive records the video id.
fn archived(archive: Option<&HashSet<String>>, video_id: &str) -> bool {
    match archive {
        Some(set) => set.contains(video_id),
        None => false,
    }
}

/// True when a completed download should be recorded in the archive file.
fn record_archive(cli: &Cli) -> bool {
    !cli.skip_download
}

/// Expand any playlist inputs into the video ids they contain.
///
/// A playlist URL or playlist id is resolved through the InnerTube "next"
/// endpoint, which returns the full list of videos with pagination. Single
/// video inputs are passed through unchanged.
async fn expand_playlists(client: &reqwest::Client, inputs: Vec<String>) -> Result<Vec<String>> {
    let mut expanded = Vec::new();
    for input in inputs {
        match util::parse_playlist_id(&input) {
            Some(list_id) => {
                let ids = playlist::fetch_playlist_video_ids(client, &list_id).await?;
                expanded.extend(ids);
            }
            None => expanded.push(input),
        }
    }
    Ok(expanded)
}

/// Build the 1-based range spec from `--playlist-items`, `--playlist-start`,
/// and `--playlist-end`.
///
/// The start/end bounds become a single open-ended or closed range; when
/// `--playlist-items` is also present the two are merged into one comma
/// separated spec whose ranges are OR-ed together during filtering.
fn build_playlist_spec(
    items: Option<&str>,
    start: Option<usize>,
    end: Option<usize>,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(s) = items.filter(|s| !s.trim().is_empty()) {
        parts.push(s.to_string());
    }
    match (start, end) {
        (Some(a), Some(b)) => parts.push(format!("{a}-{b}")),
        (Some(a), None) => parts.push(format!("{a}-")),
        (None, Some(b)) => parts.push(format!("-{b}")),
        (None, None) => {}
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(","))
    }
}

/// Filter the expanded video list with `--playlist-items` when given.
///
/// Ranges are parsed once and applied to the 1-based position of each
/// entry. When no spec is provided every entry is kept unchanged.
fn apply_playlist_items(inputs: Vec<String>, spec: Option<&str>) -> Result<Vec<String>> {
    match spec {
        None => Ok(inputs),
        Some(s) => {
            let ranges = util::parse_index_ranges(s)?;
            Ok(util::filter_by_index_ranges(inputs, &ranges))
        }
    }
}

/// Run the per-video pipeline for every input.
///
/// When `--ignore-errors` is set, a failing video is reported to stderr
/// and the run continues with the next input; otherwise the first error
/// aborts the whole run. Returns the number of inputs that failed.
async fn run_all_videos(
    cli: &Cli,
    client: &reqwest::Client,
    inputs: &[String],
    archive: Option<&HashSet<String>>,
) -> Result<usize> {
    process_each(
        inputs,
        cli.ignore_errors,
        cli.quiet,
        cli.max_downloads,
        cli.sleep_interval,
        cli.concurrent_downloads,
        |input| run_video(cli, client, input, archive),
    )
    .await
}

/// Drive a per-input task, honoring `--ignore-errors`, `--max-downloads`,
/// `--sleep-interval`, and `--concurrent-downloads`.
///
/// This is kept separate from the download pipeline so its batching
/// semantics can be tested without any network access. The input
/// lifetime is carried through the callback so the returned future may
/// borrow from the input it is given.
///
/// When `concurrent_downloads` is greater than one, up to that many
/// inputs run at once and results are gathered as they finish. The cap
/// in `--max-downloads` limits how many inputs are started; like
/// yt-dlp, a failed input still counts toward that limit.
async fn process_each<'a, F, Fut>(
    inputs: &'a [String],
    ignore_errors: bool,
    quiet: bool,
    max_downloads: Option<usize>,
    sleep_interval: Option<u64>,
    concurrent_downloads: usize,
    task: F,
) -> Result<usize>
where
    F: FnMut(&'a str) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    let concurrent = concurrent_downloads.max(1);
    let task = RefCell::new(task);
    let mut failed = 0usize;
    let mut started = 0usize;
    let mut queue = inputs.iter().enumerate().peekable();
    let mut in_flight = FuturesUnordered::new();
    let mut capped = false;

    // Fill the initial window. The cap is checked against started inputs
    // so a large concurrency value cannot overshoot the limit.
    while in_flight.len() < concurrent {
        if let Some(max) = max_downloads {
            if started >= max {
                capped = queue.peek().is_some();
                break;
            }
        }
        let Some((idx, input)) = queue.next() else {
            break;
        };
        if inputs.len() > 1 && !quiet {
            eprintln!("[rst-ytdlp] [{}/{}]", idx + 1, inputs.len());
        }
        started += 1;
        in_flight.push(run_queued(&task, input));
    }

    while let Some((input, result)) = in_flight.next().await {
        match result {
            Ok(()) => {}
            Err(e) if ignore_errors => {
                eprintln!("[rst-ytdlp] error for {}: {:#}", input, e);
                failed += 1;
            }
            Err(e) => return Err(e),
        }

        // Pace the next dispatch when a delay between inputs was requested.
        if let Some(secs) = sleep_interval {
            if secs > 0 && queue.peek().is_some() {
                tokio::time::sleep(Duration::from_secs(secs)).await;
            }
        }

        // Keep the window full until the queue or the cap is exhausted.
        while in_flight.len() < concurrent {
            if let Some(max) = max_downloads {
                if started >= max {
                    capped = queue.peek().is_some();
                    break;
                }
            }
            let Some((idx, input)) = queue.next() else {
                break;
            };
            if inputs.len() > 1 && !quiet {
                eprintln!("[rst-ytdlp] [{}/{}]", idx + 1, inputs.len());
            }
            started += 1;
            in_flight.push(run_queued(&task, input));
        }
    }

    if capped && !quiet {
        if let Some(max) = max_downloads {
            eprintln!("[rst-ytdlp] reached --max-downloads {}; stopping", max);
        }
    }

    Ok(failed)
}

/// Run one queued task and pair its result with the input it handled.
///
/// This exists as a plain function rather than a closure so every future
/// pushed onto the unordered set has the same type; closures would give
/// each call site a distinct type and fail to unify. The task lives in
/// a RefCell so several in-flight futures can share it; the mutable
/// borrow is released before the future is awaited, which keeps the
/// tasks safe to poll concurrently.
async fn run_queued<'a, F, Fut>(task: &RefCell<F>, input: &'a str) -> (&'a str, Result<()>)
where
    F: FnMut(&'a str) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    let fut = {
        let mut task = task.borrow_mut();
        task(input)
    };
    let result = fut.await;
    (input, result)
}

/// True when an estimated download size falls outside the requested
/// --min/--max-filesize range. Without either flag this always returns
/// false. A malformed size value surfaces as an error so a typo fails
/// loudly instead of behaving like an unlimited range.
fn filesize_out_of_range(cli: &Cli, bytes: u64) -> Result<bool> {
    if let Some(max) = &cli.max_filesize {
        if bytes > util::parse_size(max)? {
            return Ok(true);
        }
    }
    if let Some(min) = &cli.min_filesize {
        if bytes < util::parse_size(min)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Run the full pipeline for one video URL or ID.
async fn run_video(
    cli: &Cli,
    client: &reqwest::Client,
    input: &str,
    archive: Option<&HashSet<String>>,
) -> Result<()> {
    let video_id = util::parse_video_id(input)
        .ok_or_else(|| anyhow!("could not parse a video id from {:?}", input))?;

    if archived(archive, &video_id) {
        if !cli.quiet {
            eprintln!(
                "[rst-ytdlp] {} already recorded in archive; skipping",
                video_id
            );
        }
        return Ok(());
    }

    if !cli.quiet {
        eprintln!("[rst-ytdlp] fetching info for {}", video_id);
    }
    let (player, details) = api::fetch_player_response(client, &video_id).await?;

    if cli.dump_json {
        println!("{}", serde_json::to_string_pretty(&player)?);
        return Ok(());
    }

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
            |ext| output_path(cli, &details, ext),
        )?;
        if let Some(bytes) = plan.estimated_bytes() {
            if filesize_out_of_range(cli, bytes)? {
                println!(
                    "[rst-ytdlp] skipping: estimated download size {} is outside the requested --min/--max-filesize range",
                    util::format_bytes(bytes)
                );
                return Ok(());
            }
        }
        plan.print();
        return Ok(());
    }

    if let Some(template) = &cli.print {
        let ext = resolve_print_ext(cli, &player, &details);
        println!(
            "{}",
            util::expand_output_template(template, &details, &ext, false)
        );
        return Ok(());
    }

    if cli.write_thumbnail {
        match details.best_thumbnail_url() {
            Some(url) => {
                let thumb = thumbnail_output_path(cli, &details);
                dl::download(client, url, &thumb, true).await?;
                if !cli.quiet {
                    println!("[rst-ytdlp] saved {}", thumb.display());
                }
            }
            None if !cli.quiet => {
                eprintln!("[rst-ytdlp] no thumbnail URL available; skipping");
            }
            None => {}
        }
    }

    if cli.write_subs {
        match captions::pick_caption_track(&player, &cli.sub_lang) {
            Some(track) => match track.base_url.as_deref() {
                Some(url) => {
                    let resp = client
                        .get(url)
                        .send()
                        .await
                        .context("failed to fetch the caption track")?;
                    let status = resp.status();
                    let xml = resp
                        .text()
                        .await
                        .context("failed to read the caption track")?;
                    if !status.is_success() {
                        bail!("caption track request returned HTTP {status}");
                    }
                    let vtt = captions::xml_to_vtt(&xml)?;
                    let out = subtitle_output_path(cli, &details);
                    util::ensure_parent_dir(&out)?;
                    std::fs::write(&out, vtt).context("failed to write the subtitle file")?;
                    if !cli.quiet {
                        println!("[rst-ytdlp] saved {}", out.display());
                    }
                }
                None if !cli.quiet => {
                    eprintln!("[rst-ytdlp] caption track has no download URL; skipping");
                }
                None => {}
            },
            None if !cli.quiet => {
                eprintln!("[rst-ytdlp] no caption tracks available; skipping");
            }
            None => {}
        }
    }

    if cli.list_subs {
        let tracks = captions::list_caption_tracks(&player);
        if tracks.is_empty() {
            eprintln!("[rst-ytdlp] no caption tracks available");
        } else {
            println!("Available caption tracks:");
            for (lang, name) in tracks {
                if name.is_empty() {
                    println!("  {lang}");
                } else {
                    println!("  {lang}  {name}");
                }
            }
        }
        return Ok(());
    }

    let mut produced: Vec<PathBuf> = Vec::new();
    if !cli.skip_download {
        // Honor --min/--max-filesize before writing any file. The estimate
        // mirrors the stream selection a real download would make; videos
        // without a reported size are never filtered out.
        if cli.min_filesize.is_some() || cli.max_filesize.is_some() {
            let plan = plan::build_plan(
                cli.extract_audio,
                &cli.audio_format,
                cli.no_merge,
                cli.format,
                &player,
                &details,
                |ext| PathBuf::from(format!("out.{ext}")),
            )?;
            if let Some(bytes) = plan.estimated_bytes() {
                if filesize_out_of_range(cli, bytes)? {
                    if !cli.quiet {
                        eprintln!(
                            "[rst-ytdlp] skipping {}: estimated download size {} is outside the requested --min/--max-filesize range",
                            video_id,
                            util::format_bytes(bytes)
                        );
                    }
                    return Ok(());
                }
            }
        }
        produced = run_download(cli, client, &player, &details, &video_id).await?;
    }

    if cli.write_info_json {
        let meta = info_json_output_path(cli, &details);
        let json = serde_json::to_string_pretty(&player)?;
        util::ensure_parent_dir(&meta)?;
        std::fs::write(&meta, json).context("failed to write the info json file")?;
        if !cli.quiet {
            println!("[rst-ytdlp] saved {}", meta.display());
        }
    }

    if record_archive(cli) {
        if let Some(path) = &cli.download_archive {
            util::append_to_archive(path, &video_id)?;
        }
    }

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
        Some(p) if util::has_template_placeholder(&p.to_string_lossy()) => PathBuf::from(
            util::expand_output_template(&p.to_string_lossy(), details, ext, true),
        ),
        Some(p) if p.extension().is_some() => p.clone(),
        Some(p) => p.with_extension(ext),
        None => PathBuf::from(format!(
            "{}.{}",
            util::sanitize_filename(&details.title),
            ext
        )),
    }
}

/// Resolve the output path for one stream of a `--no-merge` run.
///
/// Templates expand with the stream's own extension (for example
/// `%(id)s.%(ext)s` becomes `<id>.mp4` for the video and `<id>.m4a`
/// for the audio). Literal paths get their extension replaced, and
/// without `--output` the video title is used as the base name.
fn separate_stream_path(cli: &Cli, details: &model::VideoDetails, ext: &str) -> PathBuf {
    match &cli.output {
        Some(p) if util::has_template_placeholder(&p.to_string_lossy()) => PathBuf::from(
            util::expand_output_template(&p.to_string_lossy(), details, ext, true),
        ),
        Some(p) => {
            let mut out = p.clone();
            out.set_extension(ext);
            out
        }
        None => PathBuf::from(format!(
            "{}.{}",
            util::sanitize_filename(&details.title),
            ext
        )),
    }
}

/// Resolve the output path for the video thumbnail.
///
/// Templates expand with a ".jpg" extension, literal paths get their
/// extension replaced, and without --output the title is used.
fn thumbnail_output_path(cli: &Cli, details: &model::VideoDetails) -> PathBuf {
    match &cli.output {
        Some(p) if util::has_template_placeholder(&p.to_string_lossy()) => PathBuf::from(
            util::expand_output_template(&p.to_string_lossy(), details, "jpg", true),
        ),
        Some(p) => {
            let mut out = p.clone();
            out.set_extension("jpg");
            out
        }
        None => PathBuf::from(format!("{}.jpg", util::sanitize_filename(&details.title))),
    }
}

/// Resolve the output path for the downloaded subtitle file.
///
/// Templates expand with a ".vtt" extension, literal paths get their
/// extension replaced, and without --output the title is used.
fn subtitle_output_path(cli: &Cli, details: &model::VideoDetails) -> PathBuf {
    match &cli.output {
        Some(p) if util::has_template_placeholder(&p.to_string_lossy()) => PathBuf::from(
            util::expand_output_template(&p.to_string_lossy(), details, "vtt", true),
        ),
        Some(p) => {
            let mut out = p.clone();
            out.set_extension("vtt");
            out
        }
        None => PathBuf::from(format!("{}.vtt", util::sanitize_filename(&details.title))),
    }
}

/// Resolve the output path for the video metadata file.
///
/// Templates expand with a ".info.json" extension, literal paths get their
/// extension replaced, and without --output the title is used.
fn info_json_output_path(cli: &Cli, details: &model::VideoDetails) -> PathBuf {
    match &cli.output {
        Some(p) if util::has_template_placeholder(&p.to_string_lossy()) => PathBuf::from(
            util::expand_output_template(&p.to_string_lossy(), details, "info.json", true),
        ),
        Some(p) => {
            let mut out = p.clone();
            out.set_extension("info.json");
            out
        }
        None => PathBuf::from(format!(
            "{}.info.json",
            util::sanitize_filename(&details.title)
        )),
    }
}

/// Resolve a representative file extension for `--print` templates.
///
/// The extension mirrors what a real run would produce: the merged or
/// progressive container for video downloads, the chosen audio container
/// for audio-only runs. When no plan can be built (for example because the
/// video has no downloadable streams) it falls back to "mp4".
fn resolve_print_ext(
    cli: &Cli,
    player: &model::PlayerResponse,
    details: &model::VideoDetails,
) -> String {
    let resolver = |ext: &str| PathBuf::from(format!("out.{ext}"));
    if let Ok(plan) = plan::build_plan(
        cli.extract_audio,
        &cli.audio_format,
        cli.no_merge,
        cli.format,
        player,
        details,
        resolver,
    ) {
        match plan.kind {
            plan::PlanKind::AudioOnly { target, .. } => target,
            plan::PlanKind::Separate { video, .. } => video.ext().to_string(),
            plan::PlanKind::Merged { video, .. } => video.ext().to_string(),
            plan::PlanKind::Progressive { stream, .. } => stream.ext().to_string(),
        }
    } else {
        "mp4".to_string()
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
        sig::track_temp_file(tmp_audio.clone());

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
        let vout = separate_stream_path(cli, details, v.ext());
        let aout = separate_stream_path(cli, details, a.ext());

        let vurl = v
            .url
            .as_deref()
            .ok_or_else(|| anyhow!("video stream has no download url"))?;
        let aurl = a
            .url
            .as_deref()
            .ok_or_else(|| anyhow!("audio stream has no download url"))?;
        // Fetch both streams in parallel before returning the file pair.
        let (vres, ares) = tokio::join!(
            dl::download(client, vurl, &vout, cli.quiet),
            dl::download(client, aurl, &aout, cli.quiet)
        );
        vres?;
        ares?;
        return Ok(vec![vout, aout]);
    }

    // --- default: best video + best audio, merged with ffmpeg ---------------
    if let Some(v) = fmt::pick_video(player, cli.format) {
        if let Some(a) = fmt::pick_audio(player) {
            let out = output_path(cli, details, v.ext());
            let tmp_v = out.with_file_name(format!(".rst-{}.video.{}", video_id, v.ext()));
            let tmp_a = out.with_file_name(format!(".rst-{}.audio.{}", video_id, a.ext()));
            sig::track_temp_file(tmp_v.clone());
            sig::track_temp_file(tmp_a.clone());

            let vurl = v
                .url
                .as_deref()
                .ok_or_else(|| anyhow!("video stream has no download url"))?;
            let aurl = a
                .url
                .as_deref()
                .ok_or_else(|| anyhow!("audio stream has no download url"))?;
            // Fetch both streams in parallel; the merge below only needs the files.
            let (vres, ares) = tokio::join!(
                dl::download(client, vurl, &tmp_v, cli.quiet),
                dl::download(client, aurl, &tmp_a, cli.quiet)
            );
            vres?;
            ares?;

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

/// Render search results as numbered lines ready for printing.
///
/// Each line includes the rank, title, channel, duration, and a watch URL.
fn render_search_results(results: &[search::SearchResult]) -> String {
    let mut out = String::new();
    for (i, r) in results.iter().enumerate() {
        let number = i + 1;
        let duration = util::format_duration(r.duration_seconds);
        out.push_str(&format!(
            "{number}. {title} - {author} [{duration}] https://www.youtube.com/watch?v={video_id}\n",
            title = r.title,
            author = r.author,
            video_id = r.video_id,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn resolve_inputs_prefers_single_url() {
        assert_eq!(
            resolve_inputs(&["https://youtu.be/jNQXAC9IVRw".to_string()], None).unwrap(),
            vec!["https://youtu.be/jNQXAC9IVRw".to_string()]
        );
    }

    #[test]
    fn resolve_inputs_accepts_multiple_urls() {
        assert_eq!(
            resolve_inputs(
                &[
                    "https://youtu.be/jNQXAC9IVRw".to_string(),
                    "dQw4w9WgXcQ".to_string(),
                ],
                None
            )
            .unwrap(),
            vec![
                "https://youtu.be/jNQXAC9IVRw".to_string(),
                "dQw4w9WgXcQ".to_string(),
            ]
        );
    }

    #[test]
    fn resolve_inputs_rejects_both_sources() {
        assert!(resolve_inputs(&["jNQXAC9IVRw".to_string()], Some(Path::new("f.txt"))).is_err());
    }

    #[test]
    fn resolve_inputs_requires_a_source() {
        assert!(resolve_inputs(&[], None).is_err());
    }

    #[test]
    fn resolve_inputs_reads_batch_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("urls.txt");
        std::fs::write(
            &path,
            "# list\n\nhttps://youtu.be/jNQXAC9IVRw\njNQXAC9IVRw \n",
        )
        .unwrap();
        assert_eq!(
            resolve_inputs(&[], Some(&path)).unwrap(),
            vec![
                "https://youtu.be/jNQXAC9IVRw".to_string(),
                "jNQXAC9IVRw".to_string()
            ]
        );
    }

    #[test]
    fn archived_reports_membership() {
        let mut set = HashSet::new();
        set.insert("jNQXAC9IVRw".to_string());
        assert!(archived(Some(&set), "jNQXAC9IVRw"));
        assert!(!archived(Some(&set), "otherID0000000"));
        assert!(!archived(None, "jNQXAC9IVRw"));
    }

    #[test]
    fn skip_download_flag_parses_and_suppresses_archive() {
        let cli = Cli::parse_from(["rst-ytdlp", "--skip-download"]);
        assert!(cli.skip_download);
        assert!(!record_archive(&cli));
        let cli = Cli::parse_from(["rst-ytdlp"]);
        assert!(!cli.skip_download);
        assert!(record_archive(&cli));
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
    fn output_path_expands_templates() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "%(title)s-%(id)s.%(ext)s"]);
        assert_eq!(
            output_path(&cli, &sample_details(), "mp4"),
            PathBuf::from("Me at the zoo-jNQXAC9IVRw.mp4")
        );
    }

    #[test]
    fn separate_stream_path_expands_templates_per_extension() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "%(id)s.%(ext)s"]);
        assert_eq!(
            separate_stream_path(&cli, &sample_details(), "mp4"),
            PathBuf::from("jNQXAC9IVRw.mp4")
        );
        assert_eq!(
            separate_stream_path(&cli, &sample_details(), "m4a"),
            PathBuf::from("jNQXAC9IVRw.m4a")
        );
    }

    #[test]
    fn separate_stream_path_replaces_extension_on_literal_path() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "custom.mp4"]);
        assert_eq!(
            separate_stream_path(&cli, &sample_details(), "webm"),
            PathBuf::from("custom.webm")
        );
    }

    #[test]
    fn separate_stream_path_defaults_to_title() {
        let cli = Cli::parse_from(["rst-ytdlp"]);
        assert_eq!(
            separate_stream_path(&cli, &sample_details(), "mp4"),
            PathBuf::from("Me at the zoo.mp4")
        );
    }

    #[test]
    fn thumbnail_path_literal_uses_jpg_extension() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "custom.mp4"]);
        assert_eq!(
            thumbnail_output_path(&cli, &sample_details()),
            PathBuf::from("custom.jpg")
        );
    }

    #[test]
    fn thumbnail_path_template_expands_with_jpg() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "%(id)s.%(ext)s"]);
        assert_eq!(
            thumbnail_output_path(&cli, &sample_details()),
            PathBuf::from("jNQXAC9IVRw.jpg")
        );
    }

    #[test]
    fn thumbnail_path_defaults_to_title() {
        let cli = Cli::parse_from(["rst-ytdlp"]);
        assert_eq!(
            thumbnail_output_path(&cli, &sample_details()),
            PathBuf::from("Me at the zoo.jpg")
        );
    }

    #[test]
    fn subtitle_path_literal_uses_vtt_extension() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "custom.mp4"]);
        assert_eq!(
            subtitle_output_path(&cli, &sample_details()),
            PathBuf::from("custom.vtt")
        );
    }

    #[test]
    fn subtitle_path_template_expands_with_vtt() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "%(id)s.%(ext)s"]);
        assert_eq!(
            subtitle_output_path(&cli, &sample_details()),
            PathBuf::from("jNQXAC9IVRw.vtt")
        );
    }

    #[test]
    fn subtitle_path_defaults_to_title() {
        let cli = Cli::parse_from(["rst-ytdlp"]);
        assert_eq!(
            subtitle_output_path(&cli, &sample_details()),
            PathBuf::from("Me at the zoo.vtt")
        );
    }

    #[test]
    fn output_path_adds_extension_to_literal_name() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "custom"]);
        assert_eq!(
            output_path(&cli, &sample_details(), "mp4"),
            PathBuf::from("custom.mp4")
        );
    }

    fn completions_for(shell: Shell) -> String {
        let mut buf = Vec::new();
        let mut cmd = Cli::command();
        match shell {
            Shell::Bash => clap_complete::generate(
                clap_complete::shells::Bash,
                &mut cmd,
                "rst-ytdlp",
                &mut buf,
            ),
            Shell::Zsh => {
                clap_complete::generate(clap_complete::shells::Zsh, &mut cmd, "rst-ytdlp", &mut buf)
            }
            Shell::Fish => clap_complete::generate(
                clap_complete::shells::Fish,
                &mut cmd,
                "rst-ytdlp",
                &mut buf,
            ),
            Shell::Powershell => clap_complete::generate(
                clap_complete::shells::PowerShell,
                &mut cmd,
                "rst-ytdlp",
                &mut buf,
            ),
            Shell::Elvish => clap_complete::generate(
                clap_complete::shells::Elvish,
                &mut cmd,
                "rst-ytdlp",
                &mut buf,
            ),
        }
        String::from_utf8(buf).expect("completions are utf8")
    }

    #[test]
    fn completions_are_generated_for_supported_shells() {
        for shell in [
            Shell::Bash,
            Shell::Zsh,
            Shell::Fish,
            Shell::Powershell,
            Shell::Elvish,
        ] {
            let out = completions_for(shell);
            assert!(
                out.contains("rst-ytdlp"),
                "{} output lacks the binary name",
                shell.to_possible_value().unwrap().get_name()
            );
        }
    }

    #[test]
    fn bash_completions_include_long_flags() {
        let out = completions_for(Shell::Bash);
        assert!(out.contains("--batch-file"));
        assert!(out.contains("--simulate"));
        assert!(out.contains("--completions"));
        assert!(out.contains("--write-info-json"));
        assert!(out.contains("--print"));
        assert!(out.contains("--ignore-errors"));
    }

    #[test]
    fn info_json_path_literal_uses_info_json_extension() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "custom.mp4"]);
        assert_eq!(
            info_json_output_path(&cli, &sample_details()),
            PathBuf::from("custom.info.json")
        );
    }

    #[test]
    fn info_json_path_template_expands_with_info_json() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "%(id)s.%(ext)s"]);
        assert_eq!(
            info_json_output_path(&cli, &sample_details()),
            PathBuf::from("jNQXAC9IVRw.info.json")
        );
    }

    #[test]
    fn info_json_path_defaults_to_title() {
        let cli = Cli::parse_from(["rst-ytdlp"]);
        assert_eq!(
            info_json_output_path(&cli, &sample_details()),
            PathBuf::from("Me at the zoo.info.json")
        );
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

    #[test]
    fn print_ext_falls_back_to_mp4_without_streams() {
        let cli = Cli::parse_from(["rst-ytdlp"]);
        assert_eq!(
            resolve_print_ext(&cli, &model::PlayerResponse::default(), &sample_details()),
            "mp4"
        );
    }

    #[test]
    fn print_ext_uses_merged_video_extension() {
        let cli = Cli::parse_from(["rst-ytdlp"]);
        let mut pr = model::PlayerResponse::default();
        pr.streaming_data
            .adaptive_formats
            .push(video_format("video/mp4; codecs=\"avc1.640028\"", 720));
        pr.streaming_data.adaptive_formats.push(audio_format());
        assert_eq!(resolve_print_ext(&cli, &pr, &sample_details()), "mp4");
    }

    #[test]
    fn sleep_interval_flag_parses() {
        let cli = Cli::parse_from(["rst-ytdlp", "--sleep-interval", "5"]);
        assert_eq!(cli.sleep_interval, Some(5));
        let cli = Cli::parse_from(["rst-ytdlp"]);
        assert_eq!(cli.sleep_interval, None);
    }

    #[test]
    fn filesize_flags_parse() {
        let cli = Cli::parse_from([
            "rst-ytdlp",
            "--min-filesize",
            "100M",
            "--max-filesize",
            "2G",
            "jNQXAC9IVRw",
        ]);
        assert_eq!(cli.min_filesize.as_deref(), Some("100M"));
        assert_eq!(cli.max_filesize.as_deref(), Some("2G"));
        let cli = Cli::parse_from(["rst-ytdlp"]);
        assert!(cli.min_filesize.is_none());
        assert!(cli.max_filesize.is_none());
    }

    #[test]
    fn filesize_filter_skips_outside_range() {
        let cli = Cli::parse_from(["rst-ytdlp", "--max-filesize", "200M", "jNQXAC9IVRw"]);
        assert!(filesize_out_of_range(&cli, 300 * 1024 * 1024).unwrap());
        assert!(!filesize_out_of_range(&cli, 100 * 1024 * 1024).unwrap());
        let cli = Cli::parse_from(["rst-ytdlp", "--min-filesize", "100M", "jNQXAC9IVRw"]);
        assert!(filesize_out_of_range(&cli, 50 * 1024 * 1024).unwrap());
        assert!(!filesize_out_of_range(&cli, 150 * 1024 * 1024).unwrap());
    }

    #[test]
    fn filesize_filter_allows_within_range() {
        let cli = Cli::parse_from([
            "rst-ytdlp",
            "--min-filesize",
            "100M",
            "--max-filesize",
            "200M",
            "jNQXAC9IVRw",
        ]);
        assert!(!filesize_out_of_range(&cli, 128 * 1024 * 1024).unwrap());
    }

    #[test]
    fn filesize_filter_keeps_boundary_sizes() {
        let cli = Cli::parse_from(["rst-ytdlp", "--max-filesize", "200M", "jNQXAC9IVRw"]);
        assert!(!filesize_out_of_range(&cli, 200 * 1024 * 1024).unwrap());
        assert!(filesize_out_of_range(&cli, 200 * 1024 * 1024 + 1).unwrap());
        let cli = Cli::parse_from(["rst-ytdlp", "--min-filesize", "100M", "jNQXAC9IVRw"]);
        assert!(!filesize_out_of_range(&cli, 100 * 1024 * 1024).unwrap());
        assert!(filesize_out_of_range(&cli, 100 * 1024 * 1024 - 1).unwrap());
    }

    #[test]
    fn filesize_filter_without_flags_allows_any_size() {
        let cli = Cli::parse_from(["rst-ytdlp", "jNQXAC9IVRw"]);
        assert!(!filesize_out_of_range(&cli, u64::MAX).unwrap());
    }

    #[test]
    fn filesize_filter_rejects_malformed_values() {
        let cli = Cli::parse_from(["rst-ytdlp", "--max-filesize", "abc", "jNQXAC9IVRw"]);
        assert!(filesize_out_of_range(&cli, 123).is_err());
    }

    #[test]
    fn playlist_bounds_spec_builds_ranges() {
        assert_eq!(build_playlist_spec(None, None, None), None);
        assert_eq!(
            build_playlist_spec(None, Some(3), None),
            Some("3-".to_string())
        );
        assert_eq!(
            build_playlist_spec(None, None, Some(5)),
            Some("-5".to_string())
        );
        assert_eq!(
            build_playlist_spec(None, Some(3), Some(6)),
            Some("3-6".to_string())
        );
        assert_eq!(
            build_playlist_spec(Some("1-2"), Some(3), Some(6)),
            Some("1-2,3-6".to_string())
        );
        assert_eq!(build_playlist_spec(Some("  "), None, None), None);
    }

    #[test]
    fn playlist_bounds_filter_applies_to_expanded_inputs() {
        let inputs = vec![
            "a".to_string(),
            "b".to_string(),
            "c".to_string(),
            "d".to_string(),
        ];
        let spec = build_playlist_spec(None, Some(2), Some(3));
        let out = apply_playlist_items(inputs, spec.as_deref()).unwrap();
        assert_eq!(out, vec!["b".to_string(), "c".to_string()]);
    }

    #[test]
    fn multi_url_output_requires_template_placeholder() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "out.mp4"]);
        assert!(!require_template_output(&cli));
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "%(id)s.%(ext)s", "a", "b"]);
        assert!(require_template_output(&cli));
        let cli = Cli::parse_from(["rst-ytdlp", "--batch-file", "f.txt"]);
        assert!(require_template_output(&cli));
    }

    #[test]
    fn multi_url_literal_output_is_rejected() {
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "out.mp4", "a", "b"]);
        assert!(validate_target_output(&cli).is_err());
        let cli = Cli::parse_from(["rst-ytdlp", "-o", "%(id)s.%(ext)s", "a", "b"]);
        assert!(validate_target_output(&cli).is_ok());
    }

    #[test]
    fn limit_rate_flag_parses() {
        let cli = Cli::parse_from(["rst-ytdlp", "--limit-rate", "1M"]);
        assert_eq!(cli.limit_rate.as_deref(), Some("1M"));
        let cli = Cli::parse_from(["rst-ytdlp"]);
        assert_eq!(cli.limit_rate, None);
    }

    #[test]
    fn cookies_flag_parses() {
        let cli = Cli::parse_from(["rst-ytdlp", "--cookies", "cookies.txt"]);
        assert_eq!(cli.cookies.as_deref(), Some(Path::new("cookies.txt")));
        let cli = Cli::parse_from(["rst-ytdlp"]);
        assert!(cli.cookies.is_none());
    }

    #[tokio::test]
    async fn process_each_concurrent_handles_all_inputs() {
        let inputs = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let mut seen = Vec::new();
        let failed = process_each(&inputs, true, true, None, None, 3, |input| {
            seen.push(input.to_string());
            process_result(input)
        })
        .await
        .unwrap();
        assert_eq!(failed, 0);
        assert_eq!(seen.len(), 3);
    }

    #[tokio::test]
    async fn process_each_concurrent_stops_at_cap() {
        let inputs = vec!["one".to_string(), "two".to_string(), "three".to_string()];
        let mut seen = Vec::new();
        let failed = process_each(&inputs, true, true, Some(1), None, 2, |input| {
            seen.push(input.to_string());
            process_result(input)
        })
        .await
        .unwrap();
        assert_eq!(failed, 0);
        assert_eq!(seen, vec!["one"]);
    }

    #[tokio::test]
    async fn process_each_concurrent_runs_tasks_in_parallel() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let inputs: Vec<String> = (0..6).map(|i| format!("v{i}")).collect();
        let failed = {
            let active = active.clone();
            let peak = peak.clone();
            process_each(&inputs, false, true, None, None, 3, move |_| {
                let active = active.clone();
                let peak = peak.clone();
                async move {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    Ok(())
                }
            })
            .await
            .unwrap()
        };
        assert_eq!(failed, 0);
        assert!(
            peak.load(Ordering::SeqCst) >= 2,
            "expected concurrent execution, peak was {}",
            peak.load(Ordering::SeqCst)
        );
    }

    async fn process_result(input: &str) -> Result<()> {
        if input == "bad" {
            Err(anyhow!("boom"))
        } else {
            Ok(())
        }
    }

    #[tokio::test]
    async fn process_each_reports_failures_and_continues() {
        let inputs = vec!["ok".to_string(), "bad".to_string(), "also-ok".to_string()];
        let mut seen = Vec::new();
        let failed = process_each(&inputs, true, true, None, None, 1, |input| {
            seen.push(input.to_string());
            process_result(input)
        })
        .await
        .unwrap();
        assert_eq!(failed, 1);
        assert_eq!(seen, vec!["ok", "bad", "also-ok"]);
    }

    #[tokio::test]
    async fn process_each_aborts_on_first_error_by_default() {
        let inputs = vec!["ok".to_string(), "bad".to_string(), "never".to_string()];
        let mut seen = Vec::new();
        let err = process_each(&inputs, false, true, None, None, 1, |input| {
            seen.push(input.to_string());
            process_result(input)
        })
        .await
        .unwrap_err();
        assert!(err.to_string().contains("boom"));
        assert_eq!(seen, vec!["ok", "bad"]);
    }

    #[tokio::test]
    async fn process_each_honors_max_downloads() {
        let inputs = vec!["one".to_string(), "two".to_string(), "three".to_string()];
        let mut seen = Vec::new();
        let failed = process_each(&inputs, true, true, Some(2), None, 1, |input| {
            seen.push(input.to_string());
            process_result(input)
        })
        .await
        .unwrap();
        assert_eq!(failed, 0);
        assert_eq!(seen, vec!["one", "two"]);
    }

    #[test]
    fn search_output_lists_matches_with_durations() {
        let results = vec![
            search::SearchResult {
                video_id: "dQw4w9WgXcQ".to_string(),
                title: "Never Gonna Give You Up".to_string(),
                duration_seconds: 213,
                author: "Rick Astley".to_string(),
                thumbnail: None,
            },
            search::SearchResult {
                video_id: "jNQXAC9IVRw".to_string(),
                title: "Me at the zoo".to_string(),
                duration_seconds: 19,
                author: "jawed".to_string(),
                thumbnail: None,
            },
        ];
        let rendered = render_search_results(&results);
        assert!(rendered.contains("1. Never Gonna Give You Up - Rick Astley [3:33]"));
        assert!(rendered.contains("2. Me at the zoo - jawed [0:19]"));
        assert!(rendered.contains("dQw4w9WgXcQ"));
        assert!(rendered.contains("jNQXAC9IVRw"));
    }

    #[test]
    fn duration_formatting_covers_hours_and_seconds() {
        assert_eq!(util::format_duration(0), "0:00");
        assert_eq!(util::format_duration(65), "1:05");
        assert_eq!(util::format_duration(3723), "1:02:03");
    }
}
