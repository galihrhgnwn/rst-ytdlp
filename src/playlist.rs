//! Playlist expansion through YouTube's InnerTube browse endpoint.
//!
//! A playlist page is fetched by posting a `VL`-prefixed playlist id to the
//! browse endpoint. Later pages arrive by posting the continuation token from
//! the previous page. Items appear as either `playlistVideoRenderer` or, on
//! newer layouts, `lockupViewModel` entries, so the parser walks the relevant
//! subtree and collects video ids wherever they occur. A continuation token is
//! remembered from the same walk for the next request.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Map, Value};

use crate::api::INNERTUBE_KEY;

/// Maximum number of pages fetched before giving up. This is a safety valve
/// against endless continuation loops, not a realistic limit.
const MAX_PAGES: usize = 500;

/// The InnerTube client used for playlist browsing.
fn context() -> Value {
    json!({
        "context": { "client": {
            "clientName": "WEB",
            "clientVersion": "2.20241201.01.00",
            "hl": "en",
            "gl": "US",
        }},
    })
}

/// Fetch every video id in a playlist, following continuation tokens.
pub async fn fetch_playlist_video_ids(
    client: &reqwest::Client,
    list_id: &str,
) -> Result<Vec<String>> {
    let endpoint = format!(
        "https://www.youtube.com/youtubei/v1/browse?key={}",
        INNERTUBE_KEY
    );

    let mut ids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut token: Option<String> = None;

    for _ in 0..MAX_PAGES {
        let body = match &token {
            Some(t) => {
                let mut body = context();
                body["continuation"] = json!(t);
                body
            }
            None => {
                let mut body = context();
                body["browseId"] = json!(format!("VL{list_id}"));
                body["racyCheckOk"] = json!(true);
                body["contentCheckOk"] = json!(true);
                body
            }
        };

        let resp = client
            .post(&endpoint)
            .json(&body)
            .header("Origin", "https://www.youtube.com")
            .header("Referer", "https://www.youtube.com/")
            .send()
            .await
            .context("failed to reach the playlist endpoint")?;

        if !resp.status().is_success() {
            bail!("playlist request returned HTTP {}", resp.status());
        }

        let text = resp
            .text()
            .await
            .context("failed to read the playlist response")?;
        let value: Value =
            serde_json::from_str(&text).context("playlist response was not valid JSON")?;

        let (page_ids, next) = parse_playlist_page(&value)?;
        for id in page_ids {
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        token = next;
        if token.is_none() {
            break;
        }
    }

    if ids.is_empty() {
        Err(anyhow!("playlist {} contained no videos", list_id))
    } else {
        Ok(ids)
    }
}

/// Extract video ids and the continuation token from one playlist page.
///
/// The first browse page nests the playlist under the selected tab of
/// `twoColumnBrowseResultsRenderer`; continuation pages reply with
/// `onResponseReceivedActions`. The walk is scoped to those subtrees so the
/// sidebar and other page furniture never leak video ids into the result.
/// If the response has neither shape, the whole tree is walked as a fallback.
pub fn parse_playlist_page(value: &Value) -> Result<(Vec<String>, Option<String>)> {
    let mut ids = Vec::new();
    let mut token = None;

    if let Some(items) = value
        .pointer("/onResponseReceivedActions/0/appendContinuationItemsAction/continuationItems")
        .and_then(Value::as_array)
    {
        collect_playlist_slice(items, &mut ids, &mut token, false);
    } else if let Some(tab_content) =
        value.pointer("/contents/twoColumnBrowseResultsRenderer/tabs/0/tabRenderer/content")
    {
        collect_playlist_items(tab_content, &mut ids, &mut token, false);
    } else {
        collect_playlist_items(value, &mut ids, &mut token, false);
    }

    Ok((ids, token))
}

/// Recursively collect video ids and a continuation token from a subtree.
fn collect_playlist_items(
    value: &Value,
    ids: &mut Vec<String>,
    token: &mut Option<String>,
    in_video_list: bool,
) {
    match value {
        Value::Array(items) => collect_playlist_slice(items, ids, token, in_video_list),
        Value::Object(map) => {
            if let Some(id) = video_id_from(map) {
                ids.push(id);
            }
            if in_video_list && token.is_none() {
                if let Some(t) = continuation_token_from(map) {
                    *token = Some(t);
                }
            }
            for child in map.values() {
                collect_playlist_items(child, ids, token, in_video_list);
            }
        }
        _ => {}
    }
}

/// Collect video ids and a continuation token from an array of playlist items.
///
/// Continuation tokens are only accepted when the current array also holds
/// video items, which keeps sidebar pager tokens from being mistaken for the
/// playlist pager.
fn collect_playlist_slice(
    items: &[Value],
    ids: &mut Vec<String>,
    token: &mut Option<String>,
    in_video_list: bool,
) {
    let has_videos = items.iter().any(is_video_item);
    let allow_tokens = in_video_list || has_videos;
    for item in items {
        collect_playlist_items(item, ids, token, allow_tokens);
    }
}

/// True when an item is a playlist entry carrying a video id.
fn is_video_item(item: &Value) -> bool {
    item.as_object()
        .is_some_and(|map| video_id_from(map).is_some())
}

/// Extract a video id from a playlist item object, if present.
fn video_id_from(map: &Map<String, Value>) -> Option<String> {
    if let Some(id) = map
        .get("playlistVideoRenderer")
        .and_then(Value::as_object)
        .and_then(|r| r.get("videoId"))
        .and_then(Value::as_str)
    {
        return Some(id.to_string());
    }
    if let Some(id) = map
        .get("lockupViewModel")
        .and_then(Value::as_object)
        .and_then(|r| r.get("contentId"))
        .and_then(Value::as_str)
    {
        if id.len() == 11 {
            return Some(id.to_string());
        }
    }
    None
}

/// Extract the playlist pagination token from an item object, if present.
fn continuation_token_from(map: &Map<String, Value>) -> Option<String> {
    map.get("continuationItemRenderer")
        .and_then(Value::as_object)
        .and_then(|r| r.get("continuationEndpoint"))
        .and_then(Value::as_object)
        .and_then(|e| e.get("continuationCommand"))
        .and_then(Value::as_object)
        .and_then(|c| c.get("token"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_page_extracts_videos_and_continuation() {
        let first = json!({
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "tabs": [
                        {
                            "tabRenderer": {
                                "content": {
                                    "sectionListRenderer": {
                                        "contents": [
                                            {
                                                "itemSectionRenderer": {
                                                    "contents": [
                                                        {"playlistVideoRenderer": {"videoId": "aaa11111111"}},
                                                        {"playlistVideoRenderer": {"videoId": "bbb22222222"}},
                                                        {"continuationItemRenderer": {
                                                            "continuationEndpoint": {
                                                                "continuationCommand": {"token": "TOKEN1"}
                                                            }
                                                        }}
                                                    ]
                                                }
                                            }
                                        ]
                                    }
                                }
                            }
                        }
                    ]
                }
            }
        });
        let (ids, token) = parse_playlist_page(&first).unwrap();
        assert_eq!(ids, vec!["aaa11111111", "bbb22222222"]);
        assert_eq!(token.as_deref(), Some("TOKEN1"));
    }

    #[test]
    fn parse_page_handles_continuation_shape() {
        let page = json!({
            "onResponseReceivedActions": [
                {"appendContinuationItemsAction": {
                    "continuationItems": [
                        {"playlistVideoRenderer": {"videoId": "ccc33333333"}},
                        {"continuationItemRenderer": {
                            "continuationEndpoint": {
                                "continuationCommand": {"token": "TOKEN2"}
                            }
                        }}
                    ]
                }}
            ]
        });
        let (ids, token) = parse_playlist_page(&page).unwrap();
        assert_eq!(ids, vec!["ccc33333333"]);
        assert_eq!(token.as_deref(), Some("TOKEN2"));
    }

    #[test]
    fn parse_page_handles_lockup_view_model_shape() {
        let page = json!({
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "tabs": [
                        {
                            "tabRenderer": {
                                "content": {
                                    "sectionListRenderer": {
                                        "contents": [
                                            {
                                                "itemSectionRenderer": {
                                                    "contents": [
                                                        {"lockupViewModel": {"contentId": "ddd44444444"}},
                                                        {"lockupViewModel": {"contentId": "eee55555555"}}
                                                    ]
                                                }
                                            }
                                        ]
                                    }
                                }
                            }
                        }
                    ]
                }
            }
        });
        let (ids, token) = parse_playlist_page(&page).unwrap();
        assert_eq!(ids, vec!["ddd44444444", "eee55555555"]);
        assert!(token.is_none());
    }

    #[test]
    fn parse_page_ignores_unrelated_continuations() {
        let page = json!({
            "contents": {
                "twoColumnBrowseResultsRenderer": {
                    "tabs": [
                        {
                            "tabRenderer": {
                                "content": {
                                    "sectionListRenderer": {
                                        "contents": [
                                            {
                                                "itemSectionRenderer": {
                                                    "contents": [
                                                        {"lockupViewModel": {"contentId": "aaa11111111"}},
                                                        {"lockupViewModel": {"contentId": "bbb22222222"}},
                                                        {"continuationItemRenderer": {
                                                            "continuationEndpoint": {
                                                                "continuationCommand": {"token": "REAL_TOKEN"}
                                                            }
                                                        }}
                                                    ]
                                                }
                                            },
                                            {
                                                "itemSectionRenderer": {
                                                    "contents": [
                                                        {"richItemRenderer": {"content": {"shortsLockupViewModel": {}}}},
                                                        {"continuationItemRenderer": {
                                                            "continuationEndpoint": {
                                                                "continuationCommand": {"token": "FAKE_TOKEN"}
                                                            }
                                                        }}
                                                    ]
                                                }
                                            }
                                        ]
                                    }
                                }
                            }
                        }
                    ]
                }
            }
        });
        let (ids, token) = parse_playlist_page(&page).unwrap();
        assert_eq!(ids.len(), 2);
        assert_eq!(token.as_deref(), Some("REAL_TOKEN"));
    }

    #[test]
    fn parse_page_returns_empty_for_unknown_shape() {
        let (ids, token) = parse_playlist_page(&json!({"foo": 1})).unwrap();
        assert!(ids.is_empty());
        assert!(token.is_none());
    }
}
