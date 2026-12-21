//! InnerTube API client for YouTube.
//!
//! Approach: warm the cookie jar with the watch page (like a browser would),
//! then POST to the InnerTube player endpoint with an Android client. That
//! client returns formats with direct download URLs.

use anyhow::{anyhow, Context, Result};
use reqwest::cookie::Jar;
use reqwest::header::{HeaderValue, USER_AGENT};
use serde_json::json;

use crate::dl::{backoff_delay, is_retryable_status};
use crate::model::{PlayerResponse, VideoDetails};
use std::sync::Arc;
use std::time::Duration;

/// A modern desktop browser user agent, used for the watch page warm-up.
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Public InnerTube API key (same key shipped with the YouTube apps).
pub(crate) const INNERTUBE_KEY: &str = "AIzaSyAO_FJ2SlqU8Q4STEHLGCilw_Y9_11qcW8";

/// Client versions that currently return playable, direct-URL formats.
const CLIENTS: &[(&str, &str, u32)] = &[("ANDROID", "20.05.33", 34), ("ANDROID", "20.08.41", 34)];

/// Wait seconds after a transient failure. Honors `Retry-After` when the
/// server sends it, capped at 30 seconds so callers stay responsive.
fn retry_wait_secs(retry_after: Option<u64>, attempt: usize) -> u64 {
    retry_after
        .unwrap_or_else(|| backoff_delay(attempt - 1))
        .min(30)
}

/// Extract the visitor id embedded in the watch page HTML.
///
/// The InnerTube Android endpoints accept the browser session's visitor id
/// via `X-Goog-Visitor-Id`. We grab the raw value from the same HTML that
/// gives us our cookies, so the request looks like it comes from a real
/// client. A hand-rolled scan keeps the dependency tree small.
fn extract_visitor_data(html: &str) -> Option<String> {
    const NEEDLE: &str = "\"VISITOR_DATA\":\"";
    let start = html.find(NEEDLE)? + NEEDLE.len();
    let rel_end = html[start..].find('"')?;
    Some(html[start..start + rel_end].to_string())
}

/// Build the shared HTTP client with browser headers and a cookie jar.
///
/// When `proxy` is given, all HTTP traffic is routed through that proxy
/// server. An invalid proxy URL is rejected here rather than at request
/// time.
pub fn http_client(proxy: Option<&str>, jar: Option<Jar>) -> Result<reqwest::Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(BROWSER_UA));

    let mut builder = reqwest::Client::builder()
        .default_headers(headers)
        .gzip(true);
    if let Some(jar) = jar {
        // Use the caller-provided cookies; they replace the default jar
        // so the session still accumulates cookies as requests are made.
        builder = builder.cookie_provider(Arc::new(jar));
    } else {
        builder = builder.cookie_store(true);
    }
    if let Some(url) = proxy {
        let proxy =
            reqwest::Proxy::all(url).with_context(|| format!("invalid proxy URL: {url}"))?;
        builder = builder.proxy(proxy);
    }
    builder.build().context("failed to configure HTTP client")
}

/// Fetch a playable player response for `video_id`.
///
/// Returns the full player response together with the video details. The
/// first client that yields a playable response with formats wins.
pub async fn fetch_player_response(
    client: &reqwest::Client,
    video_id: &str,
) -> Result<(PlayerResponse, VideoDetails)> {
    // Warm the cookie jar with the watch page and remember the visitor id.
    let watch_url = format!("https://www.youtube.com/watch?v={}", video_id);
    let warm = client
        .get(&watch_url)
        .send()
        .await
        .context("failed to reach the watch page")?;
    let warm_html = warm.text().await.unwrap_or_default();
    let visitor = extract_visitor_data(&warm_html);

    let mut last_err: Option<anyhow::Error> = None;

    for (client_name, client_version, sdk) in CLIENTS {
        let payload = json!({
            "context": { "client": {
                "clientName": client_name,
                "clientVersion": client_version,
                "androidSdkVersion": sdk,
                "hl": "en",
                "gl": "US",
            }},
            "videoId": video_id,
        });

        let endpoint = format!(
            "https://www.youtube.com/youtubei/v1/player?key={}",
            INNERTUBE_KEY
        );

        let mut attempt = 0usize;
        let resp = loop {
            let mut request = client.post(&endpoint).json(&payload);
            request = request
                .header("Origin", "https://www.youtube.com")
                .header("Referer", "https://www.youtube.com/");
            if let Some(v) = &visitor {
                request = request.header("X-Goog-Visitor-Id", v);
            }

            let resp = match request.send().await {
                Ok(r) => r,
                Err(e) => {
                    if attempt + 1 < crate::dl::max_attempts() {
                        attempt += 1;
                        tokio::time::sleep(Duration::from_secs(backoff_delay(attempt - 1))).await;
                        continue;
                    }
                    last_err = Some(e.into());
                    break None;
                }
            };

            let status = resp.status();
            if is_retryable_status(status.as_u16()) && attempt + 1 < crate::dl::max_attempts() {
                attempt += 1;
                let retry_after = resp
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok());
                let wait = retry_wait_secs(retry_after, attempt);
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }
            break Some(resp);
        };

        // Network-level failures exhausted their retries; try the next client.
        let Some(resp) = resp else { continue };
        let status = resp.status();
        let text = match resp.text().await {
            Ok(t) => t,
            Err(e) => {
                last_err = Some(e.into());
                continue;
            }
        };

        if !status.is_success() {
            last_err = Some(anyhow!(
                "InnerTube player request for {} {} returned HTTP {}",
                client_name,
                client_version,
                status
            ));
            continue;
        }

        match serde_json::from_str::<PlayerResponse>(&text) {
            Ok(pr) => {
                let playable = pr.playability_status.status == "OK"
                    && (!pr.streaming_data.formats.is_empty()
                        || !pr.streaming_data.adaptive_formats.is_empty());
                if playable {
                    let details = pr.video_details.clone();
                    return Ok((pr, details));
                }
                last_err = Some(anyhow!("video is not playable: {}", unplayable_reason(&pr)));
            }
            Err(e) => {
                last_err = Some(e.into());
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow!("no player client produced a usable response")))
}

/// Explain why a player response was not playable.
///
/// Live streams and premieres report a playable status but carry no
/// downloadable formats, so they get a dedicated hint instead of the
/// generic "unknown reason" message.
fn unplayable_reason(pr: &PlayerResponse) -> String {
    if pr.playability_status.status == "OK"
        && pr.video_details.length_seconds == "0"
        && pr.streaming_data.formats.is_empty()
        && pr.streaming_data.adaptive_formats.is_empty()
    {
        "the video is a livestream or premiere and cannot be downloaded while live".to_string()
    } else {
        pr.playability_status
            .reason
            .as_deref()
            .unwrap_or("unknown reason")
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_client_accepts_valid_proxy() {
        let client = http_client(Some("http://127.0.0.1:8080"), None).unwrap();
        let _ = client;
    }

    #[test]
    fn http_client_rejects_invalid_proxy() {
        assert!(http_client(Some("not a url"), None).is_err());
    }

    #[test]
    fn http_client_without_proxy_builds() {
        assert!(http_client(None, None).is_ok());
    }

    #[test]
    fn http_client_accepts_a_cookie_jar() {
        let client = http_client(None, Some(Jar::default())).unwrap();
        let _ = client;
    }

    #[test]
    fn retry_wait_prefers_retry_after_capped_at_30() {
        assert_eq!(retry_wait_secs(Some(2), 1), 2);
        assert_eq!(retry_wait_secs(Some(120), 1), 30);
    }

    #[test]
    fn retry_wait_falls_back_to_backoff() {
        assert_eq!(retry_wait_secs(None, 1), 1);
        assert_eq!(retry_wait_secs(None, 2), 2);
        assert_eq!(retry_wait_secs(None, 3), 4);
    }

    const LIVE_PLAYER_JSON: &str = r#"{
      "playabilityStatus": { "status": "OK" },
      "streamingData": {},
      "videoDetails": {
        "videoId": "jNQXAC9IVRw",
        "title": "Live test",
        "author": "test",
        "lengthSeconds": "0",
        "viewCount": "100"
      }
    }"#;

    #[test]
    fn unplayable_reason_flags_live_streams() {
        let pr: PlayerResponse = serde_json::from_str(LIVE_PLAYER_JSON).unwrap();
        let reason = unplayable_reason(&pr);
        assert!(reason.contains("livestream"), "got: {reason}");
    }

    #[test]
    fn unplayable_reason_uses_server_reason() {
        let json = r#"{"playabilityStatus":{"status":"ERROR","reason":"Video unavailable"},"streamingData":{},"videoDetails":{"videoId":"abc","title":"t","author":"a","lengthSeconds":"300","viewCount":"1"}}"#;
        let pr: PlayerResponse = serde_json::from_str(json).unwrap();
        assert_eq!(unplayable_reason(&pr), "Video unavailable");
    }
}
