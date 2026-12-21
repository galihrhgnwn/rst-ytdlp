//! Streaming download with a progress bar.
//!
//! Transient failures, such as rate limiting or server hiccups, are retried
//! with exponential backoff so long downloads survive brief interruptions.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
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

/// Download speed cap in bytes per second. Zero means unlimited.
static RATE_LIMIT: AtomicU64 = AtomicU64::new(0);

/// Configure the download speed cap, in bytes per second.
pub fn set_rate_limit(bytes_per_sec: u64) {
    RATE_LIMIT.store(bytes_per_sec, Ordering::Relaxed);
}

/// Parse a human-readable rate such as "500K", "2M", or "1048576".
///
/// A bare number is taken as bytes per second; the K, M, and G suffixes
/// multiply by 1024, 1024^2, and 1024^3 respectively. Empty, zero, or
/// malformed values are rejected so a typo fails loudly at startup.
pub fn parse_rate_limit(input: &str) -> Result<u64> {
    let input = input.trim();
    if input.is_empty() {
        bail!("rate must not be empty");
    }
    let (num, mult) = match input.as_bytes()[input.len() - 1] {
        b'k' | b'K' => (&input[..input.len() - 1], 1u64 << 10),
        b'm' | b'M' => (&input[..input.len() - 1], 1u64 << 20),
        b'g' | b'G' => (&input[..input.len() - 1], 1u64 << 30),
        _ => (input, 1u64),
    };
    let base: u64 = num
        .parse()
        .map_err(|_| anyhow!("invalid rate: {input:?}"))?;
    if base == 0 {
        bail!("rate must be greater than zero");
    }
    Ok(base.saturating_mul(mult))
}

/// Sleep just enough to keep the average transfer rate at or below `rate`.
///
/// The pacing is based on how much has been written since the download
/// started, so a slow start is smoothed out over the whole stream. When
/// the rate is zero no throttling happens and the future resolves at once.
async fn pace(rate: u64, started: Instant, written: u64) {
    if rate == 0 {
        return;
    }
    let expected = Duration::from_secs(written / rate);
    let elapsed = started.elapsed();
    if expected > elapsed {
        tokio::time::sleep(expected - elapsed).await;
    }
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
    let started = Instant::now();

    while let Some(item) = stream.next().await {
        let chunk = item.context("error while reading download stream")?;
        file.write_all(&chunk)
            .await
            .context("error while writing to disk")?;
        written += chunk.len() as u64;
        if let Some(pb) = &pb {
            pb.set_position(written);
        }
        pace(RATE_LIMIT.load(Ordering::Relaxed), started, written).await;
    }

    file.flush().await.ok();
    if let Some(pb) = pb {
        pb.finish_and_clear();
    }

    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rate_limit_accepts_plain_bytes() {
        assert_eq!(parse_rate_limit("1000").unwrap(), 1000);
        assert_eq!(parse_rate_limit(" 1048576 ").unwrap(), 1048576);
    }

    #[test]
    fn parse_rate_limit_accepts_suffixes() {
        assert_eq!(parse_rate_limit("500K").unwrap(), 512_000);
        assert_eq!(parse_rate_limit("2m").unwrap(), 2 * 1024 * 1024);
        assert_eq!(parse_rate_limit("1G").unwrap(), 1024 * 1024 * 1024);
    }

    #[test]
    fn parse_rate_limit_rejects_garbage() {
        assert!(parse_rate_limit("").is_err());
        assert!(parse_rate_limit("0").is_err());
        assert!(parse_rate_limit("abc").is_err());
        assert!(parse_rate_limit("10X").is_err());
        assert!(parse_rate_limit("K").is_err());
    }

    #[test]
    fn rate_limit_defaults_to_zero_and_updates() {
        assert_eq!(RATE_LIMIT.load(Ordering::Relaxed), 0);
        set_rate_limit(512_000);
        assert_eq!(RATE_LIMIT.load(Ordering::Relaxed), 512_000);
        set_rate_limit(0);
    }
}
