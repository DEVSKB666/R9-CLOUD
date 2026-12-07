use crate::{
    error::{ApiError, ApiResult},
    AppState,
};
use axum::{extract::FromRequestParts, http::request::Parts};
use jsonwebtoken::{decode, decode_header, jwk::JwkSet, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use sqlx::Row;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::RwLock;

#[derive(Clone, Debug, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub exp: u64,
    pub iss: String,
    #[serde(default)]
    pub email: String,
    #[serde(default = "aal1")]
    pub aal: String,
    #[serde(default)]
    pub role: String,
    /// "mfa" when the session was verified with a second factor (Admin Web only).
    /// Supabase tokens carry `amr` as an array; those never count as our MFA.
    #[serde(default, deserialize_with = "amr_string")]
    pub amr: String,
}
fn amr_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(v) => v,
        _ => String::new(),
    })
}
fn aal1() -> String {
    "aal1".into()
}
pub struct Verifier {
    pub issuer: String,
    local_key: Option<[u8; 32]>,
    cache: RwLock<Option<(Instant, JwkSet)>>,
    http: reqwest::Client,
}
impl Verifier {
    pub fn new(url: &str) -> Self {
        Self {
            issuer: format!("{}/auth/v1", url.trim_end_matches('/')),
            local_key: None,
            cache: RwLock::new(None),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .expect("HTTP client"),
        }
    }
    /// Fetch public issuer keys ahead of playback without authorizing any account.
    pub(crate) async fn warmup(&self) -> ApiResult<()> {
        if self.local_key.is_some() {
            return Ok(());
        }
        if self.issuer == "/auth/v1" {
            return Err(ApiError::config("Supabase Auth"));
        }
        let fresh = self
            .cache
            .read()
            .await
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(300));
        if !fresh {
            let mut cache = self.cache.write().await;
            if !cache
                .as_ref()
                .is_some_and(|(at, _)| at.elapsed() < Duration::from_secs(300))
            {
                let keys = self
                    .http
                    .get(format!("{}/.well-known/jwks.json", self.issuer))
                    .send()
                    .await
                    .map_err(|_| ApiError::config("Auth key discovery"))?
                    .error_for_status()
                    .map_err(|_| ApiError::config("Auth key discovery"))?
                    .json::<JwkSet>()
                    .await
                    .map_err(|_| ApiError::config("Auth key discovery"))?;
                *cache = Some((Instant::now(), keys));
            }
        }
        Ok(())
    }
    pub async fn verify(&self, token: &str) -> ApiResult<Claims> {
        if self.issuer == "/auth/v1" {
            return Err(ApiError::config("Supabase Auth"));
        }
        if token.len() > 16384 {
            return Err(ApiError::unauthenticated());
        }
        let header = decode_header(token).map_err(|_| ApiError::unauthenticated())?;
        if let Some(signing_key) = &self.local_key {
            if header.alg != Algorithm::HS256 {
                return Err(ApiError::unauthenticated());
            }
            let mut validation = Validation::new(Algorithm::HS256);
            validation.set_issuer(&[&self.issuer]);
            validation.set_audience(&["r9-cloud", "samplevault"]);
            validation.set_required_spec_claims(&["iss", "aud", "exp", "sub"]);
            validation.leeway = 0;
            let claims = decode::<Claims>(token, &DecodingKey::from_secret(signing_key), &validation)
                .map_err(|_| ApiError::unauthenticated())?.claims;
            return validate_account(claims);
        }
        if ![Algorithm::RS256, Algorithm::ES256].contains(&header.alg) {
            return Err(ApiError::unauthenticated());
        }
        let kid = header.kid.ok_or_else(ApiError::unauthenticated)?;
        self.warmup().await?;
        let cache = self.cache.read().await;
        let key = cache
            .as_ref()
            .and_then(|(_, keys)| keys.find(&kid))
            .ok_or_else(ApiError::unauthenticated)?;
        let key = DecodingKey::from_jwk(key).map_err(|_| ApiError::unauthenticated())?;
        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&["authenticated"]);
        validation.validate_nbf = true;
        validation.leeway = 30;
        let claims = decode::<Claims>(token, &key, &validation)
            .map_err(|_| ApiError::unauthenticated())?
            .claims;
        validate_account(claims)
    }
    #[cfg(test)]
    pub async fn set_test_keys(&self, keys: JwkSet) {
        *self.cache.write().await = Some((Instant::now(), keys));
    }
}

fn validate_account(claims: Claims) -> ApiResult<Claims> {
    if claims.role != "authenticated" || uuid::Uuid::parse_str(&claims.sub).is_err() {
        return Err(ApiError::unauthenticated());
    }
    Ok(claims)
}

#[derive(Clone)]
pub struct User(pub Claims);
pub struct Owner(pub Claims);
impl FromRequestParts<AppState> for User {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(ApiError::unauthenticated)?;
        let claims = state.verifier.verify(token).await?;
        if state.config.owner_only && claims.sub != state.config.owner_user_id {
            return Err(ApiError::forbidden());
        }
        // Routine authenticated reads must not rewrite the same user/wallet rows.
        if let Some(row)=sqlx::query("SELECT u.email,u.status,(SELECT count(*) FROM wallets w WHERE w.user_id=u.id) AS wallet_count FROM users u WHERE u.id=$1").bind(&claims.sub).fetch_optional(&state.db).await? {
            if row.get::<String,_>("email")==claims.email && row.get::<i64,_>("wallet_count")>0 {
                if row.get::<String,_>("status")=="suspended" {return Err(ApiError::forbidden());}
                return Ok(User(claims));
            }
        }

        sqlx::query("INSERT INTO users(id,email,created_at,status) VALUES($1,$2,$3,$4) ON CONFLICT(id) DO UPDATE SET email=excluded.email").bind(&claims.sub).bind(&claims.email).bind(chrono::Utc::now().timestamp_millis()).bind(if claims.sub == state.config.owner_user_id {"active"} else {"pending"}).execute(&state.db).await?;
        let status: String = sqlx::query("SELECT status FROM users WHERE id=$1")
            .bind(&claims.sub)
            .fetch_one(&state.db)
            .await?
            .get("status");
        if status == "suspended" {
            return Err(ApiError::forbidden());
        }
        sqlx::query(
            "INSERT INTO wallets(user_id,balance) VALUES($1,0) ON CONFLICT(user_id) DO NOTHING",
        )
        .bind(&claims.sub)
        .execute(&state.db)
        .await?;
        Ok(User(claims))
    }
}
impl FromRequestParts<AppState> for Owner {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let User(claims) = User::from_request_parts(parts, state).await?;
        if state.config.owner_user_id.is_empty() || claims.sub != state.config.owner_user_id {
            return Err(ApiError::forbidden());
        }
        Ok(Owner(claims))
    }
}
pub fn verifier(config: &crate::config::Config) -> Arc<Verifier> {
    let mut verifier = Verifier::new(&config.supabase_url);
    if let Some(local) = &config.vps_auth {
        verifier.issuer = config.public_api_url.clone();
        verifier.local_key = Some(local.signing_key);
    }
    Arc::new(verifier)
}
