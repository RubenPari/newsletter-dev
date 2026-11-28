pub mod auth;
pub mod feed;
pub mod upstream;

use axum::{
    Router, middleware,
    routing::{get, post},
};
use sqlx::{PgPool, migrate::MigrateError};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

pub use auth::AuthConfig;
pub use upstream::{
    Article, ExternalContentPort, FakeExternalContentAdapter, HttpExternalContentAdapter,
    LlmConfig, TitleTranslationInput, TranslationStatus, UpstreamError, UpstreamPost,
};

#[derive(Clone)]
pub struct AppState {
    pub auth: AuthConfig,
    pub db: PgPool,
    pub upstream: Arc<dyn ExternalContentPort>,
    pub in_flight_translations: Arc<Mutex<HashSet<(String, String)>>>,
}

impl AppState {
    pub fn new(auth: AuthConfig, db: PgPool, upstream: Arc<dyn ExternalContentPort>) -> Self {
        Self {
            auth,
            db,
            upstream,
            in_flight_translations: Arc::new(Mutex::new(HashSet::new())),
        }
    }
}

pub async fn run_migrations(pool: &PgPool) -> Result<(), MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

pub fn build_app(state: AppState) -> Router {
    let auth = state.auth.clone();
    let auth_routes = Router::new()
        .route("/api/auth/session", get(auth::get_session))
        .route("/api/auth/login", post(auth::login))
        .with_state(auth.clone());

    let feed_routes = Router::new()
        .route("/api/feeds/foryou", get(feed::get_for_you_feed))
        .route("/api/feeds/foryou/refresh", post(feed::refresh_for_you_feed))
        .route(
            "/api/articles/translations",
            post(feed::poll_article_translations),
        )
        .route_layer(middleware::from_fn_with_state(auth, auth::require_session))
        .with_state(state);

    auth_routes.merge(feed_routes)
}
