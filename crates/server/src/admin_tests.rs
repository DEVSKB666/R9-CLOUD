//! Admin Web: role matrix, staff management, sessions, MFA and audit guarantees.
//! Uses the same public test-only RSA fixture as `security_tests`.
use super::*;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{json, Value};
use tower::ServiceExt;

const OWNER: &str = "00000000-0000-4000-8000-000000000001";
const ALICE: &str = "00000000-0000-4000-8000-000000000002";
const BOB: &str = "00000000-0000-4000-8000-000000000003";
const PACK: &str = "00000000-0000-4000-8000-000000000004";
const CAROL: &str = "00000000-0000-4000-8000-0000000000c0";
const DAVE: &str = "00000000-0000-4000-8000-0000000000d0";

fn token_with(user: &str, amr: &str) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-key".into());
    jsonwebtoken::encode(
        &header,
        &json!({"sub":user,"exp":chrono::Utc::now().timestamp()+3600,"iss":"https://test-only.supabase.co/auth/v1","aud":"authenticated","role":"authenticated","email":"test@example.invalid","amr":amr}),
        &EncodingKey::from_rsa_pem(include_bytes!("../tests/fixtures/test-only-rsa.pem")).unwrap(),
    )
    .unwrap()
}
fn token(user: &str) -> String {
    token_with(user, "pwd")
}

async fn call(s: &AppState, method: &str, path: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path).header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let response = router(s.clone())
        .oneshot(builder.body(if body.is_null() { Body::empty() } else { Body::from(body.to_string()) }).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Base fixture plus four staff accounts: Alice administrator, Bob support,
/// Carol content manager, Dave viewer. All active.
async fn staff_setup() -> (tempfile::TempDir, AppState) {
    let (dir, s) = crate::security_tests::setup().await;
    for id in [CAROL, DAVE] {
        sqlx::query("INSERT INTO users(id,email,created_at) VALUES($1,'staff@example.invalid',0)").bind(id).execute(&s.db).await.unwrap();
        sqlx::query("INSERT INTO wallets VALUES($1,0)").bind(id).execute(&s.db).await.unwrap();
    }
    for (id, role) in [(ALICE, "administrator"), (BOB, "support"), (CAROL, "content_manager"), (DAVE, "viewer")] {
        sqlx::query("UPDATE users SET status='active' WHERE id=$1").bind(id).execute(&s.db).await.unwrap();
        sqlx::query("INSERT INTO admin_members(user_id,role,created_by,created_at,updated_at) VALUES($1,$2,$3,0,0)")
            .bind(id).bind(role).bind(OWNER).execute(&s.db).await.unwrap();
    }
    (dir, s)
}

const CUSTOMER: &str = "00000000-0000-4000-8000-0000000000e0";
async fn add_customer(s: &AppState) {
    sqlx::query("INSERT INTO users(id,email,status,created_at) VALUES($1,'customer@example.invalid','active',0)").bind(CUSTOMER).execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO wallets VALUES($1,0)").bind(CUSTOMER).execute(&s.db).await.unwrap();
}

#[tokio::test]
async fn role_matrix_is_enforced_on_the_server() {
    let (_dir, s) = staff_setup().await;
    add_customer(&s).await;
    let pack_action = format!("/v1/admin/pack-management/{PACK}");
    let hide = json!({"action":"hide","reason":"Hiding for a role test"});
    // Everyone on staff can read the console.
    for user in [OWNER, ALICE, BOB, CAROL, DAVE] {
        assert_eq!(call(&s, "GET", "/v1/admin/dashboard", Some(&token(user)), Value::Null).await.0, StatusCode::OK, "{user}");
    }
    // A signed-in customer is not staff.
    assert_eq!(call(&s, "GET", "/v1/admin/dashboard", Some(&token(CUSTOMER)), Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "GET", "/v1/admin/me", Some(&token(CUSTOMER)), Value::Null).await.0, StatusCode::FORBIDDEN);
    // Catalog writes: owner, administrator, content manager.
    assert_eq!(call(&s, "POST", &pack_action, Some(&token(DAVE)), hide.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "POST", &pack_action, Some(&token(BOB)), hide.clone()).await.0, StatusCode::FORBIDDEN);
    assert_ne!(call(&s, "POST", &pack_action, Some(&token(CAROL)), hide.clone()).await.0, StatusCode::FORBIDDEN);
    // Customer accounts: support yes, content manager and viewer no.
    assert_eq!(call(&s, "GET", "/v1/admin/users", Some(&token(CAROL)), Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "GET", "/v1/admin/users", Some(&token(DAVE)), Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "GET", "/v1/admin/users", Some(&token(BOB)), Value::Null).await.0, StatusCode::OK);
    let suspend = json!({"status":"suspended","reason":"Support suspended this account"});
    assert_eq!(call(&s, "PUT", &format!("/v1/admin/users/{CUSTOMER}/status"), Some(&token(BOB)), suspend).await.0, StatusCode::OK);
    // Audit: support reads, viewer does not.
    assert_eq!(call(&s, "GET", "/v1/admin/audit", Some(&token(DAVE)), Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "GET", "/v1/admin/audit", Some(&token(BOB)), Value::Null).await.0, StatusCode::OK);
    // A suspended staff member loses access even with a role row.
    sqlx::query("UPDATE users SET status='pending' WHERE id=$1").bind(DAVE).execute(&s.db).await.unwrap();
    assert_eq!(call(&s, "GET", "/v1/admin/dashboard", Some(&token(DAVE)), Value::Null).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn me_reports_role_permissions_and_mfa() {
    let (_dir, s) = staff_setup().await;
    let (status, me) = call(&s, "GET", "/v1/admin/me", Some(&token(OWNER)), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["role"], "owner");
    assert_eq!(me["permissions"].as_array().unwrap().len(), rbac::Perm::ALL.len());
    assert_eq!(me["mfa"], json!({"enabled":false,"verified":false}));
    let (_, viewer) = call(&s, "GET", "/v1/admin/me", Some(&token(DAVE)), Value::Null).await;
    assert_eq!(viewer["role"], "viewer");
    assert!(!viewer["permissions"].as_array().unwrap().contains(&json!("catalog.write")));
}

#[tokio::test]
async fn only_an_mfa_verified_owner_manages_staff_roles() {
    let (_dir, s) = staff_setup().await;
    add_customer(&s).await;
    let body = json!({"role":"viewer","reason":"New team member joins"});
    let path = format!("/v1/admin/members/{CUSTOMER}");
    let (status, error) = call(&s, "PUT", &path, Some(&token(OWNER)), body.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(error["code"], "MFA_REQUIRED");
    // An administrator with MFA still cannot grant roles.
    assert_eq!(call(&s, "PUT", &path, Some(&token_with(ALICE, "mfa")), body.clone()).await.0, StatusCode::FORBIDDEN);
    let (status, _) = call(&s, "PUT", &path, Some(&token_with(OWNER, "mfa")), body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(call(&s, "GET", "/v1/admin/dashboard", Some(&token(CUSTOMER)), Value::Null).await.0, StatusCode::OK);
    // The Owner role is never assignable and the Owner's role never changes.
    let owner_role = json!({"role":"owner","reason":"Trying to add an owner"});
    assert_eq!(call(&s, "PUT", &path, Some(&token_with(OWNER, "mfa")), owner_role).await.0, StatusCode::BAD_REQUEST);
    let demote = json!({"role":"viewer","reason":"Trying to demote owner"});
    assert_eq!(call(&s, "PUT", &format!("/v1/admin/members/{OWNER}"), Some(&token_with(OWNER, "mfa")), demote).await.0, StatusCode::BAD_REQUEST);
    // Removing the role ends access and is audited.
    let remove = json!({"reason":"Team member has left"});
    assert_eq!(call(&s, "POST", &format!("{path}/remove"), Some(&token_with(OWNER, "mfa")), remove).await.0, StatusCode::OK);
    assert_eq!(call(&s, "GET", "/v1/admin/dashboard", Some(&token(CUSTOMER)), Value::Null).await.0, StatusCode::FORBIDDEN);
    let (_, audit) = call(&s, "GET", "/v1/admin/audit?action=staff.", Some(&token(OWNER)), Value::Null).await;
    let mut actions: Vec<_> = audit["events"].as_array().unwrap().iter().map(|e| e["action"].as_str().unwrap().to_owned()).collect();
    actions.sort();
    assert_eq!(actions, vec!["staff.remove", "staff.role"]);
}

async fn add_session(s: &AppState, user: &str, refresh: &str, client: &str) -> String {
    let hash = crate::vps_auth::hash(refresh);
    sqlx::query("INSERT INTO login_sessions(token_hash,user_id,expires_at,client_kind,user_agent,ip_hash,created_at,last_seen_at) VALUES($1,$2,$3,$4,'Test','',0,0)")
        .bind(&hash).bind(user).bind(chrono::Utc::now().timestamp() + 3600).bind(client).execute(&s.db).await.unwrap();
    hash[..16].to_owned()
}

#[tokio::test]
async fn sessions_list_and_revoke_follow_account_rules() {
    let (_dir, s) = staff_setup().await;
    add_customer(&s).await;
    let customer_sid = add_session(&s, CUSTOMER, &"a".repeat(64), "desktop").await;
    let staff_sid = add_session(&s, ALICE, &"b".repeat(64), "admin-web").await;
    let owner_sid = add_session(&s, OWNER, &"c".repeat(64), "desktop").await;
    // Viewers see only their own sessions.
    assert_eq!(call(&s, "GET", "/v1/admin/sessions", Some(&token(DAVE)), Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "GET", &format!("/v1/admin/sessions?user={DAVE}"), Some(&token(DAVE)), Value::Null).await.0, StatusCode::OK);
    let (status, all) = call(&s, "GET", "/v1/admin/sessions", Some(&token(BOB)), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(all["sessions"].as_array().unwrap().len(), 3);
    let why = json!({"reason":"Lost device reported"});
    // Support ends a customer session, but not a staff member's or the Owner's.
    assert_eq!(call(&s, "POST", &format!("/v1/admin/sessions/{customer_sid}/revoke"), Some(&token(BOB)), why.clone()).await.0, StatusCode::OK);
    assert_eq!(call(&s, "POST", &format!("/v1/admin/sessions/{staff_sid}/revoke"), Some(&token(BOB)), why.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "POST", &format!("/v1/admin/sessions/{owner_sid}/revoke"), Some(&token_with(ALICE, "mfa")), why.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "POST", &format!("/v1/admin/users/{OWNER}/logout-all"), Some(&token_with(ALICE, "mfa")), why.clone()).await.0, StatusCode::FORBIDDEN);
    // Staff end their own sessions freely.
    assert_eq!(call(&s, "POST", &format!("/v1/admin/users/{ALICE}/logout-all"), Some(&token(ALICE)), why).await.0, StatusCode::OK);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM login_sessions").fetch_one(&s.db).await.unwrap();
    assert_eq!(left, 1, "only the Owner's session remains");
}

#[tokio::test]
async fn audit_log_is_append_only_filterable_and_exportable() {
    let (_dir, s) = staff_setup().await;
    let mut tx = s.db.begin().await.unwrap();
    for i in 0..5 {
        crate::admin::audit(&mut tx, OWNER, &format!("test.action{i}"), "t", json!({"clientSecret":"never"}), json!({"n":i}), "Testing audit pages").await.unwrap();
    }
    tx.commit().await.unwrap();
    assert!(sqlx::query("UPDATE audit_log SET reason='x'").execute(&s.db).await.is_err());
    assert!(sqlx::query("DELETE FROM audit_log").execute(&s.db).await.is_err());
    let (status, page) = call(&s, "GET", "/v1/admin/audit?action=test.&limit=2", Some(&token(OWNER)), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["events"].as_array().unwrap().len(), 2);
    assert_eq!(page["events"][0]["before"]["clientSecret"], "[redacted]");
    let mut seen = 2;
    let mut cursor = page["nextCursor"].as_str().unwrap().to_owned();
    loop {
        let (_, next) = call(&s, "GET", &format!("/v1/admin/audit?action=test.&limit=2&cursor={cursor}"), Some(&token(OWNER)), Value::Null).await;
        seen += next["events"].as_array().unwrap().len();
        match next["nextCursor"].as_str() {
            Some(c) => cursor = c.to_owned(),
            None => break,
        }
    }
    assert_eq!(seen, 5);
    // Export needs audit.export: support may read but not export.
    let response = router(s.clone())
        .oneshot(Request::get("/v1/admin/audit/export.csv?action=test.").header("authorization", format!("Bearer {}", token(BOB))).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = router(s.clone())
        .oneshot(Request::get("/v1/admin/audit/export.csv?action=test.").header("authorization", format!("Bearer {}", token(ALICE))).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let csv = String::from_utf8(response.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert_eq!(csv.lines().count(), 6);
    assert!(!csv.contains("never"));
}

#[tokio::test]
async fn mfa_enrolment_verifies_the_session_and_unlocks_sensitive_permissions() {
    let (_dir, mut s) = staff_setup().await;
    std::sync::Arc::make_mut(&mut s.config).vps_auth = Some(crate::config::VpsAuth {
        client_id: "test".into(),
        client_secret: "test".into(),
        signing_key: [7; 32],
        loopback_callback: false,
    });
    let refresh = "d".repeat(64);
    add_session(&s, OWNER, &refresh, "admin-web").await;
    let (status, setup) = call(&s, "POST", "/v1/admin/mfa/setup", Some(&token(OWNER)), json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let secret = crate::admin::base32_decode(setup["secret"].as_str().unwrap()).unwrap();
    assert!(setup["otpauthUri"].as_str().unwrap().starts_with("otpauth://totp/"));
    let bad = json!({"code":"000000","refreshToken":refresh});
    assert_eq!(call(&s, "POST", "/v1/admin/mfa/verify", Some(&token(OWNER)), bad).await.0, StatusCode::UNAUTHORIZED);
    let code = format!("{:06}", crate::admin::totp(&secret, chrono::Utc::now().timestamp() / 30));
    let (status, verified) = call(&s, "POST", "/v1/admin/mfa/verify", Some(&token(OWNER)), json!({"code":code,"refreshToken":refresh})).await;
    assert_eq!(status, StatusCode::OK, "{verified}");
    assert_eq!(verified["recoveryCodes"].as_array().unwrap().len(), 8);
    // The rotated access token carries amr=mfa and the old refresh token is gone.
    let access = verified["tokens"]["access_token"].as_str().unwrap();
    let claims: Value = serde_json::from_slice(&base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, access.split('.').nth(1).unwrap()).unwrap()).unwrap();
    assert_eq!(claims["amr"], "mfa");
    let old: i64 = sqlx::query_scalar("SELECT count(*) FROM login_sessions WHERE token_hash=$1").bind(crate::vps_auth::hash(&refresh)).fetch_one(&s.db).await.unwrap();
    assert_eq!(old, 0);
    // Replaying the same code fails; setup is refused once MFA is on.
    let new_refresh = verified["tokens"]["refresh_token"].as_str().unwrap();
    assert_eq!(call(&s, "POST", "/v1/admin/mfa/verify", Some(&token(OWNER)), json!({"code":code,"refreshToken":new_refresh})).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&s, "POST", "/v1/admin/mfa/setup", Some(&token(OWNER)), json!({})).await.0, StatusCode::CONFLICT);
    // A recovery code works once.
    let recovery = verified["recoveryCodes"][0].as_str().unwrap();
    assert_eq!(call(&s, "POST", "/v1/admin/mfa/verify", Some(&token(OWNER)), json!({"code":recovery,"refreshToken":new_refresh})).await.0, StatusCode::OK);
    let events: i64 = sqlx::query_scalar("SELECT count(*) FROM auth_events WHERE kind='mfa'").fetch_one(&s.db).await.unwrap();
    assert_eq!(events, 4);
}

#[tokio::test]
async fn web_sign_in_accepts_only_the_exact_admin_callback() {
    let (_dir, s) = crate::security_tests::setup().await;
    assert!(crate::vps_auth::redirect_target_for_tests(&s, "http://127.0.0.1:3100/api/auth/callback").unwrap() == "admin-web");
    for bad in [
        "http://127.0.0.1:3100/api/auth/callback?x=1",
        "http://127.0.0.1:3100/api/auth/callback/",
        "https://evil.example/api/auth/callback",
        "http://127.0.0.1:3101/api/auth/callback",
    ] {
        assert!(crate::vps_auth::redirect_target_for_tests(&s, bad).is_err(), "{bad}");
    }
    let desktop = format!("http://127.0.0.1:53111/auth/callback/{}", "a".repeat(32));
    assert_eq!(crate::vps_auth::redirect_target_for_tests(&s, &desktop).unwrap(), "desktop");
}

// ------------------------------------------------------------ realtime (Phase 2)

async fn audit_once(s: &AppState, action: &str, target: &str) {
    let mut tx = s.db.begin().await.unwrap();
    crate::admin::audit(&mut tx, OWNER, action, target, json!({}), json!({}), "Realtime test write").await.unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn every_audit_write_becomes_ordered_permissioned_events() {
    let (_dir, s) = staff_setup().await;
    audit_once(&s, "account.status", CUSTOMER).await;
    audit_once(&s, "staff.role", DAVE).await;
    audit_once(&s, "pack.metadata", PACK).await;
    let (_, owner) = call(&s, "GET", "/v1/admin/events?since=0", Some(&token(OWNER)), Value::Null).await;
    let kinds: Vec<_> = owner["events"].as_array().unwrap().iter().map(|e| e["type"].as_str().unwrap().to_owned()).collect();
    assert_eq!(kinds, vec!["audit.created", "user.updated", "audit.created", "staff.updated", "audit.created", "pack.updated"]);
    let ids: Vec<i64> = owner["events"].as_array().unwrap().iter().map(|e| e["id"].as_i64().unwrap()).collect();
    assert!(ids.windows(2).all(|w| w[1] == w[0] + 1), "ids are gapless and ordered: {ids:?}");
    // A viewer sees only what admin.read covers.
    let (_, viewer) = call(&s, "GET", "/v1/admin/events?since=0", Some(&token(DAVE)), Value::Null).await;
    let kinds: Vec<_> = viewer["events"].as_array().unwrap().iter().map(|e| e["type"].as_str().unwrap().to_owned()).collect();
    assert_eq!(kinds, vec!["pack.updated"]);
    assert_eq!(viewer["lastId"], owner["lastId"]);
    // Gone past retention: the client must resync.
    sqlx::query("DELETE FROM admin_events WHERE id<=2").execute(&s.db).await.unwrap();
    let (_, gap) = call(&s, "GET", "/v1/admin/events?since=0", Some(&token(OWNER)), Value::Null).await;
    assert_eq!(gap["resync"], true);
}

async fn read_sse(s: &AppState, last_event_id: Option<&str>, frames: usize) -> Vec<String> {
    let mut builder = Request::get("/v1/admin/stream").header("authorization", format!("Bearer {}", token(OWNER)));
    if let Some(id) = last_event_id {
        builder = builder.header("last-event-id", id);
    }
    let response = router(s.clone()).oneshot(builder.body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    let mut body = response.into_body();
    let mut text = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while text.matches("\n\n").count() < frames {
        let frame = tokio::time::timeout_at(deadline, body.frame()).await.expect("SSE frames in time").unwrap().unwrap();
        if let Ok(data) = frame.into_data() {
            text.push_str(&String::from_utf8_lossy(&data));
        }
    }
    text.split("\n\n").filter(|f| !f.is_empty()).map(str::to_owned).collect()
}

#[tokio::test]
async fn stream_replays_after_last_event_id_then_goes_live() {
    let (_dir, s) = staff_setup().await;
    audit_once(&s, "pack.metadata", PACK).await; // ids 1,2
    audit_once(&s, "artist.save", "melodic").await; // ids 3,4
    // Fresh connection: hello carries the head id.
    let hello = read_sse(&s, None, 1).await;
    assert!(hello[0].contains("event: hello") && hello[0].contains("id: 4"), "{hello:?}");
    // Reconnect after id 2: replay 3 and 4 exactly once, in order.
    let frames = read_sse(&s, Some("2"), 3).await;
    assert!(frames[0].contains("event: ready"), "{frames:?}");
    assert!(frames[1].contains("id: 3") && frames[1].contains("event: audit.created"), "{frames:?}");
    assert!(frames[2].contains("id: 4") && frames[2].contains("event: artist.updated"), "{frames:?}");
    // Unknown future id (restored database): resync.
    let frames = read_sse(&s, Some("99"), 1).await;
    assert!(frames[0].contains("event: resync"), "{frames:?}");
    // Live delivery through the shared poller.
    let live = {
        let s2 = s.clone();
        tokio::spawn(async move { read_sse(&s2, Some("4"), 3).await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    audit_once(&s, "pack.delete", PACK).await;
    let frames = live.await.unwrap();
    assert!(frames[1].contains("id: 5") && frames[2].contains("id: 6"), "{frames:?}");
}

#[tokio::test]
async fn system_status_needs_fresh_heartbeats() {
    let (_dir, s) = staff_setup().await;
    let (status, system) = call(&s, "GET", "/v1/admin/system", Some(&token(DAVE)), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    // No heartbeat yet: the expected API service is unknown, so the whole system is too.
    assert_eq!(system["services"][0]["name"], "api");
    assert_eq!(system["services"][0]["status"], "unknown");
    assert_eq!(system["status"], "unknown");
    let fresh = crate::routes::now();
    sqlx::query("INSERT INTO service_heartbeats(service,instance,git_sha,started_at,last_beat,detail) VALUES('api','t','abc',$1,$1,'{}'),('derive-worker','t','abc',$2,$2,'{}')")
        .bind(fresh).bind(fresh - crate::monitor::OFFLINE_MS - 1).execute(&s.db).await.unwrap();
    let (_, system) = call(&s, "GET", "/v1/admin/system", Some(&token(DAVE)), Value::Null).await;
    let by_name = |name: &str| system["services"].as_array().unwrap().iter().find(|v| v["name"] == name).unwrap()["status"].clone();
    assert_eq!(by_name("api"), "operational");
    assert_eq!(by_name("derive-worker"), "offline");
    assert_eq!(system["status"], "degraded");
    assert_eq!(system["checks"][0]["status"], "operational");
    // Customers never see system state.
    add_customer(&s).await;
    assert_eq!(call(&s, "GET", "/v1/admin/system", Some(&token(CUSTOMER)), Value::Null).await.0, StatusCode::FORBIDDEN);
}

/// A pretend Docker Engine on a unix socket, recording the actions it receives.
#[cfg(unix)]
async fn fake_docker(socket: std::path::PathBuf) -> std::sync::Arc<std::sync::Mutex<Vec<String>>> {
    use axum::routing::{get, post};
    let actions = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let ids = [("aaaaaaaaaaaa1111", "api"), ("bbbbbbbbbbbb2222", "covers")];
    let list = json!(ids.iter().map(|(id, service)| json!({
        "Id": id, "Names": [format!("/samplevault-owner-{service}-1")], "Image": "ghcr.io/devskb666/r9-cloud-server:abc", "ImageID": "sha256:1",
        "State": "running", "Status": "Up 5 minutes",
        "Labels": {"com.docker.compose.project": "samplevault-owner", "com.docker.compose.service": service, "token": "hunter2-secret"}
    })).collect::<Vec<_>>());
    let recorded = actions.clone();
    let app = axum::Router::new()
        .route("/v1.47/containers/json", get(move || { let list = list.clone(); async move { axum::Json(list) } }))
        .route("/v1.47/containers/{id}/json", get(|| async {
            axum::Json(json!({"RestartCount": 0, "State": {"Running": true, "StartedAt": "2026-12-07T10:00:00Z"}, "HostConfig": {"Memory": 1073741824i64, "NanoCpus": 1000000000i64}, "Config": {"Env": ["DATABASE_URL=postgres://u:hunter2-secret@db/r9"]}}))
        }))
        .route("/v1.47/containers/{id}/stats", get(|| async {
            axum::Json(json!({"cpu_stats": {"cpu_usage": {"total_usage": 1000}}, "memory_stats": {"usage": 2048, "stats": {"inactive_file": 0}}, "networks": {"eth0": {"rx_bytes": 10, "tx_bytes": 20}}}))
        }))
        .route("/v1.47/images/json", get(|| async { axum::Json(json!([])) }))
        .route("/v1.47/system/df", get(|| async { axum::Json(json!({})) }))
        .route("/v1.47/containers/{id}/{action}", post(move |axum::extract::Path((id, action)): axum::extract::Path<(String, String)>| {
            let recorded = recorded.clone();
            async move {
                recorded.lock().unwrap().push(format!("{action} {id}"));
                StatusCode::NO_CONTENT
            }
        }));
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    actions
}

#[cfg(unix)]
#[tokio::test]
async fn the_server_page_controls_containers_only_through_the_signed_agent() {
    let (dir, s) = staff_setup().await;
    let run = dir.path().join("agent");
    std::fs::create_dir_all(&run).unwrap();
    std::env::set_var("R9_AGENT_DIR", &run);
    std::env::set_var("DOCKER_SOCKET", dir.path().join("docker.sock"));
    std::env::set_var("HOST_CGROUP", dir.path().join("no-cgroup"));
    let actions = fake_docker(dir.path().join("docker.sock")).await;
    tokio::spawn(crate::host_agent::run());
    let mut snapshot = Value::Null;
    for _ in 0..50 {
        if let Ok(v) = crate::host_agent::call("GET", "/snapshot").await {
            if v["containers"].as_array().is_some_and(|c| c.len() == 2) {
                snapshot = v;
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(snapshot["containers"][0]["service"], "api", "{snapshot}");
    assert!(!snapshot.to_string().contains("hunter2"), "no environment or labels leave the agent");

    // Unsigned, mis-signed and replayed requests are refused by the agent itself.
    let socket = run.join("agent.sock");
    let unsigned = crate::host_agent::unix_request(&socket, "GET", "/snapshot", &[], 1 << 20, std::time::Duration::from_secs(5)).await.unwrap();
    assert_eq!(unsigned.0, 401);
    let key = std::fs::read_to_string(run.join("key")).unwrap();
    let time = chrono::Utc::now().timestamp_millis();
    let nonce = "0123456789abcdef0123";
    let signed = vec![("x-r9-time", time.to_string()), ("x-r9-nonce", nonce.to_owned()), ("x-r9-sign", crate::host_agent::sign(key.trim().as_bytes(), "GET", "/snapshot", time, nonce))];
    assert_eq!(crate::host_agent::unix_request(&socket, "GET", "/snapshot", &signed, 1 << 20, std::time::Duration::from_secs(5)).await.unwrap().0, 200);
    assert_eq!(crate::host_agent::unix_request(&socket, "GET", "/snapshot", &signed, 1 << 20, std::time::Duration::from_secs(5)).await.unwrap().0, 401, "a replay");
    let wrong = vec![("x-r9-time", time.to_string()), ("x-r9-nonce", "abcdefabcdefabcdef".to_owned()), ("x-r9-sign", crate::host_agent::sign(key.trim().as_bytes(), "POST", "/containers/bbbbbbbbbbbb/stop", time, "abcdefabcdefabcdef"))];
    assert_eq!(crate::host_agent::unix_request(&socket, "POST", "/containers/bbbbbbbbbbbb/restart", &wrong, 1 << 20, std::time::Duration::from_secs(5)).await.unwrap().0, 401, "signed for another action");

    // Every staff member sees the page; nothing secret reaches it.
    crate::server_ops::tick(&s, false).await;
    let (status, page) = call(&s, "GET", "/v1/admin/server", Some(&token(DAVE)), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!((page["agent"]["connected"].as_bool(), page["snapshot"]["containers"].as_array().map(Vec::len)), (Some(true), Some(2)), "{page}");
    assert!(!page.to_string().contains("hunter2"));

    // Only the Owner, with a second factor and a reason, acts on containers.
    let restart = "/v1/admin/server/containers/bbbbbbbbbbbb/restart";
    let why = json!({"reason": "Covers worker is stuck on a pack"});
    assert_eq!(call(&s, "POST", restart, Some(&token_with(ALICE, "mfa")), why.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "POST", restart, Some(&token(OWNER)), why.clone()).await.0, StatusCode::FORBIDDEN, "no second factor");
    let owner = token_with(OWNER, "mfa");
    assert_eq!(call(&s, "POST", restart, Some(&owner), json!({"reason": "stuck"})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&s, "POST", "/v1/admin/server/containers/aaaaaaaaaaaa/stop", Some(&owner), why.clone()).await.0, StatusCode::CONFLICT, "stopping the API would lock the Owner out");
    assert_eq!(call(&s, "POST", "/v1/admin/server/containers/aaaaaaaaaaaa/restart", Some(&owner), why.clone()).await.0, StatusCode::PRECONDITION_REQUIRED, "critical: type the name");
    assert_eq!(call(&s, "POST", "/v1/admin/server/containers/bbbbbbbbbbbb/exec", Some(&owner), why.clone()).await.0, StatusCode::BAD_REQUEST);
    let (status, body) = call(&s, "POST", restart, Some(&owner), why.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(call(&s, "POST", restart, Some(&owner), why).await.0, StatusCode::TOO_MANY_REQUESTS);
    let confirmed = json!({"reason": "Deploying a config change", "confirm": "api"});
    assert_eq!(call(&s, "POST", "/v1/admin/server/containers/aaaaaaaaaaaa/restart", Some(&owner), confirmed).await.0, StatusCode::OK);
    assert_eq!(*actions.lock().unwrap(), ["restart bbbbbbbbbbbb", "restart aaaaaaaaaaaa"]);
    let audited: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='server.container.restart'").fetch_one(&s.db).await.unwrap();
    assert_eq!(audited, 2);

    // The Cloudflare token is checked, sealed and never shown back.
    let cf = json!({"token": "abcdefghijklmnopqrstuvwxyz0123456789-_AB", "zoneId": "0123456789abcdef0123456789abcdef"});
    assert_eq!(call(&s, "PUT", "/v1/admin/connections/cloudflare", Some(&token(DAVE)), cf.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "PUT", "/v1/admin/connections/cloudflare", Some(&token(ALICE)), json!({"token": "x", "zoneId": "y"})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&s, "PUT", "/v1/admin/connections/cloudflare", Some(&token(ALICE)), cf).await.0, StatusCode::OK);
    let sealed = std::fs::read_to_string(s.config.cloud_data_dir.join("cloudflare.sealed")).unwrap();
    assert!(!sealed.contains("abcdefghijklmnop"));
    let (_, page) = call(&s, "GET", "/v1/admin/server", Some(&token(DAVE)), Value::Null).await;
    assert_eq!(page["cloudflare"]["configured"], true);
    assert!(!page.to_string().contains("abcdefghijklmnop"));
}
