//! Integration tests for the download planner used by `--simulate`.

use std::path::PathBuf;

use rst_ytdlp::model::{Format, PlayerResponse, StreamingData, VideoDetails};
use rst_ytdlp::plan::{build_plan, PlanKind};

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

fn video(mime: &str, height: u32, bitrate: u32) -> Format {
    let mut f = base_format();
    f.mime_type = Some(mime.to_string());
    f.height = Some(height);
    f.bitrate = Some(bitrate);
    f
}

fn audio_stream(bitrate: u32) -> Format {
    let mut f = base_format();
    f.itag = Some(251);
    f.mime_type = Some("audio/webm; codecs=\"opus\"".to_string());
    f.height = None;
    f.width = None;
    f.bitrate = Some(bitrate);
    f
}

fn combined(mime: &str, height: u32) -> Format {
    let mut f = video(mime, height, 400_000);
    f.itag = Some(18);
    f
}

fn player(videos: Vec<Format>, audios: Vec<Format>, combineds: Vec<Format>) -> PlayerResponse {
    let mut adaptive = videos;
    adaptive.extend(audios);
    PlayerResponse {
        playability_status: Default::default(),
        streaming_data: StreamingData {
            formats: combineds,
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

fn resolve(ext: &str) -> PathBuf {
    PathBuf::from(format!("out.{}", ext))
}

#[test]
fn audio_only_mode_selects_best_audio_and_target_extension() {
    let p = player(
        vec![],
        vec![audio_stream(70_000), audio_stream(140_000)],
        vec![],
    );
    let plan = build_plan(true, "mp3", false, None, &p, &p.video_details, resolve).unwrap();
    match plan.kind {
        PlanKind::AudioOnly { audio, out, target } => {
            assert_eq!(audio.bitrate, Some(140_000));
            assert_eq!(target, "mp3");
            assert_eq!(out, PathBuf::from("out.mp3"));
        }
        _ => panic!("expected AudioOnly plan"),
    }
}

#[test]
fn unknown_audio_target_is_rejected() {
    let p = player(vec![], vec![audio_stream(140_000)], vec![]);
    let err = build_plan(true, "ogg", false, None, &p, &p.video_details, resolve).unwrap_err();
    assert!(err.to_string().contains("unsupported audio format"));
}

#[test]
fn no_merge_uses_progressive_when_available() {
    let p = player(
        vec![video("video/mp4; codecs=\"avc1.640028\"", 1080, 1_500_000)],
        vec![audio_stream(140_000)],
        vec![combined(
            "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
            360,
        )],
    );
    let plan = build_plan(false, "mp3", true, None, &p, &p.video_details, resolve).unwrap();
    match plan.kind {
        PlanKind::Progressive { stream, out } => {
            assert_eq!(stream.height, Some(360));
            assert_eq!(out, PathBuf::from("out.mp4"));
        }
        _ => panic!("expected Progressive plan"),
    }
}

#[test]
fn no_merge_splits_streams_when_no_progressive() {
    let p = player(
        vec![video("video/mp4; codecs=\"avc1.640028\"", 1080, 1_500_000)],
        vec![audio_stream(140_000)],
        vec![],
    );
    let plan = build_plan(false, "mp3", true, None, &p, &p.video_details, resolve).unwrap();
    match plan.kind {
        PlanKind::Separate { vout, aout, .. } => {
            assert_eq!(vout, PathBuf::from("out.mp4"));
            assert_eq!(aout, PathBuf::from("out.webm"));
        }
        _ => panic!("expected Separate plan"),
    }
}

#[test]
fn default_mode_merges_best_video_and_audio() {
    let p = player(
        vec![video("video/mp4; codecs=\"avc1.640028\"", 1080, 1_500_000)],
        vec![audio_stream(140_000)],
        vec![],
    );
    let plan = build_plan(false, "mp3", false, None, &p, &p.video_details, resolve).unwrap();
    match plan.kind {
        PlanKind::Merged { video, audio, out } => {
            assert_eq!(video.height, Some(1080));
            assert_eq!(audio.bitrate, Some(140_000));
            assert_eq!(out, PathBuf::from("out.mp4"));
        }
        _ => panic!("expected Merged plan"),
    }
}

#[test]
fn default_mode_falls_back_to_progressive_without_audio() {
    let p = player(
        vec![],
        vec![],
        vec![combined(
            "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
            360,
        )],
    );
    let plan = build_plan(false, "mp3", false, None, &p, &p.video_details, resolve).unwrap();
    match plan.kind {
        PlanKind::Progressive { stream, .. } => assert!(stream.is_combined()),
        _ => panic!("expected Progressive plan"),
    }
}

#[test]
fn missing_streams_is_an_error() {
    let p = player(vec![], vec![], vec![]);
    assert!(build_plan(false, "mp3", false, None, &p, &p.video_details, resolve).is_err());
}
