use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Credentials for streaming services that support native download.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StreamingCredentials {
    /// Deezer ARL cookie (from browser).
    #[serde(default)]
    pub deezer_arl: String,

    /// Tidal OAuth access token.
    #[serde(default)]
    pub tidal_access_token: String,
    /// Tidal OAuth refresh token.
    #[serde(default)]
    pub tidal_refresh_token: String,
    /// Tidal user ID.
    #[serde(default)]
    pub tidal_user_id: String,
    /// Tidal country code.
    #[serde(default)]
    pub tidal_country_code: String,
    /// Tidal token expiry (epoch seconds).
    #[serde(default)]
    pub tidal_token_expiry: i64,

    /// Qobuz user auth token.
    #[serde(default)]
    pub qobuz_token: String,
    /// Qobuz app ID (resolved automatically).
    #[serde(default)]
    pub qobuz_app_id: String,
    /// Qobuz app secret (for request signing).
    #[serde(default)]
    pub qobuz_app_secret: String,
}

impl StreamingCredentials {
    pub fn has_deezer(&self) -> bool {
        !self.deezer_arl.is_empty()
    }

    pub fn has_tidal(&self) -> bool {
        !self.tidal_access_token.is_empty()
    }

    pub fn has_qobuz(&self) -> bool {
        !self.qobuz_token.is_empty()
    }
}

fn creds_path() -> Result<PathBuf> {
    let dir = dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.r9cloud.app");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("streaming_credentials.json"))
}

pub fn load_credentials() -> Result<StreamingCredentials> {
    let path = creds_path()?;
    if !path.exists() {
        return Ok(StreamingCredentials::default());
    }
    let data = std::fs::read_to_string(&path).context("read credentials")?;
    serde_json::from_str(&data).context("parse credentials")
}

pub fn save_credentials(creds: &StreamingCredentials) -> Result<()> {
    let path = creds_path()?;
    let data = serde_json::to_string_pretty(creds)?;
    std::fs::write(&path, data).context("write credentials")?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }

    Ok(())
}
