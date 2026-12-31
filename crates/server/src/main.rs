#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Print the production PostgreSQL schema for Admin Web (no config or database needed).
    if std::env::args().nth(1).as_deref() == Some("--admin-postgres-sql") {
        print!("{}", r9_cloud_server::admin_postgres_sql());
        return Ok(());
    }
    // The host agent container: the only R9 process with the Docker socket (see host_agent.rs).
    if std::env::args().nth(1).as_deref() == Some("--host-agent") {
        return r9_cloud_server::host_agent::run().await;
    }
    // Docker healthcheck: `r9-cloud-server --healthcheck [url]` (the slim image has no curl).
    if std::env::args().nth(1).as_deref() == Some("--healthcheck") {
        let url = std::env::args().nth(2).unwrap_or_else(|| "http://127.0.0.1:8787/health".into());
        let ok = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(3))
            .build()?
            .get(url)
            .send()
            .await
            .is_ok_and(|response| response.status().is_success());
        std::process::exit(if ok { 0 } else { 1 });
    }
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "r9_cloud_server=info,tower_http=info".into()),
        )
        .init();
    let config = r9_cloud_server::config::Config::from_env()?;
    let bind = config.bind;
    let mut attempt=0;
    let state=loop{
        let mode=std::env::args().nth(1);
        let initialized=if mode.as_deref()==Some("--media"){r9_cloud_server::AppState::for_media(config.clone()).await}
        else if mode.as_deref()!=Some("--migrate") && r9_cloud_library::env::var("EXISTING_SCHEMA").as_deref()==Ok("1"){r9_cloud_server::AppState::for_runtime(config.clone()).await}
        else{r9_cloud_server::AppState::new(config.clone()).await};
        match initialized{
            Ok(state)=>break state,
            Err(error) if attempt<4=>{attempt+=1;tracing::warn!(attempt,"Database initialization deferred; retrying without changing service configuration");drop(error);tokio::time::sleep(std::time::Duration::from_secs(1<<attempt)).await;},
            Err(error)=>return Err(error),
        }
    };
    if std::env::args().nth(1).as_deref()==Some("--migrate"){return Ok(());}
    // Long-running modes report a heartbeat for Admin Web monitoring; one-off tools do not.
    let service = match std::env::args().nth(1).as_deref() {
        None => Some("api"),
        Some("--media") => Some("media"),
        Some("--worker") => Some("media-worker"),
        Some("--import-worker") => Some("import-worker"),
        Some("--catalog-preview-worker") => Some("catalog-preview-worker"),
        Some("--cover-worker") => Some("cover-worker"),
        Some("--derive-worker") => Some("derive-worker"),
        Some("--waveform-worker") => Some("waveform-worker"),
        _ => None,
    };
    if let Some(service) = service {
        r9_cloud_server::monitor::heartbeat(state.clone(), service);
    }
    if std::env::args().nth(1).as_deref()==Some("--migrate-production-catalog") {
        return r9_cloud_server::production::migrate(&state).await;
    }
    if std::env::args().nth(1).as_deref()==Some("--import-worker") {
        return r9_cloud_server::production::run(state).await;
    }
    if std::env::args().nth(1).as_deref()==Some("--catalog-preview-worker") {
        anyhow::ensure!(r9_cloud_server::production::enabled(&state), "Production catalog must be enabled");
        return r9_cloud_server::catalog_extras::run(state).await;
    }
    if std::env::args().nth(1).as_deref() == Some("--project-worker") {
        return r9_cloud_server::project_extract::run(state).await;
    }
    if std::env::args().nth(1).as_deref() == Some("--recover-owner-catalog") {
        let report = r9_cloud_server::owner_recovery::rebuild(&state).await?;
        println!("{}", serde_json::to_string(&report)?);
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--backfill-pack-covers") {
        return r9_cloud_server::cover_backfill::run(&state).await;
    }
    if std::env::args().nth(1).as_deref() == Some("--import-verified-cover-art") {
        let directory = std::env::args_os().nth(2)
            .map(std::path::PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("Provide the reviewed cover manifest directory"))?;
        return r9_cloud_server::cover_backfill::import_verified(&state, &directory).await;
    }
    if std::env::args().nth(1).as_deref() == Some("--import-vps-covers") {
        let directory = std::env::args_os().nth(2)
            .map(std::path::PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("Provide the directory containing verified cover exports"))?;
        r9_cloud_server::covers::import_vps_covers(&state, &directory).await?;
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--sampledrive-sync") {
        let page = std::env::args()
            .nth(2)
            .map(|p| p.parse::<u32>())
            .transpose()?
            .unwrap_or(1);
        r9_cloud_server::sampledrive::sync_cli(&state, page).await?;
        return Ok(());
    }
    // Ask the assistant real questions and print what a user would get (never the key).
    if std::env::args().nth(1).as_deref() == Some("--ai-selftest") {
        return r9_cloud_server::ai_selftest::run(&state, std::env::args().nth(2)).await;
    }
    if std::env::args().nth(1).as_deref()==Some("--zip-report") {
        for root in state.sources.catalog.roots()? {println!("{}: mode={}, enabled={}",root.name,r9_cloud_server::drive_extract::zip_mode(&state,&root).await?,root.enabled);}
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--pack-report") {
        for table in ["canonical_packs", "canonical_pack_files"] {
            let n: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
                .fetch_one(&state.db)
                .await?;
            println!("{table}: {n}");
        }
        for status in ["complete", "failed", "pending"] {
            let n: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM canonical_pack_files WHERE state=$1")
                    .bind(status)
                    .fetch_one(&state.db)
                    .await?;
            println!("{status}: {n}");
        }
        return Ok(());
    }
    if std::env::args().nth(1).as_deref()==Some("--worker") {
        std::env::set_var("R9_MEDIA_WORKER","1");
        r9_cloud_server::media_worker::run(state).await?;return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--cover-worker") {
        anyhow::ensure!(state.config.owner_pilot, "Cover-only worker requires Owner Pilot");
        r9_cloud_server::covers::seed_drive_images(&state).await?;
        r9_cloud_server::covers::start(state.clone());
        r9_cloud_server::cover_backfill::start(state.clone());
        r9_cloud_server::cover_search::start(state.clone());
        r9_cloud_server::pack_genre::start(state.clone());
        r9_cloud_server::ai_jobs::start(state.clone());
        r9_cloud_server::ai_studio::start(state);
        r9_cloud_server::hardening::shutdown_signal().await;
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some("--derive-sample") {
        let id = std::env::args().nth(2).ok_or_else(|| anyhow::anyhow!("usage: --derive-sample <sample-id>"))?;
        return r9_cloud_server::derive::debug_sample(state, id).await;
    }
    if std::env::args().nth(1).as_deref() == Some("--derive-worker") {
        return r9_cloud_server::derive::run(state).await;
    }
    if std::env::args().nth(1).as_deref() == Some("--waveform-worker") {
        return r9_cloud_server::waveforms::run(state).await;
    }
    if std::env::args().nth(1).as_deref()==Some("--media") {
        let warm=state.clone();tokio::spawn(async move{warm.warm_media().await;});
        let app=r9_cloud_server::full_stream::router(state);
        let listener=tokio::net::TcpListener::bind("0.0.0.0:8788").await?;
        axum::serve(listener,app).with_graceful_shutdown(r9_cloud_server::hardening::shutdown_signal()).await?;return Ok(());
    }
    if r9_cloud_library::env::var("IMPORT_WORKER").as_deref()!=Ok("external") {
        r9_cloud_server::sources::start(state.clone());
    }

    if std::env::var("MEDIA_WORKER_MODE").as_deref()!=Ok("external") {r9_cloud_server::covers::start(state.clone());r9_cloud_server::cover_search::start(state.clone());r9_cloud_server::pack_genre::start(state.clone());r9_cloud_server::ai_jobs::start(state.clone());}
    r9_cloud_server::presets::start(state.clone());
    r9_cloud_server::sampledrive::start(state.clone());
    r9_cloud_server::pack_registry::start(state.clone());
    r9_cloud_server::similar::start(state.clone());
    r9_cloud_server::monitor::start(state.clone());
    r9_cloud_server::server_ops::start(state.clone());
    let app = r9_cloud_server::router(state);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!(%bind,"R9 CLOUD API running");
    axum::serve(listener, app)
        .with_graceful_shutdown(r9_cloud_server::hardening::shutdown_signal())
        .await?;
    Ok(())
}
