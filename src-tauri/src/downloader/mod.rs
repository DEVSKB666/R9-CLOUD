//! Music downloader module — download high-quality audio from streaming services.
//!
//! Phase 1 covers YouTube / YouTube Music / SoundCloud / Bandcamp via yt-dlp.
//! Later phases add Spotify, Apple Music, Tidal, Qobuz and Deezer.

pub mod commands;
pub mod manager;
pub mod types;
pub mod ytdlp;
