//! Streaming download with a progress bar.
//!
//! Transient failures, such as rate limiting or server hiccups, are retried
//! with exponential backoff so long downloads survive brief interruptions.

use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use futures_util::StreamExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::AsyncWriteExt;

/// Maximum number of attempts for downloading a single stream. The CLI sets
/// this once at startup from --retries; tests rely on the default of 3.
static MAX_ATTEMPTS: AtomicUsize = AtomicUsize::new(3);

/// Configure the maximum attempt count, clamped to at least 1.
pub fn set_max_attempts(n: usize) {
    MAX_ATTEMPTS.store(n.max(1), Ordering::Relaxed);
}

/// The current maximum attempt count.
pub fn max_attempts() -> usize {
    MAX_ATTEMPTS.load(Ordering::Relaxed)
}

/// True when an HTTP status indicates a transient failure worth retrying.
pub fn is_retryable_status(status: u16) -> bool {
    status == 429 || (500..=599).contains(&status)
}

/// Backoff delay in seconds for a given failed attempt (0-based).
pub fn backoff_delay(attempt: usize) -> u64 {
    1u64 << attempt.min(4)
}

/// Download `url` to `dest`. Returns the number of bytes written.
pub async fn download(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    quiet: bool,
) -> Result<u64> {
    let mut attempt = 0usize;
    let resp = loop {
        let resp = match client.get(url).send().await {
            Ok(r) => r,
            Err(e) => {
                if attempt + 1 < MAX_ATTEMPTS.load(Ordering::Relaxed) {
                    attempt += 1;
                    if !quiet {
                        eprintln!(
                            "[rst-ytdlp] request failed (attempt {}): {}; retrying",
                            attempt, e
                        );
                    }
                    tokio::time::sleep(Duration::from_secs(backoff_delay(attempt - 1))).await;
                    continue;
                }
                return Err(anyhow!(e).context("download request failed"));
            }
        };

        let status = resp.status();
        if is_retryable_status(status.as_u16())
            && attempt + 1 < MAX_ATTEMPTS.load(Ordering::Relaxed)
        {
            attempt += 1;
            let wait = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or_else(|| backoff_delay(attempt - 1))
                .min(30);
            if !quiet {
                eprintln!(
                    "[rst-ytdlp] server responded {} (attempt {}); retrying in {}s",
                    status, attempt, wait
                );
            }
            tokio::time::sleep(Duration::from_secs(wait)).await;
            continue;
        }

        break resp
            .error_for_status()
            .context("download request returned an error status")?;
    };

    let total = resp.content_length().unwrap_or(0);

    let pb = if quiet {
        None
    } else {
        let pb = indicatif::ProgressBar::new(total);
        pb.set_style(
            indicatif::ProgressStyle::with_template(
                "{bar:32} {percent:>3}% {bytes}/{total_bytes} {msg}",
            )
            .context("invalid progress template")?
            .progress_chars("=> "),
        );
        Some(pb)
    };

    let mut file = tokio::fs::File::create(dest)
        .await
        .context("cannot create output file")?;
    let mut stream = resp.bytes_stream();
    let mut written: u64 = 0;

    while let Some(item) = stream.next().await {
        let chunk = item.context("error while reading download stream")?;
        file.write_all(&chunk)
            .await
            .context("error while writing to disk")?;
        written += chunk.len() as u64;
        if let Some(pb) = &pb {
            pb.set_position(written);
        }
    }

    file.flush().await.ok();
    if let Some(pb) = pb {
        pb.finish_and_clear();
    }

    Ok(written)
}
