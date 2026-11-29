use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use newsletter_dev_backend::{
    AppState, AuthConfig, FakeExternalContentAdapter, FeedPage, UpstreamError, UpstreamPost,
    UpstreamPostDetail, build_app, run_migrations,
};
use serde::Deserialize;
use sqlx::{Connection, Executor, PgConnection, PgPool, postgres::PgPoolOptions};
use std::{collections::HashMap, sync::Arc, time::Duration};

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
    articles: Vec<UpstreamPost>,
    #[serde(default)]
    pages: HashMap<String, FeedPage>,
    #[serde(default)]
    translation_delay_ms: u64,
    translation_error: Option<String>,
    #[serde(default)]
    translations: HashMap<String, String>,
    #[serde(default)]
    post_details: HashMap<String, UpstreamPostDetail>,
    #[serde(default)]
    extracted_texts: HashMap<String, String>,
    detail_llm_error: Option<String>,
}

async fn configure_e2e(
    State(ctrl): State<E2eControlState>,
    Json(payload): Json<ConfigureUpstreamPayload>,
) -> StatusCode {
    if payload.clear_db {
        sqlx::query(
            "truncate table feed_snapshot_meta, feed_snapshots, articles restart identity cascade",
        )
        .execute(&ctrl.db)
        .await
        .expect("truncate e2e tables");
    }
    let _ = ctrl.fake.take_translated_ids();
    ctrl.fake.set_delay(Duration::from_millis(payload.delay_ms));
    if let Some(err) = payload.error {
        ctrl.fake.set_error(UpstreamError::Unavailable(err));
    } else if !payload.pages.is_empty() {
        ctrl.fake.set_pages(payload.pages);
    } else {
        ctrl.fake.set_posts(payload.articles);
    }

    ctrl.fake
        .set_translation_delay(Duration::from_millis(payload.translation_delay_ms));
    if let Some(err) = payload.translation_error {
        ctrl.fake
            .set_translation_error(UpstreamError::Unavailable(err));
    } else {
        ctrl.fake.set_translations(payload.translations);
    }

    if !payload.post_details.is_empty() {
        ctrl.fake.set_post_details(payload.post_details);
    }
    if !payload.extracted_texts.is_empty() {
        ctrl.fake.set_extracted_texts(payload.extracted_texts);
    }
    if let Some(err) = payload.detail_llm_error {
        ctrl.fake
            .set_detail_llm_error(UpstreamError::Unavailable(err));
    } else {
        ctrl.fake.clear_detail_llm_error();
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

    let fake = Arc::new(FakeExternalContentAdapter::with_posts(vec![]));
    let app = build_app(AppState::new(
        AuthConfig {
            app_password: std::env::var("APP_PASSWORD")
                .unwrap_or_else(|_| "passcode-e2e-2026".into()),
            session_secret: "e2e-session-secret-key-32-bytes-minimum".into(),
            secure_cookie: false,
        },
        db.clone(),
        fake.clone(),
    ))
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
