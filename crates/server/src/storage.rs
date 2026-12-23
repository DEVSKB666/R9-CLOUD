use crate::{
    config::Config,
    error::{ApiError, ApiResult},
};
use aws_credential_types::Credentials;
use aws_sigv4::{
    http_request::{sign, SignableBody, SignableRequest, SignatureLocation, SigningSettings},
    sign::v4,
};
use std::time::{Duration, SystemTime};

pub fn presign(config: &Config, method: &str, key: &str, ttl: u64) -> ApiResult<String> {
    if !config.storage_ready() {
        return Err(ApiError::config("Cloudflare R2"));
    }
    if !["GET", "PUT", "HEAD", "DELETE"].contains(&method)
        || key.starts_with('/')
        || key.contains("..")
        || key.chars().any(char::is_control)
    {
        return Err(ApiError::bad("Invalid object request"));
    }
    let mut url = url::Url::parse(&format!(
        "https://{}.r2.cloudflarestorage.com/",
        config.r2_account_id
    ))
    .map_err(|_| ApiError::config("R2 endpoint"))?;
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| ApiError::bad("Invalid storage URL"))?;
        segments.pop_if_empty().push(&config.r2_bucket);
        for part in key.split('/') {
            segments.push(part);
        }
    }
    let identity = Credentials::new(
        &config.r2_access_key,
        &config.r2_secret_key,
        None,
        None,
        "samplevault-r2",
    )
    .into();
    let mut settings = SigningSettings::default();
    settings.signature_location = SignatureLocation::QueryParams;
    settings.expires_in = Some(Duration::from_secs(ttl.clamp(30, 900)));
    let params = v4::SigningParams::builder()
        .identity(&identity)
        .region("auto")
        .name("s3")
        .time(SystemTime::now())
        .settings(settings)
        .build()
        .map_err(|_| ApiError::config("R2 signing"))?
        .into();
    let request = SignableRequest::new(
        method,
        url.as_str(),
        std::iter::empty(),
        SignableBody::UnsignedPayload,
    )
    .map_err(|_| ApiError::bad("Invalid storage request"))?;
    let (instructions, _) = sign(request, &params)
        .map_err(|_| ApiError::config("R2 signing"))?
        .into_parts();
    for (name, value) in instructions.params() {
        url.query_pairs_mut().append_pair(name, value);
    }
    Ok(url.into())
}

/// Where the Project Library keeps covers, sample copies and plugin pictures:
/// the main bucket, or the preview bucket on servers that only have that one
/// (production). Keys hold a random project id and a content hash, so like
/// catalog previews they cannot be guessed.
fn project_config(config: &Config) -> Config {
    let mut project = config.clone();
    if !config.storage_ready() && config.previews_ready() {
        project.r2_account_id = config.preview_r2_account_id.clone();
        project.r2_bucket = config.preview_r2_bucket.clone();
        project.r2_access_key = config.preview_r2_access_key.clone();
        project.r2_secret_key = config.preview_r2_secret_key.clone();
    }
    project
}

pub fn project_storage_ready(config: &Config) -> bool {
    config.storage_ready() || config.previews_ready()
}

/// [`presign`] for a Project Library object.
pub fn presign_project(config: &Config, method: &str, key: &str, ttl: u64) -> ApiResult<String> {
    presign(&project_config(config), method, key, ttl)
}

/// sqlx Any 0.8.6 swaps typed NULL Real/Double during argument conversion.
/// A statement first prepared with None::<f64> can expect float4, then reject
/// the 8-byte Some(f64) on reuse. Bind nullable reals as TEXT and CAST in SQL
/// so every execution has the same wire type, on PostgreSQL and SQLite.
pub fn optional_real(value: Option<f64>) -> Option<String> {
    value.map(|v| v.to_string())
}
