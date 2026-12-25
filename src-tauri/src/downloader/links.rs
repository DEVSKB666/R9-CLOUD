//! Links from streaming apps: resolve a link to song metadata.

use crate::downloader::types::Service;
use anyhow::{bail, ensure, Context, Result};
use std::time::Duration;

/// What a streaming link points at.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub duration_secs: Option<f64>,
    pub thumbnail: Option<String>,
}

/// The service a link belongs to, by its host name.
pub fn detect_service(link: &str) -> Service {
    let Some(host) = url::Url::parse(link).ok().and_then(|u| u.host_str().map(str::to_lowercase)) else {
        return Service::Other;
    };
    let is = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    let any = |domains: &[&str]| domains.iter().any(|d| is(d));
    if is("music.youtube.com") {
        Service::YoutubeMusic
    } else if any(&["youtube.com", "youtu.be"]) {
        Service::Youtube
    } else if is("soundcloud.com") {
        Service::Soundcloud
    } else if is("bandcamp.com") {
        Service::Bandcamp
    } else if any(&["spotify.com", "spotify.link"]) {
        Service::Spotify
    } else if any(&["music.apple.com", "itunes.apple.com"]) {
        Service::AppleMusic
    } else if is("tidal.com") {
        Service::Tidal
    } else if is("qobuz.com") {
        Service::Qobuz
    } else if any(&["deezer.com", "deezer.page.link"]) {
        Service::Deezer
    } else if is("tiktok.com") {
        Service::Tiktok
    } else if any(&["instagram.com", "instagr.am"]) {
        Service::Instagram
    } else if any(&["twitter.com", "x.com", "t.co"]) {
        Service::Twitter
    } else if any(&["facebook.com", "fb.watch"]) {
        Service::Facebook
    } else if any(&["reddit.com", "redd.it"]) {
        Service::Reddit
    } else if is("twitch.tv") {
        Service::Twitch
    } else if is("vimeo.com") {
        Service::Vimeo
    } else if any(&["dailymotion.com", "dai.ly"]) {
        Service::Dailymotion
    } else if any(&["bilibili.com", "b23.tv"]) {
        Service::Bilibili
    } else {
        Service::Other
    }
}

/// Services whose own audio cannot be downloaded.
pub fn needs_match(service: Service) -> bool {
    matches!(
        service,
        Service::Spotify | Service::AppleMusic | Service::Tidal | Service::Qobuz | Service::Deezer
    )
}

const SINGLE_TRACK: &str = "TRACK_LINK_ONLY";

/// Asks the service itself which song `link` is.
pub async fn track(link: &str, service: Service) -> Result<Track> {
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0")
        .timeout(Duration::from_secs(12))
        .build()?;
    let get = |address: String| {
        let client = client.clone();
        async move {
            let response = client.get(address).send().await?.error_for_status()?;
            let last = response.url().to_string();
            anyhow::Ok((last, response.text().await?))
        }
    };
    if service == Service::AppleMusic {
        let (id, country) = apple_id(link).context(SINGLE_TRACK)?;
        let (_, body) = get(format!("https://itunes.apple.com/lookup?id={id}&country={country}")).await?;
        let song = &serde_json::from_str::<serde_json::Value>(&body)?["results"][0];
        ensure!(song["wrapperType"] == "track", SINGLE_TRACK);
        let thumbnail = song["artworkUrl100"]
            .as_str()
            .map(|u| u.replace("100x100bb", "600x600bb"));
        return Ok(Track {
            title: song["trackName"].as_str().context("No song at this link")?.into(),
            artist: song["artistName"].as_str().unwrap_or_default().into(),
            duration_secs: song["trackTimeMillis"].as_f64().map(|ms| ms / 1000.0),
            thumbnail,
        });
    }
    if service == Service::Qobuz {
        let id = id_after(link, "track").context(SINGLE_TRACK)?;
        let (_, page) = get(format!("https://www.qobuz.com/opengraph/track/{id}")).await?;
        return from_page(service, &page);
    }
    // Short links lead to the real address.
    let (address, page) = get(link.to_string()).await?;
    let id = id_after(&address, "track").or_else(|| id_after(link, "track")).context(SINGLE_TRACK)?;
    if service == Service::Deezer {
        let (_, body) = get(format!("https://api.deezer.com/track/{id}")).await?;
        let song: serde_json::Value = serde_json::from_str(&body)?;
        let thumbnail = song["album"]["cover_big"]
            .as_str()
            .or_else(|| song["album"]["cover_medium"].as_str())
            .map(String::from);
        return Ok(Track {
            title: song["title"].as_str().context("No song at this link")?.into(),
            artist: song["artist"]["name"].as_str().unwrap_or_default().into(),
            duration_secs: song["duration"].as_f64(),
            thumbnail,
        });
    }
    from_page(service, &page)
}

/// The path segment after `name`: `/intl-th/track/abc` gives `abc`.
fn id_after(link: &str, name: &str) -> Option<String> {
    let address = url::Url::parse(link).ok()?;
    let mut parts = address.path_segments()?;
    parts.find(|p| *p == name)?;
    let id = parts.next()?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())).then(|| id.to_string())
}

/// Song id and store country of an Apple Music link.
fn apple_id(link: &str) -> Option<(String, String)> {
    let address = url::Url::parse(link).ok()?;
    let parts: Vec<&str> = address.path_segments()?.filter(|p| !p.is_empty()).collect();
    let id = match address.query_pairs().find(|(k, _)| k == "i") {
        Some((_, id)) => id.into_owned(),
        None if parts.contains(&"song") => parts.last()?.to_string(),
        None => return None,
    };
    let country = parts.first().filter(|p| p.len() == 2).copied().unwrap_or("us");
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) && country.chars().all(|c| c.is_ascii_alphabetic()))
        .then(|| (id, country.to_string()))
}

/// Reads the song from the preview text a page offers to chat apps.
fn from_page(service: Service, page: &str) -> Result<Track> {
    let title = meta(page, "og:title").unwrap_or_default();
    let thumbnail = meta(page, "og:image");
    let (title, artist) = match service {
        Service::Spotify => {
            let about = meta(page, "og:description").unwrap_or_default();
            (title, about.split(" · ").next().unwrap_or_default().to_string())
        }
        Service::Tidal => match title.split_once(" - ") {
            Some((artist, title)) => (title.to_string(), artist.to_string()),
            None => bail!("No song at this link"),
        },
        Service::Qobuz => {
            let name = title.strip_suffix(" is on Qobuz.com").unwrap_or(&title);
            match name.rsplit_once(" by ") {
                Some((title, artist)) => (title.to_string(), artist.to_string()),
                None => (name.to_string(), String::new()),
            }
        }
        _ => (title, String::new()),
    };
    ensure!(!title.trim().is_empty(), "No song at this link");
    Ok(Track { title, artist, duration_secs: None, thumbnail })
}

fn meta(page: &str, property: &str) -> Option<String> {
    let wanted = format!("\"{property}\"");
    page.split("<meta ").skip(1).find_map(|rest| {
        let tag = &rest[..rest.find('>')?];
        if !tag.contains(&wanted) {
            return None;
        }
        let value = tag.split("content=\"").nth(1)?.split('"').next()?;
        Some(
            value
                .replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&#x27;", "'")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_are_told_by_host() {
        for (link, service) in [
            ("https://www.youtube.com/watch?v=abc", Service::Youtube),
            ("https://music.youtube.com/watch?v=abc", Service::YoutubeMusic),
            ("https://artist.bandcamp.com/track/name", Service::Bandcamp),
            ("https://open.spotify.com/track/abc", Service::Spotify),
            ("https://x.com/a/status/1", Service::Twitter),
            ("https://netflix.com/title/1", Service::Other),
            ("https://evil.example/?u=spotify.com", Service::Other),
            ("not a link", Service::Other),
        ] {
            assert_eq!(detect_service(link), service, "{link}");
        }
    }

    #[test]
    fn ids_come_out_of_links() {
        assert_eq!(id_after("https://open.spotify.com/intl-th/track/4PTG?si=1", "track").as_deref(), Some("4PTG"));
        assert_eq!(id_after("https://open.spotify.com/album/4PTG", "track"), None);
        let apple = |l| apple_id(l).map(|(id, c)| format!("{id} {c}"));
        assert_eq!(apple("https://music.apple.com/th/album/x/155?i=156").as_deref(), Some("156 th"));
        assert_eq!(apple("https://music.apple.com/us/song/x/156").as_deref(), Some("156 us"));
        assert_eq!(apple("https://music.apple.com/us/album/x/155"), None);
    }

    #[test]
    fn songs_are_read_from_pages() {
        let page = |title: &str, about: &str| {
            format!(r#"<meta property="og:title" content="{title}"/><meta property="og:description" content="{about}">"#)
        };
        let read = |s, t: &str, d: &str| from_page(s, &page(t, d)).map(|x| (x.artist, x.title)).unwrap();
        let pair = |a: &str, t: &str| (a.to_string(), t.to_string());
        assert_eq!(read(Service::Spotify, "Rock &amp; Roll", "Rick Astley · Album · Song · 1987"), pair("Rick Astley", "Rock & Roll"));
        assert_eq!(read(Service::Tidal, "Michael Jackson - Billie Jean", ""), pair("Michael Jackson", "Billie Jean"));
        assert_eq!(read(Service::Qobuz, "Stand by Me by Ben E. King is on Qobuz.com", ""), pair("Ben E. King", "Stand by Me"));
        assert!(from_page(Service::Tidal, &page("Not Found", "")).is_err());
    }

    /// The real services: `cargo test real_links -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn real_links_name_their_song() {
        for (link, title) in [
            ("https://open.spotify.com/track/4PTG3Z6ehGkBFwjybzWkR8", "Never Gonna Give You Up"),
            ("https://music.apple.com/us/album/never-gonna-give-you-up/1559523357?i=1559523359", "Never Gonna Give You Up"),
            ("https://www.deezer.com/track/3135556", "Harder, Better, Faster, Stronger"),
            ("https://tidal.com/browse/track/1781887", "Billie Jean"),
            ("https://open.qobuz.com/track/19512574", "Dreams (2001 Remaster)"),
        ] {
            assert_eq!(track(link, detect_service(link)).await.unwrap().title, title, "{link}");
        }
    }
}
