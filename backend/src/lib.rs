pub mod auth;
pub mod feed;
pub mod upstream;

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{any, get, post},
};
use serde_json::json;
use sqlx::{PgPool, migrate::MigrateError};
use tower_http::services::{ServeDir, ServeFile};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub use auth::AuthConfig;
pub use upstream::{
    Article, DetailStatus, ExternalContentPort, FakeExternalContentAdapter, FeedPage, FeedQuery,
    FeedSource, HttpExternalContentAdapter, LlmConfig, ReadingDetailLlmInput,
    ReadingDetailLlmOutput, SummarySource, TitleTranslationInput, TranslationStatus, UpstreamError,
    UpstreamPost, UpstreamPostDetail,
};

#[derive(Clone)]
pub struct AppState {
    pub auth: AuthConfig,
    pub db: PgPool,
    pub upstream: Arc<dyn ExternalContentPort>,
    pub in_flight_translations: Arc<Mutex<HashSet<(String, String)>>>,
    pub static_dir: Option<PathBuf>,
}

impl AppState {
    pub fn new(auth: AuthConfig, db: PgPool, upstream: Arc<dyn ExternalContentPort>) -> Self {
        Self {
            auth,
            db,
            upstream,
            in_flight_translations: Arc::new(Mutex::new(HashSet::new())),
            static_dir: None,
        }
    }

    pub fn with_static_dir(mut self, dir: PathBuf) -> Self {
        self.static_dir = Some(dir);
        self
    }
}

pub async fn run_migrations(pool: &PgPool) -> Result<(), MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

async fn healthz(State(db): State<PgPool>) -> Response {
    match sqlx::query("select 1").execute(&db).await {
        Ok(_) => (StatusCode::OK, "ok").into_response(),
        Err(err) => {
            tracing::error!(?err, "healthcheck: PostgreSQL unreachable");
            (StatusCode::SERVICE_UNAVAILABLE, "database unavailable").into_response()
        }
    }
}

async fn api_not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({ "error": "Risorsa non trovata." })),
    )
        .into_response()
}

pub fn build_app(state: AppState) -> Router {
    let auth = state.auth.clone();
    let static_dir = state.static_dir.clone();

    let public_routes = Router::new()
        .route("/api/auth/session", get(auth::get_session))
        .route("/api/auth/login", post(auth::login))
        .route("/api", any(api_not_found))
        .route("/api/", any(api_not_found))
        .route("/api/{*rest}", any(api_not_found))
        .with_state(auth.clone())
        .merge(
            Router::new()
                .route("/api/health", get(healthz))
                .with_state(state.db.clone()),
        );

    let feed_routes = Router::new()
        .route("/api/feeds/foryou", get(feed::get_for_you_feed))
        .route("/api/feeds/foryou/refresh", post(feed::refresh_for_you_feed))
        .route("/api/feeds/popular", get(feed::get_popular_feed))
        .route("/api/feeds/popular/refresh", post(feed::refresh_popular_feed))
        .route("/api/feeds/discussed", get(feed::get_discussed_feed))
        .route(
            "/api/feeds/discussed/refresh",
            post(feed::refresh_discussed_feed),
        )
        .route("/api/feeds/tag/{tag}", get(feed::get_tag_feed))
        .route("/api/feeds/tag/{tag}/refresh", post(feed::refresh_tag_feed))
        .route("/api/search/posts", get(feed::search_posts))
        .route("/api/search/posts/refresh", post(feed::refresh_search_posts))
        .route(
            "/api/articles/translations",
            post(feed::poll_article_translations),
        )
        .route("/api/articles/{id}/detail", get(feed::get_article_detail))
        .route(
            "/api/articles/{id}/detail/retry",
            post(feed::retry_article_detail),
        )
        .route_layer(middleware::from_fn_with_state(auth, auth::require_session))
        .with_state(state);

    let router = public_routes.merge(feed_routes);

    match static_dir {
        // Unknown non-API paths fall back to index.html (200) so client-side navigation works
        Some(dir) => router.fallback_service(
            ServeDir::new(&dir).fallback(ServeFile::new(dir.join("index.html"))),
        ),
        None => router,
    }
}
