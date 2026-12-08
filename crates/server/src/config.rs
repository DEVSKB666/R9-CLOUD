use anyhow::{ensure, Result};
use std::{env, net::SocketAddr};
#[derive(Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub full_stream_enabled: bool,
    pub owner_pilot: bool,
    /// Pilot deployments allow only the Owner to sign in unless
    /// `R9_PUBLIC_SIGNIN=1` (or the older `SAMPLEVAULT_PUBLIC_SIGNIN`) opens sign-up (new accounts can use the app at once).
    pub owner_only: bool,
    pub pilot_owner_email: String,
    pub media_public_url: String,
    pub database_url: String,
    pub supabase_url: String,
    pub supabase_public_key: String,
    pub supabase_secret_key: String,
    pub vps_auth: Option<VpsAuth>,
    pub owner_user_id: String,
    pub stripe_secret_key: String,
    pub stripe_webhook_secret: String,
    pub checkout_return_url: String,
    pub r2_account_id: String,
    /// Separate R2 bucket + public CDN base for instant previews (see `derive`).
    pub preview_r2_account_id: String,
    pub preview_r2_bucket: String,
    pub preview_r2_access_key: String,
    pub preview_r2_secret_key: String,
    pub preview_public_url: String,
    pub r2_bucket: String,
    pub r2_cache_bucket:String,
    pub r2_cache_private_verified:bool,
    pub r2_cache_access_key:String,
    pub r2_cache_secret_key:String,
    pub r2_access_key: String,
    pub r2_secret_key: String,
    pub allowed_origins: Vec<String>,
    pub billing_enabled: bool,
    pub google_client_id: String,
    pub google_client_secret: String,
    pub google_refresh_token: String,
    pub google_redirect_uri: String,
    pub cloud_data_dir: std::path::PathBuf,
    pub public_api_url: String,
    /// Exact Admin Web sign-in callback (`ADMIN_WEB_CALLBACK_URL`); empty disables web sign-in.
    pub admin_web_callback_url: String,
}

#[derive(Clone)]
pub struct VpsAuth {
    pub client_id: String,
    pub client_secret: String,
    pub signing_key: [u8; 32],
    pub loopback_callback: bool,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let get = |key: &str| env::var(key).unwrap_or_default();
        let stripe_secret_key = get("STRIPE_SECRET_KEY");
        ensure!(
            stripe_secret_key.is_empty() || stripe_secret_key.starts_with("sk_test_"),
            "Only Stripe test keys are supported in this release"
        );
        let supabase_url = get("SUPABASE_URL").trim_end_matches('/').to_owned();
        ensure!(
            supabase_url.is_empty() || supabase_url.starts_with("https://"),
            "SUPABASE_URL must use HTTPS"
        );
        let database_url = env::var("DATABASE_URL")
            .unwrap_or_else(|_| "sqlite://data/server.sqlite?mode=rwc".into());
        if database_url.starts_with("sqlite:") {
            std::fs::create_dir_all("data")?;
        }
        let bind = env::var("BIND_ADDR")
            .unwrap_or_else(|_| "127.0.0.1:8787".into())
            .parse()?;
        let checkout_return_url = env::var("CHECKOUT_RETURN_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:8787/checkout/return".into());
        ensure!(
            checkout_return_url.starts_with("https://")
                || checkout_return_url.starts_with("http://127.0.0.1:"),
            "Checkout return URL must be HTTPS or loopback"
        );
        let public_api_url = env::var("PUBLIC_API_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:8787".into())
            .trim_end_matches('/')
            .to_owned();
        let parsed = url::Url::parse(&public_api_url)?;
        ensure!(
            (parsed.scheme() == "https"
                || (parsed.scheme() == "http"
                    && matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))))
                && parsed.username().is_empty()
                && parsed.password().is_none()
                && parsed.query().is_none()
                && parsed.fragment().is_none(),
            "PUBLIC_API_URL must use HTTPS outside loopback"
        );
        let vps_auth = if get("AUTH_PROVIDER") == "vps-google" {
            let client_id = get("GOOGLE_LOGIN_CLIENT_ID");
            let client_secret = get("GOOGLE_LOGIN_CLIENT_SECRET");
            ensure!(!client_id.is_empty() && !client_secret.is_empty(), "Configure Google Login credentials");
            let signing_key = hex::decode(get("SESSION_SIGNING_KEY"))
                .ok().and_then(|key| key.try_into().ok())
                .ok_or_else(|| anyhow::anyhow!("SESSION_SIGNING_KEY requires 32 random bytes encoded as hex"))?;
            ensure!(
                supabase_url.is_empty() && get("SUPABASE_PUBLIC_KEY").is_empty() && get("SUPABASE_SECRET_KEY").is_empty(),
                "Remove legacy Supabase configuration from the VPS runtime"
            );
            let database = url::Url::parse(&database_url)?;
            ensure!(
                database.host_str().is_none_or(|host| {
                    !host.ends_with(".supabase.co") && !host.ends_with(".supabase.com")
                }),
                "VPS mode requires its own PostgreSQL database"
            );
            let loopback_callback = r9_cloud_library::env::get("PILOT_LOOPBACK_OAUTH") == "1";
            ensure!(!loopback_callback || r9_cloud_library::env::get("OWNER_PILOT") == "1",
                "Loopback OAuth is restricted to the Owner pilot");
            Some(VpsAuth { client_id, client_secret, signing_key, loopback_callback })
        } else {
            ensure!(get("AUTH_PROVIDER").is_empty(), "Invalid AUTH_PROVIDER");
            None
        };
        let owner_pilot = r9_cloud_library::env::get("OWNER_PILOT") == "1";
        let pilot_owner_email = r9_cloud_library::env::get("PILOT_OWNER_EMAIL").to_lowercase();
        if owner_pilot {
            ensure!(vps_auth.is_some(), "Owner pilot requires VPS Google sign-in");
            ensure!(
                pilot_owner_email.ends_with("@gmail.com")
                    && pilot_owner_email.split('@').count() == 2
                    && !pilot_owner_email.chars().any(char::is_whitespace),
                "Owner pilot requires the provisioned Owner's Gmail address"
            );
            uuid::Uuid::parse_str(&get("OWNER_USER_ID"))
                .map_err(|_| anyhow::anyhow!("Owner pilot requires the provisioned Owner UUID"))?;
        }
        let admin_web_callback_url = get("ADMIN_WEB_CALLBACK_URL").trim().to_owned();
        if !admin_web_callback_url.is_empty() {
            let url = url::Url::parse(&admin_web_callback_url)?;
            ensure!(
                (url.scheme() == "https"
                    || (url.scheme() == "http"
                        && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))))
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
                    && url.path() == "/api/auth/callback",
                "ADMIN_WEB_CALLBACK_URL must be https://<admin host>/api/auth/callback"
            );
        }
        Ok(Self {
            admin_web_callback_url,
            full_stream_enabled: get("FULL_STREAM_ENABLED")=="true",
            owner_pilot,
            owner_only: owner_pilot && r9_cloud_library::env::get("PUBLIC_SIGNIN") != "1",
            pilot_owner_email,
            media_public_url: env::var("MEDIA_PUBLIC_URL").unwrap_or_else(|_|"https://cloud.r9clubradio.com".into()),
            supabase_public_key: get("SUPABASE_PUBLIC_KEY"),
            supabase_secret_key: get("SUPABASE_SECRET_KEY"),
            vps_auth,
            google_redirect_uri: env::var("GOOGLE_DRIVE_REDIRECT_URI")
                .unwrap_or_else(|_| format!("{public_api_url}/v1/oauth/google/callback")),
            google_client_id: get("GOOGLE_DRIVE_CLIENT_ID"),
            google_client_secret: get("GOOGLE_DRIVE_CLIENT_SECRET"),
            google_refresh_token: get("GOOGLE_DRIVE_REFRESH_TOKEN"),
            cloud_data_dir: env::var("CLOUD_DATA_DIR")
                .unwrap_or_else(|_| "data/cloud".into())
                .into(),
            public_api_url,
            bind,
            database_url,
            supabase_url,
            owner_user_id: get("OWNER_USER_ID"),
            stripe_secret_key,
            stripe_webhook_secret: get("STRIPE_WEBHOOK_SECRET"),
            checkout_return_url,
            billing_enabled: get("ENABLE_BILLING") == "true",
            r2_account_id: get("R2_ACCOUNT_ID"),
            preview_r2_account_id: get("PREVIEW_R2_ACCOUNT_ID"),
            preview_r2_bucket: get("PREVIEW_R2_BUCKET"),
            preview_r2_access_key: get("PREVIEW_R2_ACCESS_KEY_ID"),
            preview_r2_secret_key: get("PREVIEW_R2_SECRET_ACCESS_KEY"),
            preview_public_url: get("PREVIEW_PUBLIC_URL").trim_end_matches('/').to_owned(),
            r2_bucket: get("R2_BUCKET"),
            r2_cache_bucket: env::var("R2_CACHE_BUCKET").unwrap_or_else(|_|"samplevault-media-cache".into()),
            r2_cache_private_verified: get("R2_CACHE_PRIVATE_VERIFIED")=="true",
            r2_cache_access_key:get("R2_CACHE_ACCESS_KEY_ID"),
            r2_cache_secret_key:get("R2_CACHE_SECRET_ACCESS_KEY"),
            r2_access_key: get("R2_ACCESS_KEY_ID"),
            r2_secret_key: get("R2_SECRET_ACCESS_KEY"),
            allowed_origins: env::var("APP_ORIGINS")
                .unwrap_or_else(|_| {
                    "tauri://localhost,http://tauri.localhost,http://127.0.0.1:1420".into()
                })
                .split(',')
                .map(|v| v.trim().into())
                .collect(),
        })
    }
    pub fn auth_ready(&self) -> bool {
        self.vps_auth.is_some() || !self.supabase_url.is_empty()
    }
    pub fn previews_ready(&self) -> bool {
        ![&self.preview_r2_account_id, &self.preview_r2_bucket, &self.preview_r2_access_key,
          &self.preview_r2_secret_key, &self.preview_public_url]
            .iter()
            .any(|v| v.is_empty())
    }
    pub fn storage_ready(&self) -> bool {
        ![
            &self.r2_account_id,
            &self.r2_bucket,
            &self.r2_access_key,
            &self.r2_secret_key,
        ]
        .iter()
        .any(|v| v.is_empty())
    }
}
