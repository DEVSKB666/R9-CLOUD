//! System-browser Google sign-in. PKCE and session tokens remain in Rust.
use crate::{remote, State};
use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{sync::Mutex, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_util::sync::CancellationToken;

static LOGIN_GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static ACTIVE_LOGIN: Mutex<Option<(uuid::Uuid, CancellationToken)>> = Mutex::new(None);

struct LoginGuard(uuid::Uuid);
impl Drop for LoginGuard {
    fn drop(&mut self) {
        if let Ok(mut active) = ACTIVE_LOGIN.lock() {
            if active.as_ref().is_some_and(|(id, _)| *id == self.0) {
                *active = None;
            }
        }
    }
}
pub fn cancel() {
    if let Ok(active) = ACTIVE_LOGIN.lock() {
        if let Some((_, cancellation)) = active.as_ref() {
            cancellation.cancel();
        }
    }
}
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

#[derive(Debug, PartialEq)]
enum Callback {
    Code(String),
    Denied,
    LinkRequired,
    ProviderUnavailable,
    OwnerOnly,
}
fn callback(request: &str, authority: &str, path: &str) -> Result<Option<Callback>> {
    let (headers, _) = request
        .split_once("\r\n\r\n")
        .context("Incomplete callback")?;
    let mut lines = headers.split("\r\n");
    let parts: Vec<_> = lines
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    if parts.len() != 3
        || parts[0] != "GET"
        || !["HTTP/1.0", "HTTP/1.1"].contains(&parts[2])
        || !parts[1].starts_with('/')
        || parts[1].starts_with("//")
    {
        return Ok(None);
    }
    let hosts: Vec<_> = lines
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.trim())
        .collect();
    if hosts != [authority] {
        return Ok(None);
    }
    let url = url::Url::parse(&format!("http://{authority}{}", parts[1]))?;
    if url.path() != path || url.fragment().is_some() {
        return Ok(None);
    }
    let query: Vec<_> = url.query_pairs().collect();
    ensure!(
        !query
            .iter()
            .any(|(key, _)| key == "access_token" || key == "refresh_token"),
        "Unexpected implicit authentication flow"
    );
    if let Some((_, reason)) = query.iter().find(|(key, _)| key == "error") {
        return Ok(Some(match reason.as_ref() {
            "link_required" => Callback::LinkRequired,
            "provider_unavailable" => Callback::ProviderUnavailable,
            "owner_only" => Callback::OwnerOnly,
            _ => Callback::Denied,
        }));
    }
    let codes: Vec<_> = query
        .iter()
        .filter(|(key, _)| key == "code")
        .map(|(_, value)| value)
        .collect();
    ensure!(
        codes.len() == 1
            && !codes[0].is_empty()
            && codes[0].len() <= 2048
            && !codes[0].chars().any(char::is_control),
        "Invalid authorization callback"
    );
    Ok(Some(Callback::Code(codes[0].to_string())))
}
async fn reply(socket: &mut tokio::net::TcpStream, status: &str, message: &str) {
    let body = format!("<!doctype html><html><head><meta charset='utf-8'><title>R9-CLOUD</title></head><body style='font:18px system-ui;background:#201e21;color:#f6f3f4;padding:12vh 8vw'><h1>R9-CLOUD</h1><p>{message}</p><p>กลับไปที่แอป R9-CLOUD ได้เลย</p></body></html>");
    let response = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    let _ = socket.write_all(response.as_bytes()).await;
    let _ = socket.shutdown().await;
}
pub async fn sign_in(state: &State) -> Result<Value> {
    let _gate = LOGIN_GATE
        .try_lock()
        .context("Google sign-in is already open. Return to your browser.")?;
    let settings = remote::auth_settings(state).await?;
    let legacy = settings.vps_auth_issuer.is_empty();
    let cancellation = CancellationToken::new();
    let flow_id = uuid::Uuid::new_v4();
    *ACTIVE_LOGIN
        .lock()
        .map_err(|_| anyhow::anyhow!("Cannot start Google sign-in"))? =
        Some((flow_id, cancellation.clone()));
    let _active = LoginGuard(flow_id);
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let authority = listener.local_addr()?.to_string();
    let path = format!("/auth/callback/{}", uuid::Uuid::new_v4().simple());
    let redirect = format!("http://{authority}{path}");
    let verifier = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let prepare = async {
        if legacy {
            let base = remote::auth_base(&settings)?;
            remote::check_auth_health(&state.http, &base, &settings.supabase_anon_key).await?;
            let mut authorize = url::Url::parse(&format!("{base}/auth/v1/authorize"))?;
            authorize.query_pairs_mut()
                .append_pair("provider", "google")
                .append_pair("redirect_to", &redirect)
                .append_pair("code_challenge", &challenge(&verifier))
                .append_pair("code_challenge_method", "s256")
                .append_pair("prompt", "select_account");
            return Ok(authorize);
        }
        let result = remote::response(state.http
            .post(remote::api_url(&settings, "/v1/auth/google/start")?)
            .json(&json!({"redirect_uri":redirect,"challenge":challenge(&verifier)}))
            .timeout(Duration::from_secs(8))
            .send().await?).await?;
        let authorize = url::Url::parse(result["url"].as_str().context("Missing Google sign-in URL")?)?;
        ensure!(
            authorize.scheme()=="https" && authorize.host_str()==Some("accounts.google.com")
                && authorize.port_or_known_default()==Some(443) && authorize.username().is_empty()
                && authorize.password().is_none() && authorize.path()=="/o/oauth2/v2/auth",
            "Invalid Google sign-in URL"
        );
        Ok::<_, anyhow::Error>(authorize)
    };
    let authorize = tokio::select! {
        _ = cancellation.cancelled() => bail!("Google sign-in was cancelled."),
        result = prepare => result?,
    };
    tauri::async_runtime::spawn_blocking(move || open::that(authorize.as_str())).await??;
    let flow = async {
        loop {
            let (mut socket, address) = listener.accept().await?;
            if !address.ip().is_loopback() {
                continue;
            }
            let received = tokio::time::timeout(Duration::from_secs(5), async {
                let mut bytes = Vec::new();
                let mut chunk = [0; 2048];
                loop {
                    let n = socket.read(&mut chunk).await?;
                    ensure!(
                        n != 0 && bytes.len() + n <= 16384,
                        "Invalid callback headers"
                    );
                    bytes.extend_from_slice(&chunk[..n]);
                    if bytes.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                callback(std::str::from_utf8(&bytes)?, &authority, &path)
            })
            .await;
            let incoming = match received {
                Ok(Ok(Some(incoming))) => incoming,
                _ => {
                    reply(&mut socket, "400 Bad Request", "Invalid sign-in callback.").await;
                    continue;
                }
            };
            let Callback::Code(code) = incoming else {
                reply(
                    &mut socket,
                    "200 OK",
                    "Google sign-in was cancelled. You can try again in the app.",
                )
                .await;
                let message = match incoming {
                    Callback::LinkRequired => "This account needs to be linked by the workspace Owner.",
                    Callback::ProviderUnavailable => "Cloud sign-in is temporarily unavailable. Try again later.",
                    Callback::OwnerOnly => "Sign in with the Google account assigned as Owner.",
                    _ => "Google sign-in was cancelled or denied.",
                };
                bail!(message);
            };
            let exchanged = async {
                let request = if legacy {
                    let base = remote::auth_base(&settings)?;
                    state.http.post(format!("{base}/auth/v1/token?grant_type=pkce"))
                        .header("apikey", &settings.supabase_anon_key)
                        .json(&json!({"auth_code":code,"code_verifier":verifier}))
                } else {
                    state.http.post(remote::api_url(&settings, "/v1/auth/session/exchange")?)
                        .json(&json!({"code":code,"verifier":verifier}))
                };
                let tokens = remote::response(
                    request
                        .timeout(Duration::from_secs(15))
                        .send()
                        .await?,
                )
                .await?;
                remote::verified_session(state, &settings, &tokens).await
            }
            .await;
            reply(
                &mut socket,
                "200 OK",
                if exchanged.is_ok() {
                    "You are signed in. Return to R9-CLOUD."
                } else {
                    "Sign-in could not finish. Return to R9-CLOUD and try again."
                },
            )
            .await;
            return exchanged;
        }
    };
    tokio::select! {
        _ = cancellation.cancelled() => bail!("Google sign-in was cancelled."),
        result = tokio::time::timeout(Duration::from_secs(300), flow) => result.context("Google sign-in timed out. Please try again.")?,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pkce_uses_the_rfc7636_s256_challenge() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
    #[test]
    fn callback_is_bound_to_exact_loopback_host_path_and_single_code() {
        let request =
            |target: &str, host: &str| format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        assert_eq!(
            callback(
                &request("/auth/callback/nonce?code=ok", "127.0.0.1:4521"),
                "127.0.0.1:4521",
                "/auth/callback/nonce"
            )
            .unwrap(),
            Some(Callback::Code("ok".into()))
        );
        for (target, host) in [
            ("/auth/callback/wrong?code=ok", "127.0.0.1:4521"),
            ("/auth/callback/nonce?code=ok", "evil.test:4521"),
            ("//evil.test/auth/callback/nonce?code=ok", "127.0.0.1:4521"),
        ] {
            assert_eq!(
                callback(
                    &request(target, host),
                    "127.0.0.1:4521",
                    "/auth/callback/nonce"
                )
                .unwrap(),
                None
            );
        }
        for target in [
            "/auth/callback/nonce?code=a&code=b",
            "/auth/callback/nonce?access_token=bad",
            "/auth/callback/nonce?code=",
        ] {
            assert!(callback(
                &request(target, "127.0.0.1:4521"),
                "127.0.0.1:4521",
                "/auth/callback/nonce"
            )
            .is_err());
        }
    }
    #[test]
    fn denied_consent_is_reported_without_reflecting_provider_input() {
        assert_eq!(callback("GET /callback?error=access_denied&error_description=untrusted HTTP/1.1\r\nHost: 127.0.0.1:4500\r\n\r\n", "127.0.0.1:4500", "/callback").unwrap(), Some(Callback::Denied));
    }
}
