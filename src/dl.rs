//! Streaming download with a progress bar.

use std::path::Path;

use anyhow::{Context, Result};
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;

/// Download `url` to `dest`. Returns the number of bytes written.
pub async fn download(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    quiet: bool,
) -> Result<u64> {
    let resp = client
        .get(url)
        .send()
        .await
        .context("download request failed")?
        .error_for_status()
        .context("download request returned an error status")?;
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
