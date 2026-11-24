//! Opt-in real PostgreSQL regression. Only session-local temporary tables; always rolled back.
use sqlx::{any::AnyPoolOptions, Row};
#[tokio::test]
#[ignore = "requires configured local DATABASE_URL; uses a rollback-only temporary table"]
async fn nullable_bpm_reuses_prepared_statement_after_null_without_binary_type_mismatch() {
    dotenvy::dotenv().ok();
    sqlx::any::install_default_drivers();
    let url = std::env::var("DATABASE_URL").expect("Configure DATABASE_URL privately");
    assert!(url.starts_with("postgres"));
    let db = AnyPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .expect("PostgreSQL connection failed");
    let mut tx = db.begin().await.unwrap();
    sqlx::query(
        "CREATE TEMP TABLE samplevault_bpm_regression(bpm DOUBLE PRECISION) ON COMMIT DROP",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    for value in [None, Some(136.5), None, Some(80.0), Some(174.0), None] {
        sqlx::query(
            "INSERT INTO samplevault_bpm_regression(bpm) VALUES(CAST($1 AS DOUBLE PRECISION))",
        )
        .bind(samplevault_server::storage::optional_real(value))
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    let rows = sqlx::query("SELECT bpm FROM samplevault_bpm_regression")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let values = rows
        .iter()
        .map(|r| r.get::<Option<f64>, _>("bpm"))
        .collect::<Vec<_>>();
    assert_eq!(
        values,
        vec![None, Some(136.5), None, Some(80.0), Some(174.0), None]
    );
    tx.rollback().await.unwrap();
    db.close().await;
}
