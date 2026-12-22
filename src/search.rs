//! YouTube search through the InnerTube search endpoint.
//!
//! The search response nests `videoRenderer` entries inside a series of
//! containers, including shelf sections that mix channels and shorts with
//! regular videos. This module walks the whole response tree, keeps only
//! entries that carry a `videoRenderer`, and deduplicates by video id.

use std::collections::HashSet;

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Map, Value};

use crate::api::INNERTUBE_KEY;

/// One search result.
#[derive(Debug, Clone)]
pub struct SearchResult {
    pub video_id: String,
    pub title: String,
    pub duration_seconds: u64,
    pub author: String,
    /// Thumbnail URL. Consumed by library consumers such as the Discord bot;
    /// the CLI itself only prints text, so the field is allowed to be unused
    /// in the binary crate.
    #[allow(dead_code)]
    pub thumbnail: Option<String>,
}

/// Search YouTube for `query`, returning up to `limit` results.
pub async fn search(
    client: &reqwest::Client,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchResult>> {
    let endpoint = format!(
        "https://www.youtube.com/youtubei/v1/search?key={}",
        INNERTUBE_KEY
    );
    let body = json!({
        "context": { "client": {
            "clientName": "WEB",
            "clientVersion": "2.20241201.01.00",
            "hl": "en",
            "gl": "US",
        }},
        "query": query,
    });

    let resp = client
        .post(&endpoint)
        .json(&body)
        .header("Origin", "https://www.youtube.com")
        .header("Referer", "https://www.youtube.com/")
        .send()
        .await
        .context("failed to reach the search endpoint")?;

    if !resp.status().is_success() {
        return Err(anyhow!("search request returned HTTP {}", resp.status()));
    }

    let text = resp
        .text()
        .await
        .context("failed to read the search response")?;
    let value: Value = serde_json::from_str(&text).context("search response was not valid JSON")?;

    let mut seen = HashSet::new();
    let mut results = Vec::new();
    collect_search_results(&value, &mut seen, &mut results);
    results.truncate(limit.max(1));
    Ok(results)
}

/// Recursively collect search results from a JSON subtree.
fn collect_search_results(value: &Value, seen: &mut HashSet<String>, out: &mut Vec<SearchResult>) {
    match value {
        Value::Object(map) => {
            if let Some(r) = video_result_from(map) {
                if seen.insert(r.video_id.clone()) {
                    out.push(r);
                }
            }
            for child in map.values() {
                collect_search_results(child, seen, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_search_results(item, seen, out);
            }
        }
        _ => {}
    }
}

/// Extract a search result from an object when it carries a `videoRenderer`.
fn video_result_from(map: &Map<String, Value>) -> Option<SearchResult> {
    let renderer = map.get("videoRenderer")?.as_object()?;
    let video_id = renderer.get("videoId")?.as_str()?;
    if video_id.len() != 11 {
        return None;
    }

    let title = renderer
        .get("title")
        .and_then(|t| t.get("runs"))
        .and_then(Value::as_array)
        .and_then(|runs| runs.first())
        .and_then(|run| run.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_string();

    let duration_seconds = renderer
        .get("lengthText")
        .and_then(|l| l.get("simpleText"))
        .and_then(Value::as_str)
        .and_then(parse_duration_str)
        .unwrap_or(0);

    let author = renderer
        .get("ownerText")
        .and_then(|o| o.get("runs"))
        .and_then(Value::as_array)
        .and_then(|runs| runs.first())
        .and_then(|run| run.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let thumbnail = renderer
        .get("thumbnail")
        .and_then(|t| t.get("thumbnails"))
        .and_then(Value::as_array)
        .and_then(|thumbs| thumbs.last())
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .map(str::to_string);

    Some(SearchResult {
        video_id: video_id.to_string(),
        title,
        duration_seconds,
        author,
        thumbnail,
    })
}

/// Parse a "3:45" or "1:02:03" duration string into seconds.
fn parse_duration_str(s: &str) -> Option<u64> {
    let mut total: u64 = 0;
    for part in s.split(':') {
        total = total.checked_mul(60)? + part.parse::<u64>().ok()?;
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_duration_strings() {
        assert_eq!(parse_duration_str("3:45"), Some(225));
        assert_eq!(parse_duration_str("1:02:03"), Some(3723));
        assert_eq!(parse_duration_str("0:05"), Some(5));
        assert_eq!(parse_duration_str("abc"), None);
    }

    #[test]
    fn extract_stats_videos_and_skips_other_renderers() {
        let page = json!({
            "contents": {
                "twoColumnSearchResultsRenderer": {
                    "primaryContents": {
                        "sectionListRenderer": {
                            "contents": [
                                {
                                    "itemSectionRenderer": {
                                        "contents": [
                                            {
                                                "videoRenderer": {
                                                    "videoId": "dQw4w9WgXcQ",
                                                    "title": {"runs": [{"text": "Rick Astley - Never Gonna Give You Up"}]},
                                                    "lengthText": {"simpleText": "3:33"},
                                                    "ownerText": {"runs": [{"text": "Rick Astley"}]},
                                                    "thumbnail": {"thumbnails": [{"url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"}]}
                                                }
                                            },
                                            {
                                                "channelRenderer": {
                                                    "channelId": "UCuAXFkgsw1L7xaCfnd5JJOw"
                                                }
                                            }
                                        ]
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });

        let mut seen = HashSet::new();
        let mut out = Vec::new();
        collect_search_results(&page, &mut seen, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].video_id, "dQw4w9WgXcQ");
        assert_eq!(out[0].title, "Rick Astley - Never Gonna Give You Up");
        assert_eq!(out[0].duration_seconds, 213);
        assert_eq!(out[0].author, "Rick Astley");
        assert!(out[0].thumbnail.as_deref().unwrap().starts_with("https://"));
    }

    #[test]
    fn deduplicates_repeated_video_entries() {
        let page = json!({
            "contents": {
                "twoColumnSearchResultsRenderer": {
                    "primaryContents": {
                        "sectionListRenderer": {
                            "contents": [
                                {
                                    "itemSectionRenderer": {
                                        "contents": [
                                            {"videoRenderer": {"videoId": "aaaaaaaaaaa", "title": {"runs": [{"text": "T"}]}}},
                                            {"videoRenderer": {"videoId": "aaaaaaaaaaa", "title": {"runs": [{"text": "T"}]}}}
                                        ]
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        });
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        collect_search_results(&page, &mut seen, &mut out);
        assert_eq!(out.len(), 1);
    }
}
