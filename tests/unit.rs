//! Unit tests for rst-ytdlp core logic.
//!
//! These cover pure logic only (parsing, sanitizing, format selection,
//! model deserialization) so they run offline and fast.

use rst_ytdlp::dl::{backoff_delay, is_retryable_status};
use rst_ytdlp::fmt::{pick_audio, pick_combined, pick_video};
use rst_ytdlp::model::{Format, PlayerResponse, StreamingData, VideoDetails};
use rst_ytdlp::util::{
    expand_output_template, format_bytes, format_duration, has_template_placeholder,
    parse_video_id, read_batch_file, sanitize_filename,
};

// ---------------------------------------------------------------------------
// helpers

fn base_format() -> Format {
    Format {
        itag: Some(133),
        mime_type: Some("video/mp4; codecs=\"avc1.4D400C\"".to_string()),
        url: Some("https://example.com/stream".to_string()),
        content_length: Some("433081".to_string()),
        width: Some(320),
        height: Some(240),
        fps: Some(30),
        quality_label: Some("240p".to_string()),
        bitrate: Some(183_848),
        audio_channels: None,
        audio_sample_rate: None,
        approx_duration_ms: None,
    }
}

fn video(mime: &str, height: u32, bitrate: u32, has_url: bool) -> Format {
    let mut f = base_format();
    f.mime_type = Some(mime.to_string());
    f.height = Some(height);
    f.bitrate = Some(bitrate);
    if !has_url {
        f.url = None;
    }
    f
}

fn audio_stream(bitrate: u32, has_url: bool) -> Format {
    let mut f = base_format();
    f.itag = Some(251);
    f.mime_type = Some("audio/webm; codecs=\"opus\"".to_string());
    f.height = None;
    f.width = None;
    f.bitrate = Some(bitrate);
    if !has_url {
        f.url = None;
    }
    f
}

fn combined(mime: &str, height: u32, bitrate: u32) -> Format {
    let mut f = video(mime, height, bitrate, true);
    f.itag = Some(18);
    f
}

fn player(
    videos: Vec<Format>,
    audios: Vec<Format>,
    combined_formats: Vec<Format>,
) -> PlayerResponse {
    let mut adaptive = videos;
    adaptive.extend(audios);
    PlayerResponse {
        playability_status: Default::default(),
        streaming_data: StreamingData {
            formats: combined_formats,
            adaptive_formats: adaptive,
        },
        captions: Default::default(),
        video_details: VideoDetails {
            video_id: "jNQXAC9IVRw".to_string(),
            title: "Me at the zoo".to_string(),
            author: "jawed".to_string(),
            length_seconds: "19".to_string(),
            view_count: Some("100".to_string()),
            thumbnail: Default::default(),
        },
    }
}

// ---------------------------------------------------------------------------
// video id parsing

#[test]
fn parse_full_watch_url() {
    assert_eq!(
        parse_video_id("https://www.youtube.com/watch?v=jNQXAC9IVRw"),
        Some("jNQXAC9IVRw".into())
    );
    assert_eq!(
        parse_video_id("https://www.youtube.com/watch?v=jNQXAC9IVRw&t=42s"),
        Some("jNQXAC9IVRw".into())
    );
}

#[test]
fn parse_youtu_be_url() {
    assert_eq!(
        parse_video_id("https://youtu.be/jNQXAC9IVRw"),
        Some("jNQXAC9IVRw".into())
    );
    assert_eq!(
        parse_video_id("https://youtu.be/jNQXAC9IVRw?si=abc123"),
        Some("jNQXAC9IVRw".into())
    );
}

#[test]
fn parse_bare_id() {
    assert_eq!(parse_video_id("jNQXAC9IVRw"), Some("jNQXAC9IVRw".into()));
}

#[test]
fn parse_rejects_garbage() {
    assert_eq!(parse_video_id(""), None);
    assert_eq!(parse_video_id("https://example.com/watch?v=x"), None);
    assert_eq!(parse_video_id("short"), None);
    assert_eq!(
        parse_video_id("https://www.youtube.com/watch?v=not-11-chars"),
        None
    );
}

// ---------------------------------------------------------------------------
// filename sanitizing

#[test]
fn sanitize_replacements() {
    assert_eq!(sanitize_filename("a/b:c*d?e\"f<g>h|i"), "a_b_c_d_e_f_g_h_i");
    assert_eq!(sanitize_filename("trailing. "), "trailing");
}

#[test]
fn sanitize_empty() {
    assert_eq!(sanitize_filename("... "), "video");
}

#[test]
fn sanitize_truncates() {
    let long = "x".repeat(300);
    let s = sanitize_filename(&long);
    assert!(s.chars().count() <= 120);
}

// ---------------------------------------------------------------------------
// batch file reading

#[test]
fn batch_file_reads_entries_and_ignores_blank_and_comment_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("urls.txt");
    std::fs::write(
        &path,
        "# playlist\n\nhttps://youtu.be/jNQXAC9IVRw\njNQXAC9IVRw \n",
    )
    .unwrap();

    let entries = read_batch_file(&path).unwrap();
    assert_eq!(
        entries,
        vec![
            "https://youtu.be/jNQXAC9IVRw".to_string(),
            "jNQXAC9IVRw".to_string()
        ]
    );
}

#[test]
fn batch_file_with_only_comments_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.txt");
    std::fs::write(&path, "# nothing here\n").unwrap();
    assert!(read_batch_file(&path).is_err());
}

// ---------------------------------------------------------------------------
// pretty printers

#[test]
fn bytes_pretty() {
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(1024), "1.0 KiB");
    assert_eq!(format_bytes(1536), "1.5 KiB");
    assert_eq!(format_bytes(1048576), "1.0 MiB");
}

#[test]
fn duration_pretty() {
    assert_eq!(format_duration(0), "0:00");
    assert_eq!(format_duration(65), "1:05");
    assert_eq!(format_duration(3661), "1:01:01");
}

// ---------------------------------------------------------------------------
// model deserialization

const SAMPLE_PLAYER_JSON: &str = r#"{
  "playabilityStatus": { "status": "OK" },
  "streamingData": {
    "expiresInSeconds": "21599",
    "formats": [],
    "adaptiveFormats": [
      {
        "itag": 133,
        "mimeType": "video/mp4; codecs=\"avc1.4D400C\"",
        "bitrate": 183848,
        "width": 320,
        "height": 240,
        "contentLength": "433081",
        "fps": 15,
        "qualityLabel": "240p",
        "quality": "small",
        "projectionType": "RECTANGULAR",
        "averageBitrate": 182995,
        "approxDurationMs": "18933"
      },
      {
        "itag": 251,
        "mimeType": "audio/webm; codecs=\"opus\"",
        "bitrate": 140191,
        "contentLength": "298777",
        "audioChannels": 2,
        "audioSampleRate": "48000",
        "approxDurationMs": "18936"
      }
    ]
  },
  "videoDetails": {
    "videoId": "jNQXAC9IVRw",
    "title": "Me at the zoo",
    "author": "jawed",
    "lengthSeconds": "19",
    "viewCount": "300000000",
    "thumbnail": {
      "thumbnails": [
        {
          "url": "https://i.ytimg.com/vi/jNQXAC9IVRw/hqdefault.jpg",
          "width": 480,
          "height": 360
        },
        {
          "url": "https://i.ytimg.com/vi/jNQXAC9IVRw/maxresdefault.jpg",
          "width": 1280,
          "height": 720
        }
      ]
    }
  }
}"#;

#[test]
fn deserialize_player_response() {
    let pr: PlayerResponse = serde_json::from_str(SAMPLE_PLAYER_JSON).expect("valid player JSON");
    assert_eq!(pr.playability_status.status, "OK");
    assert!(pr.streaming_data.formats.is_empty());
    assert_eq!(pr.streaming_data.adaptive_formats.len(), 2);
    assert_eq!(pr.video_details.title, "Me at the zoo");

    let v = &pr.streaming_data.adaptive_formats[0];
    assert!(v.is_video());
    assert!(!v.is_audio_stream());
    assert!(!v.is_combined());
    assert_eq!(v.ext(), "mp4");
    assert_eq!(v.height, Some(240));

    let a = &pr.streaming_data.adaptive_formats[1];
    assert!(!a.is_video());
    assert!(a.is_audio_stream());
    assert_eq!(a.ext(), "webm");
    assert_eq!(a.bitrate, Some(140191));

    assert_eq!(
        pr.video_details.best_thumbnail_url(),
        Some("https://i.ytimg.com/vi/jNQXAC9IVRw/maxresdefault.jpg")
    );
}

#[test]
fn player_round_trips_through_json() {
    let pr: PlayerResponse = serde_json::from_str(SAMPLE_PLAYER_JSON).unwrap();
    let json = serde_json::to_string(&pr).unwrap();
    let again: PlayerResponse = serde_json::from_str(&json).unwrap();
    assert_eq!(again.video_details.video_id, "jNQXAC9IVRw");
    assert_eq!(again.streaming_data.adaptive_formats.len(), 2);
    assert_eq!(again.streaming_data.adaptive_formats[0].height, Some(240));
}

#[test]
fn player_json_uses_camel_case_keys() {
    let pr: PlayerResponse = serde_json::from_str(SAMPLE_PLAYER_JSON).unwrap();
    let json = serde_json::to_string(&pr).unwrap();
    assert!(json.contains("\"videoId\""));
    assert!(json.contains("\"adaptiveFormats\""));
    assert!(json.contains("\"playabilityStatus\""));
    assert!(!json.contains("\"video_id\""));
}

// ---------------------------------------------------------------------------
// format selection

#[test]
fn pick_video_highest() {
    let p = player(
        vec![
            video("video/mp4; codecs=\"avc1.4D400C\"", 240, 180_000, true),
            video("video/mp4; codecs=\"avc1.4D401E\"", 720, 800_000, true),
            video("video/mp4; codecs=\"avc1.640028\"", 1080, 1_500_000, true),
        ],
        vec![audio_stream(140_000, true)],
        vec![],
    );
    assert_eq!(pick_video(&p, None).unwrap().height, Some(1080));
}

#[test]
fn pick_video_preferred() {
    let p = player(
        vec![
            video("video/mp4; codecs=\"avc1.4D400C\"", 360, 300_000, true),
            video("video/mp4; codecs=\"avc1.4D401E\"", 720, 800_000, true),
            video("video/mp4; codecs=\"avc1.640028\"", 1080, 1_500_000, true),
        ],
        vec![audio_stream(140_000, true)],
        vec![],
    );
    // tallest at or below 720
    assert_eq!(pick_video(&p, Some(720)).unwrap().height, Some(720));
    // nothing below 240 -> fallback to smallest
    assert_eq!(pick_video(&p, Some(240)).unwrap().height, Some(360));
}

#[test]
fn pick_video_requires_url() {
    let p = player(
        vec![
            video("video/mp4; codecs=\"avc1.640028\"", 1080, 1_500_000, false),
            video("video/mp4; codecs=\"avc1.4D401E\"", 720, 700_000, true),
        ],
        vec![audio_stream(140_000, true)],
        vec![],
    );
    assert_eq!(pick_video(&p, None).unwrap().height, Some(720));
}

#[test]
fn pick_video_excludes_combined() {
    let p = player(
        vec![video(
            "video/mp4; codecs=\"avc1.640028\"",
            1080,
            1_500_000,
            true,
        )],
        vec![audio_stream(140_000, true)],
        vec![combined(
            "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
            360,
            400_000,
        )],
    );
    let picked = pick_video(&p, None).unwrap();
    assert_eq!(picked.height, Some(1080));
    assert!(!picked.is_combined());
}

#[test]
fn pick_audio_highest_bitrate() {
    let p = player(
        vec![],
        vec![
            audio_stream(70_000, true),
            audio_stream(140_000, true),
            audio_stream(160_000, false),
        ],
        vec![],
    );
    assert_eq!(pick_audio(&p).unwrap().bitrate, Some(140_000));
}

#[test]
fn pick_combined_prefers_requested() {
    let p = player(
        vec![video("v", 1080, 1_500_000, true)],
        vec![audio_stream(140_000, true)],
        vec![combined(
            "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
            360,
            400_000,
        )],
    );
    let c = pick_combined(&p, Some(720)).unwrap();
    assert!(c.is_combined());
    assert_eq!(c.height, Some(360)); // only combined option
}

#[test]
fn retry_status_classification() {
    assert!(is_retryable_status(429));
    assert!(is_retryable_status(500));
    assert!(is_retryable_status(503));
    assert!(!is_retryable_status(200));
    assert!(!is_retryable_status(404));
    assert!(!is_retryable_status(403));
}

#[test]
fn retry_backoff_grows_exponentially() {
    assert_eq!(backoff_delay(0), 1);
    assert_eq!(backoff_delay(1), 2);
    assert_eq!(backoff_delay(2), 4);
    assert_eq!(backoff_delay(6), 16);
}

#[test]
fn output_template_placeholder_detection() {
    assert!(has_template_placeholder("%(title)s.%(ext)s"));
    assert!(!has_template_placeholder("plain.mp4"));
    assert!(!has_template_placeholder(""));
}

#[test]
fn output_template_expansion() {
    let details = VideoDetails {
        video_id: "jNQXAC9IVRw".to_string(),
        title: "Me at the zoo".to_string(),
        author: "jawed".to_string(),
        length_seconds: "19".to_string(),
        view_count: None,
        thumbnail: Default::default(),
    };
    assert_eq!(
        expand_output_template("%(title)s.%(ext)s", &details, "mp4", true),
        "Me at the zoo.mp4"
    );
    assert_eq!(
        expand_output_template("%(id)s-%(uploader)s", &details, "webm", true),
        "jNQXAC9IVRw-jawed"
    );
    assert_eq!(
        expand_output_template("vid-%(nope)s", &details, "mp4", true),
        "vid-%(nope)s"
    );
}

#[test]
fn output_template_sanitizes_substitutions() {
    let details = VideoDetails {
        video_id: "jNQXAC9IVRw".to_string(),
        title: "Weird / Title: Part 1?".to_string(),
        author: "a|b".to_string(),
        length_seconds: "19".to_string(),
        view_count: None,
        thumbnail: Default::default(),
    };
    assert_eq!(
        expand_output_template("%(title)s - %(uploader)s", &details, "mp4", true),
        "Weird _ Title_ Part 1_ - a_b"
    );
}

#[test]
fn missing_thumbnail_returns_none() {
    let details = VideoDetails {
        video_id: "jNQXAC9IVRw".to_string(),
        title: "Me at the zoo".to_string(),
        author: "jawed".to_string(),
        length_seconds: "19".to_string(),
        view_count: None,
        thumbnail: Default::default(),
    };
    assert_eq!(details.best_thumbnail_url(), None);
}
