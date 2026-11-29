use newsletter_dev_backend::{
    AppState, AuthConfig, HttpExternalContentAdapter, LlmConfig, build_app, run_migrations,
};
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

fn require_non_empty_env(name: &str) -> String {
    let val = std::env::var(name)
        .unwrap_or_else(|_| panic!("{name} environment variable must be set"));
    assert!(!val.trim().is_empty(), "{name} must not be empty");
    val
}

fn load_llm_config() -> Option<LlmConfig> {
    let api_key = std::env::var("LLM_API_KEY")
        .or_else(|_| std::env::var("LITELLM_MASTER_KEY"))
        .ok()?;
    if api_key.trim().is_empty() {
        return None;
    }
    let base_url = std::env::var("LLM_BASE_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:4000/v1".to_string());
    let model = std::env::var("LLM_MODEL").unwrap_or_else(|_| "translator".to_string());
    Some(LlmConfig {
        base_url,
        api_key,
        model,
    })
}

#[tokio::main]
async fn main() {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let database_url = require_non_empty_env("DATABASE_URL");
    let app_password = require_non_empty_env("APP_PASSWORD");
    let session_secret = require_non_empty_env("SESSION_SECRET");

    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect(&database_url)
        .await
        .expect("connect to PostgreSQL");
    run_migrations(&db).await.expect("run SQL migrations");

    let upstream = Arc::new(HttpExternalContentAdapter::with_llm(
        std::env::var("DAILY_DEV_BASE_URL")
            .unwrap_or_else(|_| "https://api.daily.dev/public/v1".into()),
        std::env::var("DAILY_DEV_TOKEN").unwrap_or_default(),
        load_llm_config(),
    ));

    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let secure_cookie = std::env::var("COOKIE_SECURE")
        .map(|v| v == "true" || v == "1")
        .unwrap_or(host != "127.0.0.1" && host != "localhost");

    let mut state = AppState::new(
        AuthConfig {
            app_password,
            session_secret,
            secure_cookie,
        },
        db,
        upstream,
    );
    if let Ok(dir) = std::env::var("STATIC_DIR")
        && !dir.trim().is_empty()
    {
        state = state.with_static_dir(dir.into());
    }
    let app = build_app(state);

    let addr = format!("{host}:{port}");
    tracing::info!("Backend in ascolto su http://{addr}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("bind listener");
    axum::serve(listener, app).await.expect("serve app");
}
