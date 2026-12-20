use serde::{Deserialize, Serialize};

/// Minimal model of YouTube's InnerTube player response.
/// Field names are snake_case; serde maps them to the API's camelCase.

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // deserialization target; fields are populated from the API
pub struct PlayerResponse {
    #[serde(default)]
    pub playability_status: PlayabilityStatus,
    #[serde(default)]
    pub streaming_data: StreamingData,
    #[serde(default)]
    pub captions: Captions,
    #[serde(default)]
    pub video_details: VideoDetails,
}

/// Caption tracks advertised by the player response.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // deserialization target; fields are populated from the API
pub struct Captions {
    #[serde(default)]
    pub player_captions_tracklist_renderer: PlayerCaptionsTracklistRenderer,
}

/// Container for the list of caption tracks.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // deserialization target; fields are populated from the API
pub struct PlayerCaptionsTracklistRenderer {
    #[serde(default)]
    pub caption_tracks: Vec<CaptionTrack>,
}

/// A single caption track with its download URL and language.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // deserialization target; fields are populated from the API
pub struct CaptionTrack {
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub language_code: Option<String>,
    #[serde(default)]
    pub name: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayabilityStatus {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamingData {
    #[serde(default)]
    pub formats: Vec<Format>,
    #[serde(default)]
    pub adaptive_formats: Vec<Format>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // deserialization target; fields are populated from the API
pub struct Format {
    #[serde(default)]
    pub itag: Option<u32>,
    #[serde(default)]
    pub mime_type: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub content_length: Option<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub fps: Option<u32>,
    #[serde(default)]
    pub quality_label: Option<String>,
    #[serde(default)]
    pub bitrate: Option<u32>,
    #[serde(default)]
    pub audio_channels: Option<u32>,
    #[serde(default)]
    pub audio_sample_rate: Option<String>,
    #[serde(default)]
    pub approx_duration_ms: Option<String>,
}

impl Format {
    /// File extension derived from the MIME type.
    pub fn ext(&self) -> &'static str {
        match self.mime_type.as_deref() {
            Some(m) if m.starts_with("video/mp4") => "mp4",
            Some(m) if m.starts_with("video/webm") => "webm",
            Some(m) if m.starts_with("audio/mp4") => "m4a",
            Some(m) if m.starts_with("audio/webm") => "webm",
            Some(m) if m.starts_with("audio/opus") => "opus",
            Some(m) if m.starts_with("audio/mpeg") => "mp3",
            _ => "bin",
        }
    }

    /// True when the stream carries video (alone or combined with audio).
    pub fn is_video(&self) -> bool {
        self.mime_type
            .as_deref()
            .is_some_and(|m| m.starts_with("video/"))
    }

    /// True when the stream is audio only.
    pub fn is_audio_stream(&self) -> bool {
        self.mime_type
            .as_deref()
            .is_some_and(|m| m.starts_with("audio/"))
    }

    /// True when a video stream also contains audio (progressive format).
    pub fn is_combined(&self) -> bool {
        self.is_video()
            && self
                .mime_type
                .as_deref()
                .is_some_and(|m| m.split("codecs=\"").nth(1).is_some_and(|s| s.contains(',')))
    }

    pub fn has_url(&self) -> bool {
        self.url.is_some()
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // deserialization target; fields are populated from the API
pub struct VideoDetails {
    #[serde(default)]
    pub video_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub length_seconds: String,
    #[serde(default, deserialize_with = "de_opt_string")]
    pub view_count: Option<String>,
    #[serde(default)]
    pub thumbnail: Thumbnail,
}

impl VideoDetails {
    /// The URL of the largest available thumbnail image.
    pub fn best_thumbnail_url(&self) -> Option<&str> {
        self.thumbnail
            .thumbnails
            .iter()
            .max_by_key(|t| t.width.unwrap_or(0) * t.height.unwrap_or(0))
            .and_then(|t| t.url.as_deref())
    }
}

/// Thumbnail images attached to a video.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // deserialization target; fields are populated from the API
pub struct Thumbnail {
    #[serde(default)]
    pub thumbnails: Vec<ThumbnailImage>,
}

/// A single thumbnail image with its size.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[allow(dead_code)] // deserialization target; fields are populated from the API
pub struct ThumbnailImage {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

/// Deserialize a JSON value that may be a string or a number into Option<String>.
fn de_opt_string<'de, D>(d: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}
