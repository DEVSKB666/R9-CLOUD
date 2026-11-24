use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackIssue {
    Output,
    Auth,
    Access,
    Service,
    Network,
    Timeout,
    Media,
    DriveAuthorization,
    SourceMissing,
    ArchiveNeedsIndex,
    Unknown,
}

impl PlaybackIssue {
    pub fn from_http(status: u16) -> Self {
        match status {
            401 => Self::Auth,
            403 => Self::Access,
            402 | 429 | 500..=599 => Self::Service,
            404 | 409 | 416 => Self::Media,
            _ => Self::Unknown,
        }
    }

    pub fn classify(error: &anyhow::Error, fallback: Self) -> Self {
        if let Some(issue) = error.downcast_ref::<Self>() {
            return *issue;
        }
        if let Some(error) = error.downcast_ref::<crate::remote::HttpFailure>() {
            for (code, issue) in [
                ("DRIVE_REAUTH_REQUIRED", Self::DriveAuthorization),
                ("SOURCE_MISSING", Self::SourceMissing),
                ("ARCHIVE_NEEDS_INDEX", Self::ArchiveNeedsIndex),
            ] {
                if error.code_is(code) {
                    return issue;
                }
            }
            if error.code_is("DATABASE_ERROR") || error.code_is("exceed_egress_quota") {
                return Self::Service;
            }
            let issue = Self::from_http(error.status.as_u16());
            return if issue == Self::Unknown {
                fallback
            } else {
                issue
            };
        }
        if let Some(error) = error.downcast_ref::<reqwest::Error>() {
            return error
                .status()
                .map_or(Self::Network, |status| Self::from_http(status.as_u16()));
        }
        fallback
    }
}

impl std::fmt::Display for PlaybackIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Output => "Audio output unavailable. Reconnect your device and play again.",
            Self::Auth => "Sign in from the account menu to listen.",
            Self::Access => "Your account cannot listen to this sound.",
            Self::Service => "Cloud listening is temporarily unavailable.",
            Self::Network => "Cannot connect to the listening service. Try again.",
            Self::Timeout => "Playback took too long. Try again.",
            Self::Media => "This audio file could not be played.",
            Self::DriveAuthorization => "Ask the owner to reconnect Google Drive.",
            Self::SourceMissing => "The original file is missing from its source.",
            Self::ArchiveNeedsIndex => "This ZIP changed and needs to be indexed again.",
            Self::Unknown => "Playback could not start. Try again.",
        })
    }
}

impl std::error::Error for PlaybackIssue {}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn playback_preserves_http_failure_category_without_showing_the_provider_message() {
        for (status, code, issue) in [
            (401, "UNAUTHENTICATED", PlaybackIssue::Auth),
            (403, "FORBIDDEN", PlaybackIssue::Access),
            (402, "exceed_egress_quota", PlaybackIssue::Service),
            (500, "DATABASE_ERROR", PlaybackIssue::Service),
            (424, "DRIVE_REAUTH_REQUIRED", PlaybackIssue::DriveAuthorization),
            (409, "SOURCE_MISSING", PlaybackIssue::SourceMissing),
            (409, "ARCHIVE_NEEDS_INDEX", PlaybackIssue::ArchiveNeedsIndex),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                socket.read(&mut [0; 2048]).await.unwrap();
                let body = serde_json::json!({ "error": "private provider details", "code": code })
                    .to_string();
                socket.write_all(format!("HTTP/1.1 {status} Error\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            });
            let response = crate::remote::client()
                .get(format!("http://{address}/fixture"))
                .send()
                .await
                .unwrap();
            let error = crate::remote::response(response).await.unwrap_err();
            assert_eq!(
                PlaybackIssue::classify(&error, PlaybackIssue::Output),
                issue
            );
            assert!(!issue.to_string().contains("private provider details"));
            server.await.unwrap();
        }
    }
}
