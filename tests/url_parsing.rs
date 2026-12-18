//! URL parsing tests for the utilities module.
//!
//! These cover the various YouTube URL shapes the CLI accepts. They live in
//! their own file so each feature area owns its test file.

use rst_ytdlp::util::parse_video_id;

#[test]
fn parse_shorts_url() {
    assert_eq!(
        parse_video_id("https://www.youtube.com/shorts/jNQXAC9IVRw"),
        Some("jNQXAC9IVRw".into())
    );
    assert_eq!(
        parse_video_id("https://www.youtube.com/shorts/jNQXAC9IVRw?feature=share"),
        Some("jNQXAC9IVRw".into())
    );
}

#[test]
fn parse_embed_url() {
    assert_eq!(
        parse_video_id("https://www.youtube.com/embed/jNQXAC9IVRw"),
        Some("jNQXAC9IVRw".into())
    );
    assert_eq!(
        parse_video_id("https://www.youtube.com/embed/jNQXAC9IVRw?si=abc123"),
        Some("jNQXAC9IVRw".into())
    );
}

#[test]
fn parse_live_url() {
    assert_eq!(
        parse_video_id("https://www.youtube.com/live/jNQXAC9IVRw"),
        Some("jNQXAC9IVRw".into())
    );
}

#[test]
fn parse_music_watch_url() {
    assert_eq!(
        parse_video_id("https://music.youtube.com/watch?v=jNQXAC9IVRw"),
        Some("jNQXAC9IVRw".into())
    );
}

#[test]
fn parse_rejects_short_path_id() {
    assert_eq!(parse_video_id("https://www.youtube.com/shorts/abc"), None);
}
