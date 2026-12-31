pub mod admin;
pub mod admin_events;
pub mod admin_modules;
pub mod host_agent;
pub mod monitor;
pub mod server_ops;
pub mod rbac;
mod stream_cache;
mod zip_stream;
pub mod full_stream;
pub mod hardening;
pub mod derive;
mod dedupe;
pub mod similar;
pub mod artists;
pub mod archive_inspector;
pub mod auth;
mod vps_auth;
pub mod owner_recovery;
pub mod billing;
mod catalog_audio;
mod catalog_ingest;
pub mod catalog_extras;
pub mod projects;
pub mod project_extract;
mod reanalysis;
pub mod drive_storage;
pub mod plugin_icons;
pub mod share;
mod midi;
pub mod production;
mod drive_scan;
mod source_progress;
pub mod config;
pub mod connections;
pub mod cover_search;
pub mod cover_backfill;
pub mod covers;
pub mod drive_extract;
pub mod error;
pub mod management;
pub mod metadata;
pub mod media_worker;
pub mod waveforms;
mod pilot_media_cache;
pub mod taxonomy_admin;
pub mod pack_registry;
pub mod pack_genre;
pub mod ai_chat;
pub mod ai_jobs;
pub mod ai_selftest;
pub mod ai_skills;
pub mod ai_web;
pub mod ai_studio;
pub mod app_updates;
pub mod ai_router;
pub mod security;
pub mod presets;
mod remote_audio;
pub mod routes;
pub mod download_creds;
pub mod sampledrive;
mod sampledrive_import;
mod source_delivery;
pub mod sources;
pub mod storage;
pub mod support;
use axum::{
    extract::DefaultBodyLimit,
    http::{HeaderValue, Method},
    routing::{get, patch, post, put},
    Router,
};
use config::Config;
use sqlx::{any::AnyPoolOptions, Row};
use std::sync::Arc;
use tower_http::{cors::CorsLayer, trace::TraceLayer};

fn status_pool(config:&Config,primary:&sqlx::AnyPool)->anyhow::Result<sqlx::AnyPool>{
    if config.database_url.starts_with("sqlite:"){return Ok(primary.clone());}
    Ok(AnyPoolOptions::new().max_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .idle_timeout(std::time::Duration::from_secs(30))
        .after_connect(|connection,_|Box::pin(async move{
            for sql in ["SET default_transaction_read_only=on","SET statement_timeout='10s'","SET lock_timeout='3s'"] {sqlx::query(sql).execute(&mut *connection).await?;}Ok(())
        })).connect_lazy(&config.database_url)?)
}

const PROTECTED_TABLES:&[&str]=&[
                "users",
                "wallets",
                "packs",
                "samples",
                "plans",
                "orders",
                "licenses",
                "credits_ledger",
                "subscriptions",
                "webhook_events",
                "audit_log",
                "collections",
                "collection_samples",
                "uploads",
                "source_assets",
                "catalog_events",
                "catalog_clock",
                "source_jobs",
                "asset_registry",
                "asset_metadata_base",
                "asset_metadata_effective",
                "metadata_overrides",
                "categories",
                "cover_assets",
                "cover_candidates",
                "asset_cover_links",
                "presets",
                "preset_sources",
                "drive_oauth_flows",
                "drive_root_options",
                "drive_archive_jobs",
                "drive_archive_entries",
                "drive_extract_folders",
                "sampledrive_packs",
                "sampledrive_jobs",
                "sampledrive_outputs",
                "sampledrive_resolutions",
                "canonical_packs",
                "canonical_pack_files",
                "canonical_pack_aliases",
                "pack_web_covers",
                "pack_lifecycle",
                "media_derivatives",
                "pack_cover_candidates",
                "source_job_leases",
                "pack_source_exclusions",
                "catalog_extras",
                "drive_feed",
                "drive_feed_pages",
                "drive_watch_channels",
                "waveform_peak_cache",
                "sample_waveforms",
                "waveform_details",
                "pilot_audio_cache",
                "admin_members",
                "admin_mfa",
                "auth_events",
                "admin_event_clock",
                "admin_events",
                "service_heartbeats",
                "app_settings",
                "metrics_minutely",
                "usage_events",
                "admin_notifications",
                "admin_notification_reads",
                "backup_runs",
                "plugins",
                "plugin_versions",
                "security_events",
                "security_screenshots",
                "projects",
                "project_assets",
                "project_sample_waveforms",
                "project_plugins",
                "plugin_icons",
                "project_shares",
            ];

/// Admin Web columns added to existing auth tables (SQLite lacks ADD COLUMN IF NOT EXISTS).
const ADMIN_AUTH_COLUMNS: &[(&str, &str, &str)] = &[
    ("login_flows", "client_kind", "TEXT NOT NULL DEFAULT 'desktop'"),
    ("login_tickets", "client_kind", "TEXT NOT NULL DEFAULT 'desktop'"),
    ("login_sessions", "client_kind", "TEXT"),
    ("login_sessions", "user_agent", "TEXT"),
    ("login_sessions", "ip_hash", "TEXT"),
    ("login_sessions", "created_at", "BIGINT"),
    ("login_sessions", "last_seen_at", "BIGINT"),
    ("login_sessions", "mfa_at", "BIGINT"),
    // Google profile name and avatar, shown on the desktop sign-in screen and in
    // the account menu. Nullable, so externally managed schemas gain them too.
    ("users", "display_name", "TEXT"),
    ("users", "avatar_url", "TEXT"),
];

/// Columns added to Project Library tables after migration 024 created them.
const PROJECT_COLUMNS: &[(&str, &str, &str)] = &[
    // A project sample's own tempo and key.
    ("project_assets", "bpm", "DOUBLE PRECISION"),
    ("project_assets", "audio_key", "TEXT"),
];

#[derive(Clone)]
pub struct AppState {
    pub sources: Arc<sources::Sources>,
    pub db: sqlx::AnyPool,
    pub status_db: sqlx::AnyPool,
    pub config: Arc<Config>,
    pub verifier: Arc<auth::Verifier>,
    pub http: reqwest::Client,
    /// Admin realtime fan-out (one poller per process).
    pub events: Arc<admin_events::Hub>,
    pub host: Arc<monitor::HostSampler>,
    pub request_stats: Arc<monitor::RequestStats>,
}
impl AppState {
    /// The dedicated media process consumes an existing catalog. Schema/policy migrations
    /// and import job mutations belong to API startup, never to the streaming listener.
    pub async fn for_media(config:Config)->anyhow::Result<Self>{Self::existing(config,2).await}
    /// Existing deployments validate schema and protections without running DDL
    /// while other services hold catalog connections. First-time setup uses new().
    pub async fn for_runtime(config:Config)->anyhow::Result<Self>{
        anyhow::ensure!(config.database_url.starts_with("postgres"),"Existing runtime requires provisioned PostgreSQL");
        let state=Self::existing(config,3).await?;
        if state.config.vps_auth.is_some() {
            sqlx::query("SELECT l.token_hash, g.google_sub FROM login_sessions l, google_identities g LIMIT 0")
                .execute(&state.db).await?;
            // Sign-in writes these columns; refuse to start (and let r9-deploy roll back)
            // rather than break desktop sign-in when migration 017 was not applied.
            sqlx::query("SELECT l.client_kind,l.user_agent,l.ip_hash,l.created_at,l.last_seen_at,l.mfa_at,f.client_kind,t.client_kind,m.role,a.mfa,e.kind FROM login_sessions l,login_flows f,login_tickets t,admin_members m,(SELECT user_id AS mfa FROM admin_mfa) a,auth_events e LIMIT 0")
                .execute(&state.db).await.map_err(|e| anyhow::anyhow!("Admin Web schema (migration 017) is missing: {e}"))?;
            // Every audit insert fires the event trigger; without migration 018 those writes would fail.
            sqlx::query("SELECT c.value,e.id,h.service,a.key,m.minute FROM admin_event_clock c,admin_events e,service_heartbeats h,app_settings a,metrics_minutely m LIMIT 0")
                .execute(&state.db).await.map_err(|e| anyhow::anyhow!("Admin Web schema (migration 018) is missing: {e}"))?;
            // Playback and sign-in record usage; without migration 019 those inserts only log, but the admin pages would fail.
            sqlx::query("SELECT u.id,n.id,r.user_id,b.id,p.id,v.id FROM usage_events u,admin_notifications n,admin_notification_reads r,backup_runs b,plugins p,plugin_versions v LIMIT 0")
                .execute(&state.db).await.map_err(|e| anyhow::anyhow!("Admin Web schema (migration 019) is missing: {e}"))?;
            // Project Library tables; without migration 024 the projects pages and worker would fail.
            sqlx::query("SELECT p.id,a.id,w.content_key,pp.plugin_key,pi.plugin_key FROM projects p,project_assets a,project_sample_waveforms w,project_plugins pp,plugin_icons pi LIMIT 0")
                .execute(&state.db).await.map_err(|e| anyhow::anyhow!("Admin Web schema (migration 024) is missing: {e}"))?;
            sqlx::query("SELECT bpm,audio_key FROM project_assets LIMIT 0")
                .execute(&state.db).await.map_err(|e| anyhow::anyhow!("Admin Web schema (project_assets.bpm/audio_key) is missing — apply deploy/admin-postgres.sql: {e}"))?;
            sqlx::query("SELECT token,project_id,revoked FROM project_shares LIMIT 0")
                .execute(&state.db).await.map_err(|e| anyhow::anyhow!("Admin Web schema (migration 025) is missing: {e}"))?;
            if let Err(_) = sqlx::query("SELECT id FROM download_logs LIMIT 0")
                .execute(&state.db).await {
                tracing::info!("creating download_logs table (migration 026)");
                sqlx::raw_sql(include_str!("../migrations/026_download_logs.sql"))
                    .execute(&state.db).await
                    .map_err(|e| anyhow::anyhow!("failed to create download_logs: {e}"))?;
            }
            let public_grant: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace,
                 LATERAL aclexplode(c.relacl) owner_grant WHERE n.nspname='public' AND owner_grant.grantee=0)",
            ).fetch_one(&state.db).await?;
            anyhow::ensure!(!public_grant, "Remove PUBLIC grants from the R9 CLOUD database");
        } else {
            let tables=PROTECTED_TABLES.iter().map(|t|format!("'{t}'")).collect::<Vec<_>>().join(",");
            let n:i64=sqlx::query_scalar(&format!("SELECT count(*) FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='public' AND c.relname IN ({tables}) AND c.relrowsecurity AND NOT has_table_privilege('anon',c.oid,'SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER') AND NOT has_table_privilege('authenticated',c.oid,'SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER')")).fetch_one(&state.db).await?;
            anyhow::ensure!(n==PROTECTED_TABLES.len() as i64,"Existing schema protections are incomplete; run schema migration before runtime");
        }
        sqlx::query("SELECT s.analysis_state,s.cover_asset_id,s.category_ids,j.attempts,j.next_attempt,a.version,o.zip_mode,c.attempts,c.next_attempt,sa.cache_path FROM samples s,source_jobs j,asset_registry a,drive_root_options o,cover_candidates c,source_assets sa LIMIT 0").execute(&state.db).await?;
        for (key,expected) in [("metadata_registry_version","7"),("on_demand_policy","1"),("remote_zip_only","1"),("remote_zip_outputs_retired_v1","1")] {
            anyhow::ensure!(state.sources.catalog.library.get_value(key)?.as_deref()==Some(expected),"Existing source policy migration is incomplete");
        }
        Ok(state)
    }
    async fn existing(config:Config,connections:u32)->anyhow::Result<Self>{
        sqlx::any::install_default_drivers();
        let sqlite=config.database_url.starts_with("sqlite:");
        let db=AnyPoolOptions::new().max_connections(connections).acquire_timeout(std::time::Duration::from_secs(10)).idle_timeout(std::time::Duration::from_secs(30)).after_connect(move|connection,_|Box::pin(async move{
            if sqlite{sqlx::query("PRAGMA busy_timeout=10000").execute(&mut *connection).await?;sqlx::query("PRAGMA foreign_keys=ON").execute(&mut *connection).await?;}
            else {for sql in ["SET statement_timeout='15s'","SET lock_timeout='5s'","SET idle_in_transaction_session_timeout='30s'"] {sqlx::query(sql).execute(&mut *connection).await?;}}Ok(())
        })).connect(&config.database_url).await?;
        sqlx::query("SELECT a.id FROM asset_registry a JOIN samples s ON s.id=a.id JOIN packs p ON p.id=s.pack_id JOIN users u ON 1=0 LIMIT 0").execute(&db).await?;
        Ok(Self{sources:Arc::new(sources::Sources::new(&config)?),verifier:auth::verifier(&config),status_db:status_pool(&config,&db)?,db,config:Arc::new(config),http:reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(std::time::Duration::from_secs(15)).timeout(std::time::Duration::from_secs(300)).build()?,
            events:Default::default(),host:Default::default(),request_stats:Default::default()})
    }
    /// Prime bounded metadata/credential prerequisites only; never fetch audio.
    pub async fn warm_media(&self){
        if !self.config.full_stream_enabled{return;}
        let source=async{if !matches!(tokio::time::timeout(std::time::Duration::from_secs(10),self.sources.token(self)).await,Ok(Ok(_))){tracing::warn!("Media source credential warmup deferred");}};
        let keys=async{if self.verifier.warmup().await.is_err(){tracing::warn!("Media auth key warmup deferred");}};
        tokio::join!(source,stream_cache::warmup(self),keys);
    }
    pub async fn new(config: Config) -> anyhow::Result<Self> {
        sqlx::any::install_default_drivers();
        let sqlite = config.database_url.starts_with("sqlite:");
        let db = AnyPoolOptions::new()
            .max_connections(if sqlite {5} else {3})
            .acquire_timeout(std::time::Duration::from_secs(10))
            .idle_timeout(std::time::Duration::from_secs(30))
            .after_connect(move |connection, _| {
                Box::pin(async move {
                    if sqlite {
                        sqlx::query("PRAGMA busy_timeout=10000")
                            .execute(&mut *connection)
                            .await?;
                        sqlx::query("PRAGMA foreign_keys=ON")
                            .execute(&mut *connection)
                            .await?;
                    }
                    Ok(())
                })
            })
            .connect(&config.database_url)
            .await?;
        if config.database_url.starts_with("sqlite:") {
            sqlx::raw_sql(
                "PRAGMA journal_mode=WAL; PRAGMA busy_timeout=10000; PRAGMA foreign_keys=ON;",
            )
            .execute(&db)
            .await?;
        }
        sqlx::raw_sql(include_str!("../migrations/001_initial.sql"))
            .execute(&db)
            .await?;
        if missing_column(sqlx::query("SELECT analysis_state FROM samples LIMIT 0").execute(&db).await)?
        {
            sqlx::query(
                "ALTER TABLE samples ADD COLUMN analysis_state TEXT NOT NULL DEFAULT 'pending'",
            )
            .execute(&db)
            .await?;
            sqlx::query("UPDATE samples SET analysis_state='ready' WHERE waveform!='[]'")
                .execute(&db)
                .await?;
        }
        for migration in [
            include_str!("../migrations/002_metadata.sql"),
            include_str!("../migrations/003_presets.sql"),
            include_str!("../migrations/004_drive_jobs.sql"),
            include_str!("../migrations/005_sampledrive.sql"),
            include_str!("../migrations/006_pack_registry.sql"),
            include_str!("../migrations/007_cover_search.sql"),
            include_str!("../migrations/008_pack_management.sql"),
            include_str!("../migrations/009_media_worker.sql"),
            include_str!("../migrations/010_source_reconciliation.sql"),
            include_str!("../migrations/011_vps_auth.sql"),
            include_str!("../migrations/012_production_catalog.sql"),
            include_str!("../migrations/013_media_previews.sql"),
            include_str!("../migrations/014_sound_features.sql"),
            include_str!("../migrations/015_artists.sql"),
            include_str!("../migrations/017_admin_rbac.sql"),
            include_str!("../migrations/018_admin_events.sql"),
            include_str!("../migrations/019_admin_modules.sql"),
            include_str!("../migrations/020_ai_studio.sql"),
            include_str!("../migrations/021_app_installs.sql"),
            include_str!("../migrations/022_catalog_latest.sql"),
            include_str!("../migrations/023_security_monitoring.sql"),
            include_str!("../migrations/024_project_library.sql"),
            include_str!("../migrations/025_project_shares.sql"),
        ] {
            sqlx::raw_sql(migration).execute(&db).await?;
        }
        for (table, column, definition) in ADMIN_AUTH_COLUMNS.iter().chain(PROJECT_COLUMNS) {
            if missing_column(sqlx::query(&format!("SELECT {column} FROM {table} LIMIT 0")).execute(&db).await)? {
                sqlx::query(&format!("ALTER TABLE {table} ADD COLUMN {column} {definition}")).execute(&db).await?;
            }
        }
        if sqlite {
            sqlx::raw_sql(&admin_events::audit_trigger_sqlite()).execute(&db).await?;
        } else {
            sqlx::raw_sql(&admin_events::audit_trigger_postgres()).execute(&db).await?;
        }
        if sqlite {
            sqlx::raw_sql("CREATE TRIGGER IF NOT EXISTS audit_log_no_update BEFORE UPDATE ON audit_log BEGIN SELECT RAISE(ABORT,'audit_log is append-only'); END; CREATE TRIGGER IF NOT EXISTS audit_log_no_delete BEFORE DELETE ON audit_log BEGIN SELECT RAISE(ABORT,'audit_log is append-only'); END;")
                .execute(&db).await?;
        } else {
            sqlx::raw_sql(AUDIT_APPEND_ONLY_PG).execute(&db).await?;
        }
        for (column, definition) in [
            ("cover_asset_id", "TEXT"),
            ("category_ids", "TEXT NOT NULL DEFAULT '[]'"),
        ] {
            if missing_column(sqlx::query(&format!("SELECT {column} FROM samples LIMIT 0")).execute(&db).await)?
            {
                sqlx::query(&format!(
                    "ALTER TABLE samples ADD COLUMN {column} {definition}"
                ))
                .execute(&db)
                .await?;
            }
        }
        // Artist media (migration 016 for databases managed outside the server).
        for (column, definition) in [
            ("images", "TEXT NOT NULL DEFAULT '[]'"),
            ("reference_ids", "TEXT NOT NULL DEFAULT '[]'"),
            ("research", "TEXT NOT NULL DEFAULT ''"),
        ] {
            if missing_column(sqlx::query(&format!("SELECT {column} FROM artists LIMIT 0")).execute(&db).await)? {
                sqlx::query(&format!("ALTER TABLE artists ADD COLUMN {column} {definition}")).execute(&db).await?;
            }
        }
        for column in ["attempts", "next_attempt"] {
            if missing_column(sqlx::query(&format!("SELECT {column} FROM cover_candidates LIMIT 0")).execute(&db).await)?
            {
                sqlx::query(&format!(
                    "ALTER TABLE cover_candidates ADD COLUMN {column} BIGINT NOT NULL DEFAULT 0"
                ))
                .execute(&db)
                .await?;
            }
        }
        let maximum = sqlx::query("SELECT MAX(id) AS maximum FROM catalog_events")
            .fetch_one(&db)
            .await?
            .try_get::<Option<String>, _>("maximum")
            .ok()
            .flatten()
            .and_then(|s| s.chars().take(20).collect::<String>().parse::<i64>().ok())
            .unwrap_or(0);
        sqlx::query(
            "UPDATE catalog_clock SET value=CASE WHEN value<$1 THEN $1 ELSE value END WHERE id=1",
        )
        .bind(maximum)
        .execute(&db)
        .await?;
        if config.database_url.starts_with("postgres") {
            // Customer clients use the Rust API. Sensitive tables are never exposed through Supabase Data API.
            let mut protections=String::new();
            for table in PROTECTED_TABLES {
                protections.push_str(&format!("ALTER TABLE {table} ENABLE ROW LEVEL SECURITY;"));
                for role in ["anon", "authenticated"] {
                    protections.push_str(&format!("DO $$ BEGIN IF EXISTS(SELECT 1 FROM pg_roles WHERE rolname='{role}') THEN EXECUTE 'REVOKE ALL ON {table} FROM {role}'; END IF; END $$;"));
                }
            }
            sqlx::raw_sql(&protections).execute(&db).await?;
        }
        let state = Self {
            sources: Arc::new(sources::Sources::new(&config)?),
            verifier: auth::verifier(&config),
            status_db:status_pool(&config,&db)?,
            db,
            config: Arc::new(config),
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(std::time::Duration::from_secs(15))
                .timeout(std::time::Duration::from_secs(300))
                .build()?,
            events: Default::default(),
            host: Default::default(),
            request_stats: Default::default(),
        };
        state.sources.migrate_on_demand(&state).await?;
        if state
            .sources
            .catalog
            .library
            .get_value("metadata_registry_version")?
            .as_deref()
            != Some("7")
        {
            sqlx::query("DELETE FROM canonical_pack_aliases WHERE NOT EXISTS(SELECT 1 FROM audit_log WHERE action='packs.merge' AND target_id=canonical_pack_aliases.alias_id)").execute(&state.db).await?;
            sqlx::query("UPDATE canonical_pack_files SET state='pending'")
                .execute(&state.db)
                .await?;
            sqlx::query("UPDATE source_jobs SET state='queued',next_attempt=0,error='' WHERE kind='zip' AND state='complete'").execute(&state.db).await?;
            for root in state.sources.catalog.roots()? {
                state.sources.catalog.update_root(&root.id, "rescan")?;
            }
            state
                .sources
                .catalog
                .library
                .set_value("metadata_registry_version", "7")?;
        }
        if state.sources.catalog.library.get_value("remote_zip_only")?.as_deref()!=Some("1") {
            sqlx::query("UPDATE drive_root_options SET zip_mode='index' WHERE zip_mode='extract-drive'").execute(&state.db).await?;
            sqlx::query("UPDATE drive_archive_jobs SET state='cancelled',error='Replaced by Remote ZIP' WHERE state!='complete'").execute(&state.db).await?;
            for root in state.sources.catalog.roots()? {state.sources.catalog.update_root(&root.id,"rescan")?;}
            state.sources.catalog.library.set_value("remote_zip_only","1")?;
        }
        if state.sources.catalog.library.get_value("remote_zip_outputs_retired_v1")?.as_deref()!=Some("1") {
            let rows=sqlx::query("SELECT DISTINCT s.id FROM samples s JOIN source_assets a ON a.sample_id=s.id JOIN drive_archive_entries e ON e.drive_file_id=a.file_id WHERE s.status='published'").fetch_all(&state.db).await?;
            let mut tx=state.db.begin().await?;
            for row in rows {let id:String=row.get("id");sqlx::query("UPDATE samples SET status='draft' WHERE id=$1").bind(&id).execute(&mut *tx).await?;sources::event_tx(&mut tx,&id,"remove").await?;}
            tx.commit().await?;
            state.sources.catalog.library.set_value("remote_zip_outputs_retired_v1","1")?;
        }
        Ok(state)
    }
}
/// PostgreSQL guard: audit rows can be added, never changed or removed (TRUNCATE
/// stays possible for the database owner only, outside the app role's grants).
pub const AUDIT_APPEND_ONLY_PG: &str = "CREATE OR REPLACE FUNCTION audit_log_append_only() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'audit_log is append-only'; END $$;
DROP TRIGGER IF EXISTS audit_log_append_only ON audit_log;
CREATE TRIGGER audit_log_append_only BEFORE UPDATE OR DELETE ON audit_log FOR EACH ROW EXECUTE FUNCTION audit_log_append_only();";

/// The Admin Web schema for a production PostgreSQL that runs with
/// `R9_EXISTING_SCHEMA=1` (or the older `SAMPLEVAULT_EXISTING_SCHEMA`) (no automatic migrations): migrations 017–020,
/// the added auth columns and both audit triggers, in one transaction. Additive and
/// idempotent. Printed by `r9-cloud-server --admin-postgres-sql` and kept in
/// `deploy/admin-postgres.sql`; a test fails if the two drift apart.
pub fn admin_postgres_sql() -> String {
    let mut sql = String::from(
        "-- Generated by `r9-cloud-server --admin-postgres-sql`. Do not edit by hand.\n\
         -- Run as samplevault_app (owner of the public schema), e.g.\n\
         --   docker exec -i <postgres> psql -v ON_ERROR_STOP=1 -U samplevault_app -d samplevault < admin-postgres.sql\n\
         -- Additive only: CREATE ... IF NOT EXISTS, ADD COLUMN IF NOT EXISTS, CREATE OR REPLACE triggers.\n\
         BEGIN;\n\n",
    );
    sql.push_str(include_str!("../migrations/017_admin_rbac.sql"));
    sql.push_str("\n-- Auth columns used by Admin Web sessions (desktop sessions keep working with NULLs).\n");
    for (table, column, definition) in ADMIN_AUTH_COLUMNS {
        sql.push_str(&format!("ALTER TABLE {table} ADD COLUMN IF NOT EXISTS {column} {definition};\n"));
    }
    sql.push('\n');
    sql.push_str(include_str!("../migrations/018_admin_events.sql"));
    sql.push('\n');
    sql.push_str(include_str!("../migrations/019_admin_modules.sql"));
    sql.push('\n');
    sql.push_str(include_str!("../migrations/020_ai_studio.sql"));
    sql.push('\n');
    sql.push_str(include_str!("../migrations/021_app_installs.sql"));
    sql.push('\n');
    sql.push_str(include_str!("../migrations/022_catalog_latest.sql"));
    sql.push('\n');
    sql.push_str(include_str!("../migrations/023_security_monitoring.sql"));
    sql.push('\n');
    sql.push_str(include_str!("../migrations/024_project_library.sql"));
    sql.push('\n');
    sql.push_str(include_str!("../migrations/025_project_shares.sql"));
    sql.push_str("\n-- Project Library columns added after migration 024.\n");
    for (table, column, definition) in PROJECT_COLUMNS {
        sql.push_str(&format!("ALTER TABLE {table} ADD COLUMN IF NOT EXISTS {column} {definition};\n"));
    }
    sql.push_str("\n-- Every audit row becomes an ordered, permissioned admin event.\n");
    sql.push_str(&admin_events::audit_trigger_postgres());
    sql.push_str("\n\n-- Download logs: track who downloaded what.\n");
    sql.push_str(include_str!("../migrations/026_download_logs.sql"));
    sql.push_str("\n\n-- The audit log is append-only.\n");
    sql.push_str(AUDIT_APPEND_ONLY_PG);
    sql.push_str("\n\nCOMMIT;\n");
    sql
}

pub fn router(state: AppState) -> Router {
    let origins: Vec<HeaderValue> = state
        .config
        .allowed_origins
        .iter()
        .filter_map(|v| v.parse().ok())
        .collect();
    let api = Router::new()
        .route("/health", get(routes::health))
        .route("/v1/capabilities", get(routes::health))
        .route("/v1/desktop/update/{target}/{arch}/{current}", get(app_updates::manifest))
        .route("/v1/desktop-status", get(admin_modules::desktop_status))
        .route("/v1/dl/creds", get(download_creds::get_creds))
        .route("/v1/dl/log", post(download_creds::log_download).put(download_creds::update_download_log))
        .route("/v1/admin/download-creds", get(download_creds::admin_get).put(download_creds::admin_set))
        .route("/v1/admin/download-logs", get(download_creds::admin_logs))
        .route("/v1/support/reports", post(support::report))
        .route("/v1/admin/cover-search/jobs",post(cover_search::control))
        .route("/v1/admin/media-worker",get(media_worker::status).post(media_worker::retry))
        .route("/v1/admin/waveforms", get(waveforms::status))
        .route("/v1/waveforms/prioritize", post(waveforms::prioritize).layer(DefaultBodyLimit::max(2048)))
        .route("/v1/waveforms/{id}", get(waveforms::detail))
        .route("/v1/waveforms/{id}/v4", get(derive::waveform_v4))
        .route("/v1/admin/derive", get(derive::status))
        .route("/v1/sounds/{id}/similar", get(similar::similar))
        .route("/v1/artists", get(artists::list))
        .route("/v1/artists/{slug}", get(artists::detail))
        .route("/v1/admin/artists", get(artists::admin_list))
        .route("/v1/admin/artists/{slug}", put(artists::upsert).delete(artists::remove))
        .route("/v1/artists/{slug}/matching-packs", get(artists::matching_packs))
        .route(
            "/v1/admin/artists/{slug}/images",
            post(artists::upload_image).layer(DefaultBodyLimit::max(17 * 1024 * 1024)),
        )
        .route("/v1/admin/derive/retry", post(derive::retry))
        .route("/v1/admin/taxonomy",get(taxonomy_admin::status).post(taxonomy_admin::reconcile))
        .route("/v1/admin/pack-management", get(management::packs))
        .route("/v1/admin/pack-management/{id}", post(management::action))
        .route("/v1/admin/drive/browse", get(management::browse))
        .route("/v1/auth/config", get(routes::auth_config))
        .route("/v1/auth/google/start", post(vps_auth::start).layer(DefaultBodyLimit::max(4096)))
        .route("/v1/auth/google/callback", get(vps_auth::callback))
        .route("/v1/auth/session/exchange", post(vps_auth::exchange).layer(DefaultBodyLimit::max(4096)))
        .route("/v1/auth/session/refresh", post(vps_auth::refresh).layer(DefaultBodyLimit::max(4096)))
        .route("/v1/auth/session/revoke", post(vps_auth::revoke).layer(DefaultBodyLimit::max(4096)))
        .route("/v1/admin/sampledrive", get(sampledrive::list))
        .route("/v1/admin/sampledrive/sync", post(sampledrive::sync))
        .route(
            "/v1/admin/sampledrive/import-json",
            post(sampledrive::import_json).layer(DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route("/v1/admin/sampledrive/import", post(sampledrive::enqueue))
        .route(
            "/v1/admin/sampledrive/jobs/{id}/{action}",
            post(sampledrive::action),
        )
        .route(
            "/v1/admin/pack-registry",
            get(pack_registry::list).post(pack_registry::merge),
        )
        .route(
            "/v1/admin/cover-search",
            get(cover_search::status).post(cover_search::configure),
        )
        .route("/v1/admin/assets", get(metadata::assets))
        .route("/v1/admin/assets/metadata", patch(metadata::bulk))
        .route("/v1/admin/assets/{id}/metadata", patch(metadata::patch))
        .route("/v1/admin/packs/{id}/metadata", patch(metadata::patch_pack))
        .route("/v1/categories", get(metadata::categories))
        .route(
            "/v1/admin/categories",
            get(metadata::admin_categories).post(metadata::create_category),
        )
        .route(
            "/v1/admin/covers",
            get(covers::library).post(covers::upload).layer(DefaultBodyLimit::max(14 * 1024 * 1024 + 1024)),
        )
        .route("/v1/admin/covers/{id}/image", get(covers::library_image))
        .route("/v1/admin/assets/{id}/cover", put(covers::select_asset))
        .route("/v1/admin/genres", get(pack_genre::options))
        .route("/v1/admin/pack-genres", get(pack_genre::list))
        .route("/v1/admin/pack-genres/lookup", post(pack_genre::lookup_now))
        .route("/v1/admin/packs/{id}/genre", put(pack_genre::set))
        .route("/v1/admin/pack-genres/retry", post(pack_genre::retry))
        .route("/v1/admin/ai", get(ai_router::status))
        .route("/v1/admin/ai/models", get(ai_router::list_models))
        .route("/v1/admin/ai/key", put(ai_router::set_key))
        .route("/v1/admin/ai/model", put(ai_router::set_model))
        .route("/v1/admin/ai/test", post(ai_router::test))
        .route("/v1/admin/ai/jobs", get(ai_web::admin_jobs))
        .route("/v1/admin/ai/jobs/test", post(ai_web::admin_test))
        .route("/v1/admin/ai/activity", get(ai_jobs::activity))
        .route("/v1/admin/ai/activity/undo", post(ai_jobs::undo))
        .route("/v1/admin/ai/digest", post(ai_studio::digest_now))
        .route("/v1/admin/collections", get(ai_studio::list))
        .route("/v1/admin/collections/generate", post(ai_studio::generate))
        .route("/v1/admin/collections/{id}/{action}", post(ai_studio::act))
        .route("/v1/admin/ai/activity/redo", post(ai_jobs::redo))
        .route("/v1/admin/packs/{id}/cover", put(covers::select_pack))
        .route(
            "/v1/admin/assets/{id}/cover-candidates",
            get(covers::candidates),
        )
        .route("/v1/covers/{id}", get(covers::signed))
        .route("/v1/covers/{id}/image", get(covers::pilot_image))
        .route("/v1/presets", get(presets::list))
        .route("/v1/admin/presets", get(presets::admin_list))
        .route("/v1/admin/presets/{id}/inspect", post(presets::inspect))
        .route("/v1/presets/{id}/download", post(presets::download))
        .route("/v1/preset-media/{id}", get(presets::media))
        .route("/v1/admin/drive/oauth/start", post(connections::start))
        .route("/v1/admin/drive/connection", get(connections::status))
        .route("/v1/admin/drive/folders", get(connections::project_folders))
        .route("/v1/admin/settings/project-folder", get(connections::get_project_folder).put(connections::set_project_folder))
        .route("/v1/admin/drive/client", put(connections::set_client).layer(DefaultBodyLimit::max(4096)))
        .route("/v1/admin/drive/disconnect", post(connections::disconnect))
        .route("/v1/oauth/google/callback", get(connections::callback))
        .route("/v1/admin/archive-jobs", get(drive_extract::list))
        .route(
            "/v1/admin/archive-jobs/{id}/{action}",
            post(drive_extract::action),
        )
        .route("/v1/playback-grants", post(full_stream::grant))
        .route("/v1/previews/lookup", post(full_stream::preview_lookup))
        .route("/v1/admin/full-stream",get(full_stream::admin_status))
        .route("/v1/catalog", get(routes::catalog))
        .route("/v1/catalog/assets", get(catalog_extras::list))
        .route("/v1/catalog/extras/{id}", get(catalog_extras::detail).patch(catalog_extras::override_plugin))
        .route("/v1/catalog/extras/{id}/original", get(catalog_extras::original))
        .route("/v1/drive/notifications", post(production::notification).layer(DefaultBodyLimit::max(0)))
        .route("/v1/admin/import-worker", get(production::status))
        .route("/v1/catalog/changes", get(sources::changes))
        .route("/v1/catalog/snapshot", get(sources::snapshot))
        .route("/v1/events", get(sources::events))
        .route("/v1/media/{id}/{kind}", get(sources::media))
        .route("/v1/notifications", get(sources::notifications))
        .route("/v1/admin/sources/progress",get(source_progress::progress))
        .route("/v1/admin/sources", get(sources::list).post(sources::add))
        .route("/v1/admin/sources/{id}", put(sources::update))
        .route(
            "/v1/admin/sources/{root}/archives",
            get(archive_inspector::archives),
        )
        .route(
            "/v1/admin/sources/{root}/archives/{file}/entries",
            get(archive_inspector::entries),
        )
        .route(
            "/v1/admin/sources/{root}/archives/{file}/retry",
            post(archive_inspector::retry),
        )
        .route("/v1/packs", get(routes::packs))
        .route("/v1/projects", get(projects::user_list_projects))
        .route("/v1/projects/{id}", get(projects::user_get_project))
        .route("/v1/projects/{id}/assets", get(projects::user_list_assets))
        .route("/v1/projects/{id}/plugins", get(projects::user_list_plugins))
        .route("/v1/projects/{id}/archive", get(projects::user_archive))
        .route("/v1/collections/featured", get(ai_studio::featured))
        .route("/v1/ai/search", post(ai_jobs::search))
        // A long look around sends every page it read back with the question.
        .route("/v1/ai/chat", post(ai_chat::chat).layer(DefaultBodyLimit::max(4 * 1024 * 1024)))
        .route("/v1/ai/chat/feedback", post(ai_chat::feedback))
        .route("/v1/ai/web/search", post(ai_web::search))
        .route("/v1/ai/web/read", post(ai_web::read))
        .route("/v1/ai/image", post(ai_web::image))
        .route("/v1/plans", get(routes::plans))
        .route("/v1/previews/{id}", get(routes::preview))
        .route("/v1/me", get(routes::me))
        .route("/v1/licenses", get(routes::licenses))
        .route("/v1/credits", get(routes::credits))
        .route("/v1/credits/redeem", post(routes::redeem))
        .route("/v1/downloads/{id}", post(routes::download))
        .route(
            "/v1/collections",
            get(routes::collections).post(routes::create_collection),
        )
        .route("/v1/collections/{id}/samples", post(routes::collection_add))
        .route("/v1/admin/dashboard", get(routes::dashboard))
        .route(
            "/v1/admin/packs",
            get(routes::admin_packs).post(routes::save_pack),
        )
        .route(
            "/v1/admin/samples",
            get(routes::admin_samples).post(routes::save_sample),
        )
        .route(
            "/v1/admin/samples/{id}/publish",
            post(routes::publish_sample),
        )
        .route(
            "/v1/admin/plans",
            get(routes::admin_plans).post(routes::save_plan),
        )
        .route("/v1/admin/users", get(routes::users))
        .route("/v1/admin/users/{id}/status", put(routes::user_status))
        .route("/v1/admin/orders", get(routes::orders))
        .route("/v1/admin/credits/adjust", post(routes::adjust_credits))
        .route("/v1/admin/audit", get(admin::audit_log))
        .route("/v1/admin/audit/export.csv", get(admin::audit_export))
        .route("/v1/admin/me", get(admin::me))
        .route("/v1/admin/members", get(admin::members))
        .route("/v1/admin/members/{user}", put(admin::set_member))
        .route("/v1/admin/members/{user}/remove", post(admin::remove_member))
        .route("/v1/admin/members/{user}/mfa-reset", post(admin::mfa_reset))
        .route("/v1/admin/sessions", get(admin::sessions))
        .route("/v1/admin/sessions/{id}/revoke", post(admin::revoke_session))
        .route("/v1/admin/users/{id}/logout-all", post(admin::logout_all))
        .route("/v1/admin/auth-events", get(admin::auth_events))
        .route("/v1/admin/mfa/setup", post(admin::mfa_setup))
        .route("/v1/admin/mfa/verify", post(admin::mfa_verify).layer(DefaultBodyLimit::max(4096)))
        .route("/v1/admin/mfa/disable", post(admin::mfa_disable))
        .route("/v1/admin/stream", get(admin_events::stream))
        .route("/v1/admin/events", get(admin_events::poll_events))
        .route("/v1/admin/system", get(monitor::system))
        .route("/v1/admin/metrics/history", get(monitor::history))
        .route("/v1/admin/overview", get(admin_modules::overview))
        .route("/v1/admin/accounts", get(admin_modules::accounts))
        .route("/v1/admin/accounts/bulk", post(admin_modules::accounts_bulk))
        .route("/v1/admin/accounts/{id}", get(admin_modules::account))
        .route("/v1/admin/jobs", get(admin_modules::jobs))
        .route("/v1/admin/jobs/stats", get(admin_modules::job_stats))
        .route("/v1/admin/jobs/bulk", post(admin_modules::jobs_bulk))
        .route("/v1/admin/jobs/{id}/{action}", post(admin_modules::job_action))
        .route("/v1/admin/library/issues", get(admin_modules::library_issues))
        .route("/v1/admin/library/reindex", post(admin_modules::library_reindex))
        .route("/v1/admin/library/reanalyze", post(admin_modules::library_reanalyze))
        .route("/v1/admin/storage", get(admin_modules::storage))
        .route("/v1/admin/analytics", get(admin_modules::analytics))
        .route("/v1/admin/analytics/export.csv", get(admin_modules::analytics_export))
        .route("/v1/admin/settings", get(admin_modules::settings))
        .route("/v1/admin/settings/{key}", put(admin_modules::set_setting))
        .route("/v1/admin/notifications/discord", put(admin_modules::set_discord))
        .route("/v1/admin/server", get(server_ops::overview))
        .route("/v1/admin/server/containers/{id}/{action}", post(server_ops::act))
        .route("/v1/admin/connections/cloudflare", put(server_ops::set_cloudflare))
        .route("/v1/admin/notifications/discord/test", post(admin_modules::test_discord))
        .route("/v1/admin/notifications", get(admin_modules::notifications).post(admin_modules::announce))
        .route("/v1/admin/notifications/read", post(admin_modules::notifications_read))
        .route("/v1/admin/backups", get(admin_modules::backups))
        .route("/v1/admin/backups/restore-request", post(admin_modules::restore_request))
        .route("/v1/admin/releases", get(admin_modules::releases))
        .route("/v1/admin/releases/{id}", post(admin_modules::release_action))
        .route("/v1/admin/plugins", get(admin_modules::plugins))
        .route("/v1/admin/plugins/{id}", put(admin_modules::save_plugin))
        .route("/v1/admin/plugins/{id}/versions", post(admin_modules::add_plugin_version))
        .route("/v1/admin/subscriptions", get(admin_modules::subscriptions))
        .route("/v1/admin/uploads", get(admin_modules::uploaded_audio).post(routes::create_upload))
        .route(
            "/v1/admin/uploads/{id}/complete",
            post(routes::complete_upload),
        )
        .route(
            "/v1/admin/projects",
            get(projects::list_projects).post(projects::create_project),
        )
        .route(
            "/v1/admin/projects/{id}",
            get(projects::get_project).patch(projects::patch_project).delete(projects::delete_project),
        )
        .route("/v1/admin/projects/{id}/complete", post(projects::complete_project))
        .route("/v1/admin/projects/{id}/source", get(projects::download_source))
        .route("/v1/admin/projects/{id}/assets", get(projects::list_project_assets))
        .route("/v1/admin/projects/{id}/plugins", get(projects::list_project_plugins))
        .route("/v1/admin/projects/{id}/retry", post(projects::retry_project))
        .route("/v1/admin/projects/{id}/share", post(projects::create_share).delete(projects::revoke_share))
        .route("/v1/share/projects/{token}", get(share::shared_project))
        .route("/share/{token}", get(share::shared_page))
        .route("/v1/admin/plugin-icons/{key}", post(plugin_icons::upload_plugin_icon))
        .route("/v1/admin/plugin-icons/{key}/complete", post(plugin_icons::complete_plugin_icon))
        .merge(security::routes())
        .route(
            "/v1/security/screenshot",
            post(security::upload_screenshot).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(
            CorsLayer::new()
                .allow_origin(origins)
                .allow_methods([Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE])
                .allow_headers([
                    axum::http::header::CONTENT_TYPE,
                    axum::http::header::AUTHORIZATION,
                    axum::http::HeaderName::from_static("idempotency-key"),
                    axum::http::HeaderName::from_static("last-event-id"),
                ]),
        )
        .layer(TraceLayer::new_for_http().make_span_with(|request: &axum::http::Request<_>| {
            tracing::debug_span!("http", method = %request.method(), path = %request.uri().path())
        }))
        ;
    // Billing is off in production; its routes are not mounted at all unless enabled.
    let api = if state.config.billing_enabled {
        api.route("/checkout/return", get(routes::checkout_return))
            .route("/v1/checkout", post(billing::checkout))
            .route("/v1/webhooks/stripe", post(billing::webhook))
    } else {
        api
    };
    let stats = state.request_stats.clone();
    let api = api
        .route_layer(axum::middleware::from_fn_with_state(state.clone(), admin_modules::admin_modules_enabled))
        .with_state(state)
        .layer(axum::middleware::from_fn_with_state(stats, monitor::track));
    hardening::harden(api, hardening::Limits::from_env(), true)
}

#[cfg(test)]
mod security_tests;
#[cfg(test)]
mod admin_tests;
#[cfg(test)]
mod admin_module_tests;

fn missing_column<T>(result:Result<T,sqlx::Error>)->Result<bool,sqlx::Error>{
    match result {
        Ok(_)=>Ok(false),
        Err(sqlx::Error::Database(ref error)) if error.code().as_deref()==Some("42703") || (error.code().as_deref()==Some("1") && error.message().contains("no such column"))=>Ok(true),
        Err(error)=>Err(error),
    }
}
#[cfg(test)]mod schema_probe_tests{
    #[test]fn network_errors_do_not_trigger_schema_changes(){assert!(super::missing_column::<()>(Err(sqlx::Error::PoolTimedOut)).is_err());assert!(!super::missing_column(Ok(())).unwrap());}
}
