//! rst-ytdlp: a YouTube downloader in Rust.
//!
//! YouTube-only CLI, inspired by the behavior of yt-dlp but written from
//! scratch in Rust. See `main` for the CLI and each module for one concern.

pub mod api;
pub mod dl;
pub mod fmt;
pub mod merge;
pub mod model;
pub mod plan;
pub mod playlist;
pub mod search;
pub mod sig;
pub mod util;
