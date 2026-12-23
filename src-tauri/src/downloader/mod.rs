//! Downloads music and video with yt-dlp, from sites it can read directly.
//! Links from Spotify, Apple Music, Tidal, Qobuz and Deezer only name the song,
//! which is then found on YouTube.

pub mod commands;
pub mod links;
pub mod manager;
pub mod types;
pub mod ytdlp;
