//! Entirely local tests. The RSA fixture is deliberately public and is never a deployment key.
use super::*;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::{json, Value};
use sqlx::Row;
use tower::ServiceExt;
const OWNER: &str = "00000000-0000-4000-8000-000000000001";
const ALICE: &str = "00000000-0000-4000-8000-000000000002";
const BOB: &str = "00000000-0000-4000-8000-000000000003";
const PACK: &str = "00000000-0000-4000-8000-000000000004";
const SOUND: &str = "00000000-0000-4000-8000-000000000005";
/// SQLite by default. With `R9_TEST_PG_ADMIN_URL=postgres://<superuser>@host/postgres`
/// (a throwaway server only) each test gets its own fresh PostgreSQL database instead.
/// Meant for `admin_tests` and `admin_module_tests`; several older tests in this file use
/// SQLite-only SQL (printf, SQLite trigger syntax) and the SQLite source catalog, and
/// only run against SQLite.
async fn test_database_url(dir: &std::path::Path) -> String {
    let Ok(admin) = r9_cloud_library::env::var("TEST_PG_ADMIN_URL") else {
        return format!("sqlite://{}?mode=rwc", dir.join("test.sqlite").display());
    };
    let name = format!("svtest_{}", uuid::Uuid::new_v4().simple());
    sqlx::any::install_default_drivers();
    let pool = sqlx::any::AnyPoolOptions::new().max_connections(1).connect(&admin).await.unwrap();
    sqlx::query(&format!("CREATE DATABASE {name}")).execute(&pool).await.unwrap();
    pool.close().await;
    let (base, _) = admin.rsplit_once('/').unwrap();
    format!("{base}/{name}")
}

pub(crate) async fn setup() -> (tempfile::TempDir, AppState) {
    let dir = tempfile::tempdir().unwrap();
    let database_url = test_database_url(dir.path()).await;
    let cfg = Config {
        full_stream_enabled:false,
        owner_pilot: false,
        owner_only: false,
        pilot_owner_email: String::new(),
        media_public_url:"https://cloud.r9clubradio.com".into(),
        supabase_public_key: String::new(),
        supabase_secret_key: String::new(),
        vps_auth: None,
        google_redirect_uri: "http://127.0.0.1:8787/v1/oauth/google/callback".into(),
        google_client_id: String::new(),
        google_client_secret: String::new(),
        google_refresh_token: String::new(),
        cloud_data_dir: dir.path().join("cloud"),
        public_api_url: "http://127.0.0.1:8787".into(),
        bind: "127.0.0.1:0".parse().unwrap(),
        database_url,
        supabase_url: "https://test-only.supabase.co".into(),
        owner_user_id: OWNER.into(),
        stripe_secret_key: String::new(),
        stripe_webhook_secret: String::new(),
        checkout_return_url: "http://127.0.0.1:8787/checkout/return".into(),
        preview_r2_account_id: String::new(),
        preview_r2_bucket: String::new(),
        preview_r2_access_key: String::new(),
        preview_r2_secret_key: String::new(),
        preview_public_url: String::new(),
        r2_account_id: "test-account".into(),
        r2_bucket: "test-bucket".into(),
        r2_cache_bucket:"samplevault-media-cache".into(),
        r2_cache_private_verified:false,
        r2_cache_access_key:"test-only".into(),
        r2_cache_secret_key:"test-only".into(),
        r2_access_key: "test-only".into(),
        r2_secret_key: "test-only".into(),
        allowed_origins: vec!["tauri://localhost".into()],
        billing_enabled: false,
        admin_web_callback_url: "http://127.0.0.1:3100/api/auth/callback".into(),
    };
    let state = AppState::new(cfg).await.unwrap();
    state
        .verifier
        .set_test_keys(serde_json::from_str(include_str!("../tests/fixtures/jwks.json")).unwrap())
        .await;
    for id in [OWNER, ALICE, BOB] {
        sqlx::query("INSERT INTO users(id,email,created_at) VALUES($1,'test@example.invalid',0)")
            .bind(id)
            .execute(&state.db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO wallets VALUES($1,5)")
            .bind(id)
            .execute(&state.db)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,'Original test pack','published',0)").bind(PACK).execute(&state.db).await.unwrap();
    sqlx::query("INSERT INTO samples(id,pack_id,name,filename,status,rights_accepted,object_key,preview_key,created_at,duration) VALUES($1,$2,'Original test sound','test.wav','published',1,'originals/test.wav','previews/test.wav',0,1.0)").bind(SOUND).bind(PACK).execute(&state.db).await.unwrap();
    (dir, state)
}
fn token(user: &str, aal: &str) -> String {
    token_claims(
        json!({"sub":user,"exp":chrono::Utc::now().timestamp()+3600,"iss":"https://test-only.supabase.co/auth/v1","aud":"authenticated","role":"authenticated","aal":aal,"email":"test@example.invalid"}),
    )
}
fn token_claims(claims: Value) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-key".into());
    jsonwebtoken::encode(
        &header,
        &claims,
        &EncodingKey::from_rsa_pem(include_bytes!("../tests/fixtures/test-only-rsa.pem")).unwrap(),
    )
    .unwrap()
}
async fn request(
    state: &AppState,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let response = router(state.clone())
        .oneshot(
            builder
                .body(if body.is_null() {
                    Body::empty()
                } else {
                    Body::from(body.to_string())
                })
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let data = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&data).unwrap_or(Value::Null))
}
#[tokio::test]
async fn auth_bootstrap_exposes_only_public_configuration() {
    let (_dir, s) = setup().await;
    let (status, config) = request(&s, "GET", "/v1/auth/config", None, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        config,
        json!({"supabaseUrl":s.config.supabase_url,"publicKey":s.config.supabase_public_key})
    );
    assert_eq!(config.as_object().unwrap().len(), 2);
}
#[tokio::test]
async fn admin_role_is_assigned_by_server_without_a_separate_mfa_gate() {
    let (_dir, s) = setup().await;
    assert_eq!(
        request(&s, "GET", "/v1/admin/dashboard", None, Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &s,
            "GET",
            "/v1/admin/dashboard",
            Some(&token(ALICE, "aal2")),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let allowed = request(
        &s,
        "GET",
        "/v1/admin/dashboard",
        Some(&token(OWNER, "aal1")),
        Value::Null,
    )
    .await;
    assert_eq!(allowed.0, StatusCode::OK);
    for (identity, role) in [(OWNER, "owner"), (ALICE, "customer")] {
        let me = request(
            &s,
            "GET",
            "/v1/me",
            Some(&token(identity, "aal1")),
            Value::Null,
        )
        .await;
        assert_eq!(me.0, StatusCode::OK);
        assert_eq!(me.1["role"], role);
    }
    assert_eq!(
        request(
            &s,
            "GET",
            "/v1/admin/dashboard",
            Some(&token(OWNER, "aal2")),
            Value::Null
        )
        .await
        .0,
        StatusCode::OK
    );
    // A customer cannot turn a user-controlled JWT metadata field into an Owner role.
    let forged_metadata = token_claims(
        json!({"sub":ALICE,"exp":chrono::Utc::now().timestamp()+3600,"iss":"https://test-only.supabase.co/auth/v1","aud":"authenticated","role":"authenticated","aal":"aal2","user_metadata":{"role":"owner","isOwner":true}}),
    );
    assert_eq!(
        request(
            &s,
            "GET",
            "/v1/admin/users",
            Some(&forged_metadata),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}
#[tokio::test]
async fn invalid_tokens_and_suspended_accounts_cannot_access_data() {
    let (_dir, s) = setup().await;
    for (field, value) in [
        ("exp", json!(1)),
        ("aud", json!("different-app")),
        ("iss", json!("https://untrusted.example/auth/v1")),
        ("role", json!("anon")),
    ] {
        let mut c = json!({"sub":ALICE,"exp":chrono::Utc::now().timestamp()+3600,"iss":"https://test-only.supabase.co/auth/v1","aud":"authenticated","role":"authenticated"});
        c[field] = value;
        assert_eq!(
            request(&s, "GET", "/v1/me", Some(&token_claims(c)), Value::Null)
                .await
                .0,
            StatusCode::UNAUTHORIZED,
            "{field}"
        );
    }
    let mut tampered = token(ALICE, "aal1");
    let last = tampered.pop().unwrap();
    tampered.push(if last == 'a' { 'b' } else { 'a' });
    assert_eq!(
        request(&s, "GET", "/v1/me", Some(&tampered), Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    sqlx::query("UPDATE users SET status='suspended' WHERE id=$1")
        .bind(ALICE)
        .execute(&s.db)
        .await
        .unwrap();
    assert_eq!(
        request(
            &s,
            "GET",
            "/v1/me",
            Some(&token(ALICE, "aal1")),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}
#[tokio::test]
async fn collections_and_downloads_are_scoped_to_the_authenticated_account() {
    let (_dir, s) = setup().await;
    let alice = token(ALICE, "aal1");
    let bob = token(BOB, "aal1");
    let created = request(
        &s,
        "POST",
        "/v1/collections",
        Some(&alice),
        json!({"name":"Alice's private collection"}),
    )
    .await;
    assert_eq!(created.0, StatusCode::OK);
    let id = created.1["id"].as_str().unwrap();
    assert_eq!(
        request(
            &s,
            "POST",
            &format!("/v1/collections/{id}/samples"),
            Some(&bob),
            json!({"sampleId":SOUND})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(&s, "GET", "/v1/collections", Some(&bob), Value::Null)
            .await
            .1["collections"],
        json!([])
    );
    assert_eq!(
        request(
            &s,
            "POST",
            &format!("/v1/downloads/{SOUND}"),
            Some(&bob),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    routes::redeem_sample(&s, ALICE, SOUND).await.unwrap();
    let allowed = request(
        &s,
        "POST",
        &format!("/v1/downloads/{SOUND}"),
        Some(&alice),
        Value::Null,
    )
    .await;
    assert_eq!(allowed.0, StatusCode::OK);
    assert!(allowed.1["url"]
        .as_str()
        .unwrap()
        .contains("X-Amz-Signature"));
    assert_eq!(
        request(
            &s,
            "POST",
            &format!("/v1/downloads/{SOUND}"),
            Some(&bob),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}
#[tokio::test]
async fn concurrent_credit_redemption_charges_exactly_once() {
    let (_dir, s) = setup().await;
    let (a, b, c) = tokio::join!(
        routes::redeem_sample(&s, ALICE, SOUND),
        routes::redeem_sample(&s, ALICE, SOUND),
        routes::redeem_sample(&s, ALICE, SOUND)
    );
    assert!(a.is_ok(), "{a:?}");
    assert!(b.is_ok(), "{b:?}");
    assert!(c.is_ok(), "{c:?}");
    let balance: i64 = sqlx::query("SELECT balance FROM wallets WHERE user_id=$1")
        .bind(ALICE)
        .fetch_one(&s.db)
        .await
        .unwrap()
        .get(0);
    assert_eq!(balance, 4);
    let count: i64 = sqlx::query("SELECT count(*) FROM credits_ledger WHERE user_id=$1")
        .bind(ALICE)
        .fetch_one(&s.db)
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);
    sqlx::query("UPDATE wallets SET balance=0 WHERE user_id=$1")
        .bind(BOB)
        .execute(&s.db)
        .await
        .unwrap();
    assert_eq!(
        routes::redeem_sample(&s, BOB, SOUND).await.unwrap_err().0,
        StatusCode::CONFLICT
    );
}
#[tokio::test]
async fn admin_credit_adjustments_are_idempotent_and_audited() {
    let (_dir, s) = setup().await;
    let owner = token(OWNER, "aal2");
    let body = json!({"userId":ALICE,"delta":10,"reason":"Original creator testing credits","idempotencyKey":"manual-test-1"});
    for _ in 0..2 {
        assert_eq!(
            request(
                &s,
                "POST",
                "/v1/admin/credits/adjust",
                Some(&owner),
                body.clone()
            )
            .await
            .0,
            StatusCode::OK
        );
    }
    let row = sqlx::query("SELECT balance FROM wallets WHERE user_id=$1")
        .bind(ALICE)
        .fetch_one(&s.db)
        .await
        .unwrap();
    assert_eq!(row.get::<i64, _>(0), 15);
    let row = sqlx::query("SELECT count(*) FROM audit_log WHERE action='credits.adjusted'")
        .fetch_one(&s.db)
        .await
        .unwrap();
    assert_eq!(row.get::<i64, _>(0), 1);
    let negative = json!({"userId":ALICE,"delta":-100,"reason":"Must not allow negative balance","idempotencyKey":"negative"});
    assert_eq!(
        request(
            &s,
            "POST",
            "/v1/admin/credits/adjust",
            Some(&owner),
            negative
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request(
            &s,
            "POST",
            "/v1/admin/credits/adjust",
            Some(&token(ALICE, "aal2")),
            body
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}
#[tokio::test]
async fn payments_are_disabled_and_public_catalog_contains_no_original_urls() {
    let (_dir, s) = setup().await;
    let catalog = request(&s, "GET", "/v1/catalog", None, Value::Null).await;
    assert_eq!(catalog.0, StatusCode::OK);
    assert_eq!(catalog.1["billingEnabled"], false);
    assert!(!catalog.1.to_string().contains("object_key"));
    assert!(!catalog.1.to_string().contains("X-Amz"));
    assert_eq!(
        request(
            &s,
            "POST",
            "/v1/checkout",
            Some(&token(ALICE, "aal1")),
            json!({"kind":"pack","itemId":PACK})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &s,
            "POST",
            "/v1/webhooks/stripe",
            None,
            json!({"livemode":true})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}
#[test]
fn webhook_signatures_reject_replay_and_tampering() {
    use hmac::{Hmac, Mac};
    let body = b"{\"id\":\"evt_test\"}";
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(b"test-only").unwrap();
    mac.update(b"1000.");
    mac.update(body);
    let header = format!("t=1000,v1={}", hex::encode(mac.finalize().into_bytes()));
    assert!(billing::verify_signature("test-only", &header, body, 1000));
    assert!(!billing::verify_signature("test-only", &header, body, 1301));
    assert!(!billing::verify_signature(
        "test-only",
        &header,
        b"changed",
        1000
    ));
}

#[tokio::test]
async fn new_accounts_can_use_the_app_at_once_and_suspension_still_blocks() {
    let (_dir, s) = setup().await;
    let newcomer = "00000000-0000-4000-8000-000000000009";
    let jwt = token(newcomer, "aal1");
    let (status, me) = request(&s, "GET", "/v1/me", Some(&jwt), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    // No approval step: a new account is active from its first request.
    assert_eq!(me["accessStatus"], "active");
    let owner = token(OWNER, "aal2");
    assert_eq!(
        request(
            &s,
            "PUT",
            &format!("/v1/admin/users/{newcomer}/status"),
            Some(&owner),
            json!({"status":"suspended","reason":"Abuse report"})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(&s, "GET", "/v1/me", Some(&jwt), Value::Null).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &s,
            "POST",
            &format!("/v1/downloads/{SOUND}"),
            Some(&jwt),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        sqlx::query("SELECT count(*) AS n FROM audit_log WHERE target_id=$1")
            .bind(newcomer)
            .fetch_one(&s.db)
            .await
            .unwrap()
            .get::<i64, _>("n"),
        1
    );
}
#[tokio::test]
async fn source_management_is_owner_only() {
    let (_dir, s) = setup().await;
    for (method, path, body) in [
        ("GET", "/v1/admin/sources", Value::Null),
        (
            "POST",
            "/v1/admin/sources",
            json!({"folderUrl":"root_main","name":"Library","rightsAccepted":true}),
        ),
        (
            "PUT",
            "/v1/admin/sources/root_main",
            json!({"action":"remove"}),
        ),
    ] {
        assert_eq!(
            request(&s, method, path, None, body.clone()).await.0,
            StatusCode::UNAUTHORIZED
        );
        for (user, aal) in [(ALICE, "aal2"), (ALICE, "aal1")] {
            assert_eq!(
                request(&s, method, path, Some(&token(user, aal)), body.clone())
                    .await
                    .0,
                StatusCode::FORBIDDEN
            );
        }
    }
    assert_eq!(
        request(
            &s,
            "GET",
            "/v1/admin/sources",
            Some(&token(OWNER, "aal2")),
            Value::Null
        )
        .await
        .0,
        StatusCode::OK
    );
}
#[tokio::test]
async fn catalog_cursors_cannot_skip_events_created_in_the_same_millisecond() {
    let (_dir, s) = setup().await;
    let mut last = String::new();
    for _ in 0..205 {
        let mut tx = s.db.begin().await.unwrap();
        sources::event_tx(&mut tx, SOUND, "upsert").await.unwrap();
        tx.commit().await.unwrap();
    }
    for row in sqlx::query("SELECT id FROM catalog_events ORDER BY id")
        .fetch_all(&s.db)
        .await
        .unwrap()
    {
        let id: String = row.get("id");
        assert!(id > last);
        last = id;
    }
    // 205 events for one sound: only the newest is sent, it carries the sound's
    // current state, and the cursor lands on the last event.
    let first = request(&s, "GET", "/v1/catalog/changes", None, Value::Null)
        .await
        .1;
    assert_eq!(first["events"].as_array().unwrap().len(), 1);
    assert_eq!(first["hasMore"], false);
    assert_eq!(first["cursor"].as_str().unwrap(), last);
    // A client part-way through the old events still gets the newest one.
    let older: String = sqlx::query("SELECT id FROM catalog_events ORDER BY id LIMIT 1 OFFSET 100")
        .fetch_one(&s.db)
        .await
        .unwrap()
        .get("id");
    let next = request(&s, "GET", &format!("/v1/catalog/changes?cursor={older}"), None, Value::Null)
        .await
        .1;
    assert_eq!(next["events"].as_array().unwrap().len(), 1);
    assert_eq!(next["cursor"].as_str().unwrap(), last);
    let done = request(&s, "GET", &format!("/v1/catalog/changes?cursor={last}"), None, Value::Null)
        .await
        .1;
    assert!(done["events"].as_array().unwrap().is_empty());
    // Asked for, a page also says how many sounds are published in all.
    assert!(done["total"].is_null());
    let counted = request(&s, "GET", &format!("/v1/catalog/changes?cursor={last}&total=1"), None, Value::Null)
        .await
        .1;
    let published: i64 = sqlx::query_scalar("SELECT count(*) FROM samples s JOIN packs p ON p.id=s.pack_id WHERE s.status='published' AND p.status='published'")
        .fetch_one(&s.db).await.unwrap();
    assert_eq!(counted["total"], published);
    // A new library reads the sounds themselves, then follows the feed from there.
    let (status, all) = request(&s, "GET", "/v1/catalog/snapshot?total=1", None, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{all}");
    assert_eq!((all["cursor"].as_str().unwrap(), &all["total"], &all["hasMore"]), (last.as_str(), &json!(published), &json!(false)));
    let samples = all["samples"].as_array().unwrap();
    assert_eq!(samples.len() as i64, published);
    let sound = samples.iter().find(|v| v["id"] == SOUND).unwrap();
    let event = &first["events"][0]["sample"];
    for key in ["name", "packId", "packName", "filename", "coverAssetId", "tags", "bytes", "analysisState", "createdAt"] {
        assert_eq!(sound[key], event[key], "{key}");
    }
    assert!(sound.get("waveform").is_none() && sound.get("sha256").is_none(), "{sound}");
    let (_, rest) = request(&s, "GET", &format!("/v1/catalog/snapshot?after={}", all["after"].as_str().unwrap()), None, Value::Null).await;
    assert!(rest["samples"].as_array().unwrap().is_empty());
    let (status, waves) = request(&s, "GET", "/v1/catalog/snapshot?fields=waveforms", None, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{waves}");
    assert_eq!(waves["hasMore"], false);
    sqlx::query("UPDATE samples SET status='draft' WHERE id=$1").bind(SOUND).execute(&s.db).await.unwrap();
    let (_, hidden) = request(&s, "GET", "/v1/catalog/snapshot", None, Value::Null).await;
    assert!(!hidden["samples"].as_array().unwrap().iter().any(|v| v["id"] == SOUND), "only published sounds");
}

#[tokio::test]
async fn twenty_catalog_subscribers_share_each_database_revision_read() {
    let (_dir, s) = setup().await;
    let publish = || async {
        let mut tx = s.db.begin().await.unwrap();
        sources::event_tx(&mut tx, SOUND, "upsert").await.unwrap();
        tx.commit().await.unwrap();
    };
    publish().await;
    let reads = || s.sources.catalog_revision_reads.load(std::sync::atomic::Ordering::Relaxed);
    let app = crate::router(s.clone());
    let connections = futures_util::future::join_all((0..20).map(|_| {
        app.clone().oneshot(Request::builder().uri("/v1/events").body(Body::empty()).unwrap())
    })).await;
    let mut bodies = connections.into_iter().map(|result| {
        let response = result.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        response.into_body()
    }).collect::<Vec<_>>();
    async fn revision(body: &mut Body) -> String {
        let frame = tokio::time::timeout(std::time::Duration::from_secs(8), body.frame())
            .await.unwrap().unwrap().unwrap().into_data().unwrap();
        String::from_utf8(frame.to_vec()).unwrap()
    }
    let first = futures_util::future::join_all(bodies.iter_mut().map(revision)).await;
    assert!(first.iter().all(|event| event == &first[0] && event.contains("event: catalog")));
    assert_eq!(reads(), 1);
    publish().await;
    let next = futures_util::future::join_all(bodies.iter_mut().map(revision)).await;
    assert!(next.iter().all(|event| event == &next[0] && event != &first[0]));
    assert_eq!(reads(), 2);
}
async fn source_fixture(s: &AppState) -> String {
    r9_cloud_library::demo::seed(&s.sources.catalog.library).unwrap();
    let sample = s
        .sources
        .catalog
        .library
        .search(&r9_cloud_library::SearchQuery::default())
        .unwrap()
        .samples
        .remove(0);
    let p = s
        .sources
        .catalog
        .library
        .prepare(&sample.id, &r9_cloud_library::RenderSpec::default())
        .unwrap();
    sqlx::query("INSERT INTO samples(id,pack_id,name,filename,status,created_at,sha256,bytes) VALUES($1,$2,'Fixture','fixture.wav','published',0,$3,$4)").bind(&sample.id).bind(PACK).bind(&p.sha256).bind(p.bytes as i64).execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO source_assets(sample_id,root_id,file_id,payload,cache_path) VALUES($1,'root_main','file_fixture','{}',$2)").bind(&sample.id).bind(&p.path).execute(&s.db).await.unwrap();
    sample.id
}
#[tokio::test]
async fn source_media_requires_approved_manifest_and_signed_scoped_expiring_url() {
    let (_dir, s) = setup().await;
    let id = source_fixture(&s).await;
    assert_eq!(
        request(
            &s,
            "POST",
            &format!("/v1/downloads/{id}"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, manifest) = request(
        &s,
        "POST",
        &format!("/v1/downloads/{id}"),
        Some(&token(ALICE, "aal1")),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(manifest["sha256"].as_str().unwrap().len(), 64);
    let url = url::Url::parse(manifest["url"].as_str().unwrap()).unwrap();
    let route = format!("{}?{}", url.path(), url.query().unwrap());
    let response = router(s.clone())
        .oneshot(
            Request::builder()
                .uri(&route)
                .header("range", "bytes=10-")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert!(response
        .headers()
        .get("content-range")
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("bytes 10-"));
    let data = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(data.len() as i64, manifest["bytes"].as_i64().unwrap() - 10);
    assert_eq!(
        request(
            &s,
            "GET",
            &route.replace("signature=", "signature=00"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &s,
            "GET",
            &route.replace("/original?", "/preview?"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &s,
            "GET",
            &format!("/v1/media/{id}/original?expires=1&signature=00"),
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let preview = request(&s, "GET", &format!("/v1/previews/{id}"), None, Value::Null)
        .await
        .1;
    let u = url::Url::parse(preview["url"].as_str().unwrap()).unwrap();
    let r = router(s.clone())
        .oneshot(
            Request::builder()
                .uri(format!("{}?{}", u.path(), u.query().unwrap()))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let b = r.into_body().collect().await.unwrap().to_bytes();
    assert!(b.len() < 400_000);
    assert_eq!(&b[..4], b"RIFF");
}
#[tokio::test]
async fn failed_source_jobs_retry_with_backoff_and_survive_reopen() {
    let (dir, s) = setup().await;
    s.sources
        .catalog
        .add_root("root_main", "Fixture", true, false)
        .unwrap();
    sqlx::query("INSERT INTO source_jobs(id,kind,payload) VALUES('missing','zip',$1)")
        .bind(json!({"id":"nonexistent","rootId":"root_main"}).to_string())
        .execute(&s.db)
        .await
        .unwrap();
    assert!(s.sources.work_one(&s).await.unwrap());
    let row =
        sqlx::query("SELECT state,attempts,next_attempt,error FROM source_jobs WHERE id='missing'")
            .fetch_one(&s.db)
            .await
            .unwrap();
    assert_eq!(row.get::<String, _>("state"), "retry");
    assert_eq!(row.get::<i64, _>("attempts"), 1);
    assert!(row.get::<i64, _>("next_attempt") > chrono::Utc::now().timestamp_millis());
    assert!(!row.get::<String, _>("error").is_empty());
    let mut config = (*s.config).clone();
    config.cloud_data_dir = dir.path().join("cloud");
    drop(s);
    let reopened = AppState::new(config).await.unwrap();
    reopened
        .verifier
        .set_test_keys(serde_json::from_str(include_str!("../tests/fixtures/jwks.json")).unwrap())
        .await;
    assert!(!reopened.sources.work_one(&reopened).await.unwrap());
    let response = request(
        &reopened,
        "PUT",
        "/v1/admin/sources/root_main",
        Some(&token(OWNER, "aal1")),
        json!({"action":"rescan"}),
    )
    .await;
    assert_eq!(response.0, StatusCode::OK);
    let retry = sqlx::query("SELECT state,next_attempt FROM source_jobs WHERE id='missing'")
        .fetch_one(&reopened.db)
        .await
        .unwrap();
    assert_eq!(retry.get::<String, _>("state"), "queued");
    assert_eq!(retry.get::<i64, _>("next_attempt"), 0);
}

#[tokio::test]
async fn source_audit_outbox_replays_idempotently() {
    let (_dir, s) = setup().await;
    s.sources
        .catalog
        .add_root_audited("root_main", "Fixture", true, false, OWNER)
        .unwrap();
    s.sources.flush_audit(&s).await.unwrap();
    s.sources.flush_audit(&s).await.unwrap();
    let row = sqlx::query("SELECT count(*) AS n FROM audit_log WHERE action='source.added'")
        .fetch_one(&s.db)
        .await
        .unwrap();
    assert_eq!(row.get::<i64, _>("n"), 1);
    let pending: i64 = s
        .sources
        .catalog
        .library
        .connect()
        .unwrap()
        .query_row("SELECT count(*) FROM source_audit_outbox", [], |r| r.get(0))
        .unwrap();
    assert_eq!(pending, 0);
}
#[tokio::test]
async fn event_stream_announces_revision_and_honors_resume_cursor() {
    use futures_util::StreamExt;
    let (_dir, s) = setup().await;
    let mut tx = s.db.begin().await.unwrap();
    sources::event_tx(&mut tx, SOUND, "upsert").await.unwrap();
    tx.commit().await.unwrap();
    let res = router(s.clone())
        .oneshot(
            Request::builder()
                .uri("/v1/events")
                .header("last-event-id", "00000000000000000000")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get("content-type").unwrap(),
        "text/event-stream"
    );
    let mut stream = res.into_body().into_data_stream();
    let chunk = tokio::time::timeout(std::time::Duration::from_secs(2), stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let event = String::from_utf8_lossy(&chunk);
    assert!(event.contains("event: catalog"));
    assert!(event.contains("id: 00000000000000000001"));
}

#[tokio::test]
async fn renaming_a_pack_updates_every_members_delta_without_moving_originals() {
    let (_dir, s) = setup().await;
    s.sources
        .catalog
        .add_root("root_main", "Fixture", true, false)
        .unwrap();
    let root = s.sources.catalog.roots().unwrap().remove(0);
    let lib = &s.sources.catalog.library;
    r9_cloud_library::demo::seed(lib).unwrap();
    let samples = lib
        .search(&r9_cloud_library::SearchQuery::default())
        .unwrap()
        .samples;
    let mut pair = vec![];
    for mut sample in samples.into_iter().take(2) {
        sample.pack = "Pack A".into();
        let p = lib
            .prepare(&sample.id, &r9_cloud_library::RenderSpec::default())
            .unwrap();
        std::fs::copy(
            &p.path,
            lib.cache_dir().join(format!("preview_{}.wav", sample.id)),
        )
        .unwrap();
        s.sources
            .publish_sample(
                &s,
                &root,
                &sample,
                "drive:root_main:folder_pack",
                &sample.id,
                &json!({"sha256Checksum":p.sha256}),
                true,
            )
            .await
            .unwrap();
        pair.push((sample, p.path));
    }
    let before = request(&s, "GET", "/v1/catalog/changes", None, Value::Null)
        .await
        .1["cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    pair[0].0.pack = "Pack B".into();
    s.sources
        .publish_sample(
            &s,
            &root,
            &pair[0].0,
            "drive:root_main:folder_pack",
            &pair[0].0.id,
            &json!({}),
            false,
        )
        .await
        .unwrap();
    let delta = request(
        &s,
        "GET",
        &format!("/v1/catalog/changes?cursor={before}"),
        None,
        Value::Null,
    )
    .await
    .1;
    let events = delta["events"].as_array().unwrap();
    let ids: std::collections::HashSet<&str> = events
        .iter()
        .map(|e| {
            assert_eq!(e["sample"]["packName"], "Pack B");
            e["sample"]["id"].as_str().unwrap()
        })
        .collect();
    assert_eq!(ids.len(), 2);
    for (sample, path) in pair {
        assert_eq!(
            lib.resolve_audio(&sample.id).unwrap().to_string_lossy(),
            path
        );
    }
}
#[tokio::test]
async fn metadata_scan_publishes_pending_rows_without_original_jobs() {
    use r9_cloud_library::cloud::DriveFile;
    let (_dir, s) = setup().await;
    s.sources
        .catalog
        .add_root("root_main", "Fixture", true, false)
        .unwrap();
    let root = s.sources.catalog.roots().unwrap().remove(0);
    let file = DriveFile {
        id: "file_audio".into(),
        name: "kick_136_Cmin.wav".into(),
        parents: vec![root.id.clone()],
        mime_type: "audio/wav".into(),
        size: "4096".into(),
        version: "1".into(),
        ..Default::default()
    };
    s.sources.catalog.upsert(&root, &file, "first").unwrap();
    s.sources
        .publish_file(&s, &root, &file, true)
        .await
        .unwrap();
    let events = request(&s, "GET", "/v1/catalog/changes", None, Value::Null)
        .await
        .1;
    assert_eq!(events["events"].as_array().unwrap().len(), 1);
    assert_eq!(events["events"][0]["sample"]["analysisState"], "pending");
    assert_eq!(events["events"][0]["sample"]["waveform"], json!([]));
    assert_eq!(
        sqlx::query("SELECT count(*) AS n FROM source_jobs WHERE kind!='preview'")
            .fetch_one(&s.db)
            .await
            .unwrap()
            .get::<i64, _>("n"),
        0
    );
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    assert_eq!(
        std::fs::read_dir(s.sources.staging_dir().unwrap())
            .unwrap()
            .count(),
        0
    );
}

// A local HTTP Drive fixture exercises the actual scan/download/processing code.
// Endpoint override + cached fake token exist only under cfg(test), never in deployment.
#[derive(Default)]
struct DriveFixture {
    listings:Vec<(String,String)>,
    shortcut_targets:std::collections::HashMap<String,String>,
    fail_list_once:std::collections::HashSet<String>,
    metadata_reads:std::collections::HashMap<String,u64>,
    files: std::collections::HashMap<String, r9_cloud_library::cloud::DriveFile>,
    bytes: std::collections::HashMap<String, Vec<u8>>,
    changes: Vec<Value>,
    downloads: Vec<(String, u64)>,
    ranges: Vec<(String, u64, u64)>,
    ignore_ranges: bool,
    properties: std::collections::HashMap<String, Value>,
    sessions: std::collections::HashMap<String, (Value, Vec<u8>)>,
    next_id: u64,
    base_url: String,
    interrupt_upload_once: bool,
    upload_starts: u64,
    uploaded_offsets: Vec<u64>,
}
type DriveState = std::sync::Arc<std::sync::Mutex<DriveFixture>>;
async fn drive_list(
    axum::extract::State(d): axum::extract::State<DriveState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let parent = q.get("q").and_then(|q| q.split('\'').nth(1)).unwrap_or("");
    let mut d = d.lock().unwrap();
    d.listings.push((parent.to_owned(),q.get("pageToken").cloned().unwrap_or_default()));
    if d.fail_list_once.remove(parent){return StatusCode::SERVICE_UNAVAILABLE.into_response();}
    let mut files=d.files.values().filter(|f|!f.trashed && f.parents.iter().any(|p|p==parent)).collect::<Vec<_>>();
    files.sort_by(|a,b|a.id.cmp(&b.id));
    let from=q.get("pageToken").and_then(|v|v.parse::<usize>().ok()).unwrap_or(0);
    let count=q.get("pageSize").and_then(|v|v.parse::<usize>().ok()).unwrap_or(1000).min(1000);
    let end=(from+count).min(files.len());
    let mut value=json!({"files":&files[from.min(end)..end]});
    if end<files.len(){value["nextPageToken"]=json!(end.to_string());}
    axum::Json(value).into_response()
}
async fn drive_changes(
    axum::extract::State(d): axum::extract::State<DriveState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> axum::Json<Value> {
    let d = d.lock().unwrap();
    let from = q
        .get("pageToken")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let to = (from + 2).min(d.changes.len());
    let page = &d.changes[from..to];
    axum::Json(if to < d.changes.len() {
        json!({"changes":page,"nextPageToken":to.to_string()})
    } else {
        json!({"changes":page,"newStartPageToken":to.to_string()})
    })
}
async fn drive_get(
    axum::extract::State(d): axum::extract::State<DriveState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
    headers: axum::http::HeaderMap,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    assert_eq!(
        headers.get("authorization").unwrap(),
        "Bearer fixture-drive-token"
    );
    let mut d = d.lock().unwrap();
    if q.get("alt").is_some_and(|v| v == "media") {
        let Some(data) = d.bytes.get(&id).cloned() else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let size = data.len();
        let requested = headers
            .get("range")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("bytes="));
        let (offset, end) = if d.ignore_ranges {
            (0, size - 1)
        } else {
            requested
                .and_then(|v| v.split_once('-'))
                .map(|(start, end)| {
                    (
                        start.parse::<usize>().unwrap(),
                        end.parse::<usize>().unwrap_or(size - 1).min(size - 1),
                    )
                })
                .unwrap_or((0, size - 1))
        };
        d.downloads.push((id.clone(), offset as u64));
        d.ranges.push((id, offset as u64, end as u64));
        if offset >= size || end < offset {
            return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
        }
        let partial = requested.is_some() && !d.ignore_ranges;
        let mut res = axum::http::Response::builder()
            .status(if partial { 206 } else { 200 })
            .header("content-length", end - offset + 1);
        if partial {
            res = res.header("content-range", format!("bytes {offset}-{end}/{size}"));
        }
        return res.body(Body::from(data[offset..=end].to_vec())).unwrap();
    }
    *d.metadata_reads.entry(id.clone()).or_default()+=1;
    match d.files.get(&id) {
        Some(f) => {
            let mut v = json!(f);
            if let Some(target)=d.shortcut_targets.get(&id){v["shortcutDetails"]=json!({"targetId":target});}
            if let Some(properties) = d.properties.get(&id) {
                v["appProperties"] = properties.clone();
            }
            axum::Json(v).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
fn fixture_file(
    id: &str,
    name: &str,
    parent: &str,
    folder: bool,
) -> r9_cloud_library::cloud::DriveFile {
    r9_cloud_library::cloud::DriveFile {
        id: id.into(),
        name: name.into(),
        parents: if parent.is_empty() {
            vec![]
        } else {
            vec![parent.into()]
        },
        mime_type: if folder {
            "application/vnd.google-apps.folder"
        } else {
            "audio/wav"
        }
        .into(),
        version: "1".into(),
        ..Default::default()
    }
}
fn fixture_audio(
    d: &DriveState,
    temp: &std::path::Path,
    id: &str,
    name: &str,
    parent: &str,
    seed: u64,
    change: bool,
) {
    use sha2::{Digest, Sha256};
    let path = temp.join(format!("{id}.wav"));
    r9_cloud_library::audio::write_wav(
        &path,
        &r9_cloud_library::demo::synthesize("Drums", 136., seed),
    )
    .unwrap();
    let bytes = std::fs::read(path).unwrap();
    let mut file = fixture_file(id, name, parent, false);
    file.sha256_checksum = hex::encode(Sha256::digest(&bytes));
    file.size = bytes.len().to_string();
    file.version = seed.to_string();
    let mut d = d.lock().unwrap();
    d.bytes.insert(id.into(), bytes);
    d.files.insert(id.into(), file.clone());
    if change {
        d.changes
            .push(json!({"fileId":id,"removed":false,"file":file}));
    }
}
async fn drive_setup(s: &mut AppState) -> (DriveState, tokio::task::JoinHandle<()>) {
    let d = DriveState::default();
    for (id, name, parent) in [
        ("root_main", "R9CLUB", ""),
        ("folder_pack", "Night", "root_main"),
        ("folder_drums", "Drums", "folder_pack"),
    ] {
        d.lock()
            .unwrap()
            .files
            .insert(id.into(), fixture_file(id, name, parent, true));
    }
    let app = axum::Router::new()
        .route("/files", axum::routing::get(drive_list).post(drive_create))
        .route("/files/generateIds", axum::routing::get(drive_generate))
        .route("/upload/files", axum::routing::post(drive_upload_start))
        .route("/session/{id}", axum::routing::put(drive_upload_chunk))
        .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024))
        .route(
            "/files/{id}",
            axum::routing::get(drive_get).patch(drive_move),
        )
        .route(
            "/changes/startPageToken",
            axum::routing::get(|| async { axum::Json(json!({"startPageToken":"0"})) }),
        )
        .route("/changes", axum::routing::get(drive_changes))
        .with_state(d.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    d.lock().unwrap().base_url = format!("http://{addr}");
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let cfg = std::sync::Arc::make_mut(&mut s.config);
    cfg.google_client_id = "fixture".into();
    cfg.google_refresh_token = "fixture".into();
    s.sources.set_test_drive(format!("http://{addr}")).await;
    (d, server)
}
async fn process_fixture_jobs(s: &AppState) {
    while s.sources.work_publications(s).await.unwrap() {}
    for _ in 0..20 {
        if !s.sources.work_one(s).await.unwrap() {
            return;
        }
    }
    panic!("Fixture queue did not drain");
}
#[tokio::test]
async fn drive_auto_pack_scan_preview_new_version_folder_rename_and_deletion() {
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    fixture_audio(
        &d,
        dir.path(),
        "file_kick",
        "kick_136_Cmin.wav",
        "folder_drums",
        21,
        false,
    );
    fixture_audio(
        &d,
        dir.path(),
        "file_snare",
        "snare_136.wav",
        "folder_drums",
        22,
        false,
    );
    let (status, _) = request(
        &s,
        "POST",
        "/v1/admin/sources",
        Some(&token(OWNER, "aal2")),
        json!({"folderUrl":"root_main","name":"R9CLUB","primary":true,"rightsAccepted":true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    s.sources.tick(&s).await.unwrap();
    process_fixture_jobs(&s).await;
    assert!(d.lock().unwrap().downloads.is_empty());
    let initial = request(&s, "GET", "/v1/catalog/changes", None, Value::Null)
        .await
        .1;
    let events = initial["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    for e in events {
        assert_eq!(e["sample"]["packName"], "Night");
        assert_eq!(e["sample"]["instrument"], "Drums");
        assert_eq!(e["sample"]["waveform"], json!([]));
    }
    let first = events
        .iter()
        .find(|e| e["sample"]["filename"] == "kick_136_Cmin.wav")
        .unwrap()["sample"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let preview = s.sources.preview_on_demand(&s, &first).await.unwrap();
    assert_eq!(&std::fs::read(preview).unwrap()[..4], b"RIFF");
    assert!(s.sources.catalog.library.resolve_audio(&first).is_err());
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    assert_eq!(
        std::fs::read_dir(s.sources.staging_dir().unwrap())
            .unwrap()
            .count(),
        0
    );
    let (status, manifest) = request(
        &s,
        "POST",
        &format!("/v1/downloads/{first}"),
        Some(&token(ALICE, "aal1")),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        manifest["sha256"],
        d.lock().unwrap().files["file_kick"].sha256_checksum
    );
    let original = s.sources.asset(&s, &first).await.unwrap();
    assert!(original.starts_with(s.sources.staging_dir().unwrap()));
    assert_eq!(
        r9_cloud_library::library::hash_file(&original).unwrap(),
        d.lock().unwrap().files["file_kick"].sha256_checksum
    );
    let received = d.lock().unwrap().downloads.len();
    for (id, seed) in [("file_hat", 41), ("file_clap", 42), ("file_perc", 43)] {
        fixture_audio(
            &d,
            dir.path(),
            id,
            &format!("{id}_136.wav"),
            "folder_drums",
            seed,
            true,
        );
    }
    s.sources.tick(&s).await.unwrap();
    process_fixture_jobs(&s).await;
    assert_eq!(d.lock().unwrap().downloads.len(), received);
    fixture_audio(
        &d,
        dir.path(),
        "file_kick",
        "kick_136_Cmin.wav",
        "folder_drums",
        77,
        true,
    );
    s.sources.tick(&s).await.unwrap();
    process_fixture_jobs(&s).await;
    assert_eq!(d.lock().unwrap().downloads.len(), received);
    assert_eq!(
        sqlx::query("SELECT status FROM samples WHERE id=$1")
            .bind(&first)
            .fetch_one(&s.db)
            .await
            .unwrap()
            .get::<String, _>("status"),
        "draft"
    );
    assert!(original.is_file());
    {
        let mut state = d.lock().unwrap();
        let folder = state.files.get_mut("folder_pack").unwrap();
        folder.name = "Night Renamed".into();
        folder.version = "2".into();
        let file = folder.clone();
        state
            .changes
            .push(json!({"fileId":file.id,"removed":false,"file":file}));
    }
    s.sources.tick(&s).await.unwrap();
    assert_eq!(d.lock().unwrap().downloads.len(), received);
    let rows=sqlx::query("SELECT p.title FROM samples s JOIN packs p ON p.id=s.pack_id WHERE s.status='published' AND EXISTS(SELECT 1 FROM source_assets a WHERE a.sample_id=s.id)").fetch_all(&s.db).await.unwrap();
    assert_eq!(rows.len(), 5);
    assert!(rows
        .iter()
        .all(|r| r.get::<String, _>("title") == "Night Renamed"));
    {
        let mut state = d.lock().unwrap();
        state.files.get_mut("folder_pack").unwrap().trashed = true;
        state
            .changes
            .push(json!({"fileId":"folder_pack","removed":true}));
    }
    s.sources.tick(&s).await.unwrap();
    assert!(original.is_file());
    assert_eq!(
        request(
            &s,
            "POST",
            &format!("/v1/downloads/{first}"),
            Some(&token(ALICE, "aal1")),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let cfg = (*s.config).clone();
    drop(s);
    let reopened = AppState::new(cfg).await.unwrap();
    assert!(original.is_file());
    assert!(reopened
        .sources
        .catalog
        .library
        .resolve_audio(&first)
        .is_err());
    server.abort();
}
#[tokio::test]
async fn google_original_resumes_from_existing_partial_and_preserves_verified_content() {
    use sha2::{Digest, Sha256};
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    fixture_audio(
        &d,
        dir.path(),
        "file_kick",
        "kick_136.wav",
        "folder_drums",
        88,
        false,
    );
    s.sources
        .catalog
        .add_root("root_main", "Root", true, false)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    let file = d.lock().unwrap().files["file_kick"].clone();
    let key = hex::encode(Sha256::digest(
        format!(
            "{}:{}",
            file.id,
            r9_cloud_library::cloud::content_version(&file)
        )
        .as_bytes(),
    ));
    let staging = s.sources.staging_dir().unwrap().join(format!("{key}.part"));
    std::fs::write(&staging, &d.lock().unwrap().bytes["file_kick"][..4096]).unwrap();
    process_fixture_jobs(&s).await;
    assert!(d.lock().unwrap().downloads.is_empty());
    let id = s
        .sources
        .catalog
        .library
        .search(&r9_cloud_library::SearchQuery::default())
        .unwrap()
        .samples
        .remove(0)
        .id;
    let original = s.sources.asset(&s, &id).await.unwrap();
    assert_eq!(
        d.lock().unwrap().downloads,
        vec![("file_kick".into(), 4096)]
    );
    assert!(s.sources.catalog.library.resolve_audio(&id).is_err());
    assert_eq!(
        r9_cloud_library::library::hash_file(&original).unwrap(),
        file.sha256_checksum
    );
    assert!(!staging.exists());
    server.abort();
}

#[tokio::test]
async fn corrupted_google_original_is_never_delivered_or_pinned() {
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    fixture_audio(
        &d,
        dir.path(),
        "file_bad",
        "kick_136.wav",
        "folder_drums",
        99,
        false,
    );
    d.lock()
        .unwrap()
        .files
        .get_mut("file_bad")
        .unwrap()
        .sha256_checksum = "0".repeat(64);
    s.sources
        .catalog
        .add_root("root_main", "Root", true, false)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    let id = s
        .sources
        .catalog
        .library
        .search(&r9_cloud_library::SearchQuery::default())
        .unwrap()
        .samples
        .remove(0)
        .id;
    assert!(s
        .sources
        .asset(&s, &id)
        .await
        .unwrap_err()
        .to_string()
        .contains("content changed"));
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    assert!(s.sources.catalog.library.resolve_audio(&id).is_err());
    assert_eq!(
        std::fs::read_dir(s.sources.staging_dir().unwrap())
            .unwrap()
            .count(),
        0
    );
    server.abort();
}

fn long_fixture_audio(d: &DriveState, temp: &std::path::Path) {
    use sha2::{Digest, Sha256};
    let path = temp.join("long.wav");
    r9_cloud_library::audio::write_wav(
        &path,
        &r9_cloud_library::audio::Audio {
            samples: vec![0.1; 16000 * 64],
            sample_rate: 16000,
            channels: 1,
        },
    )
    .unwrap();
    let bytes = std::fs::read(path).unwrap();
    let mut file = fixture_file("file_long", "long.wav", "folder_drums", false);
    file.size = bytes.len().to_string();
    file.sha256_checksum = hex::encode(Sha256::digest(&bytes));
    let mut state = d.lock().unwrap();
    state.files.insert(file.id.clone(), file);
    state.bytes.insert("file_long".into(), bytes);
}
#[tokio::test]
async fn preview_reads_ranges_but_creates_no_original_and_cache_hit_reads_no_more() {
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    long_fixture_audio(&d, dir.path());
    s.sources
        .catalog
        .add_root("root_main", "Root", true, false)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    let id = s
        .sources
        .catalog
        .library
        .search(&r9_cloud_library::SearchQuery::default())
        .unwrap()
        .samples
        .remove(0)
        .id;
    assert!(d.lock().unwrap().downloads.is_empty());
    let path = s.sources.preview_on_demand(&s, &id).await.unwrap();
    let decoded = r9_cloud_library::audio::decode(&path).unwrap();
    assert_eq!(decoded.sample_rate, 16000);
    assert!(decoded.duration() <= 12.);
    {
        let state = d.lock().unwrap();
        let received: u64 = state
            .ranges
            .iter()
            .map(|(_, start, end)| end - start + 1)
            .sum();
        assert!(received < state.bytes["file_long"].len() as u64);
    }
    assert_eq!(
        std::fs::read_dir(s.sources.staging_dir().unwrap())
            .unwrap()
            .count(),
        0
    );
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    assert!(s.sources.catalog.library.resolve_audio(&id).is_err());
    let count = d.lock().unwrap().downloads.len();
    s.sources.preview_on_demand(&s, &id).await.unwrap();
    assert_eq!(d.lock().unwrap().downloads.len(), count);
    let events = request(&s, "GET", "/v1/catalog/changes", None, Value::Null)
        .await
        .1;
    assert!(events["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["sample"]["analysisState"] == "ready"));
    server.abort();
}
#[tokio::test]
async fn ignored_range_is_rejected_without_falling_back_to_a_disk_original() {
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    long_fixture_audio(&d, dir.path());
    d.lock().unwrap().ignore_ranges = true;
    s.sources
        .catalog
        .add_root("root_main", "Root", true, false)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    let id = s
        .sources
        .catalog
        .library
        .search(&r9_cloud_library::SearchQuery::default())
        .unwrap()
        .samples
        .remove(0)
        .id;
    assert!(s.sources.preview_on_demand(&s, &id).await.is_err());
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    assert_eq!(
        std::fs::read_dir(s.sources.staging_dir().unwrap())
            .unwrap()
            .count(),
        0
    );
    server.abort();
}
#[tokio::test]
async fn expired_staging_is_evicted_after_its_active_media_lease_ends() {
    let (_dir, s) = setup().await;
    let path = s
        .sources
        .staging_dir()
        .unwrap()
        .join(format!("{}.wav", "a".repeat(64)));
    std::fs::write(&path, b"staged").unwrap();
    std::fs::File::open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();
    let first = s.sources.lease(&path);
    let second = s.sources.lease(&path);
    s.sources.maintain_media().unwrap();
    assert!(path.exists());
    drop(first);
    s.sources.maintain_media().unwrap();
    assert!(path.exists());
    drop(second);
    s.sources.maintain_media().unwrap();
    assert!(!path.exists());
}
#[tokio::test]
async fn zip_index_and_preview_do_not_extract_or_pin_the_archive_members() {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    fixture_audio(
        &d,
        dir.path(),
        "unused",
        "kick.wav",
        "folder_drums",
        5,
        false,
    );
    let wav = d.lock().unwrap().bytes.remove("unused").unwrap();
    d.lock().unwrap().files.remove("unused");
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for name in ["Drums/kick.wav", "Bass/second.wav"] {
        writer.start_file(name, options).unwrap();
        writer.write_all(&wav).unwrap();
    }
    let bytes = writer.finish().unwrap().into_inner();
    let mut file = fixture_file("file_zip", "pack.zip", "folder_pack", false);
    file.mime_type = "application/zip".into();
    file.size = bytes.len().to_string();
    file.sha256_checksum = hex::encode(Sha256::digest(&bytes));
    {
        let mut state = d.lock().unwrap();
        state.files.insert(file.id.clone(), file);
        state.bytes.insert("file_zip".into(), bytes);
    }
    s.sources
        .catalog
        .add_root("root_main", "Root", true, true)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    process_fixture_jobs(&s).await;
    let samples = s
        .sources
        .catalog
        .library
        .search(&r9_cloud_library::SearchQuery::default())
        .unwrap()
        .samples;
    assert_eq!(samples.len(), 2);
    let zip_pack_count: i64 = sqlx::query(
        "SELECT COUNT(DISTINCT s.pack_id) FROM samples s JOIN source_assets a ON a.sample_id=s.id WHERE a.file_id=$1",
    )
    .bind("file_zip")
    .fetch_one(&s.db)
    .await
    .unwrap()
    .get(0);
    assert_eq!(
        zip_pack_count, 1,
        "one archive pack should remain one catalog pack"
    );
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    assert_eq!(
        std::fs::read_dir(s.sources.staging_dir().unwrap())
            .unwrap()
            .count(),
        0
    );
    let path = s
        .sources
        .preview_on_demand(&s, &samples[0].id)
        .await
        .unwrap();
    assert!(path.is_file());
    assert!(s
        .sources
        .catalog
        .library
        .resolve_audio(&samples[0].id)
        .is_err());
    assert_eq!(
        std::fs::read_dir(s.sources.staging_dir().unwrap())
            .unwrap()
            .count(),
        0
    );
    let original = s.sources.asset(&s, &samples[0].id).await.unwrap();
    assert_eq!(std::fs::read(original).unwrap(), wav);
    assert!(s
        .sources
        .catalog
        .library
        .resolve_audio(&samples[1].id)
        .is_err());
    server.abort();
}

#[tokio::test]
async fn full_drive_archive_names_stay_separate_but_members_share_their_pack() {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    s.sources
        .catalog
        .add_root("root_main", "Root", true, true)
        .unwrap();
    for (id, title, member) in [
        (
            "zip_drops",
            "AMECKZIDAN - Vocal Drops.zip",
            "Drops/Vocals/drop.wav",
        ),
        (
            "zip_cut",
            "AMECKZIDAN - Vocal Cut.zip",
            "Cut/Vocals/cut.wav",
        ),
        (
            "zip_other",
            "Brighter Days - Vocal Drops.zip",
            "Drops/Vocals/other.wav",
        ),
    ] {
        let audio_path = dir.path().join(format!("{id}.wav"));
        r9_cloud_library::audio::write_wav(
            &audio_path,
            &r9_cloud_library::demo::synthesize("Vocals", 120., id.len() as u64),
        )
        .unwrap();
        let audio = std::fs::read(audio_path).unwrap();
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file(
                member,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(&audio).unwrap();
        let archive = writer.finish().unwrap().into_inner();
        let mut file = fixture_file(id, title, "root_main", false);
        file.mime_type = "application/zip".into();
        file.size = archive.len().to_string();
        file.sha256_checksum = hex::encode(Sha256::digest(&archive));
        let mut fixture = d.lock().unwrap();
        fixture.bytes.insert(id.into(), archive);
        fixture.files.insert(id.into(), file);
    }
    s.sources.tick(&s).await.unwrap();
    process_fixture_jobs(&s).await;
    let rows = sqlx::query("SELECT s.id,s.pack_id,s.tags,a.file_id,a.payload FROM samples s JOIN source_assets a ON a.sample_id=s.id WHERE a.file_id IN('zip_drops','zip_cut','zip_other')")
        .fetch_all(&s.db).await.unwrap();
    assert_eq!(rows.len(), 3);
    let ameckzidan_ids = rows
        .iter()
        .filter(|r| ["zip_drops", "zip_cut"].contains(&r.get::<String, _>("file_id").as_str()))
        .map(|r| r.get::<String, _>("pack_id"))
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(ameckzidan_ids.len(), 2);
    assert_ne!(
        rows.iter()
            .find(|r| r.get::<String, _>("file_id") == "zip_other")
            .unwrap()
            .get::<String, _>("pack_id"),
        *ameckzidan_ids.iter().next().unwrap()
    );
    for row in rows {
        let source: Value = serde_json::from_str(&row.get::<String, _>("payload")).unwrap();
        let tags: Value = serde_json::from_str(&row.get::<String, _>("tags")).unwrap();
        assert!(source["entry"].as_str().unwrap().contains("/"));
        assert!(tags.as_array().unwrap().iter().any(|t| t == "Vocals"));
        let payload = source;
        assert!(payload["archive"].is_string());
    }
    let pack = ameckzidan_ids.iter().next().unwrap();
    // The public pack ID is hashed; the backend's Drive graph retains its source identity.
    let filtered = request(
        &s,
        "GET",
        &format!("/v1/catalog?packId={pack}"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(filtered.0, StatusCode::OK);
    assert_eq!(filtered.1["total"], 1);
    assert_eq!(filtered.1["samples"].as_array().unwrap().len(), 1);
    server.abort();
}

#[tokio::test]
async fn zip_arriving_via_change_feed_after_init_is_indexed_automatically() {
    // Regression: ZIP uploaded to Drive after the root was already initialized must be
    // picked up by the Drive changes feed and queued for index_zip — not silently skipped.
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    // Add the root with zip_mode = "index" so new ZIPs are auto-indexed.
    let (status, _) = request(
        &s,
        "POST",
        "/v1/admin/sources",
        Some(&token(OWNER, "aal2")),
        json!({"folderUrl":"root_main","name":"R9CLUB","primary":true,"rightsAccepted":true,"zipMode":"index"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // Initial scan: no ZIP yet, root becomes initialized.
    s.sources.tick(&s).await.unwrap();
    assert!(s.sources.catalog.roots().unwrap()[0].initialized);
    // Now build a ZIP and push it into the Drive changes feed.
    let wav = {
        let path = dir.path().join("sample.wav");
        r9_cloud_library::audio::write_wav(
            &path,
            &r9_cloud_library::demo::synthesize("Drums", 136., 7),
        )
        .unwrap();
        std::fs::read(path).unwrap()
    };
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    writer.start_file("Drums/kick.wav", opts).unwrap();
    writer.write_all(&wav).unwrap();
    let zip_bytes = writer.finish().unwrap().into_inner();
    let mut zip_file = fixture_file("file_newzip", "NewPack.zip", "folder_pack", false);
    zip_file.mime_type = "application/zip".into();
    zip_file.size = zip_bytes.len().to_string();
    zip_file.sha256_checksum = hex::encode(Sha256::digest(&zip_bytes));
    {
        let mut state = d.lock().unwrap();
        state.bytes.insert("file_newzip".into(), zip_bytes);
        state.files.insert("file_newzip".into(), zip_file.clone());
        state
            .changes
            .push(json!({"fileId":"file_newzip","removed":false,"file":zip_file}));
    }
    // tick() must pick up the change, upsert the ZIP node, and queue a source_job.
    s.sources.tick(&s).await.unwrap();
    let job_count: i64 =
        sqlx::query("SELECT COUNT(*) FROM source_jobs WHERE kind='zip' AND state='queued'")
            .fetch_one(&s.db)
            .await
            .unwrap()
            .get(0);
    assert_eq!(
        job_count, 1,
        "ZIP change should produce exactly one queued index job"
    );
    // work_one() must index the ZIP and publish its audio entries.
    process_fixture_jobs(&s).await;
    let samples = s
        .sources
        .catalog
        .library
        .search(&r9_cloud_library::SearchQuery::default())
        .unwrap()
        .samples;
    assert_eq!(
        samples.len(),
        1,
        "One audio entry inside the ZIP must be published"
    );
    assert_eq!(samples[0].filename, "kick.wav");
    let indexed: i64 =
        sqlx::query("SELECT COUNT(*) FROM source_assets WHERE payload LIKE '%file_newzip%'")
            .fetch_one(&s.db)
            .await
            .unwrap()
            .get(0);
    assert_eq!(indexed, 1, "published audio must retain its ZIP source");
    server.abort();
}

#[tokio::test]
async fn zip_in_unknown_subfolder_schedules_rescan_instead_of_crashing_tick() {
    // Regression: a ZIP change event whose parent folder is not yet in drive_nodes
    // (e.g. folder and ZIP arrived in the same batch, folder last) must not crash
    // tick() — it should schedule a rescan so the next tick picks it up.
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    let (status, _) = request(
        &s,
        "POST",
        "/v1/admin/sources",
        Some(&token(OWNER, "aal2")),
        json!({"folderUrl":"root_main","name":"R9CLUB","primary":true,"rightsAccepted":true,"zipMode":"index"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    s.sources.tick(&s).await.unwrap();
    assert!(s.sources.catalog.roots().unwrap()[0].initialized);
    // Build a ZIP whose parent folder is brand-new (not yet in drive_nodes).
    let wav = {
        let path = dir.path().join("s2.wav");
        r9_cloud_library::audio::write_wav(
            &path,
            &r9_cloud_library::demo::synthesize("Bass", 90., 3),
        )
        .unwrap();
        std::fs::read(path).unwrap()
    };
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    writer.start_file("Bass/bass.wav", opts).unwrap();
    writer.write_all(&wav).unwrap();
    let zip_bytes = writer.finish().unwrap().into_inner();
    // "new_folder" does NOT exist in drive_nodes yet.
    let new_folder = fixture_file("new_folder", "NewFolder", "root_main", true);
    let mut zip_file = fixture_file("zip_in_new", "NewFolder.zip", "new_folder", false);
    zip_file.mime_type = "application/zip".into();
    zip_file.size = zip_bytes.len().to_string();
    zip_file.sha256_checksum = hex::encode(Sha256::digest(&zip_bytes));
    {
        let mut state = d.lock().unwrap();
        state.files.insert("new_folder".into(), new_folder.clone());
        state.bytes.insert("zip_in_new".into(), zip_bytes);
        state.files.insert("zip_in_new".into(), zip_file.clone());
        // ZIP change arrives before folder change — parent not in drive_nodes yet.
        state
            .changes
            .push(json!({"fileId":"zip_in_new","removed":false,"file":zip_file}));
        state
            .changes
            .push(json!({"fileId":"new_folder","removed":false,"file":new_folder}));
    }
    // Folder reconciliation should discover the ZIP even though its change arrived first.
    s.sources.tick(&s).await.unwrap();
    process_fixture_jobs(&s).await;
    let samples = s
        .sources
        .catalog
        .library
        .search(&r9_cloud_library::SearchQuery::default())
        .unwrap()
        .samples;
    assert_eq!(
        samples.len(),
        1,
        "ZIP in new folder must be indexed after rescan"
    );
    server.abort();
}

#[tokio::test]
async fn policy_migration_cancels_background_originals_and_preserves_customer_vault() {
    use r9_cloud_library::{Library, LibraryConfig, RenderSpec};
    let (dir, s) = setup().await;
    let input = dir.path().join("input");
    std::fs::create_dir(&input).unwrap();
    let file = input.join("kick.wav");
    r9_cloud_library::audio::write_wav(
        &file,
        &r9_cloud_library::demo::synthesize("Drums", 120., 1),
    )
    .unwrap();
    let backend = &s.sources.catalog.library;
    let root = backend.register_root(&input).unwrap();
    let sample = backend
        .import_file(&root.id, &file, "local", None)
        .unwrap()
        .unwrap();
    let managed = backend.prepare(&sample.id, &RenderSpec::default()).unwrap();
    backend
        .connect()
        .unwrap()
        .execute(
            "UPDATE samples SET payload=json_set(payload,'$.source','cloud') WHERE id=?1",
            [&sample.id],
        )
        .unwrap();
    let client = Library::open(LibraryConfig {
        data_dir: dir.path().join("customer-data"),
        music_dir: dir.path().join("customer-music"),
        min_free_bytes: 0,
    })
    .unwrap();
    let root = client.register_root(&input).unwrap();
    let local = client
        .import_file(&root.id, &file, "local", None)
        .unwrap()
        .unwrap();
    let pinned = client.prepare(&local.id, &RenderSpec::default()).unwrap();
    let partial = r9_cloud_library::cloud::incoming(backend)
        .unwrap()
        .join(format!("{}.part", "a".repeat(64)));
    std::fs::write(&partial, b"obsolete partial").unwrap();
    sqlx::query("INSERT INTO source_jobs(id,kind,payload) VALUES('legacy','audio','{}')")
        .execute(&s.db)
        .await
        .unwrap();
    backend.set_value("on_demand_policy", "0").unwrap();
    s.sources.migrate_on_demand(&s).await.unwrap();
    assert!(!std::path::Path::new(&managed.path).exists());
    assert!(!partial.exists());
    assert!(client.resolve_audio(&local.id).is_ok());
    assert_eq!(
        r9_cloud_library::library::hash_file(std::path::Path::new(&pinned.path)).unwrap(),
        pinned.sha256
    );
    assert_eq!(
        sqlx::query("SELECT state FROM source_jobs WHERE id='legacy'")
            .fetch_one(&s.db)
            .await
            .unwrap()
            .get::<String, _>("state"),
        "cancelled"
    );
}
#[tokio::test]
async fn backend_preview_cache_evicts_oldest_unleased_file_at_256_mb() {
    let (_dir, s) = setup().await;
    let cache = s.sources.catalog.library.cache_dir();
    let old = cache.join("old.wav");
    let current = cache.join("current.wav");
    std::fs::File::create(&old)
        .unwrap()
        .set_len(200 * 1024 * 1024)
        .unwrap();
    std::fs::File::open(&old)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();
    std::fs::File::create(&current)
        .unwrap()
        .set_len(200 * 1024 * 1024)
        .unwrap();
    let _lease = s.sources.lease(&current);
    s.sources.maintain_media().unwrap();
    assert!(!old.exists());
    assert!(current.exists());
    assert_eq!(
        s.sources.storage_usage().unwrap()["previewBytes"],
        200 * 1024 * 1024
    );
}

#[tokio::test]
async fn new_owner_apis_reject_customers_at_every_assurance_level() {
    let (_dir, s) = setup().await;
    for path in [
        "/v1/admin/assets",
        "/v1/admin/categories",
        "/v1/admin/archive-jobs",
        "/v1/admin/drive/connection",
        "/v1/admin/cover-search",
    ] {
        assert_eq!(
            request(&s, "GET", path, Some(&token(OWNER, "aal1")), Value::Null)
                .await
                .0,
            StatusCode::OK,
            "{path}"
        );
    }

    for (method, path, body) in [
        ("GET", "/v1/admin/assets", Value::Null),
        ("GET", "/v1/admin/categories", Value::Null),
        ("GET", "/v1/admin/archive-jobs", Value::Null),
        ("GET", "/v1/admin/drive/connection", Value::Null),
        ("POST", "/v1/admin/drive/oauth/start", json!({})),
        ("POST", "/v1/admin/drive/disconnect", json!({})),
        (
            "PUT",
            "/v1/admin/drive/client",
            json!({"clientId":"1-a.apps.googleusercontent.com","clientSecret":"GOCSPX-forbidden"}),
        ),
        (
            "POST",
            "/v1/admin/cover-search",
            json!({"apiKey":"test-key-never-used"}),
        ),
        ("POST", "/v1/admin/covers", json!({"data":"eA=="})),
        (
            "PATCH",
            "/v1/admin/assets/metadata",
            json!({"ids":[SOUND],"patch":{"name":"Forbidden"}}),
        ),
        (
            "POST",
            "/v1/admin/categories",
            json!({"name":"Forbidden","parentId":null}),
        ),
    ] {
        for identity in [token(ALICE, "aal2"), token(ALICE, "aal1")] {
            assert_eq!(
                request(&s, method, path, Some(&identity), body.clone())
                    .await
                    .0,
                StatusCode::FORBIDDEN,
                "{method} {path}"
            );
        }
    }
}
#[tokio::test]
async fn metadata_overrides_survive_source_rename_new_version_and_reset_to_latest_auto_value() {
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    fixture_audio(
        &d,
        dir.path(),
        "file_meta",
        "kick_136.wav",
        "folder_drums",
        71,
        false,
    );
    s.sources
        .catalog
        .add_root("root_main", "R9CLUB", true, false)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    let owner = token(OWNER, "aal2");
    let category = request(
        &s,
        "POST",
        "/v1/admin/categories",
        Some(&owner),
        json!({"name":"Thai House","parentId":null}),
    )
    .await;
    assert_eq!(category.0, StatusCode::OK);
    let category_id = category.1["id"].as_str().unwrap();
    let id: String = sqlx::query("SELECT sample_id FROM source_assets WHERE file_id='file_meta'")
        .fetch_one(&s.db)
        .await
        .unwrap()
        .try_get("sample_id")
        .unwrap();
    let body = json!({"patch":{"name":"Owner kick","instrument":"Percussion","tags":["curated"],"categoryIds":[category_id]},"reason":"Curated for the workspace"});
    assert_eq!(
        request(
            &s,
            "PATCH",
            &format!("/v1/admin/assets/{id}/metadata"),
            Some(&token(ALICE, "aal2")),
            body.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &s,
            "PATCH",
            &format!("/v1/admin/assets/{id}/metadata"),
            Some(&owner),
            body
        )
        .await
        .0,
        StatusCode::OK
    );
    fixture_audio(
        &d,
        dir.path(),
        "file_meta",
        "snare_140.wav",
        "folder_drums",
        72,
        true,
    );
    s.sources.tick(&s).await.unwrap();
    let current: String = sqlx::query(
        "SELECT sample_id FROM source_assets WHERE file_id='file_meta' AND sample_id!=$1",
    )
    .bind(&id)
    .fetch_one(&s.db)
    .await
    .unwrap()
    .try_get("sample_id")
    .unwrap();
    let assets = request(&s, "GET", "/v1/admin/assets", Some(&owner), Value::Null)
        .await
        .1;
    let asset = assets["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == current)
        .unwrap();
    assert_eq!(asset["name"], "Owner kick");
    assert_eq!(asset["instrument"], "Percussion");
    assert_eq!(asset["categoryIds"], json!([category_id]));
    assert_eq!(asset["filename"], "snare_140.wav");
    let reset = request(
        &s,
        "PATCH",
        &format!("/v1/admin/assets/{current}/metadata"),
        Some(&owner),
        json!({"resetFields":["name","instrument","tags"]}),
    )
    .await;
    assert_eq!(reset.0, StatusCode::OK);
    assert_eq!(reset.1["name"], "snare 140");
    assert_eq!(reset.1["instrument"], "Drums");
    assert_eq!(reset.1["categoryIds"], json!([category_id]));
    assert!(
        s.sources
            .catalog
            .library
            .search(&r9_cloud_library::SearchQuery {
                text: "snare".into(),
                ..Default::default()
            })
            .unwrap()
            .total
            > 0
    );
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    assert!(d.lock().unwrap().downloads.is_empty());
    server.abort();
}
#[tokio::test]
async fn metadata_bulk_validates_all_targets_before_mutating_and_rejects_paths() {
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    fixture_audio(
        &d,
        dir.path(),
        "file_bulk",
        "kick.wav",
        "folder_drums",
        73,
        false,
    );
    s.sources
        .catalog
        .add_root("root_main", "R9CLUB", true, false)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    let id: String = sqlx::query("SELECT sample_id FROM source_assets WHERE file_id='file_bulk'")
        .fetch_one(&s.db)
        .await
        .unwrap()
        .try_get("sample_id")
        .unwrap();
    let owner = token(OWNER, "aal2");
    assert_eq!(
        request(
            &s,
            "PATCH",
            "/v1/admin/assets/metadata",
            Some(&owner),
            json!({"ids":[id],"patch":{"tags":["bulk"]},"resetFields":[]})
        )
        .await
        .0,
        StatusCode::OK
    );
    for patch in [
        json!({"filename":"../../secret"}),
        json!({"bpm":-4}),
        json!({"categoryIds":["unknown"]}),
    ] {
        assert_eq!(
            request(
                &s,
                "PATCH",
                &format!("/v1/admin/assets/{id}/metadata"),
                Some(&owner),
                json!({"patch":patch})
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        request(
            &s,
            "PATCH",
            "/v1/admin/assets/metadata",
            Some(&owner),
            json!({"ids":[id,"missing"],"patch":{"name":"Should not change"}})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let name: String = sqlx::query("SELECT name FROM samples WHERE id=$1")
        .bind(&id)
        .fetch_one(&s.db)
        .await
        .unwrap()
        .try_get("name")
        .unwrap();
    assert_eq!(name, "kick");
    server.abort();
}
#[tokio::test]
async fn oauth_pkce_flow_is_owner_bound_encrypted_expiring_and_single_use() {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let (_dir, mut s) = setup().await;
    let config = Arc::make_mut(&mut s.config);
    config.google_client_id = "client-test".into();
    config.google_client_secret = "secret-test".into();
    let result = request(
        &s,
        "POST",
        "/v1/admin/drive/oauth/start",
        Some(&token(OWNER, "aal2")),
        json!({}),
    )
    .await;
    assert_eq!(result.0, StatusCode::OK);
    let url = url::Url::parse(result.1["url"].as_str().unwrap()).unwrap();
    let params = url
        .query_pairs()
        .collect::<std::collections::HashMap<_, _>>();
    assert_eq!(url.host_str(), Some("accounts.google.com"));
    assert_eq!(params["code_challenge_method"], "S256");
    assert!(params["scope"].contains("drive.file"));
    assert!(params["scope"].contains("drive.readonly"));
    let row = sqlx::query("SELECT owner_id,verifier FROM drive_oauth_flows WHERE state_hash=$1")
        .bind(result.1["flowId"].as_str())
        .fetch_one(&s.db)
        .await
        .unwrap();
    assert_eq!(row.try_get::<String, _>("owner_id").unwrap(), OWNER);
    let sealed = row.try_get::<String, _>("verifier").unwrap();
    let verifier = crate::connections::unseal(&s.config, &sealed).unwrap();
    assert_ne!(sealed, verifier);
    assert_eq!(
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(Sha256::digest(verifier.as_bytes())),
        params["code_challenge"]
    );
    let path = format!(
        "/v1/oauth/google/callback?state={}&error=access_denied",
        params["state"]
    );
    assert_eq!(
        request(&s, "GET", &path, None, Value::Null).await.0,
        StatusCode::BAD_REQUEST
    );
    let replay = request(&s, "GET", &path, None, Value::Null).await;
    assert!(replay.1["error"].as_str().unwrap().contains("already used"));
    assert_eq!(
        request(
            &s,
            "GET",
            "/v1/oauth/google/callback?state=bad&code=bad",
            None,
            Value::Null
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let mut tampered = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(sealed)
        .unwrap();
    tampered[15] ^= 1;
    assert!(crate::connections::unseal(
        &s.config,
        &base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(tampered)
    )
    .is_err());
}
#[tokio::test]
async fn fst_discovery_inspection_and_download_remain_outside_audio_pipeline() {
    use sha2::{Digest, Sha256};
    let (_dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    let version = b"21.2.2\0";
    let mut events = vec![199, version.len() as u8];
    events.extend(version);
    let mut bytes = b"FLhd\x06\0\0\0\x40\0\0\0\0\0FLdt".to_vec();
    bytes.extend((events.len() as u32).to_le_bytes());
    bytes.extend(events);
    let mut file = fixture_file("file_fst", "Master chain.fst", "folder_drums", false);
    file.mime_type = "application/octet-stream".into();
    file.size = bytes.len().to_string();
    file.sha256_checksum = hex::encode(Sha256::digest(&bytes));
    {
        let mut state = d.lock().unwrap();
        state.files.insert(file.id.clone(), file);
        state.bytes.insert("file_fst".into(), bytes.clone());
    }
    s.sources
        .catalog
        .add_root("root_main", "R9CLUB", true, false)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    assert!(d.lock().unwrap().downloads.is_empty());
    let presets = request(
        &s,
        "GET",
        "/v1/presets",
        Some(&token(ALICE, "aal1")),
        Value::Null,
    )
    .await;
    assert_eq!(presets.0, StatusCode::OK);
    let id = presets.1["items"][0]["id"].as_str().unwrap();
    assert_eq!(id.len(), 64);
    assert_eq!(presets.1["total"], 1);
    assert_eq!(presets.1["items"][0]["inspectionStatus"], "uninspected");
    assert_eq!(
        request(
            &s,
            "POST",
            &format!("/v1/admin/presets/{id}/inspect"),
            Some(&token(ALICE, "aal2")),
            json!({})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let inspected = request(
        &s,
        "POST",
        &format!("/v1/admin/presets/{id}/inspect"),
        Some(&token(OWNER, "aal2")),
        json!({}),
    )
    .await;
    assert_eq!(inspected.0, StatusCode::OK);
    assert_eq!(inspected.1["savedWithFlVersion"], "21.2.2");
    let manifest = request(
        &s,
        "POST",
        &format!("/v1/presets/{id}/download"),
        Some(&token(ALICE, "aal1")),
        json!({}),
    )
    .await;
    assert_eq!(manifest.0, StatusCode::OK);
    assert_eq!(manifest.1["sha256"], hex::encode(Sha256::digest(&bytes)));
    assert_eq!(manifest.1["preset"]["assetKind"], "preset");
    assert_eq!(s.sources.catalog.library.stats().unwrap().samples, 0);
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    let filtered = request(
        &s,
        "GET",
        "/v1/presets?presetType=mixer",
        Some(&token(ALICE, "aal1")),
        Value::Null,
    )
    .await;
    assert_eq!(filtered.1["total"], 1);
    assert_eq!(
        request(
            &s,
            "GET",
            "/v1/presets?presetType=channel",
            Some(&token(ALICE, "aal1")),
            Value::Null
        )
        .await
        .1["total"],
        0
    );
    server.abort();
}

async fn drive_generate(
    axum::extract::State(d): axum::extract::State<DriveState>,
) -> axum::Json<Value> {
    let mut state = d.lock().unwrap();
    state.next_id += 1;
    axum::Json(json!({"ids":[format!("generated_{}",state.next_id)]}))
}
async fn drive_move(
    axum::extract::State(d): axum::extract::State<DriveState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> axum::Json<Value> {
    let mut state = d.lock().unwrap();
    let f = state.files.get_mut(&id).unwrap();
    if let Some(remove) = q.get("removeParents") {
        f.parents.retain(|p| !remove.split(',').any(|r| p == r));
    }
    if let Some(add) = q.get("addParents") {
        f.parents.push(add.clone());
    }
    axum::Json(json!(f))
}
async fn drive_create(
    axum::extract::State(d): axum::extract::State<DriveState>,
    axum::Json(v): axum::Json<Value>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let file: r9_cloud_library::cloud::DriveFile = serde_json::from_value(v.clone()).unwrap();
    let mut state = d.lock().unwrap();
    if state.files.contains_key(&file.id) {
        return StatusCode::CONFLICT.into_response();
    }
    state
        .properties
        .insert(file.id.clone(), v["appProperties"].clone());
    state.files.insert(file.id.clone(), file);
    axum::Json(v).into_response()
}
async fn drive_upload_start(
    axum::extract::State(d): axum::extract::State<DriveState>,
    axum::Json(v): axum::Json<Value>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let id = v["id"].as_str().unwrap().to_owned();
    let mut state = d.lock().unwrap();
    assert!(!state.files.contains_key(&id));
    state.upload_starts += 1;
    state.sessions.insert(id.clone(), (v, vec![]));
    let location = format!("{}/session/{id}", state.base_url);
    (
        [(axum::http::header::LOCATION, location)],
        axum::Json(json!({})),
    )
        .into_response()
}
async fn drive_upload_chunk(
    axum::extract::State(d): axum::extract::State<DriveState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    use sha2::{Digest, Sha256};
    let mut state = d.lock().unwrap();
    let range = headers
        .get("content-range")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    if range.starts_with("bytes */") {
        let session = state.sessions.get(&id).unwrap();
        let len = session.1.len();
        if let Some(file) = state.files.get(&id) {
            return axum::Json(json!(file)).into_response();
        }
        let mut response = axum::http::Response::builder().status(308);
        if len > 0 {
            response = response.header("range", format!("bytes=0-{}", len - 1));
        }
        return response.body(Body::empty()).unwrap();
    }
    let (span, size) = range
        .strip_prefix("bytes ")
        .unwrap()
        .split_once('/')
        .unwrap();
    let (start, end) = span.split_once('-').unwrap();
    let start = start.parse::<usize>().unwrap();
    let end = end.parse::<usize>().unwrap();
    let size = size.parse::<usize>().unwrap();
    assert_eq!(end - start + 1, body.len());
    state.uploaded_offsets.push(start as u64);
    let session = state.sessions.get_mut(&id).unwrap();
    assert_eq!(session.1.len(), start);
    session.1.extend(&body);
    let n = session.1.len();
    let metadata = session.0.clone();
    if n < size {
        if state.interrupt_upload_once {
            state.interrupt_upload_once = false;
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        return axum::http::Response::builder()
            .status(308)
            .header("range", format!("bytes=0-{}", n - 1))
            .body(Body::empty())
            .unwrap();
    }
    let bytes = state.sessions[&id].1.clone();
    let mut file: r9_cloud_library::cloud::DriveFile =
        serde_json::from_value(metadata.clone()).unwrap();
    file.version = "1".into();
    file.size = bytes.len().to_string();
    file.sha256_checksum = hex::encode(Sha256::digest(&bytes));
    state
        .properties
        .insert(id.clone(), metadata["appProperties"].clone());
    state.files.insert(id.clone(), file.clone());
    state.bytes.insert(id, bytes);
    axum::Json(json!(file)).into_response()
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloud_zip_resumes_chunks_verifies_publishes_and_reconciles_without_local_archive() {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let (_dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut original = vec![42u8; 8 * 1024 * 1024 + 12345];
    original[..4].copy_from_slice(b"FLhd");
    writer
        .start_file("Pack/Chains/Master.fst", options)
        .unwrap();
    writer.write_all(&original).unwrap();
    writer.start_file("Pack/readme.txt", options).unwrap();
    writer.write_all(b"licensed content").unwrap();
    writer.start_file("Pack/install.sh", options).unwrap();
    writer.write_all(b"skipped").unwrap();
    let archive = writer.finish().unwrap().into_inner();
    let mut file = fixture_file("file_extract", "Producer.zip", "folder_pack", false);
    file.mime_type = "application/zip".into();
    file.size = archive.len().to_string();
    file.sha256_checksum = hex::encode(Sha256::digest(&archive));
    {
        let mut state = d.lock().unwrap();
        state.files.insert(file.id.clone(), file.clone());
        state.bytes.insert(file.id.clone(), archive);
        state.interrupt_upload_once = true;
    }
    s.sources
        .catalog
        .add_root("root_main", "R9CLUB", true, true)
        .unwrap();
    crate::drive_extract::set_zip_mode(&s, "root_main", "extract-drive")
        .await
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    // Legacy recovery fixture: production no longer schedules extraction.
    let extraction_root=s.sources.catalog.roots().unwrap().remove(0);
    crate::drive_extract::enqueue(&s,&extraction_root,&file).await.unwrap();

    let job: String = sqlx::query("SELECT id FROM drive_archive_jobs")
        .fetch_one(&s.db)
        .await
        .unwrap()
        .try_get("id")
        .unwrap();
    sqlx::query("UPDATE drive_archive_jobs SET state='running' WHERE id=$1")
        .bind(&job)
        .execute(&s.db)
        .await
        .unwrap();
    assert!(crate::drive_extract::run(&s, &job).await.is_err());
    assert_eq!(
        d.lock()
            .unwrap()
            .uploaded_offsets
            .iter()
            .filter(|&&offset| offset == 0)
            .count(),
        2
    );
    let rows=sqlx::query("SELECT upload_session,state FROM drive_archive_entries WHERE job_id=$1 ORDER BY entry_index").bind(&job).fetch_all(&s.db).await.unwrap();
    let sealed: String = rows[0].try_get("upload_session").unwrap();
    assert!(!sealed.is_empty());
    assert!(!sealed.contains("http"));
    assert_eq!(rows[0].try_get::<String, _>("state").unwrap(), "uploading");
    crate::drive_extract::run(&s, &job).await.unwrap();
    let row = sqlx::query("SELECT completed_entries,state FROM drive_archive_jobs WHERE id=$1")
        .bind(&job)
        .fetch_one(&s.db)
        .await
        .unwrap();
    assert_eq!(row.try_get::<String, _>("state").unwrap(), "complete");
    assert_eq!(row.try_get::<i64, _>("completed_entries").unwrap(), 2);
    assert_eq!(
        d.lock().unwrap().uploaded_offsets,
        vec![0, 0, 8 * 1024 * 1024]
    );
    assert_eq!(d.lock().unwrap().upload_starts, 2);
    let preset = request(
        &s,
        "GET",
        "/v1/presets",
        Some(&token(ALICE, "aal1")),
        Value::Null,
    )
    .await
    .1;
    assert_eq!(preset["total"], 1);
    assert_eq!(preset["items"][0]["pack"], "Pack");
    let origin = sqlx::query("SELECT file_id FROM asset_registry WHERE asset_kind='preset'")
        .fetch_one(&s.db)
        .await
        .unwrap()
        .try_get::<String, _>("file_id")
        .unwrap();
    assert_eq!(d.lock().unwrap().bytes[&origin], original);
    assert_eq!(
        crate::drive_extract::origin(&s, &origin)
            .await
            .unwrap()
            .unwrap()["entryPath"],
        "Pack/Chains/Master.fst"
    );
    let root = s.sources.catalog.roots().unwrap().remove(0);
    s.sources.scan_root(&s, &root).await.unwrap();
    assert_eq!(
        request(
            &s,
            "GET",
            "/v1/presets",
            Some(&token(ALICE, "aal1")),
            Value::Null
        )
        .await
        .1["total"],
        1
    );
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    assert_eq!(
        std::fs::read_dir(s.sources.staging_dir().unwrap())
            .unwrap()
            .count(),
        0
    );
    assert!(d.lock().unwrap().files.contains_key("file_extract"));
    server.abort();
}

#[tokio::test]
async fn covers_are_normalized_private_inherited_and_hidden_when_pack_is_unpublished() {
    use axum::routing::{get, post};
    use base64::Engine;
    let (dir, mut s) = setup().await;
    let (d, drive_server) = drive_setup(&mut s).await;
    fixture_audio(
        &d,
        dir.path(),
        "file_cover",
        "kick.wav",
        "folder_drums",
        90,
        false,
    );
    s.sources
        .catalog
        .add_root("root_main", "R9CLUB", true, false)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    let objects = Arc::new(std::sync::Mutex::new(std::collections::HashMap::<
        String,
        Vec<u8>,
    >::new()));
    let captured = objects.clone();
    let app=axum::Router::new()
        .route("/storage/v1/bucket/samplevault-covers",get(||async{axum::Json(json!({"public":false}))}))
        .route("/storage/v1/object/samplevault-covers/{*path}",post(move|axum::extract::Path(path):axum::extract::Path<String>,headers:axum::http::HeaderMap,body:axum::body::Bytes|{let captured=captured.clone();async move{assert_eq!(headers.get("apikey").unwrap(),"fixture-secret");assert_eq!(headers.get("content-type").unwrap(),"image/webp");captured.lock().unwrap().insert(path,body.to_vec());axum::Json(json!({"Key":"stored"}))}}))
        .route("/storage/v1/object/sign/samplevault-covers/{*path}",post(|axum::extract::Path(path):axum::extract::Path<String>|async move{axum::Json(json!({"signedURL":format!("/object/sign/samplevault-covers/{path}?token=fixture")}))}));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let storage_server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let config = Arc::make_mut(&mut s.config);
    config.supabase_url = format!("http://{address}");
    config.supabase_secret_key = "fixture-secret".into();
    let mut image = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(1200, 800)
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    let owner = token(OWNER, "aal2");
    let uploaded = request(
        &s,
        "POST",
        "/v1/admin/covers",
        Some(&owner),
        json!({"data":base64::engine::general_purpose::STANDARD.encode(image.into_inner())}),
    )
    .await;
    assert_eq!(uploaded.0, StatusCode::OK);
    let cover = uploaded.1["coverAssetId"].as_str().unwrap();
    let oversized_json = request(
        &s,
        "POST",
        "/v1/admin/covers",
        Some(&owner),
        json!({"data":base64::engine::general_purpose::STANDARD.encode(vec![0u8;2*1024*1024])}),
    )
    .await;
    assert_eq!(oversized_json.0,StatusCode::BAD_REQUEST,"Route accepts bounded cover uploads larger than the default JSON limit before image validation");
    assert_eq!(objects.lock().unwrap().len(), 2);
    for (key, data) in objects.lock().unwrap().iter() {
        assert_eq!(image::guess_format(data).unwrap(), image::ImageFormat::WebP);
        assert_eq!(
            image::load_from_memory(data).unwrap().width(),
            if key.ends_with("256.webp") { 256 } else { 1024 }
        );
    }
    assert_eq!(
        request(&s, "GET", &format!("/v1/covers/{cover}"), None, Value::Null)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let row=sqlx::query("SELECT sample_id,pack_id FROM source_assets JOIN samples ON id=sample_id WHERE file_id='file_cover'").fetch_one(&s.db).await.unwrap();
    let id: String = row.try_get("sample_id").unwrap();
    let pack: String = row.try_get("pack_id").unwrap();
    let mut colored = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        300,
        300,
        image::Rgb([240, 100, 100]),
    ))
    .write_to(&mut colored, image::ImageFormat::Png)
    .unwrap();
    let colored = colored.into_inner();
    let mut file = fixture_file("file_image", "cover.png", "folder_drums", false);
    file.mime_type = "image/png".into();
    file.size = colored.len().to_string();
    file.version = "color-v1".into();
    {
        let mut fixture = d.lock().unwrap();
        fixture.files.insert(file.id.clone(), file.clone());
        fixture.bytes.insert(file.id.clone(), colored);
    }
    let root = s.sources.catalog.roots().unwrap().remove(0);
    s.sources
        .catalog
        .upsert(&root, &file, "incremental")
        .unwrap();
    crate::covers::discover(&s, &root, &file).await.unwrap();
    crate::covers::work_one(&s).await.unwrap();
    let automatic: String = sqlx::query("SELECT cover_asset_id FROM samples WHERE id=$1")
        .bind(&id)
        .fetch_one(&s.db)
        .await
        .unwrap()
        .try_get("cover_asset_id")
        .unwrap();
    assert_ne!(automatic, cover);
    assert!(!automatic.is_empty());
    assert_eq!(
        request(
            &s,
            "PUT",
            &format!("/v1/admin/packs/{pack}/cover"),
            Some(&owner),
            json!({"coverAssetId":cover})
        )
        .await
        .0,
        StatusCode::OK
    );
    let signed = request(&s, "GET", &format!("/v1/covers/{cover}"), None, Value::Null).await;
    assert_eq!(signed.0, StatusCode::OK);
    assert!(signed.1["url"]
        .as_str()
        .unwrap()
        .contains("/storage/v1/object/sign/"));
    assert_eq!(signed.1["contentType"], "image/webp");
    assert_eq!(
        sqlx::query("SELECT cover_asset_id FROM samples WHERE id=$1")
            .bind(&id)
            .fetch_one(&s.db)
            .await
            .unwrap()
            .try_get::<String, _>("cover_asset_id")
            .unwrap(),
        cover
    );
    assert_eq!(
        request(
            &s,
            "PUT",
            &format!("/v1/admin/assets/{id}/cover"),
            Some(&owner),
            json!({"coverAssetId":automatic})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        sqlx::query("SELECT cover_asset_id FROM samples WHERE id=$1")
            .bind(&id)
            .fetch_one(&s.db)
            .await
            .unwrap()
            .try_get::<String, _>("cover_asset_id")
            .unwrap(),
        automatic
    );
    assert_eq!(
        request(
            &s,
            "PUT",
            &format!("/v1/admin/assets/{id}/cover"),
            Some(&owner),
            json!({"coverAssetId":null})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        sqlx::query("SELECT cover_asset_id FROM samples WHERE id=$1")
            .bind(&id)
            .fetch_one(&s.db)
            .await
            .unwrap()
            .try_get::<String, _>("cover_asset_id")
            .unwrap(),
        cover
    );
    sqlx::query("UPDATE packs SET status='draft' WHERE id=$1")
        .bind(&pack)
        .execute(&s.db)
        .await
        .unwrap();
    assert_eq!(
        request(&s, "GET", &format!("/v1/covers/{cover}"), None, Value::Null)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    storage_server.abort();
    drive_server.abort();
}

#[tokio::test]
async fn root_pause_and_legacy_zip_switch_cannot_leave_drive_writes_running() {
    let (_dir, s) = setup().await;
    s.sources
        .catalog
        .add_root("root_main", "Main", true, true)
        .unwrap();
    crate::drive_extract::set_zip_mode(&s, "root_main", "extract-drive")
        .await
        .unwrap();
    let root = s.sources.catalog.roots().unwrap().remove(0);
    let mut file = fixture_file("zip_switch", "pack.zip", "root_main", false);
    file.size = "100".into();
    crate::drive_extract::enqueue(&s, &root, &file)
        .await
        .unwrap();
    let owner = token(OWNER, "aal2");
    for action in ["pause", "resume"] {
        assert_eq!(
            request(
                &s,
                "PUT",
                "/v1/admin/sources/root_main",
                Some(&owner),
                json!({"action":action})
            )
            .await
            .0,
            StatusCode::OK
        );
        let state: String = sqlx::query("SELECT state FROM drive_archive_jobs")
            .fetch_one(&s.db)
            .await
            .unwrap()
            .try_get("state")
            .unwrap();
        assert_eq!(
            state,
            if action == "pause" {
                "paused"
            } else {
                "queued"
            }
        );
    }
    assert_eq!(
        request(
            &s,
            "PUT",
            "/v1/admin/sources/root_main",
            Some(&owner),
            json!({"action":"autoZipOff"})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        crate::drive_extract::zip_mode(&s, &root).await.unwrap(),
        "off"
    );
    assert_eq!(
        request(
            &s,
            "PUT",
            "/v1/admin/sources/root_main",
            Some(&owner),
            json!({"action":"autoZipOn"})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        crate::drive_extract::zip_mode(&s, &root).await.unwrap(),
        "index"
    );
}

#[tokio::test]
async fn catalog_prepares_waveforms_before_listen_and_deduplicates_preview_requests() {
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    long_fixture_audio(&d, dir.path());
    s.sources
        .catalog
        .add_root("root_main", "Hidden Drive Label", true, false)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    assert!(crate::catalog_audio::work_one(&s).await.unwrap());
    let rows = s
        .sources
        .catalog
        .library
        .search(&r9_cloud_library::SearchQuery::default())
        .unwrap();
    let sample = &rows.samples[0];
    assert_eq!(sample.analysis_state, "ready");
    assert_eq!(sample.waveform.len(), 160);
    let events = request(&s, "GET", "/v1/catalog/changes", None, Value::Null)
        .await
        .1;
    assert!(events["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["sample"]["waveform"]
            .as_array()
            .is_some_and(|v| v.len() == 160)));
    assert_eq!(sample.pack, "Night");
    assert!(!sample
        .tags
        .iter()
        .any(|tag| tag.contains("Hidden Drive Label")));
    let before = d.lock().unwrap().ranges.len();
    let (a, b) = tokio::join!(
        s.sources.preview_on_demand(&s, &sample.id),
        s.sources.preview_on_demand(&s, &sample.id)
    );
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(before, d.lock().unwrap().ranges.len());
    {
        let state = d.lock().unwrap();
        let received: u64 = state
            .ranges
            .iter()
            .map(|(_, start, end)| end - start + 1)
            .sum();
        assert!(received < state.bytes["file_long"].len() as u64);
    }
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    assert_eq!(
        std::fs::read_dir(s.sources.staging_dir().unwrap())
            .unwrap()
            .count(),
        0
    );
    server.abort();
}

#[tokio::test]
async fn archive_range_pages_are_reused_in_ram_and_scoped_to_content_version() {
    use std::io::Read;
    let (_dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    let mut file = fixture_file("archive_cache", "Pack.zip", "folder_pack", false);
    file.size = (9 * 1024 * 1024).to_string();
    d.lock()
        .unwrap()
        .bytes
        .insert(file.id.clone(), vec![5; 9 * 1024 * 1024]);
    for _ in 0..2 {
        let mut input = crate::remote_audio::RemoteAudio::archive(&s, &file).unwrap();
        tokio::task::spawn_blocking(move || {
            let mut bytes = [0; 64];
            input.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, [5; 64]);
        })
        .await
        .unwrap();
    }
    assert_eq!(d.lock().unwrap().ranges.len(), 1);
    file.version = "2".into();
    let mut input = crate::remote_audio::RemoteAudio::archive(&s, &file).unwrap();
    tokio::task::spawn_blocking(move || {
        let mut bytes = [0; 64];
        input.read_exact(&mut bytes).unwrap();
    })
    .await
    .unwrap();
    assert_eq!(d.lock().unwrap().ranges.len(), 2);
    assert!(s.sources.archive_pages.lock().unwrap().len() <= 4);
    server.abort();
}

#[tokio::test]
async fn one_zip_keeps_same_named_packs_separate_and_original_delivery_uses_selected_entry() {
    use sha2::Digest;
    use std::io::Write;
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    let wave = dir.path().join("source.wav");
    r9_cloud_library::audio::write_wav(
        &wave,
        &r9_cloud_library::demo::synthesize("Drums", 128., 3),
    )
    .unwrap();
    let audio = std::fs::read(wave).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for path in [
        "Bundle/Producer A/AS Past 1/House/Drums/kick.wav",
        "Bundle/Producer A/AS Past 1/House/Bass/bass.wav",
        "Bundle/Producer B/AS Past 1/Trap/Drums/kick.wav",
    ] {
        writer
            .start_file(
                path,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(&audio).unwrap();
    }
    let bytes = writer.finish().unwrap().into_inner();
    let mut file = fixture_file("zip_multi_pack", "Bundle.zip", "folder_pack", false);
    file.size = bytes.len().to_string();
    file.mime_type = "application/zip".into();
    file.sha256_checksum = hex::encode(sha2::Sha256::digest(&bytes));
    {
        let mut drive = d.lock().unwrap();
        drive.files.insert(file.id.clone(), file.clone());
        drive.bytes.insert(file.id.clone(), bytes);
    }
    s.sources
        .catalog
        .add_root("root_main", "Private Drive Root", true, true)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    process_fixture_jobs(&s).await;
    let rows=sqlx::query("SELECT s.id,s.pack_id,s.genre,s.instrument,p.title FROM samples s JOIN source_assets a ON a.sample_id=s.id JOIN packs p ON p.id=s.pack_id WHERE a.file_id=$1 ORDER BY s.id").bind(&file.id).fetch_all(&s.db).await.unwrap();
    assert_eq!(rows.len(), 3);
    let packs = rows
        .iter()
        .map(|r| r.get::<String, _>("pack_id"))
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(packs.len(), 2);
    assert!(rows
        .iter()
        .all(|r| r.get::<String, _>("title") == "AS Past 1"));
    assert!(rows.iter().any(|r| r.get::<String, _>("genre") == "House"));
    assert!(rows.iter().any(|r| r.get::<String, _>("genre") == "Trap"));
    let id = rows[0].get::<String, _>("id");
    let before = d.lock().unwrap().ranges.len();
    let preview = s.sources.preview_on_demand(&s, &id).await.unwrap();
    assert!(
        r9_cloud_library::audio::decode(&preview)
            .unwrap()
            .duration()
            > 0.
    );
    assert!(
        d.lock().unwrap().ranges.len() - before <= 3,
        "Preview must not visit every other member header"
    );
    let original = s.sources.asset(&s, &id).await.unwrap();
    assert_eq!(std::fs::read(original).unwrap(), audio);
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    let details = request(
        &s,
        "GET",
        "/v1/admin/assets?limit=100",
        Some(&token(OWNER, "aal1")),
        Value::Null,
    )
    .await;
    assert_eq!(details.0, StatusCode::OK);
    let details = details.1["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .unwrap();
    assert!(details["archiveProvenance"]["entryPath"]
        .as_str()
        .unwrap()
        .contains("Producer "));
    assert_eq!(details["archiveProvenance"]["attribution"], "unassigned");
    server.abort();
}

#[tokio::test]
async fn conflicting_automatic_genre_can_be_reviewed_and_manual_override_survives_reset_projection()
{
    let (_dir, s) = setup().await;
    sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,created_at) VALUES($1,'sample',$1,$2,0)").bind(SOUND).bind(PACK).execute(&s.db).await.unwrap();
    let mut base = json!({"id":SOUND,"name":"kick","filename":"kick.wav","packId":PACK,"genre":"Uncategorized","instrument":"Drums","kind":"One-shot","tags":[],"categoryIds":[],"classification":r9_cloud_library::taxonomy::classify("House/Trap/Drums/kick.wav")});
    crate::metadata::record_base(&s, SOUND, &base)
        .await
        .unwrap();
    crate::metadata::sync_sample(&s, SOUND).await.unwrap();
    let r = request(
        &s,
        "GET",
        "/v1/admin/assets?review=true",
        Some(&token(OWNER, "aal1")),
        Value::Null,
    )
    .await;
    assert_eq!(r.0, StatusCode::OK);
    assert!(r.1["assets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["id"] == SOUND));
    let mutation=request(&s,"PATCH",&format!("/v1/admin/assets/{SOUND}/metadata"),Some(&token(OWNER,"aal1")),json!({"patch":{"genre":"House"},"resetFields":[],"reason":"Owner checked pack documentation"})).await;
    assert_eq!(mutation.0, StatusCode::OK);
    base["name"] = json!("Renamed kick");
    crate::metadata::record_base(&s, SOUND, &base)
        .await
        .unwrap();
    crate::metadata::sync_sample(&s, SOUND).await.unwrap();
    let r = request(
        &s,
        "GET",
        "/v1/admin/assets?limit=100",
        Some(&token(OWNER, "aal1")),
        Value::Null,
    )
    .await;
    let effective = r.1["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == SOUND)
        .unwrap();
    assert_eq!(effective["genre"], "House");
    assert_eq!(effective["classification"]["genre"]["status"], "manual");
    assert_eq!(effective["classification"]["needsReview"], false);
}

fn sampledrive_pack() -> Value {
    json!({"id":77682,"title":"Test Sample Pack","url":"https://www.sampledrive.org/test/","size":"12 MB","download":"http://link99.bid/test","category":"Sample Packs"})
}
#[tokio::test]
async fn sampledrive_owner_ingestion_is_idempotent_and_does_not_publish_source_links() {
    let (_dir, s) = setup().await;
    let body = json!({"packs":[sampledrive_pack()]});
    for (method, path, payload) in [
        ("GET", "/v1/admin/sampledrive", Value::Null),
        ("POST", "/v1/admin/sampledrive/import-json", body.clone()),
        ("POST", "/v1/admin/sampledrive/sync", json!({"page":1})),
        (
            "POST",
            "/v1/admin/sampledrive/import",
            json!({"postId":77682,"rootId":"root_main"}),
        ),
        ("POST", "/v1/admin/sampledrive/jobs/nope/retry", json!({})),
    ] {
        assert_eq!(
            request(&s, method, path, None, payload.clone()).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            request(&s, method, path, Some(&token(ALICE, "aal1")), payload)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }
    let owner = token(OWNER, "aal1");
    for _ in 0..2 {
        assert_eq!(
            request(
                &s,
                "POST",
                "/v1/admin/sampledrive/import-json",
                Some(&owner),
                body.clone()
            )
            .await
            .0,
            StatusCode::OK
        );
    }
    let list = request(
        &s,
        "GET",
        "/v1/admin/sampledrive?text=sample",
        Some(&owner),
        Value::Null,
    )
    .await;
    assert_eq!(list.0, StatusCode::OK);
    assert_eq!(list.1["total"], 1);
    assert_eq!(list.1["packs"][0]["id"], 77682);
    let samples: i64 = sqlx::query("SELECT COUNT(*) AS n FROM samples")
        .fetch_one(&s.db)
        .await
        .unwrap()
        .get("n");
    assert_eq!(
        samples, 1,
        "Discovery must not publish fake playable samples"
    );
    let mut invalid = sampledrive_pack();
    invalid["direct"] = json!("http://169.254.169.254/latest/meta-data/");
    assert_eq!(
        request(
            &s,
            "POST",
            "/v1/admin/sampledrive/import-json",
            Some(&owner),
            json!({"packs":[invalid]})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let mut wrong = sampledrive_pack();
    wrong["category"] = json!("Plugins");
    assert_eq!(
        request(
            &s,
            "POST",
            "/v1/admin/sampledrive/import-json",
            Some(&owner),
            json!({"packs":[wrong]})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sampledrive_zip_import_checks_files_moves_completed_pack_and_recovers_without_duplicates()
{
    use std::io::Write;
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    s.sources
        .catalog
        .add_root("root_main", "Library", true, false)
        .unwrap();
    fixture_audio(
        &d,
        dir.path(),
        "source_audio",
        "kick_136.wav",
        "outside_watch",
        4,
        false,
    );
    let original = d.lock().unwrap().bytes["source_audio"].clone();
    let path = dir.path().join("samplepack.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("Drums/kick_136.wav", opts).unwrap();
    zip.write_all(&original).unwrap();
    zip.start_file("license.txt", opts).unwrap();
    zip.write_all(b"Fixture license").unwrap();
    zip.start_file("installer.exe", opts).unwrap();
    zip.write_all(b"Must not import").unwrap();
    zip.finish().unwrap();
    let owner = token(OWNER, "aal1");
    request(
        &s,
        "POST",
        "/v1/admin/sampledrive/import-json",
        Some(&owner),
        json!({"packs":[sampledrive_pack()]}),
    )
    .await;
    let queued = request(
        &s,
        "POST",
        "/v1/admin/sampledrive/import",
        Some(&owner),
        json!({"postId":77682,"rootId":"root_main"}),
    )
    .await;
    assert_eq!(queued.0, StatusCode::OK, "{:?}", queued.1);
    let job = queued.1["id"].as_str().unwrap();
    assert_eq!(
        request(
            &s,
            "POST",
            "/v1/admin/sampledrive/import",
            Some(&owner),
            json!({"postId":77682,"rootId":"root_main"})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request(
            &s,
            "POST",
            &format!("/v1/admin/sampledrive/jobs/{job}/cancel"),
            Some(&owner),
            json!({})
        )
        .await
        .0,
        StatusCode::OK
    );
    sqlx::query("UPDATE sampledrive_packs SET direct='https://files.example.com/expired.zip' WHERE id=77682").execute(&s.db).await.unwrap();
    assert_eq!(
        request(
            &s,
            "POST",
            &format!("/v1/admin/sampledrive/jobs/{job}/retry"),
            Some(&owner),
            json!({"directUrl":""})
        )
        .await
        .0,
        StatusCode::OK
    );
    let direct: String = sqlx::query("SELECT direct FROM sampledrive_packs WHERE id=77682")
        .fetch_one(&s.db)
        .await
        .unwrap()
        .get("direct");
    assert!(
        direct.is_empty(),
        "Clearing an expired direct URL must restore source-link resolution"
    );
    sqlx::query("UPDATE sampledrive_jobs SET state='running' WHERE id=$1")
        .bind(job)
        .execute(&s.db)
        .await
        .unwrap();
    {
        let mut fixture = d.lock().unwrap();
        fixture.files.insert(
            "source_archive".into(),
            fixture_file("source_archive", "pack.zip", "outside_watch", false),
        );
        fixture
            .bytes
            .insert("source_archive".into(), std::fs::read(&path).unwrap());
    }
    let response = s
        .http
        .get(format!(
            "{}/files/source_archive?alt=media",
            s.sources.api()
        ))
        .bearer_auth("fixture-drive-token")
        .send()
        .await
        .unwrap();
    let downloaded = dir.path().join("downloaded.zip");
    crate::sampledrive_import::download_response(&s, job, response, &downloaded)
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(&downloaded).unwrap(),
        std::fs::read(&path).unwrap()
    );
    crate::sampledrive_import::import_archive(&s, job, &downloaded)
        .await
        .unwrap();
    let result =
        sqlx::query("SELECT state,folder_id,completed_files FROM sampledrive_jobs WHERE id=$1")
            .bind(job)
            .fetch_one(&s.db)
            .await
            .unwrap();
    assert_eq!(result.get::<String, _>("state"), "complete");
    assert_eq!(result.get::<i64, _>("completed_files"), 2);
    let folder: String = result.get("folder_id");
    {
        let guard = d.lock().unwrap();
        assert!(guard.files[&folder].parents.contains(&"root_main".into()));
        assert!(!guard.files.values().any(|f| f.name == "installer.exe"));
        assert_eq!(guard.upload_starts, 2);
    }
    let root = s.sources.catalog.roots().unwrap().remove(0);
    s.sources.scan_root(&s, &root).await.unwrap();
    let row=sqlx::query("SELECT s.id,p.title FROM samples s JOIN packs p ON p.id=s.pack_id WHERE p.title='Test Sample Pack' AND s.status='published'").fetch_one(&s.db).await.unwrap();
    assert_eq!(row.get::<String, _>("title"), "Test Sample Pack");
    assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes, 0);
    // Crash after the Drive move but before committing completion: reconcile, do not redownload.
    sqlx::query("UPDATE sampledrive_jobs SET state='queued',phase='publish' WHERE id=$1")
        .bind(job)
        .execute(&s.db)
        .await
        .unwrap();
    assert!(crate::sampledrive_import::work_one(&s).await.unwrap());
    assert_eq!(d.lock().unwrap().upload_starts, 2);
    assert_eq!(
        request(
            &s,
            "GET",
            "/v1/admin/sampledrive",
            Some(&owner),
            Value::Null
        )
        .await
        .1["jobs"][0]["state"],
        "complete"
    );
    crate::pack_registry::reconcile(&s).await.unwrap();
    let count: i64 =
        sqlx::query("SELECT COUNT(*) AS n FROM canonical_pack_files WHERE state='complete'")
            .fetch_one(&s.db)
            .await
            .unwrap()
            .get("n");
    assert_eq!(count, 2);
    let before = d.lock().unwrap().upload_starts;
    crate::pack_registry::reconcile(&s).await.unwrap();
    assert_eq!(
        d.lock().unwrap().upload_starts,
        before,
        "Organization must move existing files, never reupload"
    );
    server.abort();
}

#[tokio::test]
async fn drive_extraction_of_multi_pack_archive_preserves_separate_paths_and_stable_pack_ids() {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let (dir, mut s) = setup().await;
    let (d, server) = drive_setup(&mut s).await;
    let path = dir.path().join("tiny.wav");
    r9_cloud_library::audio::write_wav(
        &path,
        &r9_cloud_library::audio::Audio {
            samples: vec![0.1; 1600],
            sample_rate: 16000,
            channels: 1,
        },
    )
    .unwrap();
    let audio = std::fs::read(path).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for name in [
        "Producer A/AS Past 1/Drums/kick.wav",
        "Producer B/AS Past 1/Drums/kick.wav",
    ] {
        writer
            .start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(&audio).unwrap();
    }
    let bytes = writer.finish().unwrap().into_inner();
    let mut file = fixture_file("zip_extract_multi", "Collection.zip", "folder_pack", false);
    file.size = bytes.len().to_string();
    file.sha256_checksum = hex::encode(Sha256::digest(&bytes));
    file.mime_type = "application/zip".into();
    {
        let mut drive = d.lock().unwrap();
        drive.files.insert(file.id.clone(), file.clone());
        drive.bytes.insert(file.id.clone(), bytes);
    }
    s.sources
        .catalog
        .add_root("root_main", "Root", true, true)
        .unwrap();
    crate::drive_extract::set_zip_mode(&s, "root_main", "extract-drive")
        .await
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    // Legacy recovery fixture: production no longer schedules extraction.
    let extraction_root=s.sources.catalog.roots().unwrap().remove(0);
    crate::drive_extract::enqueue(&s,&extraction_root,&file).await.unwrap();

    let job = sqlx::query("SELECT id FROM drive_archive_jobs")
        .fetch_one(&s.db)
        .await
        .unwrap()
        .get::<String, _>("id");
    sqlx::query("UPDATE drive_archive_jobs SET state='running' WHERE id=$1")
        .bind(&job)
        .execute(&s.db)
        .await
        .unwrap();
    crate::drive_extract::run(&s, &job).await.unwrap();
    let rows=sqlx::query("SELECT a.file_id,a.pack_id FROM asset_registry a JOIN source_assets x ON x.sample_id=a.id WHERE a.asset_kind='sample'").fetch_all(&s.db).await.unwrap();
    assert_eq!(rows.len(), 2);
    let pack_ids = rows
        .iter()
        .map(|r| r.get::<String, _>("pack_id"))
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(pack_ids.len(), 2);
    let mut parents = std::collections::HashSet::new();
    for row in rows {
        let id = row.get::<String, _>("file_id");
        let origin = crate::drive_extract::origin(&s, &id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(origin["packFolder"]["name"], "AS Past 1");
        assert!(origin["entryPath"]
            .as_str()
            .unwrap()
            .starts_with("Producer "));
        let drive = d.lock().unwrap();
        assert_eq!(drive.bytes[&id], audio);
        parents.insert(drive.files[&id].parents[0].clone());
    }
    assert_eq!(parents.len(), 2);
    s.sources.tick(&s).await.unwrap();
    let after =
        sqlx::query("SELECT DISTINCT pack_id FROM asset_registry WHERE asset_kind='sample'")
            .fetch_all(&s.db)
            .await
            .unwrap()
            .iter()
            .map(|r| r.get::<String, _>("pack_id"))
            .collect::<std::collections::HashSet<_>>();
    assert_eq!(after, pack_ids);
    assert_eq!(
        std::fs::read_dir(s.sources.staging_dir().unwrap())
            .unwrap()
            .count(),
        0
    );
    server.abort();
}

#[tokio::test]
async fn owner_can_merge_pack_projection_without_replacing_sample_identity() {
    let (_dir, s) = setup().await;
    let target = "00000000-0000-4000-8000-000000000099";
    sqlx::query(
        "INSERT INTO packs(id,title,status,created_at) VALUES($1,'Unified Pack','published',0)",
    )
    .bind(target)
    .execute(&s.db)
    .await
    .unwrap();
    let payload = json!({"sourceId":PACK,"targetId":target});
    assert_eq!(
        request(&s, "POST", "/v1/admin/pack-registry", None, payload.clone())
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &s,
            "POST",
            "/v1/admin/pack-registry",
            Some(&token(ALICE, "aal1")),
            payload.clone()
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &s,
            "POST",
            "/v1/admin/pack-registry",
            Some(&token(OWNER, "aal1")),
            payload
        )
        .await
        .0,
        StatusCode::OK
    );
    let row = sqlx::query("SELECT id,filename,pack_id FROM samples WHERE id=$1")
        .bind(SOUND)
        .fetch_one(&s.db)
        .await
        .unwrap();
    assert_eq!(row.get::<String, _>("pack_id"), target);
    assert_eq!(row.get::<String, _>("filename"), "test.wav");
    assert_eq!(
        crate::pack_registry::resolve(&s, PACK).await.unwrap(),
        target
    );
    assert_eq!(
        request(
            &s,
            "POST",
            "/v1/admin/pack-registry",
            Some(&token(OWNER, "aal1")),
            json!({"sourceId":target,"targetId":PACK})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn owner_pack_delete_purges_catalog_and_blocks_drive_reimport() {
    use r9_cloud_library::cloud::DriveFile;
    let (_dir, s) = setup().await;
    s.sources
        .catalog
        .add_root("root_main", "Fixture", true, false)
        .unwrap();
    let root = s.sources.catalog.roots().unwrap().remove(0);
    let file = DriveFile {
        id: "lifecycle_audio".into(),
        name: "kick.wav".into(),
        parents: vec![root.id.clone()],
        mime_type: "audio/wav".into(),
        size: "4096".into(),
        version: "1".into(),
        ..Default::default()
    };
    s.sources.catalog.upsert(&root, &file, "first").unwrap();
    s.sources
        .publish_file(&s, &root, &file, true)
        .await
        .unwrap();
    let pack:String=sqlx::query_scalar("SELECT pack_id FROM source_assets JOIN samples ON samples.id=source_assets.sample_id WHERE file_id='lifecycle_audio'").fetch_one(&s.db).await.unwrap();
    let path = format!("/v1/admin/pack-management/{pack}");
    assert_eq!(
        request(
            &s,
            "POST",
            &path,
            Some(&token(ALICE, "aal1")),
            json!({"action":"delete"})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let owner = token(OWNER, "aal1");
    assert_eq!(
        request(&s, "POST", &path, Some(&owner), json!({"action":"delete"}))
            .await
            .0,
        StatusCode::OK
    );
    // The pack is gone from R9 CLOUD immediately; Drive files are untouched.
    assert!(sqlx::query("SELECT id FROM packs WHERE id=$1")
        .bind(&pack)
        .fetch_optional(&s.db)
        .await
        .unwrap()
        .is_none());
    assert!(sqlx::query("SELECT id FROM samples WHERE pack_id=$1")
        .bind(&pack)
        .fetch_optional(&s.db)
        .await
        .unwrap()
        .is_none());
    assert!(sqlx::query("SELECT asset_id FROM asset_metadata_base WHERE asset_id IN(SELECT id FROM asset_registry WHERE pack_id=$1)")
        .bind(&pack)
        .fetch_optional(&s.db)
        .await
        .unwrap()
        .is_none());
    assert!(sqlx::query("SELECT logical_key FROM metadata_overrides WHERE logical_key=$1")
        .bind(format!("pack:{pack}"))
        .fetch_optional(&s.db)
        .await
        .unwrap()
        .is_none());
    // A Drive rescan must not re-import the purged pack.
    s.sources
        .publish_file(&s, &root, &file, true)
        .await
        .unwrap();
    assert!(sqlx::query("SELECT id FROM packs WHERE id=$1")
        .bind(&pack)
        .fetch_optional(&s.db)
        .await
        .unwrap()
        .is_none());
    let mut renamed = file.clone();
    renamed.name = "renamed_kick.wav".into();
    renamed.version = "2".into();
    s.sources
        .catalog
        .upsert(&root, &renamed, "renamed")
        .unwrap();
    s.sources
        .publish_file(&s, &root, &renamed, true)
        .await
        .unwrap();
    assert!(crate::management::excluded(&s, &root.id, &file.id)
        .await
        .unwrap());
    assert!(sqlx::query("SELECT id FROM packs WHERE id=$1")
        .bind(&pack)
        .fetch_optional(&s.db)
        .await
        .unwrap()
        .is_none());
    // Clients receive realtime removal events through the catalog delta.
    let delta = request(&s, "GET", "/v1/catalog/changes", None, Value::Null)
        .await
        .1;
    assert!(delta["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["action"] == "remove"));
    // Restore only applies to packs that still exist; a purged pack is gone.
    assert_eq!(
        request(&s, "POST", &path, Some(&owner), json!({"action":"restore"}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &s,
            "GET",
            "/v1/admin/drive/browse",
            Some(&token(ALICE, "aal1")),
            Value::Null
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn drive_browser_reports_live_children_and_existing_source() {
    let (_dir, mut s) = setup().await;
    let (_drive, server) = drive_setup(&mut s).await;
    s.sources
        .catalog
        .add_root("root_main", "Fixture", true, false)
        .unwrap();
    s.sources.tick(&s).await.unwrap();
    let (status, data) = request(
        &s,
        "GET",
        "/v1/admin/drive/browse?parent=root_main",
        Some(&token(OWNER, "aal1")),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{data}");
    let item = &data["items"][0];
    assert_eq!(item["id"], "folder_pack");
    assert_eq!(item["folder"], true);
    assert_eq!(item["rootId"], "root_main");
    let (status, _) = request(
        &s,
        "GET",
        "/v1/admin/drive/browse?parent=bad%27id",
        Some(&token(OWNER, "aal1")),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    server.abort();
}

#[tokio::test]
async fn owner_ui_capabilities_and_archive_routes_are_available() {
    let (_dir,s)=setup().await;
    let (status,health)=request(&s,"GET","/v1/capabilities",None,Value::Null).await;
    assert_eq!(status,StatusCode::OK);
    assert!(health["capabilities"].as_array().unwrap().iter().any(|v|v=="archive-inspector"));
    s.sources.catalog.add_root("root_main","Fixture",true,false).unwrap();
    let path="/v1/admin/sources/root_main/archives";
    assert_eq!(request(&s,"GET",path,None,Value::Null).await.0,StatusCode::UNAUTHORIZED);
    let (status,data)=request(&s,"GET",path,Some(&token(OWNER,"aal1")),Value::Null).await;
    assert_eq!(status,StatusCode::OK,"{data}");
    assert_eq!(data["summary"]["total"],0);
}

#[tokio::test]
async fn taxonomy_facets_preserve_manual_fields_and_merge_duplicates() {
 let (_dir,s)=setup().await;
 sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,created_at) VALUES($1,'sample','test:taxonomy',$2,0)").bind(SOUND).bind(PACK).execute(&s.db).await.unwrap();
 sqlx::query("INSERT INTO metadata_overrides(logical_key,field,value,updated_by,updated_at) VALUES('test:taxonomy','instrument','\"Guitar\"',$1,0)").bind(OWNER).execute(&s.db).await.unwrap();
 crate::taxonomy_admin::enrich(&s,SOUND,json!({"name":"kick","filename":"Kick_128.wav","pack":"House","tags":[],"categoryIds":[],"kind":"One-shot"})).await.unwrap();
 let v:String=sqlx::query_scalar("SELECT payload FROM asset_metadata_effective WHERE asset_id=$1").bind(SOUND).fetch_one(&s.db).await.unwrap();let v:Value=serde_json::from_str(&v).unwrap();assert_eq!(v["instrument"],"Guitar");assert!(v["tags"].as_array().unwrap().contains(&json!("Kick")));
 for (id,name) in [("dupe-a","Unused"),("dupe-b"," unused ")] {sqlx::query("INSERT INTO categories(id,name,created_at) VALUES($1,$2,0)").bind(id).bind(name).execute(&s.db).await.unwrap();}
 assert!(crate::taxonomy_admin::cleanup(&s).await.unwrap()>=2);
}

#[tokio::test]
async fn preview_lease_blocks_duplicates_and_recovers_expired_work() {
 let (_dir,s)=setup().await;
 sqlx::query("INSERT INTO source_jobs(id,kind,payload,state) VALUES('lease-test','preview','{\"id\":\"absent\"}','running')").execute(&s.db).await.unwrap();
 sqlx::query("INSERT INTO source_job_leases VALUES('lease-test','other',$1)").bind(crate::routes::now()+120000).execute(&s.db).await.unwrap();
 assert!(!crate::catalog_audio::work_one(&s).await.unwrap());
 sqlx::query("UPDATE source_job_leases SET expires_at=0 WHERE job_id='lease-test'").execute(&s.db).await.unwrap();
 assert!(crate::catalog_audio::work_one(&s).await.unwrap());
 let state:String=sqlx::query_scalar("SELECT state FROM source_jobs WHERE id='lease-test'").fetch_one(&s.db).await.unwrap();assert_eq!(state,"complete");
 assert!(!crate::catalog_audio::work_one(&s).await.unwrap());
}

#[tokio::test]
async fn interactive_preview_slot_never_claims_background_work() {
 let (_dir,s)=setup().await;
 sqlx::query("INSERT INTO source_jobs(id,kind,payload) VALUES('background','preview','{\"id\":\"absent\"}')").execute(&s.db).await.unwrap();
 assert!(!crate::catalog_audio::work_one_mode(&s,true).await.unwrap());
 sqlx::query("UPDATE source_jobs SET next_attempt=-1 WHERE id='background'").execute(&s.db).await.unwrap();
 assert!(crate::catalog_audio::work_one_mode(&s,true).await.unwrap());
 let error=crate::error::ApiError::from(anyhow::Error::from(crate::source_delivery::PreviewPending));
 assert_eq!(error.0,axum::http::StatusCode::SERVICE_UNAVAILABLE);
 assert_eq!(error.1,"PREVIEW_PENDING");
}

#[tokio::test]
async fn ready_previews_use_expiring_storage_urls_and_hidden_packs_cannot_sign() {
 use axum::Json;
 let (_dir,mut s)=setup().await;
 let app=axum::Router::new().route("/storage/v1/object/sign/samplevault-previews/{*path}",post(|axum::extract::Path(path):axum::extract::Path<String>,Json(body):Json<Value>|async move{
  assert_eq!(body["expiresIn"],120);
  Json(json!({"signedURL":format!("/object/sign/samplevault-previews/{path}?token=fixture")}))
 }));
 let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let address=listener.local_addr().unwrap();
 let server=tokio::spawn(async move{axum::serve(listener,app).await.unwrap()});
 let config=Arc::make_mut(&mut s.config);config.supabase_url=format!("http://{address}");config.supabase_secret_key="fixture-only".into();
 sqlx::query("INSERT INTO source_assets(sample_id,root_id,file_id,payload) VALUES($1,'root','file','{}')").bind(SOUND).execute(&s.db).await.unwrap();
 sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,version,created_at) VALUES($1,'sample','preview:test',$2,'v1',0)").bind(SOUND).bind(PACK).execute(&s.db).await.unwrap();
 sqlx::query("INSERT INTO media_derivatives(asset_id,version,object_key,sha256,state,updated_at) VALUES($1,'v1','sound/hash.wav','hash','ready',0)").bind(SOUND).execute(&s.db).await.unwrap();
 let (status,data)=request(&s,"GET",&format!("/v1/previews/{SOUND}"),None,Value::Null).await;assert_eq!(status,StatusCode::OK);assert!(data["url"].as_str().unwrap().contains("/storage/v1/object/sign/samplevault-previews/"));
 sqlx::query("UPDATE asset_registry SET version='v2' WHERE id=$1").bind(SOUND).execute(&s.db).await.unwrap();
 let (_,data)=request(&s,"GET",&format!("/v1/previews/{SOUND}"),None,Value::Null).await;assert!(data["url"].as_str().unwrap().contains("/v1/media/"));
 sqlx::query("UPDATE packs SET status='hidden' WHERE id=$1").bind(PACK).execute(&s.db).await.unwrap();
 assert_eq!(request(&s,"GET",&format!("/v1/previews/{SOUND}"),None,Value::Null).await.0,StatusCode::NOT_FOUND);
 server.abort();
}

#[tokio::test]
async fn cover_search_status_reports_fallback_cover_without_undefined_columns() {
 let (_dir,s)=setup().await;
 let owner=token(OWNER,"aal2");
 let (status,data)=request(&s,"GET","/v1/admin/cover-search",Some(&owner),Value::Null).await;
 assert_eq!(status,StatusCode::OK,"cover status must only reference columns created by migrations: {data}");
 let pack=data["packs"].as_array().unwrap().iter().find(|p|p["id"]==json!(PACK)).unwrap();
 assert_eq!(pack["state"],"missing");
 assert_eq!(pack["coverAssetId"],"");
 sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,version,created_at) VALUES($1,'sample','cover:fallback',$2,'v1',0)").bind(SOUND).bind(PACK).execute(&s.db).await.unwrap();
 sqlx::query("INSERT INTO asset_cover_links VALUES($1,'cover-asset-1')").bind(SOUND).execute(&s.db).await.unwrap();
 let (_,data)=request(&s,"GET","/v1/admin/cover-search",Some(&owner),Value::Null).await;
 let pack=data["packs"].as_array().unwrap().iter().find(|p|p["id"]==json!(PACK)).unwrap();
 assert_eq!(pack["coverAssetId"],"cover-asset-1");
}

#[tokio::test]
async fn reviewed_cover_fills_the_live_pack_even_with_an_empty_legacy_duplicate() {
    use sha2::{Digest, Sha256};

    let (dir, mut s) = setup().await;
    enable_vps_auth(&mut s);
    let config = Arc::make_mut(&mut s.config);
    config.owner_pilot = true;
    config.owner_only = true;
    config.r2_bucket.clear();
    let title: String = sqlx::query_scalar("SELECT title FROM packs WHERE id=$1")
        .bind(PACK).fetch_one(&s.db).await.unwrap();
    sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES('legacy-empty',$1,'published',0)")
        .bind(&title).execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,version,created_at)
        VALUES($1,'sample','fixture:reviewed-art',$2,'v1',0)")
        .bind(SOUND).bind(PACK).execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO asset_metadata_effective(asset_id,payload) VALUES($1,$2)")
        .bind(SOUND).bind(r#"{"duration":1.5}"#).execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO pack_web_covers(pack_id,title,state,cover_asset_id) VALUES($1,$2,'ready','unreviewed')")
        .bind(PACK).bind(&title).execute(&s.db).await.unwrap();
    assert!(crate::cover_search::fallback(&s, SOUND).await.unwrap().is_none());

    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(64,64).write_to(&mut png,image::ImageFormat::Png).unwrap();
    let bytes = png.into_inner();
    std::fs::write(dir.path().join("cover.png"), &bytes).unwrap();
    std::fs::write(dir.path().join("manifest.json"), json!([{
        "packTitle":title, "sourceUrl":"https://example.com/product",
        "imageUrl":"https://example.com/cover.png", "filename":"cover.png",
        "sha256":hex::encode(Sha256::digest(&bytes))
    }]).to_string()).unwrap();
    crate::cover_backfill::import_verified(&s, dir.path()).await.unwrap();
    let cover: String = sqlx::query_scalar("SELECT cover_asset_id FROM samples WHERE id=$1")
        .bind(SOUND).fetch_one(&s.db).await.unwrap();
    let payload: String = sqlx::query_scalar("SELECT payload FROM asset_metadata_effective WHERE asset_id=$1")
        .bind(SOUND).fetch_one(&s.db).await.unwrap();
    assert_eq!(serde_json::from_str::<Value>(&payload).unwrap(),json!({"duration":1.5,"coverAssetId":cover}));
    assert_eq!(crate::cover_search::fallback(&s, SOUND).await.unwrap().as_deref(), Some(cover.as_str()));
    let events = || sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM catalog_events WHERE sample_id=$1")
        .bind(SOUND).fetch_one(&s.db);
    let count = events().await.unwrap();
    assert!(count > 0);
    crate::cover_backfill::import_verified(&s, dir.path()).await.unwrap();
    assert_eq!(events().await.unwrap(), count);
}

#[tokio::test]
async fn full_listen_grants_require_active_users_and_proxy_only_requested_original_ranges() {
 let (dir,mut s)=setup().await;let (drive,server)=drive_setup(&mut s).await;
 fixture_audio(&drive,dir.path(),"full_sound","Exact Original.WAV","folder_drums",73,false);
 s.sources.catalog.add_root("root_main","Full stream fixture",true,false).unwrap();s.sources.tick(&s).await.unwrap();
 let id:String=sqlx::query_scalar("SELECT sample_id FROM source_assets WHERE file_id='full_sound'").fetch_one(&s.db).await.unwrap();
 Arc::make_mut(&mut s.config).full_stream_enabled=true;
 let input=json!({"sample_id":id});
 assert_eq!(request(&s,"POST","/v1/playback-grants",None,input.clone()).await.0,StatusCode::UNAUTHORIZED);
 sqlx::query("UPDATE users SET status='pending' WHERE id=$1").bind(ALICE).execute(&s.db).await.unwrap();
 assert_eq!(request(&s,"POST","/v1/playback-grants",Some(&token(ALICE,"aal1")),input.clone()).await.0,StatusCode::FORBIDDEN);
 sqlx::query("UPDATE users SET status='active' WHERE id=$1").bind(ALICE).execute(&s.db).await.unwrap();
 let (status,grant)=request(&s,"POST","/v1/playback-grants",Some(&token(ALICE,"aal1")),input.clone()).await;assert_eq!(status,StatusCode::OK,"{grant}");
 let verified_reads=drive.lock().unwrap().metadata_reads["full_sound"];
 let repeated=request(&s,"POST","/v1/playback-grants",Some(&token(ALICE,"aal1")),input.clone()).await;assert_eq!(repeated.0,StatusCode::OK);assert_eq!(drive.lock().unwrap().metadata_reads["full_sound"],verified_reads,"warm grants reuse source verification");
 let url=url::Url::parse(grant["url"].as_str().unwrap()).unwrap();assert_eq!(url.host_str(),Some("cloud.r9clubradio.com"));assert!(!url.as_str().contains("full_sound"));
 let route=format!("{}?{}",url.path(),url.query().unwrap());
 let app=crate::full_stream::router(s.clone());
 let post=|jwt:Option<String>,body:String|{let mut r=Request::builder().method("POST").uri("/v1/playback-grants").header("content-type","application/json");if let Some(jwt)=jwt{r=r.header("authorization",format!("Bearer {jwt}"));}r.body(Body::from(body)).unwrap()};
 assert_eq!(app.clone().oneshot(post(None,input.to_string())).await.unwrap().status(),StatusCode::UNAUTHORIZED);
 assert_eq!(app.clone().oneshot(post(Some(token(ALICE,"aal1")),input.to_string())).await.unwrap().status(),StatusCode::OK);
 assert_eq!(app.clone().oneshot(post(Some(token(ALICE,"aal1")),json!({"sample_id":id,"padding":"x".repeat(2048)}).to_string())).await.unwrap().status(),StatusCode::PAYLOAD_TOO_LARGE);
 assert_eq!(app.clone().oneshot(Request::builder().uri("/v1/admin/users").body(Body::empty()).unwrap()).await.unwrap().status(),StatusCode::NOT_FOUND);

 let response=app.clone().oneshot(Request::builder().uri(&route).header("Range","bytes=0-63").body(Body::empty()).unwrap()).await.unwrap();
 assert_eq!(response.status(),StatusCode::PARTIAL_CONTENT);assert_eq!(response.headers()["cache-control"],"no-store");
 assert_eq!(drive.lock().unwrap().metadata_reads["full_sound"],verified_reads,"media must not repeat the Drive metadata request carried in its sealed fresh grant");
 let bytes=response.into_body().collect().await.unwrap().to_bytes();assert_eq!(bytes.as_ref(),&drive.lock().unwrap().bytes["full_sound"][..64]);
 assert_eq!(drive.lock().unwrap().ranges.last().unwrap().1,0);assert_eq!(drive.lock().unwrap().ranges.last().unwrap().2,63);
 assert_eq!(std::fs::read_dir(s.sources.staging_dir().unwrap()).unwrap().count(),0);
 assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes,0);
 let response=app.clone().oneshot(Request::builder().method("HEAD").uri(&route).body(Body::empty()).unwrap()).await.unwrap();assert_eq!(response.status(),StatusCode::OK);assert_eq!(response.headers()["content-length"].to_str().unwrap(),grant["bytes"].to_string());
 let response=app.clone().oneshot(Request::builder().uri(&route).header("Range","bytes=999999999-").body(Body::empty()).unwrap()).await.unwrap();assert_eq!(response.status(),StatusCode::RANGE_NOT_SATISFIABLE);
 drive.lock().unwrap().ignore_ranges=true;
 let response=app.clone().oneshot(Request::builder().uri(&route).header("Range","bytes=64-127").body(Body::empty()).unwrap()).await.unwrap();assert_eq!(response.status(),StatusCode::BAD_GATEWAY);
 let cap=url.query_pairs().find(|(k,_)|k=="cap").unwrap().1.into_owned();
 let raw=crate::connections::unseal(&s.config,&cap).unwrap();let original:Value=serde_json::from_str(&raw).unwrap();
 for (field,value) in [("expires",json!(0)),("version",json!("wrong-version")),("sample",json!("wrong-sample"))]{
  let mut g=original.clone();g[field]=value;let cap=crate::connections::seal(&s.config,&g.to_string()).unwrap();
  let route=format!("/v1/stream/{id}?cap={cap}");let response=app.clone().oneshot(Request::builder().uri(route).header("Range","bytes=0-63").body(Body::empty()).unwrap()).await.unwrap();assert_eq!(response.status(),StatusCode::FORBIDDEN);
 }
 sqlx::query("UPDATE users SET status='suspended' WHERE id=$1").bind(ALICE).execute(&s.db).await.unwrap();assert_eq!(request(&s,"POST","/v1/playback-grants",Some(&token(ALICE,"aal1")),input).await.0,StatusCode::FORBIDDEN);
 server.abort();
}

#[tokio::test]
async fn full_listen_zip_reads_stored_ranges_and_prepares_only_selected_deflate_member() {
 use std::io::Write;
 let (dir,mut s)=setup().await;let (drive,server)=drive_setup(&mut s).await;
 fixture_audio(&drive,dir.path(),"seed-audio","seed.wav","folder_drums",91,false);
 let wav=drive.lock().unwrap().bytes.remove("seed-audio").unwrap();drive.lock().unwrap().files.remove("seed-audio");
 let mut writer=zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
 for (name,method) in [("Pack/Stored.WAV",zip::CompressionMethod::Stored),("Pack/Deflate.WAV",zip::CompressionMethod::Deflated)] {
  writer.start_file(name,zip::write::SimpleFileOptions::default().compression_method(method)).unwrap();writer.write_all(&wav).unwrap();
 }
 let bytes=writer.finish().unwrap().into_inner();let mut file=fixture_file("listen-zip","Listen.zip","folder_pack",false);file.mime_type="application/zip".into();file.size=bytes.len().to_string();
 {let mut drive=drive.lock().unwrap();drive.bytes.insert(file.id.clone(),bytes);drive.files.insert(file.id.clone(),file);}
 s.sources.catalog.add_root("root_main","ZIP listen test",true,true).unwrap();s.sources.tick(&s).await.unwrap();process_fixture_jobs(&s).await;
 let samples=s.sources.catalog.library.search(&r9_cloud_library::SearchQuery::default()).unwrap().samples;
 let stored=samples.iter().find(|s|s.filename=="Stored.WAV").unwrap();let deflate=samples.iter().find(|s|s.filename=="Deflate.WAV").unwrap();
 let location=s.sources.stream_source(&s,&stored.id).await.unwrap();assert!(location.local.is_none());assert!(location.offset>0);assert_eq!(location.size,wav.len() as u64);
 assert!(!s.sources.catalog.library.config.data_dir.join("stream-zip-temp").exists());
 let location=s.sources.stream_source(&s,&deflate.id).await.unwrap();let path=location.local.unwrap();assert_eq!(std::fs::read(&path).unwrap(),wav);
 assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().filter_map(Result::ok).filter(|e|e.path().extension().is_some_and(|s|s=="audio")).count(),1);
 assert_eq!(std::fs::read_dir(s.sources.staging_dir().unwrap()).unwrap().count(),0);assert_eq!(s.sources.catalog.library.stats().unwrap().vault_bytes,0);
 server.abort();
}

#[tokio::test]
async fn media_startup_does_not_mutate_import_jobs_or_run_policy_migrations(){
 let (_dir,s)=setup().await;
 sqlx::query("INSERT INTO source_jobs(id,kind,state,payload) VALUES('listen-startup-sentinel','audio','queued','{}')").execute(&s.db).await.unwrap();
 let media=crate::AppState::for_media((*s.config).clone()).await.unwrap();
 let job:String=sqlx::query_scalar("SELECT state FROM source_jobs WHERE id='listen-startup-sentinel'").fetch_one(&media.db).await.unwrap();assert_eq!(job,"queued");
}

#[tokio::test]
async fn concurrent_listen_grants_share_one_drive_verification(){
 let (dir,mut s)=setup().await;let (drive,server)=drive_setup(&mut s).await;
 fixture_audio(&drive,dir.path(),"shared-verify","Shared Original.WAV","folder_drums",73,false);
 s.sources.catalog.add_root("root_main","Verification flight",true,false).unwrap();s.sources.tick(&s).await.unwrap();
 let id:String=sqlx::query_scalar("SELECT sample_id FROM source_assets WHERE file_id='shared-verify'").fetch_one(&s.db).await.unwrap();
 Arc::make_mut(&mut s.config).full_stream_enabled=true;
 sqlx::query("UPDATE users SET status='active' WHERE id=$1").bind(ALICE).execute(&s.db).await.unwrap();
 let before=drive.lock().unwrap().metadata_reads.get("shared-verify").copied().unwrap_or(0);
 let jwt=token(ALICE,"aal1");
 let results=futures_util::future::join_all((0..10).map(|_|request(&s,"POST","/v1/playback-grants",Some(&jwt),json!({"sample_id":id})))).await;
 assert!(results.iter().all(|r|r.0==StatusCode::OK));
 assert_eq!(drive.lock().unwrap().metadata_reads["shared-verify"]-before,1,"simultaneous grants must share source verification");
 server.abort();
}

#[tokio::test]
async fn listen_grant_supplies_audio_start_without_reading_large_id3_payload(){
 use sha2::{Digest,Sha256};
 let (dir,mut s)=setup().await;let (drive,server)=drive_setup(&mut s).await;
 fixture_audio(&drive,dir.path(),"tagged-source","Artwork.mp3","folder_drums",73,false);
 let tag_size=512*1024_usize;
 {
  let mut d=drive.lock().unwrap();let wave=d.bytes.remove("tagged-source").unwrap();
  let mut bytes=vec![0;tag_size+10];bytes[..6].copy_from_slice(b"ID3\x04\x00\x00");
  for i in 0..4{bytes[6+i]=((tag_size>>(7*(3-i)))&127) as u8;}
  bytes.extend(wave);let file=d.files.get_mut("tagged-source").unwrap();file.size=bytes.len().to_string();file.sha256_checksum=hex::encode(Sha256::digest(&bytes));d.bytes.insert("tagged-source".into(),bytes);
 }
 s.sources.catalog.add_root("root_main","Tag fixture",true,false).unwrap();s.sources.tick(&s).await.unwrap();
 let id:String=sqlx::query_scalar("SELECT sample_id FROM source_assets WHERE file_id='tagged-source'").fetch_one(&s.db).await.unwrap();
 Arc::make_mut(&mut s.config).full_stream_enabled=true;
 sqlx::query("UPDATE users SET status='active' WHERE id=$1").bind(ALICE).execute(&s.db).await.unwrap();
 let (status,grant)=request(&s,"POST","/v1/playback-grants",Some(&token(ALICE,"aal1")),json!({"sample_id":id})).await;
 assert_eq!(status,StatusCode::OK);assert_eq!(grant["codecStart"],tag_size+10);
 let bytes:u64=drive.lock().unwrap().ranges.iter().filter(|r|r.0=="tagged-source").map(|r|r.2-r.1+1).sum();
 assert!(bytes<=128*1024,"metadata inspection should seek across, not download, the large tag");
 server.abort();
}

#[tokio::test]
async fn fresh_listen_grant_needs_no_second_policy_query_for_first_bytes(){
 let (dir,mut s)=setup().await;let (drive,server)=drive_setup(&mut s).await;
 fixture_audio(&drive,dir.path(),"one-policy-query","One Policy.WAV","folder_drums",73,false);
 s.sources.catalog.add_root("root_main","Policy snapshot",true,false).unwrap();s.sources.tick(&s).await.unwrap();
 let id:String=sqlx::query_scalar("SELECT sample_id FROM source_assets WHERE file_id='one-policy-query'").fetch_one(&s.db).await.unwrap();
 Arc::make_mut(&mut s.config).full_stream_enabled=true;
 sqlx::query("UPDATE users SET status='active' WHERE id=$1").bind(ALICE).execute(&s.db).await.unwrap();
 let (status,grant)=request(&s,"POST","/v1/playback-grants",Some(&token(ALICE,"aal1")),json!({"sample_id":id})).await;assert_eq!(status,StatusCode::OK);
 let url=url::Url::parse(grant["url"].as_str().unwrap()).unwrap();let route=format!("{}?{}",url.path(),url.query().unwrap());
 s.db.close().await; // A duplicate policy query would now fail instead of serving bytes.
 let response=crate::full_stream::router(s).oneshot(Request::builder().uri(route).header("Range","bytes=0-15").body(Body::empty()).unwrap()).await.unwrap();assert_eq!(response.status(),StatusCode::PARTIAL_CONTENT);
 assert_eq!(response.into_body().collect().await.unwrap().to_bytes().len(),16);server.abort();
}

#[tokio::test]
async fn metadata_crawl_paginates_past_one_thousand_and_rescan_is_idempotent_without_media() {
    let (_dir,mut s)=setup().await;
    let (d,server)=drive_setup(&mut s).await;
    s.sources.catalog.add_root("root_main","Catalog",true,true).unwrap();
    for i in 0..1005 {
        let id=format!("audio_{i:06}");let mut f=fixture_file(&id,&format!("kick_{i}.wav"),"root_main",false);f.size="4096".into();d.lock().unwrap().files.insert(id,f);
    }
    let started=std::time::Instant::now();
    for _ in 0..10 {s.sources.tick(&s).await.unwrap();if s.sources.catalog.roots().unwrap()[0].initialized{break;}}
    process_fixture_jobs(&s).await;
    assert!(s.sources.catalog.roots().unwrap()[0].initialized);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_assets").fetch_one(&s.db).await.unwrap(),1005);
    assert!(d.lock().unwrap().listings.iter().any(|(folder,page)|folder=="root_main" && page=="1000"));
    assert!(d.lock().unwrap().downloads.is_empty(),"Discovery must never fetch audio bytes");
    let revision:i64=sqlx::query_scalar("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await.unwrap();
    // Enrichment/pack projection may rewrite display metadata; unchanged Drive
    // hierarchy must not enqueue every member on the next crawl.
    s.sources.catalog.library.connect().unwrap().execute(
        "UPDATE samples SET payload=json_set(payload,'$.tags',json('[\"enriched\"]'),'$.pack','Projected display title')",[]
    ).unwrap();
    s.sources.catalog.update_root("root_main","rescan").unwrap();s.sources.tick(&s).await.unwrap();
    assert_eq!(s.sources.catalog.library.connect().unwrap().query_row::<i64,_,_>("SELECT count(*) FROM drive_publications",[],|r|r.get(0)).unwrap(),0);
    process_fixture_jobs(&s).await;
    assert_eq!(revision,sqlx::query_scalar::<_,i64>("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await.unwrap());
    println!("1005 metadata entries + unchanged rescan: {:?}",started.elapsed());
    server.abort();
}

#[tokio::test]
async fn failed_folder_crawl_survives_restart_and_imports_siblings_before_retry() {
    let (_dir,mut s)=setup().await;
    let (d,server)=drive_setup(&mut s).await;
    s.sources.catalog.add_root("root_main","Catalog",true,true).unwrap();
    for (id,parent) in [("audio_root","root_main"),("audio_deep","folder_drums")] {
        let mut f=fixture_file(id,"kick.wav",parent,false);f.size="4096".into();d.lock().unwrap().files.insert(id.into(),f);
    }
    d.lock().unwrap().fail_list_once.insert("folder_drums".into());
    s.sources.tick(&s).await.unwrap();
    assert!(!s.sources.catalog.roots().unwrap()[0].initialized);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_assets").fetch_one(&s.db).await.unwrap(),1);
    let config=(*s.config).clone();let base=d.lock().unwrap().base_url.clone();drop(s);
    let reopened=AppState::new(config).await.unwrap();reopened.sources.set_test_drive(base).await;
    reopened.sources.catalog.library.connect().unwrap().execute("UPDATE drive_scan_pages SET next_attempt=0",[]).unwrap();
    reopened.sources.tick(&reopened).await.unwrap();
    assert!(reopened.sources.catalog.roots().unwrap()[0].initialized);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_assets").fetch_one(&reopened.db).await.unwrap(),2);
    assert_eq!(d.lock().unwrap().listings.iter().filter(|(f,_)|f=="root_main").count(),1,"Completed pages must not restart after a process crash");
    assert!(d.lock().unwrap().downloads.is_empty());server.abort();
}

#[tokio::test]
async fn shortcut_failure_does_not_block_later_pages_and_recovers_to_target_without_duplicate() {
    let (_dir,mut s)=setup().await;let (d,server)=drive_setup(&mut s).await;
    s.sources.catalog.add_root("root_main","Catalog",true,true).unwrap();
    let mut link=fixture_file("000_shortcut","Target.zip","root_main",false);link.mime_type="application/vnd.google-apps.shortcut".into();
    // Missing shortcut details and target initially model a temporarily inaccessible link.
    d.lock().unwrap().files.insert(link.id.clone(),link.clone());
    for i in 0..1001 {let id=format!("zz_audio_{i:06}");let mut f=fixture_file(&id,"kick.wav","root_main",false);f.size="1024".into();d.lock().unwrap().files.insert(id,f);}
    for _ in 0..10 {
        s.sources.tick(&s).await.unwrap();
        let pending:i64=s.sources.catalog.library.connect().unwrap().query_row("SELECT count(*) FROM drive_scan_pages WHERE done=0 AND folder_id NOT LIKE '@retry:%'",[],|r|r.get(0)).unwrap();
        if pending==0{break;}
    }
    process_fixture_jobs(&s).await;
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_assets").fetch_one(&s.db).await.unwrap(),1001);
    assert!(!s.sources.catalog.roots().unwrap()[0].initialized);
    // The dedicated retry remains durable; an accessible target is resolved on retry.
    let failed:i64=s.sources.catalog.library.connect().unwrap().query_row("SELECT count(*) FROM drive_scan_pages WHERE folder_id LIKE '@retry:%' AND done=0",[],|r|r.get(0)).unwrap();assert_eq!(failed,1);
    {let mut f=fixture_file("target_audio","real_filename.wav","outside_folder",false);f.size="4096".into();let mut fixture=d.lock().unwrap();fixture.files.insert(f.id.clone(),f);fixture.shortcut_targets.insert(link.id.clone(),"target_audio".into());}
    s.sources.catalog.library.connect().unwrap().execute("UPDATE drive_scan_pages SET next_attempt=0",[]).unwrap();
    s.sources.tick(&s).await.unwrap();process_fixture_jobs(&s).await;
    assert!(s.sources.catalog.roots().unwrap()[0].initialized);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_assets").fetch_one(&s.db).await.unwrap(),1002);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_assets WHERE file_id='target_audio'").fetch_one(&s.db).await.unwrap(),1);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_jobs WHERE kind='zip'").fetch_one(&s.db).await.unwrap(),0,"The link name must not determine target format");
    assert!(d.lock().unwrap().downloads.is_empty());server.abort();
}

#[tokio::test]
async fn folder_shortcut_imports_external_subtree_and_cycle_does_not_duplicate_or_reparent_root(){
 let (_dir,mut s)=setup().await;let (d,server)=drive_setup(&mut s).await;
 s.sources.catalog.add_root("root_main","Catalog",true,true).unwrap();
 {
  let mut fixture=d.lock().unwrap();
  let mut link=fixture_file("link_folder","External Pack","root_main",false);link.mime_type="application/vnd.google-apps.shortcut".into();fixture.files.insert(link.id.clone(),link);
  fixture.shortcut_targets.insert("link_folder".into(),"outside_pack".into());fixture.files.insert("outside_pack".into(),fixture_file("outside_pack","External Pack","outside_parent",true));
  let mut audio=fixture_file("outside_audio","pad_120_C.wav","outside_pack",false);audio.size="2048".into();fixture.files.insert(audio.id.clone(),audio);
  let mut back=fixture_file("link_cycle","Back","outside_pack",false);back.mime_type="application/vnd.google-apps.shortcut".into();fixture.files.insert(back.id.clone(),back);fixture.shortcut_targets.insert("link_cycle".into(),"root_main".into());
 }
 s.sources.tick(&s).await.unwrap();process_fixture_jobs(&s).await;
 assert!(s.sources.catalog.roots().unwrap()[0].initialized);
 assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_assets WHERE file_id='outside_audio'").fetch_one(&s.db).await.unwrap(),1);
 let root_nodes:i64=s.sources.catalog.library.connect().unwrap().query_row("SELECT count(*) FROM drive_nodes WHERE file_id='root_main'",[],|r|r.get(0)).unwrap();assert_eq!(root_nodes,0);
 assert!(d.lock().unwrap().downloads.is_empty());server.abort();
}

#[tokio::test]
#[ignore="requires TEST_POSTGRES_URL; all writes confined to session-local TEMP tables"]
async fn postgres_metadata_batches_use_numbered_parameters_and_nullable_bpm(){
    use sha2::Digest;
    let (_dir,mut s)=setup().await;
    let url=std::env::var("TEST_POSTGRES_URL").expect("explicit PostgreSQL test connection required");
    assert!(url.starts_with("postgres"));
    let pool=sqlx::any::AnyPoolOptions::new().max_connections(1).connect(&url).await.expect("PostgreSQL probe connection failed");
    // A dedicated single-connection pool; TEMP tables shadow production tables.
    // LIKE copies schema/defaults/indexes, not foreign keys or triggers.
    for table in ["samples","packs","source_assets","asset_registry","asset_metadata_base","asset_metadata_effective","source_jobs","catalog_clock","catalog_events","canonical_pack_files","pack_source_exclusions","canonical_pack_aliases","pack_lifecycle","metadata_overrides","categories","canonical_packs"] {
        sqlx::raw_sql(&format!("CREATE TEMP TABLE {table} (LIKE public.{table} INCLUDING ALL) ON COMMIT PRESERVE ROWS")).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO catalog_clock(id,value) VALUES(1,0)").execute(&pool).await.unwrap();
    s.db=pool;
    let mut config=(*s.config).clone();config.database_url=url;s.config=std::sync::Arc::new(config);
    s.sources.catalog.add_root("root_pg_probe","Probe",true,true).unwrap();
    let root=s.sources.catalog.roots().unwrap().remove(0);let mut items=vec![];
    let folder=fixture_file("pg_probe_folder","Subfolder",&root.id,true);
    crate::drive_scan::folder_categories(&s,&root,&[folder.clone()]).await.unwrap();
    let child=fixture_file("pg_probe_child","Child",&folder.id,true);
    crate::drive_scan::folder_categories(&s,&root,&[child]).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM categories WHERE parent_id IS NOT NULL").fetch_one(&s.db).await.unwrap(),1);
    for (id,name) in [("pg_probe_a","kick_128_C.wav"),("pg_probe_b","pad_C.wav")] {
        let mut file=fixture_file(id,name,&root.id,false);file.size="4096".into();if id=="pg_probe_b"{file.sha256_checksum="b".repeat(64);}
        s.sources.catalog.upsert(&root,&file,"probe").unwrap();
        let sample=s.sources.catalog.library.record(&s.sources.catalog.sample_source_id(&root,&file.id).unwrap().unwrap()).unwrap().sample;
        let pack=sample.pack_id.clone();items.push((sample,json!(file),pack,file.id));
    }
    let original=hex::encode(sha2::Sha256::digest(items[0].2.as_bytes()));
    sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES('pg_merged_final','Combined Pack','published',0)").execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO canonical_pack_aliases(alias_id,target_id) VALUES($1,'pg_merged_middle'),('pg_merged_middle','pg_merged_final')").bind(original).execute(&s.db).await.unwrap();
    s.sources.publish_batch(&s,&root,&items).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM samples WHERE pack_id='pg_merged_final'").fetch_one(&s.db).await.unwrap(),2);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM samples").fetch_one(&s.db).await.unwrap(),2);
    let bpm=sqlx::query("SELECT bpm FROM samples WHERE filename='kick_128_C.wav'").fetch_one(&s.db).await.unwrap().get::<f64,_>("bpm");assert_eq!(bpm,128.);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM samples WHERE bpm IS NULL").fetch_one(&s.db).await.unwrap(),1);
    s.sources.publish_batch(&s,&root,&items).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM catalog_events").fetch_one(&s.db).await.unwrap(),2);
    let old_id=items[0].0.id.clone();let mut updated:r9_cloud_library::cloud::DriveFile=serde_json::from_value(items[0].1.clone()).unwrap();updated.version="2".into();
    s.sources.catalog.upsert(&root,&updated,"probe-v2").unwrap();
    let sample=s.sources.catalog.library.record(&s.sources.catalog.sample_source_id(&root,&updated.id).unwrap().unwrap()).unwrap().sample;
    let pack=sample.pack_id.clone();s.sources.publish_batch(&s,&root,&[(sample,json!(updated),pack,updated.id)]).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_,String>("SELECT status FROM samples WHERE id=$1").bind(old_id).fetch_one(&s.db).await.unwrap(),"draft");
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM samples WHERE status='published'").fetch_one(&s.db).await.unwrap(),2);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM catalog_events").fetch_one(&s.db).await.unwrap(),4);
    let mut unchanged:r9_cloud_library::cloud::DriveFile=serde_json::from_value(items[1].1.clone()).unwrap();unchanged.version="8".into();
    s.sources.catalog.upsert(&root,&unchanged,"metadata-only").unwrap();
    let sample=s.sources.catalog.library.record(&s.sources.catalog.sample_source_id(&root,&unchanged.id).unwrap().unwrap()).unwrap().sample;let id=sample.id.clone();let pack=sample.pack_id.clone();
    s.sources.publish_batch(&s,&root,&[(sample,json!(unchanged),pack,unchanged.id)]).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM catalog_events").fetch_one(&s.db).await.unwrap(),4);
    assert_eq!(sqlx::query_scalar::<_,String>("SELECT version FROM asset_registry WHERE id=$1").bind(id).fetch_one(&s.db).await.unwrap(),"1");
    let preserved_id=items[1].0.id.clone();
    for table in ["asset_metadata_base","asset_metadata_effective"] {
        let raw:String=sqlx::query_scalar(&format!("SELECT payload FROM {table} WHERE asset_id=$1")).bind(&preserved_id).fetch_one(&s.db).await.unwrap();
        let mut value:Value=serde_json::from_str(&raw).unwrap();value["waveform"]=json!([0.25,0.5]);value["features"]=json!([1.25,2.5]);value["preservedMetadata"]=json!({"custom":"retain"});
        sqlx::query(&format!("UPDATE {table} SET payload=$1 WHERE asset_id=$2")).bind(value.to_string()).bind(&preserved_id).execute(&s.db).await.unwrap();
    }
    assert!(crate::pack_registry::reconcile_catalog(&s).await.unwrap()>0);
    for table in ["asset_metadata_base","asset_metadata_effective"] {
        let raw:String=sqlx::query_scalar(&format!("SELECT payload FROM {table} WHERE asset_id=$1")).bind(&preserved_id).fetch_one(&s.db).await.unwrap();let value:Value=serde_json::from_str(&raw).unwrap();
        assert_eq!(value["waveform"],json!([0.25,0.5]));assert_eq!(value["features"],json!([1.25,2.5]));assert_eq!(value["preservedMetadata"],json!({"custom":"retain"}));
    }
    s.db.close().await; // All probe tables disappear; no public data was written.
}

#[tokio::test]
async fn change_feed_burst_uses_durable_batch_ingest_and_never_reads_audio(){
 let (_dir,mut s)=setup().await;let (d,server)=drive_setup(&mut s).await;
 s.sources.catalog.add_root("root_main","Catalog",true,true).unwrap();s.sources.tick(&s).await.unwrap();
 for i in 0..130 {
  let id=format!("burst_audio_{i:06}");let mut file=fixture_file(&id,&format!("kick_{i}.wav"),"root_main",false);file.size="4096".into();
  let mut fixture=d.lock().unwrap();fixture.files.insert(id.clone(),file.clone());fixture.changes.push(json!({"fileId":id,"removed":false,"file":file}));
 }
 s.sources.tick(&s).await.unwrap();process_fixture_jobs(&s).await;
 assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_assets").fetch_one(&s.db).await.unwrap(),130);
 assert_eq!(s.sources.catalog.library.get_value("drive_changes_cursor").unwrap().as_deref(),Some("130"));
 let clock:i64=sqlx::query_scalar("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await.unwrap();
 s.sources.tick(&s).await.unwrap();process_fixture_jobs(&s).await;
 assert_eq!(clock,sqlx::query_scalar::<_,i64>("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await.unwrap());
 assert!(d.lock().unwrap().downloads.is_empty());server.abort();
}

#[tokio::test]
async fn idle_drive_does_not_query_a_twenty_thousand_preset_catalog_or_rescan() {
    let (_dir, mut s) = setup().await;
    let (drive, server) = drive_setup(&mut s).await;
    s.sources.catalog.add_root("root_main", "Catalog", true, true).unwrap();
    s.sources.tick(&s).await.unwrap();
    sqlx::query("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<20000) INSERT INTO presets(id,pack_id,name,filename,version,created_at) SELECT printf('idle-%05d',i),$1,'Preset','Fixture.fst','1',0 FROM n")
        .bind(PACK).execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO preset_sources(preset_id,root_id,file_id,payload) SELECT id,'root_main',id,'{}' FROM presets")
        .execute(&s.db).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM preset_sources").fetch_one(&s.db).await.unwrap(), 20000);
    s.sources.catalog.library.connect().unwrap().execute("UPDATE drive_watches SET last_scan=0", []).unwrap();
    drive.lock().unwrap().listings.clear();
    // Any hosted SQL on a quiet change-feed tick would now fail.
    s.db.close().await;
    for _ in 0..3 {
        s.sources.tick(&s).await.unwrap();
    }
    assert!(drive.lock().unwrap().listings.is_empty());
    server.abort();
}

#[tokio::test]
async fn drive_page_removes_changed_audio_and_zip_descendants_without_touching_other_packs() {
    use std::io::Write;
    let (dir, mut s) = setup().await;
    let (drive, server) = drive_setup(&mut s).await;
    fixture_audio(&drive, dir.path(), "moving_audio", "Move.wav", "folder_drums", 4, false);
    fixture_audio(&drive, dir.path(), "keep_audio", "Keep.wav", "root_main", 8, false);
    let sound = drive.lock().unwrap().bytes["moving_audio"].clone();
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("Archive sound.wav", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
    zip.write_all(&sound).unwrap();
    let archive_bytes = zip.finish().unwrap().into_inner();
    let mut archive = fixture_file("deleted_archive", "Fixture.zip", "folder_drums", false);
    archive.mime_type = "application/zip".into();
    archive.size = archive_bytes.len().to_string();
    {
        let mut drive = drive.lock().unwrap();
        drive.bytes.insert(archive.id.clone(), archive_bytes);
        drive.files.insert(archive.id.clone(), archive);
    }
    s.sources.catalog.add_root("root_main", "Catalog", true, true).unwrap();
    s.sources.tick(&s).await.unwrap();
    process_fixture_jobs(&s).await;
    let db = &s.db;
    let status = |file: &'static str| async move {
        sqlx::query_scalar::<_, String>("SELECT p.status FROM samples p JOIN source_assets a ON a.sample_id=p.id WHERE a.file_id=$1")
            .bind(file).fetch_one(db).await.unwrap()
    };
    assert_eq!(status("moving_audio").await, "published");
    assert_eq!(status("deleted_archive").await, "published");
    {
        let mut drive = drive.lock().unwrap();
        let moved = drive.files.get_mut("moving_audio").unwrap();
        moved.parents = vec!["outside".into()];
        let moved = moved.clone();
        drive.changes.push(json!({"fileId":"moving_audio","file":moved}));
        drive.changes.push(json!({"fileId":"folder_drums","removed":true}));
    }
    s.sources.tick(&s).await.unwrap();
    assert_eq!(status("moving_audio").await, "draft");
    assert_eq!(status("deleted_archive").await, "draft");
    assert_eq!(status("keep_audio").await, "published");
    assert_eq!(s.sources.catalog.library.get_value("drive_changes_cursor").unwrap().as_deref(), Some("2"));
    let removes = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM catalog_events WHERE action='remove'").fetch_one(&s.db).await.unwrap()
    };
    assert_eq!(removes().await, 2);
    s.sources.catalog.library.set_value("drive_changes_cursor", "0").unwrap();
    s.sources.tick(&s).await.unwrap();
    assert_eq!(removes().await, 2, "replayed pages do not republish removals");
    server.abort();
}

#[tokio::test]
async fn import_progress_is_owner_only_and_uses_committed_acknowledgements_without_wallet_writes(){
 let (_dir,s)=setup().await;
 sqlx::query("UPDATE users SET status='active' WHERE id=$1").bind(OWNER).execute(&s.db).await.unwrap();
 assert_eq!(request(&s,"GET","/v1/admin/sources/progress",None,Value::Null).await.0,StatusCode::UNAUTHORIZED);
 assert_eq!(request(&s,"GET","/v1/admin/sources/progress",Some(&token(ALICE,"aal1")),Value::Null).await.0,StatusCode::FORBIDDEN);
 s.sources.catalog.add_root("root_progress","Progress",true,true).unwrap();let root=s.sources.catalog.roots().unwrap().remove(0);
 let mut file=fixture_file("progress_audio","kick_128.wav",&root.id,false);file.size="4096".into();
 s.sources.catalog.upsert(&root,&file,"progress").unwrap();s.sources.enqueue_publication(&root,&file).unwrap();
 // Explicit calls keep the token alive across the future.
 let owner=token(OWNER,"aal1");
 let snapshot=request(&s,"GET","/v1/admin/sources/progress",Some(&owner),Value::Null).await.1;
 assert_eq!(snapshot["roots"][0]["total"],Value::Null);assert_eq!(snapshot["roots"][0]["phase"],"discovering");
 s.sources.catalog.finish_scan(&root.id,"progress").unwrap();
 let snapshot=request(&s,"GET","/v1/admin/sources/progress",Some(&owner),Value::Null).await.1;
 assert_eq!(snapshot["roots"][0]["total"],1);assert_eq!(snapshot["roots"][0]["completed"],0);assert_eq!(snapshot["roots"][0]["phase"],"publishing");
 s.sources.work_publications(&s).await.unwrap();
 let snapshot=request(&s,"GET","/v1/admin/sources/progress",Some(&owner),Value::Null).await.1;
 assert_eq!(snapshot["roots"][0]["completed"],1);assert_eq!(snapshot["roots"][0]["phase"],"complete");assert_eq!(snapshot["roots"][0]["packs"][0]["total"],1);
 sqlx::query("DELETE FROM wallets WHERE user_id=$1").bind(OWNER).execute(&s.db).await.unwrap();
 assert_eq!(request(&s,"GET","/v1/admin/sources/progress",Some(&owner),Value::Null).await.0,StatusCode::OK);
 assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM wallets WHERE user_id=$1").bind(OWNER).fetch_one(&s.db).await.unwrap(),0);
 sqlx::query("UPDATE users SET status='suspended' WHERE id=$1").bind(OWNER).execute(&s.db).await.unwrap();
 assert_eq!(request(&s,"GET","/v1/admin/sources/progress",Some(&owner),Value::Null).await.0,StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn progress_never_declares_an_unread_zip_complete_and_counts_published_chunks(){
 let (_dir,s)=setup().await;sqlx::query("UPDATE users SET status='active' WHERE id=$1").bind(OWNER).execute(&s.db).await.unwrap();
 s.sources.catalog.add_root("root_progress","Progress",true,true).unwrap();let root=s.sources.catalog.roots().unwrap().remove(0);
 let mut file=fixture_file("progress_archive","Pack.zip",&root.id,false);file.mime_type="application/zip".into();file.size="4096".into();
 s.sources.catalog.upsert(&root,&file,"progress").unwrap();s.sources.catalog.finish_scan(&root.id,"progress").unwrap();let owner=token(OWNER,"aal1");
 let snapshot=request(&s,"GET","/v1/admin/sources/progress",Some(&owner),Value::Null).await.1;
 assert_eq!(snapshot["roots"][0]["total"],Value::Null);assert_eq!(snapshot["roots"][0]["phase"],"reading-archives");
 s.sources.catalog.library.set_value("zip-progress-v1:root_progress:progress_archive:1",&json!({"total":3,"completed":1}).to_string()).unwrap();
 let snapshot=request(&s,"GET","/v1/admin/sources/progress",Some(&owner),Value::Null).await.1;
 assert_eq!(snapshot["roots"][0]["total"],3);assert_eq!(snapshot["roots"][0]["completed"],1);assert_eq!(snapshot["roots"][0]["phase"],"publishing");
 s.sources.catalog.library.set_value("zip-v8:root_progress:progress_archive:1","complete").unwrap();
 let snapshot=request(&s,"GET","/v1/admin/sources/progress",Some(&owner),Value::Null).await.1;
 assert_eq!(snapshot["roots"][0]["completed"],3);assert_eq!(snapshot["roots"][0]["phase"],"complete");
}

#[tokio::test]
async fn drive_metadata_version_change_keeps_committed_audio_and_analysis_without_catalog_churn(){
 let (_dir,s)=setup().await;
 s.sources.catalog.add_root("root_version_metadata","Pack",true,true).unwrap();let root=s.sources.catalog.roots().unwrap().remove(0);
 let mut file=fixture_file("unchanged_audio","kick.wav",&root.id,false);file.size="4096".into();file.sha256_checksum="a".repeat(64);
 s.sources.catalog.upsert(&root,&file,"initial").unwrap();s.sources.enqueue_publication(&root,&file).unwrap();s.sources.work_publications(&s).await.unwrap();
 let id=s.sources.catalog.sample_source_id(&root,&file.id).unwrap().unwrap();
 let revision:i64=sqlx::query_scalar("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await.unwrap();
 let base:String=sqlx::query_scalar("SELECT payload FROM asset_metadata_base WHERE asset_id=$1").bind(&id).fetch_one(&s.db).await.unwrap();
 file.version="8".into();s.sources.catalog.upsert(&root,&file,"next").unwrap();s.sources.enqueue_publication(&root,&file).unwrap();
 assert_eq!(s.sources.catalog.library.connect().unwrap().query_row::<i64,_,_>("SELECT count(*) FROM drive_publications",[],|r|r.get(0)).unwrap(),0,"A metadata counter change must not enqueue unchanged audio");
 s.sources.work_publications(&s).await.unwrap();
 let payload:String=sqlx::query_scalar("SELECT payload FROM source_assets WHERE sample_id=$1").bind(&id).fetch_one(&s.db).await.unwrap();assert_eq!(serde_json::from_str::<Value>(&payload).unwrap()["version"],"1");
 assert_eq!(sqlx::query_scalar::<_,i64>("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await.unwrap(),revision);
 assert_eq!(sqlx::query_scalar::<_,String>("SELECT payload FROM asset_metadata_base WHERE asset_id=$1").bind(&id).fetch_one(&s.db).await.unwrap(),base);
 assert_eq!(sqlx::query_scalar::<_,String>("SELECT version FROM asset_registry WHERE id=$1").bind(&id).fetch_one(&s.db).await.unwrap(),"1");
 assert_eq!(s.sources.catalog.library.connect().unwrap().query_row::<i64,_,_>("SELECT count(*) FROM drive_publications",[],|r|r.get(0)).unwrap(),0);
 for table in ["asset_metadata_base","asset_metadata_effective"] {
  let raw:String=sqlx::query_scalar(&format!("SELECT payload FROM {table} WHERE asset_id=$1")).bind(&id).fetch_one(&s.db).await.unwrap();let mut value:Value=serde_json::from_str(&raw).unwrap();value["waveform"]=json!([0.25,0.5]);value["features"]=json!([1.25,2.5]);
  sqlx::query(&format!("UPDATE {table} SET payload=$1 WHERE asset_id=$2")).bind(value.to_string()).bind(&id).execute(&s.db).await.unwrap();
 }
 assert_eq!(crate::pack_registry::reconcile_catalog(&s).await.unwrap(),1);
 for table in ["asset_metadata_base","asset_metadata_effective"] {
  let raw:String=sqlx::query_scalar(&format!("SELECT payload FROM {table} WHERE asset_id=$1")).bind(&id).fetch_one(&s.db).await.unwrap();let value:Value=serde_json::from_str(&raw).unwrap();assert_eq!(value["waveform"],json!([0.25,0.5]));assert_eq!(value["features"],json!([1.25,2.5]));
 }
}

#[tokio::test]
async fn existing_runtime_refuses_unprovisioned_database_instead_of_skipping_security(){
 let (_dir,s)=setup().await;let result=crate::AppState::for_runtime((*s.config).clone()).await;assert!(result.is_err());
}

#[tokio::test]
#[ignore="requires TEST_POSTGRES_URL; read-only schema and session-setting checks only"]
async fn postgres_runtime_reserves_a_separate_readonly_status_connection(){
 let (_dir,s)=setup().await;let mut config=(*s.config).clone();config.database_url=std::env::var("TEST_POSTGRES_URL").unwrap();
 let runtime=tokio::time::timeout(std::time::Duration::from_secs(45),crate::AppState::for_runtime(config)).await.unwrap().unwrap();
 assert_eq!(runtime.db.options().get_max_connections(),3);assert_eq!(runtime.status_db.options().get_max_connections(),1);
 assert_eq!(sqlx::query_scalar::<_,String>("SHOW default_transaction_read_only").fetch_one(&runtime.status_db).await.unwrap(),"on");
 assert_eq!(sqlx::query_scalar::<_,String>("SHOW statement_timeout").fetch_one(&runtime.status_db).await.unwrap(),"10s");
 assert_eq!(sqlx::query_scalar::<_,String>("SHOW statement_timeout").fetch_one(&runtime.db).await.unwrap(),"15s");
 runtime.status_db.close().await;runtime.db.close().await;
}

#[tokio::test]
async fn ordinary_authenticated_reads_do_not_rewrite_existing_user_or_wallet(){
 let (_dir,s)=setup().await;let owner=token(OWNER,"aal1");
 assert_eq!(request(&s,"GET","/v1/me",Some(&owner),Value::Null).await.0,StatusCode::OK);
 sqlx::raw_sql("CREATE TRIGGER forbid_noop_user_write BEFORE UPDATE ON users WHEN OLD.email=NEW.email BEGIN SELECT RAISE(ABORT,'redundant user write'); END; CREATE TRIGGER forbid_noop_wallet_insert BEFORE INSERT ON wallets WHEN EXISTS(SELECT 1 FROM wallets WHERE user_id=NEW.user_id) BEGIN SELECT RAISE(ABORT,'redundant wallet insert'); END;").execute(&s.db).await.unwrap();
 assert_eq!(request(&s,"GET","/v1/me",Some(&owner),Value::Null).await.0,StatusCode::OK);
 sqlx::query("UPDATE users SET status='suspended',email='different@example.invalid' WHERE id=$1").bind(OWNER).execute(&s.db).await.unwrap();
 assert_eq!(request(&s,"GET","/v1/me",Some(&owner),Value::Null).await.0,StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn checksum_stamp_still_detects_a_changed_parent_folder_path(){
 let (_dir,s)=setup().await;s.sources.catalog.add_root("root_tree","Library",true,true).unwrap();let root=s.sources.catalog.roots().unwrap().remove(0);
 let pack=fixture_file("pack_tree","Example Audio - Bright Days",&root.id,true);let mut folder=fixture_file("folder_tree","Drums",&pack.id,true);let mut file=fixture_file("audio_tree","kick.wav",&folder.id,false);file.sha256_checksum="a".repeat(64);file.size="4096".into();
 for f in [&pack,&folder,&file]{s.sources.catalog.upsert(&root,f,"initial").unwrap();}s.sources.enqueue_publication(&root,&file).unwrap();s.sources.work_publications(&s).await.unwrap();
 let id=s.sources.catalog.sample_source_id(&root,&file.id).unwrap().unwrap();
 folder.name="Percussion".into();s.sources.catalog.upsert(&root,&folder,"renamed").unwrap();s.sources.catalog.upsert(&root,&file,"renamed").unwrap();s.sources.enqueue_publication(&root,&file).unwrap();
 assert_eq!(s.sources.catalog.library.connect().unwrap().query_row::<i64,_,_>("SELECT count(*) FROM drive_publications",[],|r|r.get(0)).unwrap(),1);
 s.sources.work_publications(&s).await.unwrap();let raw:String=sqlx::query_scalar("SELECT payload FROM asset_metadata_base WHERE asset_id=$1").bind(&id).fetch_one(&s.db).await.unwrap();assert_eq!(serde_json::from_str::<Value>(&raw).unwrap()["folderPath"],"Percussion");
 // Full canonical pack names must not invent product folders; legacy
 // migration queues remain idempotent after canonical pack reconciliation.
 assert!(crate::pack_registry::identity(&pack.name).2.is_empty());
 crate::pack_registry::reconcile_catalog(&s).await.unwrap();let revision:i64=sqlx::query_scalar("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await.unwrap();
 s.sources.catalog.library.connect().unwrap().execute("DELETE FROM settings WHERE key LIKE 'drive-published-v3:%'",[]).unwrap();file.version="8".into();s.sources.catalog.upsert(&root,&file,"counter-only").unwrap();s.sources.enqueue_publication(&root,&file).unwrap();s.sources.work_publications(&s).await.unwrap();
 assert_eq!(sqlx::query_scalar::<_,i64>("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await.unwrap(),revision,"Canonical product folders must not cause repeated republishing");
}

#[tokio::test]
async fn category_rescan_does_not_rewrite_unchanged_folders(){
 let (_dir,s)=setup().await;s.sources.catalog.add_root("root_noop_categories","Pack",true,true).unwrap();let root=s.sources.catalog.roots().unwrap().remove(0);
 let mut folder=fixture_file("folder_noop","Drums",&root.id,true);
 crate::drive_scan::folder_categories(&s,&root,&[folder.clone()]).await.unwrap();
 sqlx::query("CREATE TRIGGER reject_category_noop BEFORE UPDATE ON categories WHEN old.parent_id IS new.parent_id AND old.name=new.name BEGIN SELECT RAISE(ABORT,'redundant folder write'); END").execute(&s.db).await.unwrap();
 crate::drive_scan::folder_categories(&s,&root,&[folder.clone()]).await.unwrap();
 folder.name="Percussion".into();crate::drive_scan::folder_categories(&s,&root,&[folder]).await.unwrap();
 assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM categories WHERE name='Percussion'").fetch_one(&s.db).await.unwrap(),1);
}

#[tokio::test]
async fn preview_backfill_is_cursor_bounded_and_preserves_existing_jobs(){
 let (_dir,s)=setup().await;
 s.sources.catalog.add_root("root_backfill","Pack",true,true).unwrap();let root=s.sources.catalog.roots().unwrap().remove(0);
 for i in 0..130 {let file=fixture_file(&format!("backfill_{i}"),&format!("kick_{i}.wav"),&root.id,false);s.sources.catalog.upsert(&root,&file,"initial").unwrap();s.sources.enqueue_publication(&root,&file).unwrap();}
 assert!(s.sources.publication_pending());assert!(!crate::catalog_audio::work_one(&s).await.unwrap(),"Bulk audio analysis waits while metadata publication is pending");
 while s.sources.work_publications(&s).await.unwrap(){}
 assert!(!s.sources.publication_pending());
 sqlx::query("DELETE FROM source_jobs WHERE kind='preview'").execute(&s.db).await.unwrap();
 let next=crate::catalog_audio::backfill_page(&s,"").await.unwrap().unwrap();
 assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_jobs WHERE kind='preview'").fetch_one(&s.db).await.unwrap(),128);
 sqlx::query("UPDATE source_jobs SET state='complete'").execute(&s.db).await.unwrap();
 crate::catalog_audio::backfill_page(&s,"").await.unwrap();
 assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_jobs WHERE state='complete'").fetch_one(&s.db).await.unwrap(),128,"Backfill cannot reset complete jobs");
 let next=crate::catalog_audio::backfill_page(&s,&next).await.unwrap().unwrap();
 assert!(crate::catalog_audio::backfill_page(&s,&next).await.unwrap().is_none());
 assert!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM source_jobs WHERE kind='preview'").fetch_one(&s.db).await.unwrap()>=130);
}

#[tokio::test]
async fn legacy_ack_migration_requires_checksum_and_exact_committed_context(){
 use sha2::Digest;
 let (_dir,s)=setup().await;s.sources.catalog.add_root("root_legacy_ack","Pack",true,true).unwrap();let root=s.sources.catalog.roots().unwrap().remove(0);
 let mut file=fixture_file("legacy_sound","kick.wav",&root.id,false);file.sha256_checksum="a".repeat(64);file.size="4096".into();
 s.sources.catalog.upsert(&root,&file,"initial").unwrap();s.sources.enqueue_publication(&root,&file).unwrap();s.sources.work_publications(&s).await.unwrap();
 let context:(String,String,String)=s.sources.catalog.library.connect().unwrap().query_row("SELECT path,pack,pack_id FROM drive_nodes WHERE file_id=?1",[&file.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
 let known=hex::encode(sha2::Sha256::digest(json!([file,context]).to_string()));let key=format!("drive-published-v3:{}:{}",root.id,file.id);
 file.version="8".into();s.sources.catalog.upsert(&root,&file,"counter").unwrap();
 s.sources.catalog.library.set_value(&key,"not-a-commit-proof").unwrap();s.sources.enqueue_publication(&root,&file).unwrap();s.sources.catalog.library.set_value(&key,&known).unwrap();
 let revision=sqlx::query_scalar::<_,i64>("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await.unwrap();
 assert_eq!(s.sources.migrate_legacy_publications().unwrap(),1);assert!(!s.sources.publication_pending());
 assert_eq!(sqlx::query_scalar::<_,i64>("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await.unwrap(),revision);
 // Future rescans can migrate the same proven counter-only change without an outbox item.
 s.sources.catalog.library.set_value(&key,&known).unwrap();s.sources.enqueue_publication(&root,&file).unwrap();assert!(!s.sources.publication_pending());
 for kind in ["checksum","path","missing-checksum","unproven"] {
  let mut changed=file.clone();if kind=="checksum"{changed.sha256_checksum="b".repeat(64);}if kind=="missing-checksum"{changed.sha256_checksum.clear();changed.md5_checksum.clear();}
  if kind=="path"{s.sources.catalog.library.connect().unwrap().execute("UPDATE drive_nodes SET path='Pack/Other/kick.wav' WHERE file_id=?1",[&file.id]).unwrap();}
  s.sources.catalog.library.set_value(&key,if kind=="unproven"{"not-a-commit-proof"}else{&known}).unwrap();s.sources.enqueue_publication(&root,&changed).unwrap();
  assert_eq!(s.sources.migrate_legacy_publications().unwrap(),0,"{kind} must retain normal DB verification");assert!(s.sources.publication_pending());
  s.sources.catalog.library.connect().unwrap().execute("DELETE FROM drive_publications",[]).unwrap();s.sources.catalog.library.connect().unwrap().execute("UPDATE drive_nodes SET path=?1 WHERE file_id=?2",rusqlite::params![context.0,file.id]).unwrap();
 }
}

#[test]
fn publication_timeout_and_capacity_errors_retry_without_recursive_batch_splitting(){
 for code in ["57014","08006","08001","53300","53400","55P03","57P01","57P02","57P03","40001","40P01"] {assert!(crate::drive_scan::publication_retry_code(code),"{code} is a transient service failure");}
 for code in ["23505","23503","22001","22P02","42601"] {assert!(!crate::drive_scan::publication_retry_code(code),"{code} still requires data/query error isolation");}
}

fn enable_vps_auth(s: &mut AppState) {
    let config = Arc::make_mut(&mut s.config);
    config.vps_auth = Some(crate::config::VpsAuth {
        client_id: "test-only.apps.googleusercontent.com".into(),
        client_secret: "test-only".into(),
        signing_key: [71; 32],
        loopback_callback: false,
    });
    config.supabase_url.clear();
    s.verifier = crate::auth::verifier(&s.config);
}

fn vps_jwt(s: &AppState, user: &str) -> String {
    jsonwebtoken::encode(
        &Header::new(Algorithm::HS256),
        &json!({"sub":user,"exp":chrono::Utc::now().timestamp()+300,"iss":s.config.public_api_url,
            "aud":"samplevault","role":"authenticated","email":"test@example.invalid"}),
        &EncodingKey::from_secret(&s.config.vps_auth.as_ref().unwrap().signing_key),
    ).unwrap()
}

#[tokio::test]
async fn production_drive_feed_replays_a_folder_and_serves_its_midi() {
    let _ = tracing_subscriber::fmt().with_test_writer().with_max_level(tracing::Level::ERROR).try_init();
    let (_dir, mut s)=setup().await;
    let (drive, server)=drive_setup(&mut s).await;
    s.sources.catalog.add_root("root_main","Drive",true,true).unwrap();
    enable_vps_auth(&mut s);
    Arc::make_mut(&mut s.config).owner_pilot=true;
    s.sources.tick(&s).await.unwrap();

    let folder=fixture_file("future-folder","Night patterns","root_main",true);
    let mut file=fixture_file("new-midi","Bass A#.MID","future-folder",false);
    let bytes=b"MThd\0\0\0\x06\0\0\0\x01\x01\xe0MTrk\0\0\0\x0c\0\x90\x3c\x64\x83\x60\x3c\0\0\xff\x2f\0".to_vec();
    file.size=bytes.len().to_string();
    {
        let mut drive=drive.lock().unwrap();
        drive.files.insert(folder.id.clone(),folder.clone());
        drive.files.insert(file.id.clone(),file.clone());
        drive.bytes.insert(file.id.clone(),bytes.clone());
        drive.changes.push(json!({"fileId":folder.id,"file":folder}));
    }
    sqlx::query("UPDATE drive_feed SET last_checked=0 WHERE id='owner'").execute(&s.db).await.unwrap();
    s.sources.tick(&s).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM drive_feed_pages").fetch_one(&s.db).await.unwrap(),1);
    s.sources.tick(&s).await.unwrap();
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM drive_feed_pages").fetch_one(&s.db).await.unwrap(),0);
    let owner=vps_jwt(&s,OWNER);
    let (status,result)=request(&s,"GET","/v1/catalog/assets?kind=midi&q=Bass",Some(&owner),Value::Null).await;
    assert_eq!(status,StatusCode::OK,"{result}");
    assert_eq!(result["items"].as_array().unwrap().len(),1);
    assert_eq!(result["items"][0]["filename"],file.name);
    assert_eq!(result["items"][0]["pack"],"Night patterns");
    let id=result["items"][0]["id"].as_str().unwrap();
    // A guest sees the list; the notes and the file itself need an account.
    let (status,listed)=request(&s,"GET","/v1/catalog/assets?kind=midi&q=Bass",None,Value::Null).await;
    assert_eq!((status,listed["items"].as_array().unwrap().len()),(StatusCode::OK,1));
    for path in [format!("/v1/catalog/extras/{id}"),format!("/v1/catalog/extras/{id}/original")] {
        assert_eq!(request(&s,"GET",&path,None,Value::Null).await.0,StatusCode::UNAUTHORIZED,"{path}");
    }
    let response=crate::router(s.clone()).oneshot(Request::builder()
        .uri(format!("/v1/catalog/extras/{id}/original"))
        .header("authorization",format!("Bearer {owner}")).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(),StatusCode::OK);
    assert_eq!(response.headers()["x-samplevault-filename"],hex::encode(file.name.as_bytes()));
    assert_eq!(response.into_body().collect().await.unwrap().to_bytes(),bytes[..]);
    assert_eq!(request(&s,"GET","/v1/catalog/assets?kind=preset",Some(&owner),Value::Null).await.0,StatusCode::OK);
    server.abort();
}

#[tokio::test]
async fn a_new_drive_credential_clears_the_rejected_revision() {
    let (_dir, mut state) = setup().await;
    let config = Arc::make_mut(&mut state.config);
    config.google_client_id = "test-client".into();
    config.google_refresh_token = "test-revoked-refresh".into();
    let rejected = crate::connections::credential_revision(config).unwrap();
    crate::connections::reject(config, &rejected).unwrap();
    assert!(crate::connections::rejected(config).unwrap());

    config.google_refresh_token = "test-reconnected-refresh".into();
    assert!(!crate::connections::rejected(config).unwrap());
}

#[tokio::test]
async fn pilot_covers_recover_from_drive_and_require_the_owner() {
    use sha2::{Digest, Sha256};

    let (dir, mut state) = setup().await;
    let (drive, server) = drive_setup(&mut state).await;
    fixture_audio(&drive, dir.path(), "pilot-kick", "Kick.WAV", "folder_drums", 90, false);
    state.sources.catalog.add_root("root_main", "Drive", true, false).unwrap();
    state.sources.tick(&state).await.unwrap();
    enable_vps_auth(&mut state);
    let config = Arc::make_mut(&mut state.config);
    config.owner_pilot = true;
    config.owner_only = true;
    config.r2_bucket.clear();

    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(300, 300).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let bytes = png.into_inner();
    let mut file = fixture_file("pilot-art", "Cover.png", "folder_pack", false);
    file.mime_type = "image/png".into();
    file.size = bytes.len().to_string();
    {
        let mut data = drive.lock().unwrap();
        data.files.insert(file.id.clone(), file.clone());
        data.bytes.insert(file.id.clone(), bytes);
    }
    let root = state.sources.catalog.roots().unwrap().remove(0);
    state.sources.catalog.upsert(&root, &file, "existing").unwrap();
    // Recovered file and registry can keep different pack identities.
    state.sources.catalog.library.connect().unwrap().execute(
        "UPDATE drive_nodes SET pack_id='old-folder-identity' WHERE root_id=?1 AND file_id='folder_pack'",
        [&root.id],
    ).unwrap();
    crate::covers::seed_drive_images(&state).await.unwrap();
    crate::covers::work_one(&state).await.unwrap();

    let cover: String = sqlx::query_scalar(
        "SELECT s.cover_asset_id FROM samples s JOIN asset_registry a ON a.id=s.id WHERE a.file_id='pilot-kick'",
    ).fetch_one(&state.db).await.unwrap();
    let path = format!("/v1/covers/{cover}/image");
    let app = crate::router(state.clone());
    let owner = vps_jwt(&state, OWNER);
    let customer = vps_jwt(&state, ALICE);
    for (token, expected) in [(None, StatusCode::UNAUTHORIZED),
        (Some(&customer), StatusCode::FORBIDDEN), (Some(&owner), StatusCode::OK)] {
        let mut builder = Request::builder().uri(&path);
        if let Some(token) = token {
            builder = builder.header("Authorization", format!("Bearer {token}"));
        }
        let response = app.clone().oneshot(builder.body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(), expected);
        if expected == StatusCode::OK {
            assert_eq!(response.headers()["content-type"], "image/webp");
            let etag = response.headers()["etag"].clone();
            let image = response.into_body().collect().await.unwrap().to_bytes();
            assert_eq!(etag, format!("\"{}\"", hex::encode(Sha256::digest(&image))));
            assert_eq!(image::load_from_memory(&image).unwrap().width(), 256);
        }
    }
    let mut uploaded_png = std::io::Cursor::new(Vec::new());
    let image = image::RgbImage::from_pixel(32, 32, image::Rgb([20, 140, 64]));
    image::DynamicImage::ImageRgb8(image).write_to(&mut uploaded_png, image::ImageFormat::Png).unwrap();
    let payload = json!({
        "data": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, uploaded_png.into_inner()),
        "filename": "Reusable artwork.png",
    });
    let (status, result) = request(&state, "POST", "/v1/admin/covers", Some(&owner), payload).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let uploaded = result["coverAssetId"].as_str().unwrap();
    let (status, library) = request(&state, "GET", "/v1/admin/covers?q=reusable", Some(&owner), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{library}");
    assert_eq!(library["covers"][0]["filename"], "Reusable artwork.png");
    assert_eq!(library["covers"][0]["packCount"], 0);
    let (status, _) = request(&state, "GET", &format!("/v1/covers/{uploaded}/image"), Some(&owner), Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "desktop must only read published artwork");
    let image = Request::get(format!("/v1/admin/covers/{uploaded}/image"))
        .header("Authorization", format!("Bearer {owner}"))
        .body(Body::empty()).unwrap();
    let response = app.oneshot(image).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "image/webp");
    let pack: String = sqlx::query_scalar("SELECT pack_id FROM asset_registry WHERE file_id='pilot-kick'")
        .fetch_one(&state.db).await.unwrap();
    let (status, _) = request(&state, "PUT", &format!("/v1/admin/packs/{pack}/cover"), Some(&owner),
        json!({"coverAssetId":uploaded})).await;
    assert_eq!(status, StatusCode::OK);
    let (status, library) = request(&state, "GET", "/v1/admin/covers?q=reusable", Some(&owner), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(library["covers"][0]["packCount"], 1);
    let visible = Request::get(format!("/v1/covers/{uploaded}/image"))
        .header("Authorization", format!("Bearer {owner}"))
        .body(Body::empty()).unwrap();
    assert_eq!(crate::router(state.clone()).oneshot(visible).await.unwrap().status(), StatusCode::OK);
    Arc::make_mut(&mut state.config).owner_only = false;
    for (path, expected) in [
        (format!("/v1/covers/{uploaded}/image"), StatusCode::OK),
        (format!("/v1/admin/covers/{uploaded}/image"), StatusCode::FORBIDDEN),
    ] {
        let image = Request::get(path).header("Authorization", format!("Bearer {customer}"))
            .body(Body::empty()).unwrap();
        assert_eq!(crate::router(state.clone()).oneshot(image).await.unwrap().status(), expected);
    }
    // A new install shows pack covers before anyone signs in; unpublished ones stay private.
    let (status, _) = request(&state, "GET", &format!("/v1/admin/covers/{uploaded}/image"), None, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let open = |path: String| crate::router(state.clone()).oneshot(Request::get(path).body(Body::empty()).unwrap());
    assert_eq!(open(format!("/v1/covers/{uploaded}/image")).await.unwrap().status(), StatusCode::OK);
    sqlx::query("UPDATE packs SET status='draft' WHERE id=$1").bind(&pack).execute(&state.db).await.unwrap();
    assert_eq!(open(format!("/v1/covers/{uploaded}/image")).await.unwrap().status(), StatusCode::NOT_FOUND);
    server.abort();
}

#[tokio::test]
async fn vps_sessions_preserve_user_id_and_rotate_single_use_credentials() {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use sha2::{Digest, Sha256};
    let (_dir, mut state) = setup().await;
    enable_vps_auth(&mut state);
    let config = request(&state, "GET", "/v1/auth/config", None, Value::Null).await.1;
    assert_eq!(config, json!({"provider":"vps-google","issuer":state.config.public_api_url}));
    let joe = token(ALICE, "aal1");
    assert_eq!(request(&state, "GET", "/v1/me", Some(&joe), Value::Null).await.0, StatusCode::UNAUTHORIZED);

    let verifier = "a".repeat(64);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let redirect = "http://127.0.0.1:54321/auth/callback/0123456789abcdef0123456789abcdef";
    let invalid = request(&state, "POST", "/v1/auth/google/start", None,
        json!({"redirect_uri":"https://example.org/callback","challenge":challenge})).await;
    assert_eq!(invalid.0, StatusCode::BAD_REQUEST);
    let started = request(&state, "POST", "/v1/auth/google/start", None,
        json!({"redirect_uri":redirect,"challenge":challenge})).await;
    assert_eq!(started.0, StatusCode::OK);
    let authorization = url::Url::parse(started.1["url"].as_str().unwrap()).unwrap();
    assert_eq!(authorization.host_str(), Some("accounts.google.com"));
    assert!(authorization.query_pairs().any(|(k,v)| k=="scope" && v=="openid email"));

    let ticket = "b".repeat(64);
    sqlx::query("INSERT INTO login_tickets(ticket_hash,desktop_challenge,user_id,expires_at) VALUES($1,$2,$3,$4)")
        .bind(hex::encode(Sha256::digest(ticket.as_bytes()))).bind(&challenge).bind(OWNER)
        .bind(chrono::Utc::now().timestamp() + 60).execute(&state.db).await.unwrap();
    let path = "/v1/auth/session/exchange";
    let wrong = request(&state, "POST", path, None, json!({"code":ticket,"verifier":"c".repeat(64)})).await;
    assert_eq!(wrong.0, StatusCode::UNAUTHORIZED);
    let input = json!({"code":ticket,"verifier":verifier});
    let (status, tokens) = request(&state, "POST", path, None, input.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(request(&state, "POST", path, None, input).await.0, StatusCode::UNAUTHORIZED);
    let profile = request(&state, "GET", "/v1/me", tokens["access_token"].as_str(), Value::Null).await.1;
    assert_eq!(profile["userId"], OWNER);
    assert_eq!(profile["credits"], 5);
    assert_eq!(profile["role"], "owner");
    let refresh = json!({"refresh_token":tokens["refresh_token"]});
    let rotated = request(&state, "POST", "/v1/auth/session/refresh", None, refresh.clone()).await;
    assert_eq!(rotated.0, StatusCode::OK);
    assert_eq!(request(&state, "POST", "/v1/auth/session/refresh", None, refresh).await.0, StatusCode::UNAUTHORIZED);
    let rotated = json!({"refresh_token":rotated.1["refresh_token"]});
    assert_eq!(request(&state, "POST", "/v1/auth/session/revoke", None, rotated.clone()).await.0, StatusCode::NO_CONTENT);
    assert_eq!(request(&state, "POST", "/v1/auth/session/refresh", None, rotated).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn nested_zip_keeps_audio_and_midi_under_the_drive_pack() {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let (_dir, mut state) = setup().await;
    let (drive, server) = drive_setup(&mut state).await;
    Arc::make_mut(&mut state.config).owner_pilot = true;
    Arc::make_mut(&mut state.config).owner_only = true;
    state.sources.catalog.add_root("root_main", "Drive", true, true).unwrap();
    let root = state.sources.catalog.roots().unwrap().remove(0);
    let pack = fixture_file("fixture_parent_pack", "Artist - Main Pack", &root.id, true);
    let projects = fixture_file("fixture_projects", "Project Files", &pack.id, true);

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for path in ["Song/Audio/kick.wav", "Song/MIDI/melody.mid"] {
        writer.start_file(path, zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(b"fixture").unwrap();
    }
    let zip = writer.finish().unwrap().into_inner();
    let mut archive = fixture_file("fixture_project_zip", "Logic Pro.zip", &root.id, false);
    let mut independent = fixture_file("fixture_independent_zip", &archive.name, &root.id, false);
    archive.size = zip.len().to_string();
    independent.size = archive.size.clone();
    for file in [&pack, &projects, &archive, &independent] {
        state.sources.catalog.upsert(&root, file, "initial").unwrap();
    }
    for file in [&archive, &independent] {
        drive.lock().unwrap().bytes.insert(file.id.clone(), zip.clone());
        drive.lock().unwrap().files.insert(file.id.clone(), file.clone());
        assert_eq!(state.sources.index_zip(&state, &root, file).await.unwrap(), 1);
    }
    let old = crate::pack_registry::identity("Logic Pro").0;
    let expected = hex::encode(Sha256::digest(format!("drive:{}:{}", root.id, pack.id)));
    crate::pack_registry::reconcile_catalog(&state).await.unwrap();
    let sample_id: String = sqlx::query_scalar("SELECT sample_id FROM source_assets WHERE file_id=$1")
        .bind(&archive.id).fetch_one(&state.db).await.unwrap();
    archive.parents = vec![projects.id.clone()];
    state.sources.catalog.upsert(&root, &archive, "moved").unwrap();
    assert_eq!(crate::pack_registry::reconcile_catalog(&state).await.unwrap(), 2);
    assert_eq!(crate::pack_registry::reconcile_catalog(&state).await.unwrap(), 0);
    for (file, pack_id) in [(&archive, &expected), (&independent, &old)] {
        let sample_pack: String = sqlx::query_scalar("SELECT s.pack_id FROM samples s JOIN source_assets a ON a.sample_id=s.id WHERE a.file_id=$1")
            .bind(&file.id).fetch_one(&state.db).await.unwrap();
        let extra_pack: String = sqlx::query_scalar("SELECT pack_id FROM catalog_extras WHERE file_id=$1")
            .bind(&file.id).fetch_one(&state.db).await.unwrap();
        assert_eq!(&sample_pack, pack_id);
        assert_eq!(&extra_pack, pack_id);
    }
    let sample_pack: String = sqlx::query_scalar("SELECT pack_id FROM samples WHERE id=$1")
        .bind(&sample_id).fetch_one(&state.db).await.unwrap();
    assert_eq!(sample_pack, expected);
    let folder: String = sqlx::query_scalar("SELECT folder_path FROM catalog_extras WHERE file_id=$1")
        .bind(&archive.id).fetch_one(&state.db).await.unwrap();
    assert_eq!(folder, "Project Files/Logic Pro/MIDI");
    assert_eq!(crate::pack_registry::resolve(&state, &old).await.unwrap(), old);

    let mut new_archive = fixture_file("fixture_new_project", "New project.zip", &projects.id, false);
    new_archive.size = zip.len().to_string();
    state.sources.catalog.upsert(&root, &new_archive, "new").unwrap();
    drive.lock().unwrap().bytes.insert(new_archive.id.clone(), zip);
    drive.lock().unwrap().files.insert(new_archive.id.clone(), new_archive.clone());
    assert_eq!(state.sources.index_zip(&state, &root, &new_archive).await.unwrap(), 1);
    let new_pack: String = sqlx::query_scalar("SELECT pack_id FROM catalog_extras WHERE file_id=$1")
        .bind(&new_archive.id).fetch_one(&state.db).await.unwrap();
    assert_eq!(new_pack, expected);
    server.abort();
}

#[tokio::test]
async fn vps_zip_download_issues_metadata_before_inflating_and_checks_sha_after_transfer() {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    let (dir, mut state) = setup().await;
    let (drive, server) = drive_setup(&mut state).await;
    fixture_audio(&drive, dir.path(), "vps-seed", "seed.wav", "folder_drums", 84, false);
    let wav = drive.lock().unwrap().bytes.remove("vps-seed").unwrap();
    drive.lock().unwrap().files.remove("vps-seed");
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer.start_file("Pack/Samples/Drums/Kicks/Original.WAV", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
    writer.write_all(&wav).unwrap();
    writer.start_file("Pack/Samples/Loops/Other.wav", zip::write::SimpleFileOptions::default()).unwrap();
    writer.write_all(&wav).unwrap();
    let zip = writer.finish().unwrap().into_inner();
    fixture_audio(&drive, dir.path(), "vps-loose-daw", "เบส #1.WAV", "folder_drums", 123, false);
    let mut file = fixture_file("vps-test-zip", "Listen.zip", "folder_pack", false);
    file.mime_type = "application/zip".into();
    file.size = zip.len().to_string();
    {
        let mut drive = drive.lock().unwrap();
        drive.bytes.insert(file.id.clone(), zip);
        drive.files.insert(file.id.clone(), file);
    }
    state.sources.catalog.add_root("root_main", "VPS ZIP", true, true).unwrap();
    state.sources.tick(&state).await.unwrap();
    process_fixture_jobs(&state).await;
    enable_vps_auth(&mut state);
    Arc::make_mut(&mut state.config).full_stream_enabled = true;
    let sample = state.sources.catalog.library.search(&r9_cloud_library::SearchQuery::default())
        .unwrap().samples.into_iter().find(|sample| sample.filename == "Original.WAV").unwrap();
    // A live legacy ZIP can be published with the version only in its source payload.
    sqlx::query("UPDATE asset_registry SET version='' WHERE id=$1")
        .bind(&sample.id).execute(&state.db).await.unwrap();
    let ranges_before = drive.lock().unwrap().ranges.len();
    let jwt = vps_jwt(&state, ALICE);
    let (status, manifest) = request(&state, "POST", &format!("/v1/downloads/{}", sample.id), Some(&jwt), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{manifest}");
    assert_eq!(manifest["sample"]["filename"], "Original.WAV");
    let (status, compact) = request(&state, "POST", &format!("/v1/downloads/{}?delivery=daw", sample.id), Some(&jwt), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{compact}");
    assert_eq!(compact["dawLayout"], json!({"pack":"Night","folders":["Listen","Samples","Drums","Kicks"],"filename":"Original.WAV"}));
    assert!(compact["version"].as_str().is_some_and(|version| !version.is_empty()));
    assert!(compact["sample"].get("waveform").is_none());
    let loose: String = sqlx::query_scalar("SELECT sample_id FROM source_assets WHERE file_id='vps-loose-daw'")
        .fetch_one(&state.db).await.unwrap();
    let (status, loose) = request(&state, "POST", &format!("/v1/downloads/{loose}?delivery=daw"), Some(&jwt), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{loose}");
    assert_eq!(loose["dawLayout"], json!({"pack":"Night","folders":["Drums"],"filename":"เบส #1.WAV"}));
    assert!(loose["sha256"].is_string());
    assert_eq!(drive.lock().unwrap().ranges.len(), ranges_before);
    assert!(manifest["sha256"].is_null());
    let relative = |field: &str| {
        let url = url::Url::parse(manifest[field].as_str().unwrap()).unwrap();
        format!("{}?{}", url.path(), url.query().unwrap())
    };
    let media = crate::full_stream::router(state.clone());
    let get = |path: &str| Request::builder().uri(path).header("Range", "bytes=0-").body(Body::empty()).unwrap();
    let download = relative("url");
    let wrong_scope = download.replace("/v1/original/", "/v1/stream/");
    assert_eq!(media.clone().oneshot(get(&wrong_scope)).await.unwrap().status(), StatusCode::FORBIDDEN);
    let response = media.clone().oneshot(get(&download)).await.unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.as_ref(), wav);
    let checksum = media.oneshot(get(&relative("checksumUrl"))).await.unwrap();
    assert_eq!(checksum.status(), StatusCode::OK);
    let data: Value = serde_json::from_slice(&checksum.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(data["sha256"], hex::encode(Sha256::digest(&wav)));
    assert_eq!(std::fs::read_dir(state.sources.staging_dir().unwrap()).unwrap().count(), 0);
    server.abort();
}

#[tokio::test]
async fn owner_sets_a_new_drive_client_from_the_app_and_its_secret_stays_sealed() {
    let (_dir, mut s) = setup().await;
    let config = Arc::make_mut(&mut s.config);
    config.google_client_id = "old-client.apps.googleusercontent.com".into();
    config.google_client_secret = "old-secret-value".into();
    let owner = token(OWNER, "aal2");
    let bad = request(&s, "PUT", "/v1/admin/drive/client", Some(&owner), json!({"clientId":"not-a-client","clientSecret":"x"})).await;
    assert_eq!(bad.0, StatusCode::BAD_REQUEST);
    let id = "123-abc.apps.googleusercontent.com";
    let secret = "GOCSPX-new-secret-value";
    let set = request(&s, "PUT", "/v1/admin/drive/client", Some(&owner), json!({"clientId":id,"clientSecret":secret})).await;
    assert_eq!(set.0, StatusCode::OK, "{:?}", set.1);
    assert!(!set.1.to_string().contains(secret));
    let status = request(&s, "GET", "/v1/admin/drive/connection", Some(&owner), Value::Null).await;
    assert_eq!(status.1["clientId"], id);
    assert_eq!(status.1["clientSource"], "app");
    assert_eq!(status.1["connected"], false);
    assert!(!status.1.to_string().contains(secret));
    let stored = std::fs::read_to_string(s.config.cloud_data_dir.join("secrets/drive.client")).unwrap();
    assert!(!stored.contains(secret) && !stored.contains(id));
    let start = request(&s, "POST", "/v1/admin/drive/oauth/start", Some(&owner), json!({})).await;
    assert_eq!(start.0, StatusCode::OK);
    let url = url::Url::parse(start.1["url"].as_str().unwrap()).unwrap();
    let client = url.query_pairs().find(|(k, _)| k == "client_id").unwrap().1.into_owned();
    assert_eq!(client, id);
}

#[tokio::test]
async fn sounds_still_arriving_join_the_pack_organization_made_for_their_name() {
    let (_dir, s) = setup().await;
    s.sources.catalog.add_root("root_main", "Fixture", true, false).unwrap();
    let root = s.sources.catalog.roots().unwrap().remove(0);
    let lib = &s.sources.catalog.library;
    r9_cloud_library::demo::seed(lib).unwrap();
    let samples = lib.search(&r9_cloud_library::SearchQuery::default()).unwrap().samples;
    let real = crate::pack_registry::identity("Indie Chill").0;
    // Organization already made the pack for this name.
    sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,'Indie Chill','published',0)").bind(&real).execute(&s.db).await.unwrap();
    let publish = |sample: &r9_cloud_library::Sample, folder: &str, pack: &str| {
        let mut sample = sample.clone();
        sample.pack = pack.into();
        sample.pack_series_name = String::new();
        (sample, format!("drive:root_main:{folder}"))
    };
    let (keys, keys_folder) = publish(&samples[0], "folder_keys", "Indie Chill");
    s.sources.publish_sample(&s, &root, &keys, &keys_folder, &keys.id, &json!({}), true).await.unwrap();
    let pack: String = sqlx::query_scalar("SELECT pack_id FROM samples WHERE id=$1").bind(&keys.id).fetch_one(&s.db).await.unwrap();
    assert_eq!(pack, real, "a sound still arriving joins the pack of its name");
    let packs = request(&s, "GET", "/v1/packs", None, Value::Null).await.1;
    let same = packs["packs"].as_array().unwrap().iter().filter(|p| p["title"] == "Indie Chill").count();
    assert_eq!(same, 1, "{packs}");
    // A pack of another name keeps its folder's own id.
    let (other, other_folder) = publish(&samples[1], "folder_other", "Other Pack");
    s.sources.publish_sample(&s, &root, &other, &other_folder, &other.id, &json!({}), true).await.unwrap();
    let pack: String = sqlx::query_scalar("SELECT pack_id FROM samples WHERE id=$1").bind(&other.id).fetch_one(&s.db).await.unwrap();
    assert_eq!(pack, hex::encode(<sha2::Sha256 as sha2::Digest>::digest(other_folder.as_bytes())));
}

#[tokio::test]
async fn app_versions_are_counted_per_installation() {
    let (_dir, s) = setup().await;
    let v = |t: &str| crate::app_updates::version_of(t).unwrap();
    let a = "6f9619ff-8b86-4d11-b42d-00c04fc964ff";
    let b = "7f9619ff-8b86-4d11-b42d-00c04fc964ff";
    crate::app_updates::remember(&s, a, &v("0.1.0"), "windows", "x86_64", "stable").await;
    crate::app_updates::remember(&s, b, &v("0.1.0"), "windows", "x86_64", "stable").await;
    // The same installation after updating counts once, on its new version.
    crate::app_updates::remember(&s, a, &v("0.1.1-beta.2"), "windows", "x86_64", "beta").await;
    // Made-up platforms are not stored.
    crate::app_updates::remember(&s, b, &v("9.9.9"), "<script>", "x86_64", "stable").await;
    let list = crate::app_updates::installs(&s).await.unwrap();
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!((list[0]["version"].as_str(), list[0]["installs"].as_i64(), list[0]["channel"].as_str()), (Some("0.1.1-beta.2"), Some(1), Some("beta")));
    assert_eq!((list[1]["version"].as_str(), list[1]["installs"].as_i64()), (Some("0.1.0"), Some(1)));
}

#[tokio::test]
async fn presets_split_from_their_sounds_join_the_pack() {
    let (_dir, s) = setup().await;
    let q = |sql: &'static str| sqlx::query(sql);
    // The presets arrived first under the folder's own pack; the sounds went to the named pack.
    q("INSERT INTO packs(id,title,status,created_at) VALUES('stray','MACDII - JDM CULTURE SAMPLE PACK','published',1)").execute(&s.db).await.unwrap();
    q("INSERT INTO packs(id,title,status,created_at) VALUES('home','MACDII - JDM CULTURE SAMPLE PACK','published',2)").execute(&s.db).await.unwrap();
    q("INSERT INTO packs(id,title,status,created_at) VALUES('other','Another Pack','published',3)").execute(&s.db).await.unwrap();
    q("INSERT INTO samples(id,pack_id,name,filename,instrument,genre,kind,bytes,tags,waveform,sha256,rights_accepted,status,created_at) VALUES('s1','home','Kick','kick.wav','Kick','EDM','one-shot',1,'[]','[]','x',1,'published',1)").execute(&s.db).await.unwrap();
    q("INSERT INTO presets(id,pack_id,name,filename,bytes,version,created_at) VALUES('p1','stray','MACDII - BASS','bass.fst',1,'1',1)").execute(&s.db).await.unwrap();
    // A preset-only pack with no namesake stays as it is.
    q("INSERT INTO packs(id,title,status,created_at) VALUES('alone','Presets Only','published',4)").execute(&s.db).await.unwrap();
    q("INSERT INTO presets(id,pack_id,name,filename,bytes,version,created_at) VALUES('p2','alone','Lead','lead.fst',1,'1',1)").execute(&s.db).await.unwrap();

    assert_eq!(crate::pack_registry::join_stray_packs(&s).await.unwrap(), 1);
    let pack: String = sqlx::query_scalar("SELECT pack_id FROM presets WHERE id='p1'").fetch_one(&s.db).await.unwrap();
    assert_eq!(pack, "home");
    let alone: String = sqlx::query_scalar("SELECT pack_id FROM presets WHERE id='p2'").fetch_one(&s.db).await.unwrap();
    assert_eq!(alone, "alone");
    assert_eq!(crate::pack_registry::resolve(&s, "stray").await.unwrap(), "home", "later presets follow");
    // The Admin no longer lists the emptied pack, and a second pass does nothing.
    let listed: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM packs p WHERE p.id='stray' AND NOT {}", crate::pack_registry::LEFTOVER_PACK)).fetch_one(&s.db).await.unwrap();
    assert_eq!(listed, 0);
    assert_eq!(crate::pack_registry::join_stray_packs(&s).await.unwrap(), 0);
}

#[tokio::test]
async fn an_upload_folder_is_one_pack_whatever_the_names() {
    use sha2::{Digest, Sha256};
    let (_dir, s) = setup().await;
    // One top-level Drive folder: a sound in a subfolder and a preset beside it.
    let folder = "drive:root1:topfolder";
    let stray = hex::encode(Sha256::digest(folder.as_bytes()));
    {
        let db = s.sources.catalog.library.connect().unwrap();
        db.execute("INSERT INTO drive_watches(id,name) VALUES('root1','Packs')", []).unwrap();
        for (file, path) in [("f-sound", "Packs/Upload/Drums/kick.wav"), ("f-preset", "Packs/Upload/Presets/bass.fst")] {
            db.execute(
                "INSERT INTO drive_nodes(root_id,file_id,parent_id,payload,path,pack,pack_id,generation) VALUES('root1',?1,'p','{\"mimeType\":\"audio/wav\"}',?2,'Upload',?3,'g')",
                rusqlite::params![file, path, folder],
            ).unwrap();
        }
    }
    let q = |sql: &'static str| sqlx::query(sql);
    // Organization renamed the sounds' pack, so the names no longer match.
    q("INSERT INTO packs(id,title,status,created_at) VALUES('named','Upload (Full Version)','published',1)").execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,'Upload','published',2)").bind(&stray).execute(&s.db).await.unwrap();
    q("INSERT INTO samples(id,pack_id,name,filename,instrument,genre,kind,bytes,tags,waveform,sha256,rights_accepted,status,created_at) VALUES('s1','named','Kick','kick.wav','Kick','EDM','one-shot',1,'[]','[]','x',1,'published',1)").execute(&s.db).await.unwrap();
    q("INSERT INTO source_assets(sample_id,root_id,file_id,payload) VALUES('s1','root1','f-sound','{}')").execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO presets(id,pack_id,name,filename,bytes,version,created_at) VALUES('p1',$1,'Bass','bass.fst',1,'1',1)").bind(&stray).execute(&s.db).await.unwrap();

    assert_eq!(crate::pack_registry::folder_home(&s, folder).await.unwrap().as_deref(), Some("named"));
    assert_eq!(crate::pack_registry::join_stray_packs(&s).await.unwrap(), 1);
    let pack: String = sqlx::query_scalar("SELECT pack_id FROM presets WHERE id='p1'").fetch_one(&s.db).await.unwrap();
    assert_eq!(pack, "named");
}
