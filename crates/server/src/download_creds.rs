use axum::Json;
use serde_json::{json, Value};

/// Shared streaming credentials for the desktop app.
/// Values come from environment variables — empty if not set.
pub async fn get_creds() -> Json<Value> {
    Json(json!({
        "deezer_arl": env("DL_DEEZER_ARL"),
        "tidal_access_token": env("DL_TIDAL_ACCESS_TOKEN"),
        "tidal_refresh_token": env("DL_TIDAL_REFRESH_TOKEN"),
        "tidal_user_id": env("DL_TIDAL_USER_ID"),
        "tidal_country_code": env("DL_TIDAL_COUNTRY_CODE"),
        "tidal_token_expiry": env("DL_TIDAL_TOKEN_EXPIRY").parse::<i64>().unwrap_or(0),
        "qobuz_token": env("DL_QOBUZ_TOKEN"),
        "qobuz_app_id": env("DL_QOBUZ_APP_ID"),
        "qobuz_app_secret": env("DL_QOBUZ_APP_SECRET"),
    }))
}

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}
