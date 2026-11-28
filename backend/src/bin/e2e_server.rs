use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use newsletter_dev_backend::{
    AppState, Article, AuthConfig, FakeExternalContentAdapter, UpstreamError, build_app,
    run_migrations,
};
use serde::Deserialize;
use sqlx::{Connection, Executor, PgConnection, PgPool, postgres::PgPoolOptions};
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
struct E2eControlState {
    db: PgPool,
    fake: Arc<FakeExternalContentAdapter>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigureUpstreamPayload {
    #[serde(default)]
    clear_db: bool,
    #[serde(default)]
    delay_ms: u64,
    error: Option<String>,
    #[serde(default)]
    articles: Vec<Article>,
}

async fn configure_e2e(
    State(ctrl): State<E2eControlState>,
    Json(payload): Json<ConfigureUpstreamPayload>,
) -> StatusCode {
    if payload.clear_db {
        sqlx::query("truncate table feed_snapshots, articles restart identity cascade")
            .execute(&ctrl.db)
            .await
            .expect("truncate e2e tables");
    }
    ctrl.fake.set_delay(Duration::from_millis(payload.delay_ms));
    if let Some(err) = payload.error {
        ctrl.fake.set_error(UpstreamError::Unavailable(err));
    } else {
        ctrl.fake.set_articles(payload.articles);
    }
    StatusCode::NO_CONTENT
}

#[tokio::main]
async fn main() {
    let admin_url = std::env::var("TEST_ADMIN_DATABASE_URL").unwrap_or_else(|_| {
        "postgres://newsletter:newsletter@localhost:5432/postgres".to_string()
    });
    let db_name = std::env::var("E2E_DB_NAME").unwrap_or_else(|_| "newsletter_e2e".to_string());

    let mut admin = PgConnection::connect(&admin_url)
        .await
        .expect("connect to Postgres admin DB for E2E");
    let _ = admin
        .execute(format!("DROP DATABASE IF EXISTS \"{db_name}\" WITH (FORCE)").as_str())
        .await;
    admin
        .execute(format!("CREATE DATABASE \"{db_name}\"").as_str())
        .await
        .expect("create E2E database");

    let base = admin_url
        .rsplit_once('/')
        .map(|(prefix, _)| prefix)
        .unwrap_or("postgres://newsletter:newsletter@localhost:5432");
    let db_url = format!("{base}/{db_name}");
    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect(&db_url)
        .await
        .expect("connect to E2E database");
    run_migrations(&db).await.expect("run E2E migrations");

    let fake = Arc::new(FakeExternalContentAdapter::with_articles(vec![]));
    let app = build_app(AppState {
        auth: AuthConfig {
            app_password: std::env::var("APP_PASSWORD")
                .unwrap_or_else(|_| "passcode-e2e-2026".into()),
            session_secret: "e2e-session-secret-key-32-bytes-minimum".into(),
            secure_cookie: false,
        },
        db: db.clone(),
        upstream: fake.clone(),
    })
    .merge(
        Router::new()
            .route("/__e2e/configure", post(configure_e2e))
            .with_state(E2eControlState { db, fake }),
    );

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3100);
    let addr = format!("127.0.0.1:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("bind E2E server");
    println!("E2E backend ready on http://{addr}");
    axum::serve(listener, app).await.expect("serve E2E app");
}
