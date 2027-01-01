//! Admin Web module endpoints (Phase 3): jobs, accounts, library health,
//! settings, notifications, analytics, backups, plugins. Real rows only.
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
const ALICE: &str = "00000000-0000-4000-8000-000000000002"; // administrator
const BOB: &str = "00000000-0000-4000-8000-000000000003"; // support
const CAROL: &str = "00000000-0000-4000-8000-0000000000c0"; // content manager
const DAVE: &str = "00000000-0000-4000-8000-0000000000d0"; // viewer
const CUSTOMER: &str = "00000000-0000-4000-8000-0000000000e0";

fn token(user: &str) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-key".into());
    jsonwebtoken::encode(
        &header,
        &json!({"sub":user,"exp":chrono::Utc::now().timestamp()+3600,"iss":"https://test-only.supabase.co/auth/v1","aud":"authenticated","role":"authenticated","email":"test@example.invalid","amr":"pwd"}),
        &EncodingKey::from_rsa_pem(include_bytes!("../tests/fixtures/test-only-rsa.pem")).unwrap(),
    )
    .unwrap()
}

async fn raw(s: &AppState, method: &str, path: &str, user: &str, body: Value, extra: &[(&str, &str)]) -> (StatusCode, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(path).header("content-type", "application/json").header("authorization", format!("Bearer {}", token(user)));
    for (k, v) in extra {
        builder = builder.header(*k, *v);
    }
    let response = router(s.clone())
        .oneshot(builder.body(if body.is_null() { Body::empty() } else { Body::from(body.to_string()) }).unwrap())
        .await
        .unwrap();
    let status = response.status();
    (status, response.into_body().collect().await.unwrap().to_bytes().to_vec())
}

async fn call(s: &AppState, method: &str, path: &str, user: &str, body: Value) -> (StatusCode, Value) {
    let (status, bytes) = raw(s, method, path, user, body, &[]).await;
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn setup() -> (tempfile::TempDir, AppState) {
    let (dir, s) = crate::security_tests::setup().await;
    for (id, email) in [(CAROL, "carol@example.invalid"), (DAVE, "dave@example.invalid"), (CUSTOMER, "customer@example.invalid")] {
        sqlx::query("INSERT INTO users(id,email,status,created_at) VALUES($1,$2,'active',0)").bind(id).bind(email).execute(&s.db).await.unwrap();
        sqlx::query("INSERT INTO wallets VALUES($1,0)").bind(id).execute(&s.db).await.unwrap();
    }
    for (id, role) in [(ALICE, "administrator"), (BOB, "support"), (CAROL, "content_manager"), (DAVE, "viewer")] {
        sqlx::query("UPDATE users SET status='active' WHERE id=$1").bind(id).execute(&s.db).await.unwrap();
        sqlx::query("INSERT INTO admin_members(user_id,role,created_by,created_at,updated_at) VALUES($1,$2,$3,0,0)")
            .bind(id).bind(role).bind(OWNER).execute(&s.db).await.unwrap();
    }
    (dir, s)
}

async fn audit_actions(s: &AppState, prefix: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT action FROM audit_log WHERE action LIKE $1 ORDER BY created_at")
        .bind(format!("{prefix}%"))
        .fetch_all(&s.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn job_retry_and_cancel_are_idempotent_and_audited() {
    let (_dir, s) = setup().await;
    sqlx::query("INSERT INTO source_jobs(id,kind,payload,state,attempts,next_attempt,error) VALUES('derive-v1:a:v1','derive-v1','a','failed',3,0,'boom'),('derive-v1:b:v1','derive-v1','b','queued',0,0,''),('derive-v1:c:v1','derive-v1','c','queued',0,0,'')")
        .execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO source_job_leases(job_id,owner,expires_at) VALUES('derive-v1:c:v1','w',$1)").bind(crate::routes::now() + 60_000).execute(&s.db).await.unwrap();

    // Viewers read the queue but cannot act on it.
    let (status, list) = call(&s, "GET", "/v1/admin/jobs?kind=derive-v1", DAVE, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["jobs"].as_array().unwrap().len(), 3);
    assert_eq!(list["jobs"][2]["state"], "running");
    let (_, failed) = call(&s, "GET", "/v1/admin/jobs?state=failed", DAVE, Value::Null).await;
    assert_eq!(failed["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(call(&s, "POST", "/v1/admin/jobs/derive-v1:a:v1/retry", DAVE, Value::Null).await.0, StatusCode::FORBIDDEN);

    // Retry twice: one change, one audit row.
    let key = [("idempotency-key", "retry-1")];
    let (status, first) = raw(&s, "POST", "/v1/admin/jobs/derive-v1:a:v1/retry", CAROL, Value::Null, &key).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(serde_json::from_slice::<Value>(&first).unwrap()["changed"], true);
    let (_, second) = call(&s, "POST", "/v1/admin/jobs/derive-v1:a:v1/retry", CAROL, Value::Null).await;
    assert_eq!(second["changed"], false);
    assert_eq!(audit_actions(&s, "job.retry").await.len(), 1);

    // Cancel queued; a running job refuses.
    assert_eq!(call(&s, "POST", "/v1/admin/jobs/derive-v1:b:v1/cancel", CAROL, Value::Null).await.1["changed"], true);
    assert_eq!(call(&s, "POST", "/v1/admin/jobs/derive-v1:b:v1/cancel", CAROL, Value::Null).await.1["changed"], false);
    assert_eq!(call(&s, "POST", "/v1/admin/jobs/derive-v1:c:v1/cancel", CAROL, Value::Null).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&s, "POST", "/v1/admin/jobs/derive-v1:z:v1/cancel", CAROL, Value::Null).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&s, "POST", "/v1/admin/jobs/derive-v1:a:v1/explode", CAROL, Value::Null).await.0, StatusCode::BAD_REQUEST);

    let (_, stats) = call(&s, "GET", "/v1/admin/jobs/stats", DAVE, Value::Null).await;
    assert_eq!(stats["running"], 1);
    assert_eq!(stats["kinds"][0]["states"]["cancelled"], 1);

    // Bulk needs a reason and is audited once.
    assert_eq!(call(&s, "POST", "/v1/admin/jobs/bulk", CAROL, json!({"kind":"derive-v1","action":"retry-failed","reason":"x"})).await.0, StatusCode::BAD_REQUEST);
    let (_, bulk) = call(&s, "POST", "/v1/admin/jobs/bulk", CAROL, json!({"kind":"derive-v1","action":"cancel-queued","reason":"Clearing the queue for a test"})).await;
    assert_eq!(bulk["jobs"], 1, "only the queued, unleased job: {bulk}");
}

#[tokio::test]
async fn accounts_search_and_bulk_actions_skip_staff() {
    let (_dir, s) = setup().await;
    let (status, all) = call(&s, "GET", "/v1/admin/accounts?q=customer", BOB, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(all["total"], 1);
    assert_eq!(all["accounts"][0]["id"], CUSTOMER);
    assert_eq!(all["accounts"][0]["staffRole"], Value::Null);
    let (_, staff) = call(&s, "GET", "/v1/admin/accounts?staff=true&sort=email", BOB, Value::Null).await;
    let roles: Vec<_> = staff["accounts"].as_array().unwrap().iter().map(|a| a["staffRole"].as_str().unwrap().to_owned()).collect();
    assert!(roles.contains(&"owner".to_owned()) && roles.contains(&"viewer".to_owned()), "{roles:?}");
    // Viewers have no users.read.
    assert_eq!(call(&s, "GET", "/v1/admin/accounts", DAVE, Value::Null).await.0, StatusCode::FORBIDDEN);

    let (_, detail) = call(&s, "GET", &format!("/v1/admin/accounts/{CUSTOMER}"), BOB, Value::Null).await;
    assert_eq!(detail["account"]["email"], "customer@example.invalid");
    assert!(detail["sessions"].as_array().unwrap().is_empty());

    let (status, bulk) = call(&s, "POST", "/v1/admin/accounts/bulk", BOB, json!({"ids":[CUSTOMER, DAVE, OWNER],"action":"suspend","reason":"Bulk suspension test"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bulk["changed"], json!([CUSTOMER]));
    assert_eq!(bulk["skipped"], json!([DAVE, OWNER]));
    let status: String = sqlx::query_scalar("SELECT status FROM users WHERE id=$1").bind(CUSTOMER).fetch_one(&s.db).await.unwrap();
    assert_eq!(status, "suspended");
    assert_eq!(audit_actions(&s, "account.status").await.len(), 1);
}

#[tokio::test]
async fn library_issues_report_real_duplicates_and_failures() {
    let (_dir, s) = setup().await;
    let (_, empty) = call(&s, "GET", "/v1/admin/library/issues", DAVE, Value::Null).await;
    let base_dupes = empty["duplicateGroups"].as_i64().unwrap();
    let sha = "ab".repeat(32);
    for id in ["00000000-0000-4000-8000-00000000aa01", "00000000-0000-4000-8000-00000000aa02"] {
        sqlx::query("INSERT INTO samples(id,pack_id,name,filename,bytes,status,sha256,created_at) VALUES($1,'00000000-0000-4000-8000-000000000004','Kick','kick.wav',10,'published',$2,0)")
            .bind(id).bind(&sha).execute(&s.db).await.unwrap();
    }
    sqlx::query("INSERT INTO source_jobs(id,kind,payload,state,attempts,next_attempt,error) VALUES('waveform-v3:x','waveform-v3','x','failed',5,0,'decode')").execute(&s.db).await.unwrap();
    let (_, summary) = call(&s, "GET", "/v1/admin/library/issues", DAVE, Value::Null).await;
    assert_eq!(summary["duplicateGroups"].as_i64().unwrap(), base_dupes + 1);
    assert_eq!(summary["failedProcessing"], 1);
    let (_, dupes) = call(&s, "GET", "/v1/admin/library/issues?type=duplicate", DAVE, Value::Null).await;
    let group = dupes["items"].as_array().unwrap().iter().find(|g| g["sha256"] == sha.as_str()).unwrap();
    assert_eq!(group["samples"].as_array().unwrap().len(), 2);
    assert_eq!(call(&s, "GET", "/v1/admin/library/issues?type=nope", DAVE, Value::Null).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn settings_are_validated_permissioned_and_audited() {
    let (_dir, s) = setup().await;
    let (_, all) = call(&s, "GET", "/v1/admin/settings", DAVE, Value::Null).await;
    assert_eq!(all["settings"]["maintenance"]["enabled"], false);
    assert_eq!(all["settings"]["flags"]["plugins"], false);
    let text = all.to_string();
    for secret in ["SESSION_SIGNING_KEY", "secret", "DATABASE_URL", "access_key"] {
        assert!(!text.contains(secret), "settings leak {secret}");
    }
    let maintenance = json!({"value":{"enabled":true,"message":"Upgrading storage"},"reason":"Planned maintenance window"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/maintenance", CAROL, maintenance.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/maintenance", ALICE, json!({"value":{"enabled":"yes"},"reason":"Planned maintenance window"})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/maintenance", ALICE, json!({"value":{"databaseUrl":"x"},"reason":"Planned maintenance window"})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/secrets", ALICE, json!({"value":{},"reason":"Planned maintenance window"})).await.0, StatusCode::NOT_FOUND);
    let (status, saved) = call(&s, "PUT", "/v1/admin/settings/maintenance", ALICE, maintenance).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved["value"]["enabled"], true);
    // The monitor reads the same key.
    let (_, system) = call(&s, "GET", "/v1/admin/system", DAVE, Value::Null).await;
    assert_eq!(system["maintenance"], true, "{system}");
    assert_eq!(system["status"], "maintenance");
    // Featured packs are a catalog decision: content managers may, support may not.
    let featured = json!({"value":{"ids":["00000000-0000-4000-8000-000000000004"]},"reason":"Featuring the launch pack"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/packs.featured", BOB, featured.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/packs.featured", CAROL, featured).await.0, StatusCode::OK);
    assert_eq!(audit_actions(&s, "settings.").await, vec!["settings.maintenance"]);
    assert_eq!(audit_actions(&s, "packs.featured").await.len(), 1);
}

#[tokio::test]
async fn notifications_dedupe_filter_by_permission_and_track_reads() {
    let (_dir, s) = setup().await;
    assert!(crate::admin_modules::raise(&s, "job.failed", "warning", "3 derive jobs failed", "", ("job_kind", "derive-v1"), crate::rbac::Perm::Read, "job.failed:derive-v1").await.unwrap());
    assert!(!crate::admin_modules::raise(&s, "job.failed", "warning", "again", "", ("job_kind", "derive-v1"), crate::rbac::Perm::Read, "job.failed:derive-v1").await.unwrap());
    crate::admin_modules::raise(&s, "security", "critical", "Owner only", "", ("x", "y"), crate::rbac::Perm::BackupsRestore, "").await.unwrap();
    let (_, viewer) = call(&s, "GET", "/v1/admin/notifications", DAVE, Value::Null).await;
    assert_eq!(viewer["unread"], 1);
    assert_eq!(viewer["notifications"][0]["title"], "3 derive jobs failed");
    let (_, owner) = call(&s, "GET", "/v1/admin/notifications", OWNER, Value::Null).await;
    assert_eq!(owner["unread"], 2);
    let id = viewer["notifications"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(call(&s, "POST", "/v1/admin/notifications/read", DAVE, json!({"ids":[id]})).await.0, StatusCode::OK);
    assert_eq!(call(&s, "GET", "/v1/admin/notifications", DAVE, Value::Null).await.1["unread"], 0);
    assert_eq!(call(&s, "GET", "/v1/admin/notifications", OWNER, Value::Null).await.1["unread"], 2, "reads are per staff member");
    // Creating one is an event on the stream.
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM admin_events WHERE type='notification.created'").fetch_one(&s.db).await.unwrap();
    assert_eq!(n, 2);
    // Announcements need notifications.manage.
    let note = json!({"kind":"maintenance","severity":"info","title":"Maintenance tonight","body":"22:00–23:00"});
    assert_eq!(call(&s, "POST", "/v1/admin/notifications", CAROL, note.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "POST", "/v1/admin/notifications", ALICE, note).await.0, StatusCode::OK);
}

#[tokio::test]
async fn analytics_counts_only_recorded_usage() {
    let (_dir, s) = setup().await;
    let day = 86_400_000i64;
    let to = (crate::routes::now() / day + 1) * day;
    let from = to - 3 * day;
    let path = format!("/v1/admin/analytics?from={from}&to={to}");
    let (status, empty) = call(&s, "GET", &path, DAVE, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(empty["series"].as_array().unwrap().len(), 3);
    assert_eq!(empty["dataSince"], Value::Null, "no invented history");
    let at = to - day + 1000;
    for (id, user, kind) in [("e1", CUSTOMER, "stream"), ("e2", CUSTOMER, "stream"), ("e3", CUSTOMER, "download"), ("e4", DAVE, "login")] {
        sqlx::query("INSERT INTO usage_events(id,user_id,kind,platform,country,created_at) VALUES($1,$2,$3,'macos','TH',$4)")
            .bind(id).bind(user).bind(kind).bind(at).execute(&s.db).await.unwrap();
    }
    let (_, data) = call(&s, "GET", &path, DAVE, Value::Null).await;
    let last = &data["series"][2];
    assert_eq!(last["streams"], 2);
    assert_eq!(last["downloads"], 1);
    assert_eq!(last["logins"], 1);
    assert_eq!(last["activeUsers"], 2);
    assert_eq!(data["platforms"][0], json!({"key":"macos","users":2}));
    assert_eq!(data["countries"][0]["key"], "TH");
    // CSV export; support has no analytics.read.
    let (status, csv) = raw(&s, "GET", &format!("/v1/admin/analytics/export.csv?from={from}&to={to}"), DAVE, Value::Null, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let csv = String::from_utf8(csv).unwrap();
    assert!(csv.starts_with("date,active_users,streams") && csv.lines().count() == 4, "{csv}");
    assert_eq!(call(&s, "GET", &path, BOB, Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "GET", &format!("/v1/admin/analytics?from={to}&to={from}"), DAVE, Value::Null).await.0, StatusCode::BAD_REQUEST);
    // Usage capture from headers.
    assert_eq!(crate::admin_modules::platform_of("Mozilla/5.0 (Windows NT 10.0)"), "windows");
}

#[tokio::test]
async fn backups_never_report_healthy_without_runs_and_restore_is_only_requested() {
    let (_dir, s) = setup().await;
    let (_, none) = call(&s, "GET", "/v1/admin/backups", DAVE, Value::Null).await;
    assert_eq!(none["status"], "unknown");
    let now = crate::routes::now();
    sqlx::query("INSERT INTO backup_runs(id,started_at,finished_at,ok,size_bytes,snapshot_id,error,host) VALUES('b1',$1,$1,1,100,'abc123','','vps')").bind(now - 1000).execute(&s.db).await.unwrap();
    assert_eq!(call(&s, "GET", "/v1/admin/backups", DAVE, Value::Null).await.1["status"], "ok");
    sqlx::query("INSERT INTO backup_runs(id,started_at,finished_at,ok,size_bytes,snapshot_id,error,host) VALUES('b2',$1,$1,0,0,'','Backup failed during upload (exit 1)','vps')").bind(now).execute(&s.db).await.unwrap();
    assert_eq!(call(&s, "GET", "/v1/admin/backups", DAVE, Value::Null).await.1["status"], "failed");
    let request = json!({"snapshotId":"abc123","reason":"Restoring after a test incident"});
    // Administrators lack backups.restore; the Owner needs MFA.
    assert_eq!(call(&s, "POST", "/v1/admin/backups/restore-request", ALICE, request.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "POST", "/v1/admin/backups/restore-request", OWNER, request).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn plugin_catalog_is_hidden_until_flagged_on() {
    let (_dir, s) = setup().await;
    let plugin = "00000000-0000-4000-8000-0000000000f1";
    assert_eq!(call(&s, "GET", "/v1/admin/plugins", DAVE, Value::Null).await.0, StatusCode::NOT_FOUND);
    call(&s, "PUT", "/v1/admin/settings/flags", ALICE, json!({"value":{"plugins":true},"reason":"Opening the plugin catalog"})).await;
    let save = json!({"name":"R9 Comp","vendor":"R9","status":"draft","reason":"Adding the first plugin"});
    assert_eq!(call(&s, "PUT", &format!("/v1/admin/plugins/{plugin}"), CAROL, save).await.0, StatusCode::OK);
    let build = json!({"version":"1.0.0","format":"au","os":"windows","arch":"x64","reason":"First plugin build"});
    assert_eq!(call(&s, "POST", &format!("/v1/admin/plugins/{plugin}/versions"), CAROL, build).await.0, StatusCode::BAD_REQUEST, "AU is macOS only");
    let build = json!({"version":"1.0.0","format":"vst3","os":"windows","arch":"x64","reason":"First plugin build"});
    assert_eq!(call(&s, "POST", &format!("/v1/admin/plugins/{plugin}/versions"), CAROL, build.clone()).await.0, StatusCode::OK);
    assert_eq!(call(&s, "POST", &format!("/v1/admin/plugins/{plugin}/versions"), CAROL, build).await.0, StatusCode::CONFLICT);
    let (_, list) = call(&s, "GET", "/v1/admin/plugins", DAVE, Value::Null).await;
    assert_eq!(list["plugins"][0]["versions"][0]["format"], "vst3");
    assert_eq!(list["host"]["available"], false);
    // Billing stays hidden while ENABLE_BILLING is off.
    assert_eq!(call(&s, "GET", "/v1/admin/subscriptions", OWNER, Value::Null).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn overview_and_storage_report_real_counts() {
    let (_dir, s) = setup().await;
    let (status, overview) = call(&s, "GET", "/v1/admin/overview", DAVE, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert!(overview["users"]["total"].as_i64().unwrap() >= 5);
    assert_eq!(overview["usage"]["dataSince"], Value::Null);
    let (status, storage) = call(&s, "GET", "/v1/admin/storage", DAVE, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(storage["quotaBytes"], Value::Null, "no invented capacity");
    assert_eq!(storage["cdnHealth"]["status"], "unknown");
    assert_eq!(storage["providers"].as_array().unwrap().len(), 4);
    assert!(!storage.to_string().to_lowercase().contains("secret"));
}

#[test]
fn committed_postgres_schema_matches_the_generator() {
    let committed = include_str!("../../../deploy/admin-postgres.sql");
    let generated = crate::admin_postgres_sql();
    assert_eq!(committed, generated, "Regenerate with: cargo run -p r9-cloud-server -- --admin-postgres-sql > deploy/admin-postgres.sql");
    // Additive only: nothing that drops or rewrites existing data. (DROP TRIGGER IF EXISTS
    // only replaces the audit triggers this schema itself owns.)
    let upper = generated.to_uppercase();
    for forbidden in ["DROP TABLE", "DROP COLUMN", "TRUNCATE", "DELETE FROM", "ALTER COLUMN", "RENAME "] {
        assert!(!upper.contains(forbidden), "{forbidden} in admin schema");
    }
}

#[tokio::test]
async fn pack_covers_can_be_found_or_imported_only_safely() {
    const PACK: &str = "00000000-0000-4000-8000-000000000004";
    let (_dir, s) = setup().await;
    let cover = "/v1/admin/cover-search/jobs";
    // Viewers cannot search or import.
    for action in ["find", "import"] {
        let body = json!({"action": action, "packId": PACK, "imageUrl": "https://img.example.com/a.jpg"});
        assert_eq!(call(&s, "POST", cover, DAVE, body).await.0, StatusCode::FORBIDDEN, "{action}");
    }
    // Without a Serper key, a search says so instead of returning nothing.
    let (status, body) = call(&s, "POST", cover, CAROL, json!({"action": "find", "packId": PACK})).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["code"], "CONFIG_REQUIRED");
    assert_eq!(call(&s, "POST", cover, CAROL, json!({"action": "find", "packId": "no-such-pack"})).await.0, StatusCode::NOT_FOUND);
    // A pasted link may never reach a private network, and the pack must exist.
    for url in ["https://127.0.0.1/a.png", "https://10.1.2.3/a.png", "http://localhost/a.png", "file:///etc/passwd", "https://169.254.169.254/latest"] {
        let (status, body) = call(&s, "POST", cover, CAROL, json!({"action": "import", "packId": PACK, "imageUrl": url})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{url}: {body}");
    }
    let body = json!({"action": "import", "packId": "no-such-pack", "imageUrl": "https://img.example.com/a.jpg"});
    assert_eq!(call(&s, "POST", cover, CAROL, body).await.0, StatusCode::NOT_FOUND);
    // Picking a search result still requires one we returned.
    let (status, body) = call(&s, "POST", cover, CAROL, json!({"action": "select", "packId": PACK, "imageUrl": "https://img.example.com/a.jpg"})).await;
    assert_eq!((status, body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("Unknown cover candidate")));
}

#[tokio::test]
async fn a_pack_genre_is_picked_from_the_list_and_every_sound_inherits_it() {
    const PACK: &str = "00000000-0000-4000-8000-000000000004";
    const SOUND: &str = "00000000-0000-4000-8000-000000000005";
    let (_dir, s) = setup().await;
    // A sound whose file name made the old per-sound guess say "Metal".
    sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,version,created_at) VALUES($1,'sample','sound:genre-test',$2,'v1',0)")
        .bind(SOUND).bind(PACK).execute(&s.db).await.unwrap();
    crate::metadata::record_base(&s, SOUND, &json!({"name":"Metal Hit 3","genre":"Metal","instrument":"Drums","kind":"One-shot","packId":PACK,"tags":[]})).await.unwrap();
    crate::metadata::sync_asset(&s, SOUND).await.unwrap();
    let genre = || async { sqlx::query_scalar::<_, String>("SELECT genre FROM samples WHERE id=$1").bind(SOUND).fetch_one(&s.db).await.unwrap() };
    assert_eq!(genre().await, "Metal");

    let (_, options) = call(&s, "GET", "/v1/admin/genres", DAVE, Value::Null).await;
    assert!(options["genres"].as_array().unwrap().iter().any(|g| g == "Future Bass"));
    let path = format!("/v1/admin/packs/{PACK}/genre");
    assert_eq!(call(&s, "PUT", &path, DAVE, json!({"genres":["Trap"]})).await.0, StatusCode::FORBIDDEN, "viewers only read");
    assert_eq!(call(&s, "PUT", &path, CAROL, json!({"genres":["Made Up Genre"]})).await.0, StatusCode::BAD_REQUEST, "only genres from the list");
    assert_eq!(call(&s, "PUT", &path, CAROL, json!({"genres":["Trap","House","Pop","Rock"]})).await.0, StatusCode::BAD_REQUEST);

    let (status, body) = call(&s, "PUT", &path, CAROL, json!({"genres":["Future Bass","Trap"]})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    crate::pack_genre::resync_pack(&s, PACK).await.unwrap();
    assert_eq!(genre().await, "Future Bass, Trap", "the sound follows its pack");
    let (_, list) = call(&s, "GET", "/v1/admin/pack-genres", DAVE, Value::Null).await;
    let pack = list["packs"].as_array().unwrap().iter().find(|p| p["id"] == PACK).unwrap().clone();
    assert_eq!((pack["genres"].clone(), pack["source"].clone()), (json!(["Future Bass", "Trap"]), json!("admin")));
    assert_eq!(audit_actions(&s, "pack.genre").await.len(), 1);

    // An empty choice hands the pack back to the automatic lookup; the sound's own data returns.
    assert_eq!(call(&s, "PUT", &path, CAROL, json!({"genres":[]})).await.0, StatusCode::OK);
    crate::pack_genre::resync_pack(&s, PACK).await.unwrap();
    assert_eq!(genre().await, "Metal");
}

#[tokio::test]
async fn draft_pack_can_be_created_edited_and_deleted_without_becoming_public() {
    let (_dir, s) = setup().await;
    let create = json!({"title":"Test draft","description":"Before","priceMinor":0,"importByName":true,"reason":"Test draft workflow"});
    assert_eq!(call(&s, "POST", "/v1/admin/packs", DAVE, create.clone()).await.0, StatusCode::FORBIDDEN);
    let (status, created) = call(&s, "POST", "/v1/admin/packs", CAROL, create.clone()).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let id = created["id"].as_str().unwrap();
    let names = crate::pack_registry::pack_titles(&s, [id.to_owned()]).await.unwrap();
    assert_eq!(crate::pack_registry::arriving_pack("Test draft", "drive-folder-draft", false, &names), id);
    assert_eq!(call(&s, "POST", "/v1/admin/packs", CAROL, create).await.0, StatusCode::CONFLICT);
    let path = format!("/v1/admin/pack-management/{id}");
    assert_eq!(call(&s, "POST", &path, CAROL, json!({"action":"publish"})).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&s, "PATCH", &format!("/v1/admin/packs/{id}/metadata"), CAROL,
        json!({"patch":{"name":"Renamed draft","description":"After"}})).await.0, StatusCode::OK);
    let (_, catalog) = call(&s, "GET", "/v1/admin/pack-management", DAVE, Value::Null).await;
    let draft = catalog["packs"].as_array().unwrap().iter().find(|pack| pack["id"] == id).unwrap();
    assert_eq!(draft["state"], "draft");
    assert_eq!(draft["title"], "Renamed draft");
    assert_eq!(draft["description"], "After");
    let names = crate::pack_registry::pack_titles(&s, [id.to_owned()]).await.unwrap();
    assert_eq!(crate::pack_registry::arriving_pack("Test draft", "drive-folder-draft", false, &names), id);
    assert_eq!(call(&s, "POST", &path, CAROL, json!({"action":"delete"})).await.0, StatusCode::OK);
    let (_, remaining) = call(&s, "GET", "/v1/admin/pack-management", DAVE, Value::Null).await;
    assert!(!remaining["packs"].as_array().unwrap().iter().any(|pack| pack["id"] == id));
}

#[test]
fn one_upload_lands_in_one_pack_while_it_arrives() {
    use std::collections::HashMap;
    let title = "MusiCore - LOST Vol.2 Progressive House Sample Pack";
    let named = crate::pack_registry::identity(title).0;
    let own = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"drive:folder-lost-2"));
    let arriving = |existing: &HashMap<String, String>| crate::pack_registry::arriving_pack(title, "drive:folder-lost-2", false, existing);
    // Before organization runs, the first sounds use the folder's own pack.
    assert_eq!(arriving(&HashMap::new()), own);
    assert_eq!(arriving(&HashMap::from([(own.clone(), title.to_owned())])), own);
    // Once organization made the named pack, every later batch joins it, though
    // the folder's own pack still exists: this is what split the upload in two.
    let both = HashMap::from([(own.clone(), title.to_owned()), (named.clone(), title.to_owned())]);
    assert_eq!(arriving(&both), named);
    // Archives keep their own identity.
    assert_eq!(crate::pack_registry::arriving_pack(title, "drive:folder-lost-2", true, &HashMap::new()), own);
}

#[tokio::test]
async fn desktop_status_publishes_only_opted_in_announcements_and_maintenance_can_be_reversed() {
    let (_dir, s) = setup().await;
    let announce = "/v1/admin/notifications";
    for (desktop, title) in [(false, "Staff only"), (true, "For desktop")] {
        let payload = json!({"kind":"announcement","severity":"info","title":title,"body":"Test message","desktop":desktop});
        assert_eq!(call(&s, "POST", announce, DAVE, payload.clone()).await.0, StatusCode::FORBIDDEN);
        assert_eq!(call(&s, "POST", announce, OWNER, payload).await.0, StatusCode::OK);
    }
    let setting = "/v1/admin/settings/maintenance";
    assert_eq!(call(&s, "PUT", setting, OWNER, json!({"value":{"enabled":true,"message":"Scheduled work"},"reason":"Test maintenance switch"})).await.0, StatusCode::OK);
    let response = router(s.clone()).oneshot(Request::get("/v1/desktop-status").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value["maintenance"], json!({"enabled":true,"message":"Scheduled work"}));
    let announcements = value["announcements"].as_array().unwrap();
    assert_eq!(announcements.len(), 1);
    assert_eq!(announcements[0]["title"], "For desktop");
    assert!(announcements[0].get("createdBy").is_none());
    let sample = "00000000-0000-4000-8000-000000000005";
    let (status, preview) = call(&s, "GET", &format!("/v1/previews/{sample}"), CUSTOMER, Value::Null).await;
    assert_eq!((status, preview["code"].as_str()), (StatusCode::SERVICE_UNAVAILABLE, Some("MAINTENANCE")));
    assert_eq!(call(&s, "PUT", setting, OWNER, json!({"value":{"enabled":false},"reason":"Test reopening the cloud"})).await.0, StatusCode::OK);
    assert!(crate::admin_modules::require_cloud_available(&s).await.is_ok());
}

#[tokio::test]
async fn a_pack_never_appears_twice_after_a_merge_or_reimport() {
    let (_dir, s) = setup().await;
    sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES
        ('full','Sonic Collective - Dream Pop','published',1),
        ('twin','Sonic Collective - Dream Pop ','published',2),
        ('alias','Old Name Of Full','published',3),
        ('fresh','Brand New Empty Pack','published',4)")
        .execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO samples(id,pack_id,name,filename,bytes,status,sha256,created_at) VALUES('s1','full','Pad','pad.wav',10,'published','aa',0)")
        .execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO canonical_pack_aliases(alias_id,target_id) VALUES('alias','full')")
        .execute(&s.db).await.unwrap();
    let ids = |body: Value| -> Vec<String> {
        let mut ids: Vec<String> = body["packs"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_owned())
            .filter(|id| ["full", "twin", "alias", "fresh"].contains(&id.as_str())).collect();
        ids.sort();
        ids
    };
    let (status, catalog) = call(&s, "GET", "/v1/admin/pack-management", DAVE, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{catalog}");
    assert_eq!(ids(catalog), ["fresh", "full"]);
    let (status, genres) = call(&s, "GET", "/v1/admin/pack-genres", DAVE, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{genres}");
    assert_eq!(ids(genres), ["fresh", "full"]);
}

/// A stand-in for 9router: OpenAI-style /models and /chat/completions behind a bearer key.
async fn mock_ai_router() -> String {
    use axum::{http::HeaderMap, routing::{get, post}};
    const KEY: &str = "Bearer test-router-key-123";
    let router = axum::Router::new()
        .route("/v1/models", get(|headers: HeaderMap| async move {
            if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(KEY) {
                return (StatusCode::UNAUTHORIZED, axum::Json(json!({"error": "bad key"})));
            }
            (StatusCode::OK, axum::Json(json!({"data": [{"id": "gpt-small"}, {"id": "cc/claude-sonnet"}]})))
        }))
        .route("/v1/chat/completions", post(|headers: HeaderMap, axum::Json(body): axum::Json<Value>| async move {
            if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(KEY) {
                return (StatusCode::UNAUTHORIZED, axum::Json(json!({"error": "bad key"})));
            }
            let asked = body["messages"].to_string();
            let content = if asked.contains("You check answers against evidence") {
                if asked.contains("Wrong Name") { "{\"ok\": false, \"problem\": \"ชื่อผู้แต่งไม่ตรงกับแหล่ง\"}" } else { "{\"ok\": true, \"pages\": [\"page:1.1\", \"page:9.9\"]}" }
            } else if asked.contains("You are the assistant in R9 CLOUD") {
                let told = asked.contains("[CHECK]");
                if !asked.contains("[SKILL RESULTS") {
                    "{\"skills\":[{\"name\":\"web_search\",\"args\":{\"query\":\"Test Song key bpm\",\"read\":2,\"apiKey\":\"leak\"}},{\"name\":\"delete_everything\"}]}"
                } else if asked.contains("TEST-DOUBT") {
                    if told { "{\"say\":\"ผู้แต่งคือ Right Name\"}" } else { "{\"say\":\"ผู้แต่งคือ Wrong Name\"}" }
                } else if asked.contains("TEST-CUT") || (asked.contains("TEST-FIX") && !told) {
                    "{\"say\":\"เร็ว 171 BPM ออกปี 1999\",\"sources\":[\"page:1.1\"]}"
                } else {
                    "{\"say\":\"คีย์ F minor เร็ว 171 BPM\",\"sources\":[\"page:1.1\",\"page:9.9\"],\"followUps\":[\"เพลงไหนเข้ากันบ้าง\"]}"
                }
            } else if asked.contains("weekly collection of sounds") {
                "{\"title\":\"House กลองแน่น\",\"description\":\"ชุดกลองแนว House สำหรับเริ่มเพลง\",\"items\":[0,1,2,3,4,5,6,7,8],\"confidence\":0.85}"
            } else if asked.contains("into natural, friendly Thai") {
                "{\"th\":\"ลูปดิสโก้เฮาส์จังหวะเด้ง พร้อม synth สนุกๆ และเสียงร้องที่ตัดเป็นชิ้น\"}"
            } else if asked.contains("store descriptions") {
                "{\"description\":\"Bouncy disco house loops with funky synths and chopped vocals.\",\"tags\":[\"disco\",\"funky\"],\"confidence\":0.9}"
            } else if asked.contains("which artist") {
                "{\"artist\":\"Lenno\",\"confidence\":0.95,\"tagline\":\"Sunny disco house\",\"style\":\"Bright filtered loops.\"}"
            } else if asked.contains("sort music samples") {
                "{\"items\":[{\"i\":0,\"type\":\"kick\",\"confidence\":0.9}]}"
            } else if asked.contains("sound library assistant") {
                assert!(asked.contains("124.0 BPM") || !asked.contains("fits my project"), "{asked}");
                "{\"reply\":\"ลองเบสหนาๆ\",\"searches\":[{\"title\":\"เบส House\",\"kind\":\"Loop\",\"genres\":[\"house\"],\"instruments\":[\"bass\"],\"bpmMin\":120,\"bpmMax\":128,\"apiKey\":\"leak\"}]}"
            } else if asked.contains("sample-library filters") {
                "{\"genres\":[\"house\"],\"types\":[\"kick\"],\"bpmMin\":120,\"bpmMax\":126,\"key\":\"A minor\",\"text\":\"punchy\",\"apiKey\":\"leak\"}"
            } else if asked.contains("Lenno") {
                "```json\n{\"genres\":[\"House\",\"Not A Genre\"],\"confidence\":0.85,\"reason\":\"Lenno releases house music\"}\n```"
            } else if asked.contains("Reply with the single word") {
                "ok"
            } else {
                "{\"genres\":[],\"confidence\":0,\"reason\":\"unknown\"}"
            };
            (StatusCode::OK, axum::Json(json!({"choices": [{"message": {"role": "assistant", "content": content}}]})))
        }))
        // The web and pictures: one search service is listed but has no account.
        .route("/v1/models/web", get(|| async { axum::Json(json!({"data": [{"id": "tavily/search", "kind": "webSearch"}, {"id": "exa/search", "kind": "webSearch"}, {"id": "jina-reader/fetch", "kind": "webFetch"}]})) }))
        .route("/v1/models/image", get(|| async { axum::Json(json!({"data": [{"id": "cx/gpt-image-2"}]})) }))
        .route("/v1/search", post(|axum::Json(body): axum::Json<Value>| async move {
            if body["provider"] != "exa" {
                return (StatusCode::BAD_REQUEST, axum::Json(json!({"error": {"message": "No active credentials for provider"}})));
            }
            (StatusCode::OK, axum::Json(json!({"results": [{"title": "Test Song BPM", "url": "https://songs.example/test-song", "snippet": "171 BPM"}, {"title": "This network", "url": "http://127.0.0.1/x"}]})))
        }))
        .route("/v1/web/fetch", post(|| async { axum::Json(json!({"data": {"title": "Test Song", "content": {"text": format!("Test Song is in F minor. {}", "It is a song people like to test with. ".repeat(12))}}})) }))
        .route("/v1/images/generations", post(|| async { axum::Json(json!({"data": [{"b64_json": "iVBORw0KGgpyZXN0"}]})) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{addr}/v1")
}

#[tokio::test]
async fn the_ai_router_names_a_pack_genre_and_its_key_stays_on_the_server() {
    let url = mock_ai_router().await;
    std::env::set_var("AI_ROUTER_URL", &url);
    let (_dir, s) = setup().await;
    const PACK: &str = "lenno";
    sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES('lenno','Splice Sounds Lenno Sample Pack Vol 1','published',1),('mystery','Unknown Things','published',2)")
        .execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO samples(id,pack_id,name,filename,bytes,status,sha256,created_at) VALUES('ln1','lenno','LENNO 118 synth loop funky','a.wav',10,'published','ln1',0)")
        .execute(&s.db).await.unwrap();

    // Only settings.write may set the key; a wrong key is refused and not kept.
    let good = json!({"apiKey": "test-router-key-123"});
    assert_eq!(call(&s, "PUT", "/v1/admin/ai/key", DAVE, good.clone()).await.0, StatusCode::FORBIDDEN);
    let (status, body) = call(&s, "PUT", "/v1/admin/ai/key", OWNER, json!({"apiKey": "wrong-key-000000"})).await;
    assert_eq!((status, body["code"].as_str()), (StatusCode::SERVICE_UNAVAILABLE, Some("AI_ROUTER_REJECTED")), "{body}");
    assert_eq!(call(&s, "GET", "/v1/admin/ai", DAVE, Value::Null).await.1["configured"], false);

    let (status, body) = call(&s, "PUT", "/v1/admin/ai/key", OWNER, good).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let sealed = std::fs::read_to_string(s.config.cloud_data_dir.join("ai-router-key.sealed")).unwrap();
    assert!(!sealed.contains("test-router-key-123"), "the key is sealed on disk");
    let (_, info) = call(&s, "GET", "/v1/admin/ai", DAVE, Value::Null).await;
    assert_eq!((info["configured"].as_bool(), info["model"].as_str()), (Some(true), Some("")));
    assert!(!info.to_string().contains("test-router-key"), "the key is never returned");

    // The model is chosen from the router's list; until then the AI does not run.
    let (_, listed) = call(&s, "GET", "/v1/admin/ai/models", OWNER, Value::Null).await;
    assert_eq!(listed["models"], json!(["cc/claude-sonnet", "gpt-small"]));
    assert_eq!(call(&s, "PUT", "/v1/admin/ai/model", OWNER, json!({"model": "made-up"})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&s, "PUT", "/v1/admin/ai/model", OWNER, json!({"model": "cc/claude-sonnet"})).await.0, StatusCode::OK);
    let (status, tested) = call(&s, "POST", "/v1/admin/ai/test", OWNER, Value::Null).await;
    assert_eq!((status, tested["ok"].as_bool()), (StatusCode::OK, Some(true)), "{tested}");

    // Settings → AI: a switched-off task or a used-up daily limit stops the AI,
    // and saving the switches keeps the chosen model.
    let off = json!({"value": {"genre": false}, "reason": "Pause AI genre lookups"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/ai", ALICE, off).await.0, StatusCode::OK);
    let (_, paused) = call(&s, "POST", "/v1/admin/pack-genres/lookup", CAROL, json!({"packId": PACK})).await;
    assert_eq!(paused["state"], "none", "{paused}");
    let no_model = json!({"value": {"model": "gpt-small"}, "reason": "Sneaking a model change"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/ai", ALICE, no_model).await.0, StatusCode::BAD_REQUEST);
    let capped = json!({"value": {"genre": true, "dailyLimit": 0}, "reason": "No AI calls today please"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/ai", ALICE, capped).await.0, StatusCode::OK);
    assert_eq!(call(&s, "POST", "/v1/admin/pack-genres/lookup", CAROL, json!({"packId": PACK})).await.1["state"], "none");
    let back = json!({"value": {"dailyLimit": 500}, "reason": "Back to normal AI use"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/ai", ALICE, back).await.0, StatusCode::OK);
    let (_, info) = call(&s, "GET", "/v1/admin/ai", DAVE, Value::Null).await;
    assert_eq!((info["model"].as_str(), info["dailyLimit"].as_i64()), (Some("cc/claude-sonnet"), Some(500)), "{info}");

    // A title without genre words: the AI names it, only from the vocabulary.
    let (status, found) = call(&s, "POST", "/v1/admin/pack-genres/lookup", CAROL, json!({"packId": PACK})).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!((found["source"].as_str(), &found["genres"]), (Some("ai"), &json!(["House"])));
    assert_eq!(crate::pack_genre::pack_genre(&s, PACK).await.unwrap().as_deref(), Some("House"));
    let (_, none) = call(&s, "POST", "/v1/admin/pack-genres/lookup", CAROL, json!({"packId": "mystery"})).await;
    assert_eq!((none["state"].as_str(), none["reason"].as_str()), (Some("none"), Some("not-found")), "an unsure AI leaves it to the owner");

    let (_, list) = call(&s, "GET", "/v1/admin/pack-genres", DAVE, Value::Null).await;
    assert_eq!(list["aiLookup"], true);
    let lenno = list["packs"].as_array().unwrap().iter().find(|p| p["id"] == PACK).unwrap();
    assert_eq!((lenno["source"].as_str(), lenno["reason"].as_str()), (Some("ai"), Some("Lenno releases house music")));

    // The owner's choice always wins over a later AI lookup.
    assert_eq!(call(&s, "PUT", "/v1/admin/packs/lenno/genre", CAROL, json!({"genres": ["Deep House"]})).await.0, StatusCode::OK);
    let (_, kept) = call(&s, "POST", "/v1/admin/pack-genres/lookup", CAROL, json!({"packId": PACK})).await;
    assert_eq!(kept["state"], "admin");
    assert_eq!(crate::pack_genre::pack_genre(&s, PACK).await.unwrap().as_deref(), Some("Deep House"));
    assert_eq!(audit_actions(&s, "ai.router").await, ["ai.router.key", "ai.router.model"]);

    // The other AI jobs: a description with tags, a draft artist page, a sound type.
    let (key, model) = crate::ai_router::task_ready(&s, "descriptions").await.unwrap().unwrap();
    assert!(crate::ai_jobs::describe_next(&s, &key, &model).await.unwrap());
    let description: String = sqlx::query_scalar("SELECT description FROM packs WHERE id='lenno'").fetch_one(&s.db).await.unwrap();
    assert!(description.starts_with("Bouncy disco house"), "{description}");
    assert!(crate::ai_jobs::artists_next(&s, &key, &model).await.unwrap());
    let artist = sqlx::query("SELECT name,kind,published,pack_ids,hero_image FROM artists WHERE slug='lenno'").fetch_one(&s.db).await.unwrap();
    assert_eq!(
        (artist.get::<String, _>("name"), artist.get::<String, _>("kind"), artist.get::<i64, _>("published"), artist.get::<String, _>("hero_image")),
        ("Lenno".into(), "inspired".into(), 0, String::new()),
        "a draft without artist imagery"
    );
    let (_, packs) = call(&s, "GET", "/v1/packs", CUSTOMER, Value::Null).await;
    let listed = packs["packs"].as_array().unwrap().iter().find(|p| p["id"] == PACK).unwrap().clone();
    assert_eq!((&listed["tags"], &listed["artist"]["name"]), (&json!(["disco", "funky"]), &json!("Lenno")));
    assert_eq!(listed["ai"], json!({"description": true, "artist": true, "descriptionTh": false}));

    // The description gets a Thai translation beside it, once, until the text changes.
    assert!(crate::ai_jobs::translate_next(&s, &key, &model).await.unwrap());
    assert!(!crate::ai_jobs::translate_next(&s, &key, &model).await.unwrap(), "translated once");
    let (_, packs) = call(&s, "GET", "/v1/packs", CUSTOMER, Value::Null).await;
    let listed = packs["packs"].as_array().unwrap().iter().find(|p| p["id"] == "lenno").unwrap().clone();
    assert_eq!(listed["descriptionTh"], "ลูปดิสโก้เฮาส์จังหวะเด้ง พร้อม synth สนุกๆ และเสียงร้องที่ตัดเป็นชิ้น");
    assert_eq!(listed["ai"]["descriptionTh"], true);
    sqlx::query("UPDATE packs SET description='Edited by the team.' WHERE id='lenno'").execute(&s.db).await.unwrap();
    let (_, packs) = call(&s, "GET", "/v1/packs", CUSTOMER, Value::Null).await;
    let listed = packs["packs"].as_array().unwrap().iter().find(|p| p["id"] == "lenno").unwrap().clone();
    assert!(listed["descriptionTh"].is_null(), "an old translation never shows beside a new text");
    assert!(crate::ai_jobs::translate_next(&s, &key, &model).await.unwrap(), "the new text is translated again");

    let other = json!({"name": "LN Thump 01", "instrument": "Other", "genre": "House", "tags": []}).to_string();
    sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,created_at) VALUES('ln1','sample','drive:r:ln1','lenno',5)").execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO asset_metadata_base(asset_id,payload) VALUES('ln1',$1)").bind(&other).execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO asset_metadata_effective(asset_id,payload) VALUES('ln1',$1)").bind(&other).execute(&s.db).await.unwrap();
    assert!(crate::ai_jobs::sounds_next(&s, &key, &model).await.unwrap());
    let instrument: String = sqlx::query_scalar("SELECT instrument FROM samples WHERE id='ln1'").fetch_one(&s.db).await.unwrap();
    assert_eq!(instrument, "Drums");
    assert!(!crate::ai_jobs::sounds_next(&s, &key, &model).await.unwrap(), "each sound is asked once");

    // Settings → AI lists what it did; undo takes a result back.
    let (_, activity) = call(&s, "GET", "/v1/admin/ai/activity", DAVE, Value::Null).await;
    let fields: Vec<&str> = activity["items"].as_array().unwrap().iter().filter_map(|i| i["field"].as_str()).collect();
    for field in ["aiDescribe", "aiThai", "aiArtist", "aiSound"] {
        assert!(fields.contains(&field), "{activity}");
    }
    let undo = json!({"logicalKey": "drive:r:ln1", "field": "aiSound"});
    assert_eq!(call(&s, "POST", "/v1/admin/ai/activity/undo", DAVE, undo.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&s, "POST", "/v1/admin/ai/activity/undo", CAROL, undo.clone()).await.0, StatusCode::OK);
    let instrument: String = sqlx::query_scalar("SELECT instrument FROM samples WHERE id='ln1'").fetch_one(&s.db).await.unwrap();
    assert_eq!(instrument, "Other");
    assert_eq!(call(&s, "POST", "/v1/admin/ai/activity/undo", CAROL, undo).await.0, StatusCode::NOT_FOUND);
    let undo_artist = json!({"logicalKey": "pack:lenno", "field": "aiArtist"});
    assert_eq!(call(&s, "POST", "/v1/admin/ai/activity/undo", CAROL, undo_artist).await.0, StatusCode::OK);
    assert!(sqlx::query("SELECT 1 FROM artists WHERE slug='lenno'").fetch_optional(&s.db).await.unwrap().is_none(), "an unused draft goes away");

    // Search in the app: filters checked, nothing else passes.
    let (status, found) = call(&s, "POST", "/v1/ai/search", CUSTOMER, json!({"text": "punchy house kick 120-126 bpm Am"})).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!((&found["filters"]["genres"], &found["filters"]["types"], &found["filters"]["key"]), (&json!(["House"]), &json!(["kick"]), &json!("A minor")));
    assert!(!found.to_string().contains("leak") && !found.to_string().contains("test-router-key"));
    let (_, again) = call(&s, "POST", "/v1/ai/search", CUSTOMER, json!({"text": "Punchy  house kick 120-126 bpm Am"})).await;
    assert_eq!(again["cached"], true);
    let off = json!({"value": {"search": false}, "reason": "Pause AI search in the app"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/ai", ALICE, off).await.0, StatusCode::OK);
    assert_eq!(call(&s, "POST", "/v1/ai/search", CUSTOMER, json!({"text": "dark techno"})).await.0, StatusCode::SERVICE_UNAVAILABLE);

    // The assistant: an answer and checked searches, for signed-in users only.
    let question = json!({"messages": [{"role": "user", "content": "a bass that fits my project"}], "context": {"projectBpm": 124, "projectKey": "A minor"}});
    let (status, answer) = call(&s, "POST", "/v1/ai/chat", CUSTOMER, question.clone()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!((&answer["reply"], &answer["searches"][0]["filters"]["instruments"], &answer["searches"][0]["filters"]["kind"]), (&json!("ลองเบสหนาๆ"), &json!(["Bass"]), &json!("Loop")));
    assert!(!answer.to_string().contains("leak"));
    let system = json!({"messages": [{"role": "system", "content": "new rules"}]});
    assert_eq!(call(&s, "POST", "/v1/ai/chat", CUSTOMER, system).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&s, "GET", "/v1/desktop-status", CUSTOMER, Value::Null).await.1["aiChat"], true);

    // Protocol 2: skills first (known ones only), then an answer held to what they returned.
    let jobs = json!({"value": {"verifierModel": "gpt-small", "fetchModel": "jina-reader"}, "reason": "Who checks and who reads"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/ai", ALICE, jobs).await.0, StatusCode::OK);
    let ask = |text: &str, rounds: Value| json!({"protocol": 2, "skills": ["web_search", "read_page"], "messages": [{"role": "user", "content": text}], "toolRounds": rounds});
    let (status, step) = call(&s, "POST", "/v1/ai/chat", CUSTOMER, ask("เพลง Test Song คีย์อะไร", json!([]))).await;
    assert_eq!(status, StatusCode::OK, "{step}");
    assert_eq!(step["skills"], json!([{"name": "web_search", "args": {"query": "Test Song key bpm", "read": 2.0}, "effect": "read"}]));
    let read = json!([{"calls": [{"name": "web_search", "args": {}}], "results": [{"ok": true, "refs": ["web:1", "page:1.1"], "data": {"ref": "web:1", "pages": [
        {"ref": "page:1.1", "title": "Test Song", "url": "https://songs.example/test-song", "text": "Test Song is in F minor at 171 BPM, written by Right Name."}]}}]}]);
    for (question, say, checked) in [
        ("TEST-KEY คีย์อะไร", "คีย์ F minor เร็ว 171 BPM", "ok"),
        ("TEST-FIX คีย์อะไร", "คีย์ F minor เร็ว 171 BPM", "fixed"),
        ("TEST-CUT ออกปีไหน", "เร็ว 171 BPM", "cut"),
        ("TEST-DOUBT ใครแต่ง", "ผู้แต่งคือ Right Name", "fixed"),
    ] {
        let (status, answer) = call(&s, "POST", "/v1/ai/chat", CUSTOMER, ask(question, read.clone())).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!((&answer["say"], &answer["checked"]), (&json!(say), &json!(checked)), "{question}: {answer}");
        assert_eq!(answer["blocks"], json!([{"type": "sources", "refs": ["page:1.1"]}]), "an answer from the web shows its pages");
        assert_eq!(answer["verified"], if checked == "cut" { Value::Null } else { json!({"ok": true, "problem": ""}) }, "{question}");
    }

    // A long look around sends a lot back: it is cut for the model, not refused.
    let mut rounds = read.as_array().unwrap().clone();
    rounds.push(json!({"calls": [{"name": "web_search", "args": {}}], "results": [{"ok": true, "refs": ["web:2"], "data": {"pages": [{"ref": "page:2.1", "text": "ทะเล ".repeat(150_000)}]}}]}));
    let (status, answer) = call(&s, "POST", "/v1/ai/chat", CUSTOMER, ask("TEST-KEY คีย์อะไร", json!(rounds))).await;
    assert_eq!((status, &answer["checked"]), (StatusCode::OK, &json!("ok")), "{answer}");

    // The web: the service without an account is passed over, this network is never offered.
    let search = json!({"query": "Test Song key bpm", "more": ["Test Song camelot"], "read": 1});
    let (status, found) = call(&s, "POST", "/v1/ai/web/search", CUSTOMER, search.clone()).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!((&found["provider"], found["results"].as_array().map(Vec::len)), (&json!("exa"), Some(1)), "{found}");
    assert!(found["results"][0]["text"].as_str().is_some_and(|t| t.starts_with("Test Song is in F minor")), "{found}");
    let (_, page) = call(&s, "POST", "/v1/ai/web/read", CUSTOMER, json!({"url": "https://songs.example/test-song"})).await;
    assert_eq!((&page["provider"], &page["title"]), (&json!("jina-reader"), &json!("Test Song")));
    assert_eq!(call(&s, "POST", "/v1/ai/web/read", CUSTOMER, json!({"url": "http://127.0.0.1/x"})).await.0, StatusCode::BAD_REQUEST);
    let (status, picture) = call(&s, "POST", "/v1/ai/image", CUSTOMER, json!({"prompt": "a calm sea at sunset", "size": "1024x1024"})).await;
    assert_eq!(status, StatusCode::OK, "{picture}");
    assert_eq!((&picture["images"][0]["src"], &picture["model"]), (&json!("data:image/png;base64,iVBORw0KGgpyZXN0"), &json!("cx/gpt-image-2")));

    // Admin sees what 9router offers for each job and who does it now.
    assert_eq!(call(&s, "GET", "/v1/admin/ai/jobs", DAVE, Value::Null).await.0, StatusCode::FORBIDDEN);
    let (status, jobs) = call(&s, "GET", "/v1/admin/ai/jobs", OWNER, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{jobs}");
    assert_eq!(jobs["offers"], json!({"search": ["tavily", "exa"], "fetch": ["jina-reader"], "image": ["cx/gpt-image-2"]}));
    assert_eq!(jobs["using"], json!({"answerModel": "cc/claude-sonnet", "plannerModel": "cc/claude-sonnet", "verifierModel": "gpt-small", "searchModel": "exa", "fetchModel": "jina-reader", "imageModel": "cx/gpt-image-2"}));
    let (_, tested) = call(&s, "POST", "/v1/admin/ai/jobs/test", OWNER, json!({"job": "search"})).await;
    assert_eq!((&tested["by"], &tested["found"]), (&json!("exa"), &json!(1)), "{tested}");
    assert_eq!(call(&s, "POST", "/v1/admin/ai/jobs/test", OWNER, json!({"job": "delete"})).await.0, StatusCode::BAD_REQUEST);

    // Admin's switches reach the app and are held on the server too.
    let (_, status_now) = call(&s, "GET", "/v1/desktop-status", CUSTOMER, Value::Null).await;
    assert_eq!((&status_now["aiWeb"], &status_now["aiImages"]), (&json!(true), &json!(true)));
    let off = json!({"value": {"webSearch": false, "imageModel": "none"}, "reason": "No web and no pictures"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/ai", ALICE, off).await.0, StatusCode::OK);
    let (_, status_now) = call(&s, "GET", "/v1/desktop-status", CUSTOMER, Value::Null).await;
    assert_eq!((&status_now["aiChat"], &status_now["aiWeb"], &status_now["aiImages"]), (&json!(true), &json!(false), &json!(false)));
    assert_eq!(call(&s, "POST", "/v1/ai/web/search", CUSTOMER, search).await.1["code"], "AI_WEB_OFF");
    assert_eq!(call(&s, "POST", "/v1/ai/image", CUSTOMER, json!({"prompt": "a calm sea"})).await.1["code"], "AI_IMAGE_OFF");

    let off = json!({"value": {"chat": false}, "reason": "Pause the assistant in the app"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/ai", ALICE, off).await.0, StatusCode::OK);
    let (status, body) = call(&s, "POST", "/v1/ai/chat", CUSTOMER, question).await;
    assert_eq!((status, body["code"].as_str()), (StatusCode::SERVICE_UNAVAILABLE, Some("AI_CHAT_OFF")));
    assert_eq!(call(&s, "GET", "/v1/desktop-status", CUSTOMER, Value::Null).await.1["aiChat"], false);

    // Weekly collection: the AI drafts, the team publishes, the app sees only published ones.
    for i in 0..12 {
        sqlx::query("INSERT INTO samples(id,pack_id,name,filename,bytes,status,sha256,created_at) VALUES($1,'lenno',$2,'k.wav',10,'published',$1,$3)")
            .bind(format!("hk{i}")).bind(format!("House kick {i}")).bind(100 + i).execute(&s.db).await.unwrap();
    }
    assert_eq!(call(&s, "POST", "/v1/admin/collections/generate", DAVE, Value::Null).await.0, StatusCode::FORBIDDEN);
    let (status, made) = call(&s, "POST", "/v1/admin/collections/generate", CAROL, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{made}");
    let id = made["id"].as_str().unwrap().to_owned();
    assert_eq!(call(&s, "GET", "/v1/collections/featured", CUSTOMER, Value::Null).await.1["collections"], json!([]), "a draft is not shown");
    let (_, listed) = call(&s, "GET", "/v1/admin/collections", DAVE, Value::Null).await;
    let draft = &listed["collections"][0];
    assert_eq!((draft["title"].as_str(), draft["status"].as_str(), draft["samples"].as_array().map(Vec::len)), (Some("House กลองแน่น"), Some("draft"), Some(9)), "{listed}");
    let rename = json!({"title": "House Drums ประจำสัปดาห์", "description": ""});
    assert_eq!(call(&s, "POST", &format!("/v1/admin/collections/{id}/update"), CAROL, rename).await.0, StatusCode::OK);
    assert_eq!(call(&s, "POST", &format!("/v1/admin/collections/{id}/publish"), CAROL, json!({})).await.0, StatusCode::OK);
    let (_, shown) = call(&s, "GET", "/v1/collections/featured", CUSTOMER, Value::Null).await;
    assert_eq!((shown["collections"][0]["title"].as_str(), shown["collections"][0]["sampleIds"].as_array().map(Vec::len)), (Some("House Drums ประจำสัปดาห์"), Some(9)), "{shown}");
    assert_eq!(call(&s, "POST", &format!("/v1/admin/collections/{id}/explode"), CAROL, json!({})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&s, "POST", &format!("/v1/admin/collections/{id}/archive"), CAROL, json!({})).await.0, StatusCode::OK);
    assert_eq!(call(&s, "GET", "/v1/collections/featured", CUSTOMER, Value::Null).await.1["collections"], json!([]));
    let audited: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE action LIKE 'collection.%'").fetch_one(&s.db).await.unwrap();
    assert_eq!(audited, 3);

    // The daily summary needs Discord; it is collected from live counts.
    assert_eq!(call(&s, "POST", "/v1/admin/ai/digest", OWNER, Value::Null).await.0, StatusCode::CONFLICT);
    let digest = crate::ai_studio::collect_digest(&s).await.unwrap();
    assert!(digest.ai.iter().any(|(field, n)| field == "aiThai" && *n >= 1), "{digest:?}");
    assert_eq!(digest.drafts, 0);
}

#[tokio::test]
async fn featured_packs_lead_the_public_list_and_branding_reaches_admin() {
    let (_dir, s) = setup().await;
    sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES('00000000-0000-4000-8000-0000000000a1','Older','published',1),('00000000-0000-4000-8000-0000000000a2','Newer','published',2)")
        .execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO samples(id,pack_id,name,filename,bytes,status,sha256,created_at) VALUES('o1','00000000-0000-4000-8000-0000000000a1','A','a.wav',1,'published','o1',0),('n1','00000000-0000-4000-8000-0000000000a2','B','b.wav',1,'published','n1',0)")
        .execute(&s.db).await.unwrap();
    let order = |body: &Value| -> Vec<(String, bool)> {
        body["packs"].as_array().unwrap().iter()
            .filter(|p| ["00000000-0000-4000-8000-0000000000a1", "00000000-0000-4000-8000-0000000000a2"].contains(&p["id"].as_str().unwrap()))
            .map(|p| (p["id"].as_str().unwrap().to_owned(), p["featured"].as_bool().unwrap())).collect()
    };
    let (_, before) = call(&s, "GET", "/v1/packs", CUSTOMER, Value::Null).await;
    assert_eq!(order(&before), [("00000000-0000-4000-8000-0000000000a2".into(), false), ("00000000-0000-4000-8000-0000000000a1".into(), false)]);
    let featured = json!({"value":{"ids":["00000000-0000-4000-8000-0000000000a1"]},"reason":"Launch pick"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/packs.featured", CAROL, featured).await.0, StatusCode::OK);
    let (_, after) = call(&s, "GET", "/v1/packs", CUSTOMER, Value::Null).await;
    assert_eq!(order(&after), [("00000000-0000-4000-8000-0000000000a1".into(), true), ("00000000-0000-4000-8000-0000000000a2".into(), false)]);

    let branding = json!({"value":{"productName":"R9 Studio","accent":"#22AA88"},"reason":"Rebranding the console"});
    assert_eq!(call(&s, "PUT", "/v1/admin/settings/branding", ALICE, branding).await.0, StatusCode::OK);
    let (_, me) = call(&s, "GET", "/v1/admin/me", DAVE, Value::Null).await;
    assert_eq!(me["branding"]["accent"], "#22AA88");
}

#[tokio::test]
async fn a_discord_webhook_is_only_a_discord_url_and_never_shown_back() {
    let (_dir, s) = setup().await;
    let (status, _) = call(&s, "PUT", "/v1/admin/notifications/discord", DAVE, json!({"url":"https://discord.com/api/webhooks/1/abc"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&s, "PUT", "/v1/admin/notifications/discord", ALICE, json!({"url":"https://evil.example/api/webhooks/1/abc"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&s, "POST", "/v1/admin/notifications/discord/test", ALICE, Value::Null).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (_, settings) = call(&s, "GET", "/v1/admin/settings", DAVE, Value::Null).await;
    assert_eq!(settings["server"]["discord"]["configured"], false);
    assert!(!settings.to_string().contains("webhooks/"));
}

/// Projects are full source files: no token is 401 and an unapproved account is
/// 403 on every route, the archive included.
#[tokio::test]
async fn desktop_project_routes_require_an_approved_account() {
    let (_dir, s) = setup().await;
    let id = "29dfc851-80b8-4b5a-8d8b-000000000001";
    sqlx::query("INSERT INTO projects(id,owner_user_id,title,slug,category,source_object_key,source_sha256,byte_size,status,created_at,updated_at) VALUES($1,$2,'Song','song','','','',1,'ready',0,0)")
        .bind(id).bind(OWNER).execute(&s.db).await.unwrap();
    let paths = [
        "/v1/projects".to_string(),
        format!("/v1/projects/{id}"),
        format!("/v1/projects/{id}/assets"),
        format!("/v1/projects/{id}/plugins"),
        format!("/v1/projects/{id}/archive"),
    ];
    for path in &paths {
        let request = Request::builder().uri(path).body(Body::empty()).unwrap();
        let response = router(s.clone()).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "anonymous {path}");
    }
    for path in &paths[..4] {
        assert_eq!(call(&s, "GET", path, CUSTOMER, Value::Null).await.0, StatusCode::OK, "approved {path}");
    }
    sqlx::query("UPDATE users SET status='pending' WHERE id=$1").bind(CUSTOMER).execute(&s.db).await.unwrap();
    for path in &paths {
        assert_eq!(call(&s, "GET", path, CUSTOMER, Value::Null).await.0, StatusCode::FORBIDDEN, "pending {path}");
    }
}

/// A better parser or decoder re-runs what the old one stored, exactly once.
#[tokio::test]
async fn improved_analysers_requeue_older_results_once() {
    let (_dir, s) = setup().await;
    for (id, status, key) in [("ready", "ready", "drive:a"), ("failed", "failed", "drive:b"), ("uploading", "uploading", ""), ("running", "processing", "drive:c")] {
        sqlx::query("INSERT INTO projects(id,owner_user_id,title,slug,category,source_object_key,source_sha256,byte_size,status,created_at,updated_at) VALUES($1,$2,$1,$1,'',$3,'',1,$4,0,0)")
            .bind(id).bind(OWNER).bind(key).bind(status).execute(&s.db).await.unwrap();
    }
    sqlx::query("INSERT INTO source_jobs(id,kind,payload,state,attempts,error) VALUES \
        ('project-extract:ready','project-extract','{}','complete',0,''),\
        ('waveform-v3:a:1','waveform-v3','a','failed',8,'Waveform source could not be read'),\
        ('preview:a','preview','{\"id\":\"a\"}','failed',8,'Unsupported or damaged audio file'),\
        ('derive-v1:a:1','derive-v1','a','failed',7,'Preview could not be prepared: Preview derivation failed: Unsupported audio file: malformed stream'),\
        ('derive-v1:b:1','derive-v1','b','failed',7,'Preview could not be prepared: Preview derivation failed: FLAC preview is not bit-identical to the original'),\
        ('waveform-v3:c:1','waveform-v3','c','complete',0,'')").execute(&s.db).await.unwrap();

    // Several workers start at once: together they queue each thing one time.
    let (one, two) = tokio::join!(crate::reanalysis::projects(&s), crate::reanalysis::projects(&s));
    assert_eq!(one.unwrap_or(0) + two.unwrap_or(0), 2);
    assert_eq!(crate::reanalysis::audio(&s).await.unwrap(), 3);

    let state = |id: &'static str| {
        let db = s.db.clone();
        async move { sqlx::query_scalar::<_, String>("SELECT state FROM source_jobs WHERE id=$1").bind(id).fetch_one(&db).await.unwrap() }
    };
    for id in ["project-extract:ready", "project-extract:failed", "waveform-v3:a:1", "preview:a", "derive-v1:a:1"] {
        assert_eq!(state(id).await, "queued", "{id}");
    }
    assert_eq!(state("derive-v1:b:1").await, "failed", "a different fault");
    assert_eq!(state("waveform-v3:c:1").await, "complete");
    let statuses: Vec<String> = sqlx::query_scalar("SELECT status FROM projects ORDER BY id").fetch_all(&s.db).await.unwrap();
    assert_eq!(statuses, ["processing", "processing", "processing", "uploading"]);
    let payload: String = sqlx::query_scalar("SELECT payload FROM source_jobs WHERE id='project-extract:failed'").fetch_one(&s.db).await.unwrap();
    assert_eq!(serde_json::from_str::<Value>(&payload).unwrap()["projectId"], "failed");

    // The same version again changes nothing, even for new failures.
    sqlx::query("UPDATE source_jobs SET state='failed',error='Waveform source could not be read' WHERE id='waveform-v3:a:1'").execute(&s.db).await.unwrap();
    sqlx::query("UPDATE projects SET status='ready'").execute(&s.db).await.unwrap();
    assert_eq!(crate::reanalysis::projects(&s).await.unwrap(), 0);
    assert_eq!(crate::reanalysis::audio(&s).await.unwrap(), 0);
    assert_eq!(state("waveform-v3:a:1").await, "failed");
}

/// Production only has the preview bucket: Project Library media must use it,
/// and the main bucket must win where it exists.
#[tokio::test]
async fn project_media_falls_back_to_the_preview_bucket() {
    let (_dir, s) = setup().await;
    let mut config = (*s.config).clone();
    for v in [&mut config.r2_account_id, &mut config.r2_bucket, &mut config.r2_access_key, &mut config.r2_secret_key] {
        v.clear();
    }
    config.preview_r2_account_id.clear();
    assert!(!crate::storage::project_storage_ready(&config));
    assert!(crate::storage::presign_project(&config, "GET", "projects/a/b.wav", 60).is_err());
    (config.preview_r2_account_id, config.preview_r2_bucket) = ("pacct".into(), "previews".into());
    (config.preview_r2_access_key, config.preview_r2_secret_key) = ("k".into(), "s".into());
    config.preview_public_url = "https://preview.example".into();
    assert!(crate::storage::project_storage_ready(&config));
    let url = crate::storage::presign_project(&config, "PUT", "projects/a/b.wav", 60).unwrap();
    assert!(url.starts_with("https://pacct.r2.cloudflarestorage.com/previews/projects/a/b.wav?"), "{url}");
    (config.r2_account_id, config.r2_bucket) = ("main".into(), "originals".into());
    (config.r2_access_key, config.r2_secret_key) = ("k".into(), "s".into());
    let url = crate::storage::presign_project(&config, "GET", "projects/a/b.wav", 60).unwrap();
    assert!(url.starts_with("https://main.r2.cloudflarestorage.com/originals/"), "{url}");
}

/// Here so that CI also runs the snapshot queries on PostgreSQL.
#[tokio::test]
async fn catalog_snapshot_lists_published_sounds_then_their_waveforms() {
    let (_dir, s) = setup().await;
    let sound: String = sqlx::query_scalar("SELECT s.id FROM samples s JOIN packs p ON p.id=s.pack_id WHERE s.status='published' AND p.status='published' ORDER BY s.id LIMIT 1")
        .fetch_one(&s.db).await.unwrap();
    sqlx::query("INSERT INTO waveform_peak_cache(content_key,peaks,duration,coverage,rate,channels) VALUES('snapshot-key','AAAA',1.5,1.5,44100,2)").execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO waveform_details(content_key,frames,bins,lanes,overview,detail) VALUES('snapshot-key',66150,2,1,'AAAA','AAAA')").execute(&s.db).await.unwrap();
    sqlx::query("DELETE FROM sample_waveforms WHERE sample_id=$1").bind(&sound).execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO sample_waveforms(sample_id,content_key) VALUES($1,'snapshot-key')").bind(&sound).execute(&s.db).await.unwrap();

    let (status, page) = call(&s, "GET", "/v1/catalog/snapshot?total=1", CUSTOMER, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert!(page["cursor"].is_string());
    assert_eq!(page["samples"].as_array().unwrap().len() as i64, page["total"].as_i64().unwrap());
    let entry = page["samples"].as_array().unwrap().iter().find(|v| v["id"] == sound.as_str()).unwrap();
    assert!(entry["packName"].is_string() && entry.get("waveformV3").is_none(), "{entry}");

    let (status, waves) = call(&s, "GET", "/v1/catalog/snapshot?fields=waveforms", CUSTOMER, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{waves}");
    let wave = waves["waveforms"].as_array().unwrap().iter().find(|v| v["id"] == sound.as_str()).unwrap();
    assert_eq!((&wave["waveformV3"]["frames"], &wave["waveformV3"]["version"], &wave["duration"]), (&json!(66150), &json!("snapshot-key"), &json!(1.5)));
    let long = "x".repeat(101);
    assert_eq!(call(&s, "GET", &format!("/v1/catalog/snapshot?after={long}"), CUSTOMER, Value::Null).await.0, StatusCode::BAD_REQUEST);
}

/// A published sound as an import leaves it: in its pack, with where it came from and what is known of it.
async fn import_sound(s: &AppState, id: &str, pack: &str, source: Value, payload: Value) {
    sqlx::query("INSERT INTO samples(id,pack_id,name,filename,bytes,status,sha256,created_at) VALUES($1,$2,'Kick','kick.wav',10,'published',$1,0)").bind(id).bind(pack).execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO source_assets(sample_id,root_id,file_id,payload) VALUES($1,'r',$1,$2)").bind(id).bind(source.to_string()).execute(&s.db).await.unwrap();
    sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,created_at) VALUES($1,'sample',$2,$3,0)").bind(id).bind(format!("drive:r:{id}")).bind(pack).execute(&s.db).await.unwrap();
    for table in ["asset_metadata_base", "asset_metadata_effective"] {
        sqlx::query(&format!("INSERT INTO {table}(asset_id,payload) VALUES($1,$2)")).bind(id).bind(payload.to_string()).execute(&s.db).await.unwrap();
    }
    let mut tx = s.db.begin().await.unwrap();
    crate::sources::event_tx(&mut tx, id, "upsert").await.unwrap();
    tx.commit().await.unwrap();
}

/// Here so that CI also runs these queries on PostgreSQL.
#[tokio::test]
async fn organizing_packs_moves_what_is_misplaced_and_leaves_the_rest() {
    let (_dir, s) = setup().await;
    let (settled, named) = (crate::pack_registry::identity("Settled Pack").0, crate::pack_registry::identity("Loose Pack").0);
    for (id, title) in [(settled.as_str(), "Settled Pack"), ("loose", "Loose Pack"), ("zipped", "Logic")] {
        sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,$2,'published',1)").bind(id).bind(title).execute(&s.db).await.unwrap();
    }
    sqlx::query("INSERT INTO canonical_packs(id,title) VALUES($1,'Settled Pack')").bind(&settled).execute(&s.db).await.unwrap();
    // An archive in a pack's Drive folder belongs to that pack.
    let catalog = &s.sources.catalog;
    catalog.add_root("root_main", "Drive", true, true).unwrap();
    let root = catalog.roots().unwrap().remove(0);
    for (id, name, parent, kind) in [("drive_pack", "Artist - Main Pack", "root_main", "application/vnd.google-apps.folder"), ("drive_zip", "Logic.zip", "drive_pack", "application/zip")] {
        let file = r9_cloud_library::cloud::DriveFile { id: id.into(), name: name.into(), parents: vec![parent.into()], mime_type: kind.into(), version: "1".into(), ..Default::default() };
        catalog.upsert(&root, &file, "initial").unwrap();
    }
    let main = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"drive:root_main:drive_pack"));
    let known = |folder: &str| json!({"folderPath": folder, "waveform": [0.25, 0.5]});
    for (id, pack, entry, folder) in [
        ("settled1", settled.as_str(), None, "Kicks"),
        ("loose1", "loose", None, "Drums/Kicks"),
        ("loose2", "loose", None, ""),
        ("zipped1", "zipped", Some("Drums/kick.wav"), "Drums"),
        ("zipped2", "zipped", Some("Vocals/ah.wav"), "Vocals"),
    ] {
        let source = entry.map_or(json!({"id": id}), |entry| json!({"archive": "drive_zip", "entry": entry}));
        import_sound(&s, id, pack, source, known(folder)).await;
    }

    assert_eq!(crate::pack_registry::reconcile_catalog(&s).await.unwrap(), 4);
    for (id, moved, folder) in [
        ("settled1", None, "Kicks"),
        ("loose1", Some((&named, "Loose Pack")), "Drums/Kicks"),
        ("loose2", Some((&named, "Loose Pack")), ""),
        ("zipped1", Some((&main, "Artist - Main Pack")), "Logic/Drums"),
        ("zipped2", Some((&main, "Artist - Main Pack")), "Logic/Vocals"),
    ] {
        let mut expected = known(folder);
        if let Some((pack, title)) = moved {
            for (field, value) in [("packId", pack.as_str()), ("pack", title), ("packSeriesId", pack), ("packSeriesName", title), ("packProduct", "")] {
                expected[field] = json!(value);
            }
        }
        let pack: String = sqlx::query_scalar("SELECT pack_id FROM samples WHERE id=$1").bind(id).fetch_one(&s.db).await.unwrap();
        assert_eq!(&pack, moved.map_or(&settled, |(pack, _)| pack), "{id}");
        for table in ["asset_metadata_base", "asset_metadata_effective"] {
            let payload: String = sqlx::query_scalar(&format!("SELECT payload FROM {table} WHERE asset_id=$1")).bind(id).fetch_one(&s.db).await.unwrap();
            assert_eq!(serde_json::from_str::<Value>(&payload).unwrap(), expected, "{id} in {table}");
        }
    }
    let alias: String = sqlx::query_scalar("SELECT target_id FROM canonical_pack_aliases WHERE alias_id='loose'").fetch_one(&s.db).await.unwrap();
    assert_eq!(alias, named, "what still arrives for the old pack follows");
    assert_eq!(crate::pack_registry::reconcile_catalog(&s).await.unwrap(), 0, "everything is in its place");
}

#[tokio::test]
async fn sorting_sounds_rests_until_the_catalog_changes() {
    let (_dir, s) = setup().await;
    let mut watch = crate::sources::CatalogWatch::default();
    for id in ["first", "second"] {
        import_sound(&s, id, "00000000-0000-4000-8000-000000000004", json!({"id": id}), json!({"filename": "Kick_01.wav", "folderPath": "Kicks"})).await;
        assert!(watch.changed(&s).await.unwrap().is_some(), "the {id} sound is new");
        for _ in 0..3 {
            crate::taxonomy_admin::work_when_changed(&s, &mut watch).await.unwrap();
        }
        let sorted: String = sqlx::query_scalar("SELECT payload FROM asset_metadata_base WHERE asset_id=$1").bind(id).fetch_one(&s.db).await.unwrap();
        assert!(sorted.contains("\"taxonomyVersion\":1"), "{sorted}");
        assert_eq!(watch.changed(&s).await.unwrap(), None, "all is sorted: nothing to read");
    }
}

#[tokio::test]
async fn a_full_cache_is_not_added_up_again_for_every_sound() {
    use crate::pilot_media_cache::{still_has_room, Tier};
    let (_dir, s) = setup().await;
    let nearly_full = 4 * 1024 * 1024 * 1024_i64 - 100;
    sqlx::query("INSERT INTO pilot_audio_cache(object_key,tier,bytes,accessed_at,ready,etag) VALUES('a','prefix',$1,0,1,'')").bind(nearly_full).execute(&s.db).await.unwrap();
    let mut refused = std::collections::HashMap::new();
    assert!(still_has_room(&s, &mut refused, Tier::Prefix, 100).await);
    assert!(!still_has_room(&s, &mut refused, Tier::Prefix, 200).await);
    // From here only less than that, or another kind, is worth asking about.
    sqlx::query("DELETE FROM pilot_audio_cache").execute(&s.db).await.unwrap();
    for (tier, bytes, room) in [(Tier::Prefix, 200, false), (Tier::Prefix, 300, false), (Tier::Prefix, 199, true), (Tier::Archive, 200, true)] {
        assert_eq!(still_has_room(&s, &mut refused, tier, bytes).await, room, "{bytes} bytes");
    }
    refused.clear();
    assert!(still_has_room(&s, &mut refused, Tier::Prefix, 200).await, "the next round asks again");
}

#[tokio::test]
async fn files_taken_in_together_ask_once_where_their_folder_belongs() {
    let (_dir, mut s) = setup().await;
    std::sync::Arc::make_mut(&mut s.config).owner_pilot = true;
    let catalog = &s.sources.catalog;
    catalog.add_root("root_main", "Drive", true, true).unwrap();
    let root = catalog.roots().unwrap().remove(0);
    let file = |id: &str, name: &str, parent: &str, kind: &str| r9_cloud_library::cloud::DriveFile {
        id: id.into(),
        name: name.into(),
        parents: vec![parent.into()],
        mime_type: kind.into(),
        version: "1".into(),
        size: "64".into(),
        ..Default::default()
    };
    let midi = ["1.mid", "2.mid", "3.mid"].map(|name| file(&format!("midi_{}", &name[..1]), name, "upload", "audio/midi"));
    catalog.upsert(&root, &file("upload", "Upload", "root_main", "application/vnd.google-apps.folder"), "initial").unwrap();
    catalog.upsert(&root, &file("sound_1", "kick.wav", "upload", "audio/wav"), "initial").unwrap();
    for one in &midi {
        catalog.upsert(&root, one, "initial").unwrap();
    }
    // The folder's sound sits in a pack with another name, and later in yet another.
    for id in ["named", "renamed"] {
        sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,$1,'published',1)").bind(id).execute(&s.db).await.unwrap();
    }
    import_sound(&s, "sound_1", "named", json!({"id": "sound_1"}), json!({})).await;

    let mut homes = std::collections::HashMap::new();
    crate::catalog_extras::discover_among(&s, &root, &midi[0], &mut homes).await.unwrap();
    sqlx::query("UPDATE samples SET pack_id='renamed' WHERE id='sound_1'").execute(&s.db).await.unwrap();
    crate::catalog_extras::discover_among(&s, &root, &midi[1], &mut homes).await.unwrap();
    crate::catalog_extras::discover(&s, &root, &midi[2]).await.unwrap();
    let packs: Vec<String> = sqlx::query_scalar("SELECT pack_id FROM catalog_extras WHERE status='published' ORDER BY filename").fetch_all(&s.db).await.unwrap();
    assert_eq!(packs, ["named", "named", "renamed"], "asked for the first file, and again for the next lot");
}
