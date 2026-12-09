use axum::{
    Json, Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
use chrono::{TimeZone, Utc};
use http_body_util::BodyExt;
use newsletter_dev_backend::{
    AppState, AuthConfig, ExternalContentPort, FakeExternalContentAdapter, FeedPage, FeedQuery,
    FeedSource, HttpExternalContentAdapter, LlmConfig, TitleTranslationInput, UpstreamError,
    UpstreamPost, build_app, run_migrations,
};
use serde_json::{Value, json};
use sqlx::{Connection, Executor, PgConnection, PgPool, postgres::PgPoolOptions};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tower::ServiceExt;

fn test_auth_config() -> AuthConfig {
    AuthConfig {
        app_password: "passcode-segreto-2026".to_string(),
        session_secret: "chiave-di-firma-molto-lunga-per-test-hmac".to_string(),
        secure_cookie: false,
    }
}

static DB_COUNTER: AtomicUsize = AtomicUsize::new(1);

struct TestDatabase {
    pool: PgPool,
    db_name: String,
    admin_url: String,
}

impl TestDatabase {
    async fn create() -> Self {
        let admin_url = std::env::var("TEST_ADMIN_DATABASE_URL").unwrap_or_else(|_| {
            "postgres://newsletter:newsletter@localhost:5432/postgres".to_string()
        });
        let id = DB_COUNTER.fetch_add(1, Ordering::SeqCst);
        let db_name = format!(
            "newsletter_test_{}_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0),
            id
        );

        let mut admin = PgConnection::connect(&admin_url)
            .await
            .expect("connect to Postgres admin DB");
        admin
            .execute(format!("CREATE DATABASE \"{db_name}\"").as_str())
            .await
            .expect("create disposable test database");

        let base = admin_url
            .rsplit_once('/')
            .map(|(prefix, _)| prefix)
            .unwrap_or("postgres://newsletter:newsletter@localhost:5432");
        let test_db_url = format!("{base}/{db_name}");
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect(&test_db_url)
            .await
            .expect("connect to disposable test database");

        run_migrations(&pool)
            .await
            .expect("run migrations on disposable test database");

        Self {
            pool,
            db_name,
            admin_url,
        }
    }

    async fn cleanup(self) {
        self.pool.close().await;
        if let Ok(mut admin) = PgConnection::connect(&self.admin_url).await {
            let _ = admin
                .execute(
                    format!("DROP DATABASE IF EXISTS \"{}\" WITH (FORCE)", self.db_name).as_str(),
                )
                .await;
        }
    }
}

fn sample_post(id: &str, title: &str, url: &str) -> UpstreamPost {
    UpstreamPost {
        id: id.to_string(),
        title: title.to_string(),
        url: url.to_string(),
        source_name: "Rust Blog".to_string(),
        source_icon_url: Some("https://blog.rust-lang.org/favicon.ico".to_string()),
        published_at: Utc.with_ymd_and_hms(2026, 11, 28, 18, 30, 0).unwrap(),
        read_time_minutes: Some(6),
        tags: vec!["rust".to_string(), "axum".to_string()],
        upvotes_count: 142,
        comments_count: 19,
    }
}

async fn login_cookie(app: &Router) -> String {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "passcode": "passcode-segreto-2026" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    res.headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn unauthenticated_session_and_feed_requests_are_rejected() {
    let test_db = TestDatabase::create().await;
    let fake = Arc::new(FakeExternalContentAdapter::with_posts(vec![]));
    let app = build_app(AppState::new(
        test_auth_config(),
        test_db.pool.clone(),
        fake,
    ));

    let session_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(session_res.status(), StatusCode::OK);
    let session_body: Value = serde_json::from_slice(
        &session_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    assert_eq!(session_body["authenticated"], json!(false));

    let feed_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/foryou")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(feed_res.status(), StatusCode::UNAUTHORIZED);
    let feed_body: Value =
        serde_json::from_slice(&feed_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        feed_body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("Accesso"),
        "expected Italian error message, got: {feed_body}"
    );

    let poll_res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/articles/translations")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "ids": ["post-1"] }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(poll_res.status(), StatusCode::UNAUTHORIZED);

    test_db.cleanup().await;
}

#[tokio::test]
async fn login_rejects_wrong_passcode_and_issues_90_day_signed_cookie_on_valid_passcode() {
    let test_db = TestDatabase::create().await;
    let fake = Arc::new(FakeExternalContentAdapter::with_posts(vec![]));
    let app = build_app(AppState::new(
        test_auth_config(),
        test_db.pool.clone(),
        fake,
    ));

    let bad_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "passcode": "sbagliato" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_res.status(), StatusCode::UNAUTHORIZED);
    let bad_body: Value =
        serde_json::from_slice(&bad_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(bad_body["error"], json!("Passcode non valido."));

    let ok_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "passcode": "passcode-segreto-2026" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_res.status(), StatusCode::OK);

    let set_cookie = ok_res
        .headers()
        .get(header::SET_COOKIE)
        .expect("Set-Cookie header must be present")
        .to_str()
        .unwrap()
        .to_string();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("Max-Age=7776000"));
    assert!(set_cookie.contains("SameSite=Lax"));

    let cookie_pair = set_cookie.split(';').next().unwrap().to_string();

    let authed_session = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/auth/session")
                .header(header::COOKIE, &cookie_pair)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let authed_body: Value = serde_json::from_slice(
        &authed_session.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    assert_eq!(authed_body["authenticated"], json!(true));

    let tampered = format!("{cookie_pair}ff");
    let tampered_session = app
        .oneshot(
            Request::builder()
                .uri("/api/auth/session")
                .header(header::COOKIE, tampered)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let tampered_body: Value = serde_json::from_slice(
        &tampered_session.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    assert_eq!(tampered_body["authenticated"], json!(false));

    test_db.cleanup().await;
}

#[tokio::test]
async fn for_you_feed_persists_in_postgres_serves_cached_snapshot_and_updates_on_refresh() {
    let test_db = TestDatabase::create().await;
    let fake = Arc::new(FakeExternalContentAdapter::with_posts(vec![
        sample_post(
            "post-1",
            "Async Rust in Production",
            "https://blog.rust-lang.org/2026/11/async-rust",
        ),
        sample_post(
            "post-2",
            "PostgreSQL Indexing Deep Dive",
            "https://postgresql.org/articles/indexing",
        ),
    ]));
    let app = build_app(AppState::new(
        test_auth_config(),
        test_db.pool.clone(),
        fake.clone(),
    ));
    let cookie = login_cookie(&app).await;

    let first_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/foryou")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(first_res.status(), StatusCode::OK);
    let first_body: Value = serde_json::from_slice(
        &first_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    let items = first_body["articles"].as_array().expect("articles array");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], json!("post-1"));
    assert_eq!(items[0]["title"], json!("Async Rust in Production"));
    assert_eq!(
        items[0]["url"],
        json!("https://blog.rust-lang.org/2026/11/async-rust")
    );
    assert_eq!(items[0]["sourceName"], json!("Rust Blog"));
    assert_eq!(items[0]["readTimeMinutes"], json!(6));
    assert_eq!(items[0]["tags"], json!(["rust", "axum"]));
    assert_eq!(items[0]["upvotesCount"], json!(142));
    assert_eq!(items[0]["commentsCount"], json!(19));

    fake.set_posts(vec![sample_post(
        "post-3",
        "Vue 3 Composition Patterns",
        "https://vuejs.org/blog/composition-patterns",
    )]);
    let cached_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/foryou")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cached_res.status(), StatusCode::OK);
    let cached_body: Value = serde_json::from_slice(
        &cached_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    assert_eq!(cached_body["articles"].as_array().unwrap().len(), 2);
    assert_eq!(cached_body["articles"][0]["id"], json!("post-1"));

    let refresh_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/feeds/foryou/refresh")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(refresh_res.status(), StatusCode::OK);
    let refresh_body: Value = serde_json::from_slice(
        &refresh_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    let refreshed_items = refresh_body["articles"].as_array().unwrap();
    assert_eq!(refreshed_items.len(), 1);
    assert_eq!(refreshed_items[0]["id"], json!("post-3"));
    assert_eq!(
        refreshed_items[0]["title"],
        json!("Vue 3 Composition Patterns")
    );

    tokio::time::sleep(Duration::from_millis(50)).await;
    test_db.cleanup().await;
}

#[tokio::test]
async fn upstream_failure_returns_clear_italian_error_message() {
    let test_db = TestDatabase::create().await;
    let fake = Arc::new(FakeExternalContentAdapter::with_posts(vec![]));
    fake.set_error(UpstreamError::Unavailable("connection reset".to_string()));

    let app = build_app(AppState::new(
        test_auth_config(),
        test_db.pool.clone(),
        fake,
    ));
    let cookie = login_cookie(&app).await;

    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/feeds/foryou")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_GATEWAY);
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("daily.dev"),
        "expected clear Italian upstream error message, got: {body}"
    );

    test_db.cleanup().await;
}

#[tokio::test]
async fn http_adapter_parses_official_openapi_payload_and_skips_non_external_urls() {
    let upstream_server = Router::new().route(
        "/feeds/foryou",
        get(|headers: HeaderMap| async move {
            let auth = headers
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            if auth != "Bearer dda_test_token_123" {
                return (StatusCode::UNAUTHORIZED, Json(json!({}))).into_response();
            }
            (
                StatusCode::OK,
                Json(json!({
                    "data": [
                        {
                            "id": "dd-99",
                            "title": "Zero-Copy Deserialization in Rust",
                            "url": "https://fasterthanli.me/articles/zero-copy",
                            "commentsPermalink": "https://app.daily.dev/posts/dd-99",
                            "publishedAt": "2026-11-28T10:15:00.000Z",
                            "createdAt": "2026-11-28T10:20:00.000Z",
                            "source": {
                                "id": "src-1",
                                "name": "fasterthanli.me",
                                "handle": "fasterthanlime",
                                "image": "https://fasterthanli.me/icon.png"
                            },
                            "tags": ["rust", "performance"],
                            "readTime": 11,
                            "numUpvotes": 310,
                            "numComments": 27
                        },
                        {
                            "id": "dd-internal",
                            "title": "Internal Discussion Thread",
                            "url": "https://app.daily.dev/posts/dd-internal",
                            "createdAt": "2026-11-28T10:20:00.000Z",
                            "tags": [],
                            "numUpvotes": 5,
                            "numComments": 2
                        }
                    ]
                })),
            )
                .into_response()
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, upstream_server).await.unwrap();
    });

    let adapter = HttpExternalContentAdapter::new(format!("http://{addr}"), "dda_test_token_123");
    let page = adapter
        .fetch_feed(FeedQuery {
            source: FeedSource::ForYou,
            cursor: None,
        })
        .await
        .expect("fetch from stub daily.dev server");
    let posts = page.posts;

    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].id, "dd-99");
    assert_eq!(posts[0].url, "https://fasterthanli.me/articles/zero-copy");
    assert_eq!(posts[0].source_name, "fasterthanli.me");
    assert_eq!(posts[0].read_time_minutes, Some(11));
    assert_eq!(posts[0].upvotes_count, 310);
    assert_eq!(posts[0].comments_count, 27);
}

#[tokio::test]
async fn two_phase_translation_returns_immediately_skips_cached_ids_and_degrades_gracefully() {
    let test_db = TestDatabase::create().await;
    let fake = Arc::new(FakeExternalContentAdapter::with_posts(vec![
        sample_post(
            "post-1",
            "Understanding SSR Hydration and Deadlock Prevention",
            "https://example.com/ssr-hydration",
        ),
        sample_post(
            "post-2",
            "Zero-Copy Parsing in Rust",
            "https://example.com/zero-copy",
        ),
    ]));
    fake.set_translation_delay(Duration::from_millis(220));
    fake.set_translations(HashMap::from([
        (
            "post-1".to_string(),
            "Comprendere la hydration SSR e prevenire i deadlock".to_string(),
        ),
        (
            "post-2".to_string(),
            "Parsing zero-copy in Rust".to_string(),
        ),
    ]));

    let app = build_app(AppState::new(
        test_auth_config(),
        test_db.pool.clone(),
        fake.clone(),
    ));
    let cookie = login_cookie(&app).await;

    // Phase 1: GET /api/feeds/foryou responds immediately without waiting for the 220ms LLM
    let started = Instant::now();
    let initial_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/foryou")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let elapsed = started.elapsed();
    assert_eq!(initial_res.status(), StatusCode::OK);
    assert!(
        elapsed < Duration::from_millis(160),
        "feed response blocked on LLM ({elapsed:?})"
    );

    let initial_body: Value = serde_json::from_slice(
        &initial_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    let initial_articles = initial_body["articles"].as_array().unwrap();
    assert_eq!(initial_articles[0]["translationStatus"], json!("pending"));
    assert_eq!(initial_articles[0]["translatedTitle"], Value::Null);

    // Phase 2: Wait for batch translation to finish, then poll /api/articles/translations
    tokio::time::sleep(Duration::from_millis(280)).await;
    assert_eq!(fake.take_translated_ids(), vec!["post-1", "post-2"]);

    let poll_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/articles/translations")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({ "ids": ["post-1", "post-2"] }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(poll_res.status(), StatusCode::OK);
    let poll_body: Value = serde_json::from_slice(
        &poll_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    let polled = poll_body["items"].as_array().unwrap();
    assert_eq!(polled.len(), 2);
    assert_eq!(polled[0]["translationStatus"], json!("ready"));
    assert_eq!(
        polled[0]["translatedTitle"],
        json!("Comprendere la hydration SSR e prevenire i deadlock")
    );

    // Reloading the cached feed invokes the LLM 0 times
    let cached_reload = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/foryou")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cached_reload.status(), StatusCode::OK);
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(
        fake.take_translated_ids().is_empty(),
        "cached articles must never re-invoke the LLM provider"
    );

    // Mixed feed + graceful degradation:
    // Refresh with [post-1 (already cached!) + post-3 (new!)] while LLM fails
    fake.set_translation_delay(Duration::from_millis(20));
    fake.set_translation_error(UpstreamError::Unavailable("llm timeout".to_string()));
    fake.set_posts(vec![
        sample_post(
            "post-1",
            "Understanding SSR Hydration and Deadlock Prevention",
            "https://example.com/ssr-hydration",
        ),
        sample_post(
            "post-3",
            "New Untranslated Article",
            "https://example.com/new-article",
        ),
    ]);

    let refresh_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/feeds/foryou/refresh")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(refresh_res.status(), StatusCode::OK);
    let refresh_body: Value = serde_json::from_slice(
        &refresh_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    let refreshed = refresh_body["articles"].as_array().unwrap();
    assert_eq!(refreshed[0]["id"], json!("post-1"));
    assert_eq!(refreshed[0]["translationStatus"], json!("ready"));
    assert_eq!(
        refreshed[0]["translatedTitle"],
        json!("Comprendere la hydration SSR e prevenire i deadlock")
    );
    assert_eq!(refreshed[1]["id"], json!("post-3"));
    assert_eq!(refreshed[1]["translationStatus"], json!("pending"));

    tokio::time::sleep(Duration::from_millis(80)).await;
    // Only post-3 was sent to the LLM; cached post-1 was completely skipped!
    assert_eq!(fake.take_translated_ids(), vec!["post-3"]);

    let degraded_res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/articles/translations")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "ids": ["post-1", "post-3"] }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let degraded_body: Value = serde_json::from_slice(
        &degraded_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    let degraded_items = degraded_body["items"].as_array().unwrap();
    assert_eq!(degraded_items[0]["translationStatus"], json!("ready"));
    assert_eq!(degraded_items[1]["translationStatus"], json!("failed"));
    assert_eq!(degraded_items[1]["translatedTitle"], Value::Null);

    test_db.cleanup().await;
}

async fn get_text(app: &Router, uri: &str) -> (StatusCode, String, String) {
    let res = app
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let content_type = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let body = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec())
        .unwrap();
    (status, content_type, body)
}

#[tokio::test]
async fn production_router_serves_vue_bundle_with_spa_fallback_and_healthcheck() {
    let test_db = TestDatabase::create().await;
    let static_dir = std::env::temp_dir().join(format!(
        "nd-static-{}-{}",
        std::process::id(),
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    std::fs::create_dir_all(static_dir.join("assets")).unwrap();
    std::fs::write(
        static_dir.join("index.html"),
        "<!doctype html><div id=\"app\"></div>",
    )
    .unwrap();
    std::fs::write(static_dir.join("assets/app.js"), "console.log('rassegna')").unwrap();

    let fake = Arc::new(FakeExternalContentAdapter::with_posts(vec![]));
    let app = build_app(
        AppState::new(test_auth_config(), test_db.pool.clone(), fake)
            .with_static_dir(static_dir.clone()),
    );

    let (status, content_type, body) = get_text(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.starts_with("text/html"), "{content_type}");
    assert!(body.contains("id=\"app\""));

    let (status, content_type, body) = get_text(&app, "/assets/app.js").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.contains("javascript"), "{content_type}");
    assert!(body.contains("rassegna"));

    // Client-side navigation paths fall back to the SPA shell
    let (status, _, body) = get_text(&app, "/per-te").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("id=\"app\""));

    // Unknown API paths (including trailing slash) stay JSON 404s instead of returning the SPA shell
    let (status, _, body) = get_text(&app, "/api/non-esiste").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("Risorsa non trovata"), "{body}");

    let (status, _, body) = get_text(&app, "/api/").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("Risorsa non trovata"), "{body}");

    let (status, _, body) = get_text(&app, "/api/health").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "ok");

    let _ = std::fs::remove_dir_all(&static_dir);
    test_db.cleanup().await;
}

#[tokio::test]
async fn litellm_proxy_adapter_translates_batch_and_preserves_technical_jargon_prompt() {
    let llm_server = Router::new().route(
        "/v1/chat/completions",
        post(|headers: HeaderMap, Json(payload): Json<Value>| async move {
            let auth = headers
                .get(header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            if auth != "Bearer sk-litellm-local-dev" {
                return (StatusCode::UNAUTHORIZED, Json(json!({}))).into_response();
            }
            assert_eq!(payload["model"], json!("translator"));
            let sys_prompt = payload["messages"][0]["content"]
                .as_str()
                .unwrap_or_default();
            assert!(
                sys_prompt.contains("hydration") && sys_prompt.contains("deadlock"),
                "system prompt must instruct keeping technical jargon invariant: {sys_prompt}"
            );

            (
                StatusCode::OK,
                Json(json!({
                    "choices": [
                        {
                            "message": {
                                "content": "```json\n{\"translations\":[{\"id\":\"a1\",\"translatedTitle\":\" Evitare i deadlock nei hook di React con SSR \"}]}\n```"
                            }
                        }
                    ]
                })),
            )
                .into_response()
        }),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, llm_server).await.unwrap();
    });

    let adapter = HttpExternalContentAdapter::with_llm(
        "http://127.0.0.1:9",
        "dda_unused",
        Some(LlmConfig {
            base_url: format!("http://{addr}/v1"),
            api_key: "sk-litellm-local-dev".to_string(),
            model: "translator".to_string(),
        }),
    );

    let result = adapter
        .translate_titles(vec![TitleTranslationInput {
            id: "a1".to_string(),
            title: "Avoiding Deadlocks in React Hooks with SSR".to_string(),
        }])
        .await
        .expect("translate batch via OpenAI-compatible stub");

    assert_eq!(
        result.get("a1").map(String::as_str),
        Some("Evitare i deadlock nei hook di React con SSR")
    );
}

#[tokio::test]
async fn feeds_popular_discussed_tag_search_and_cursor_pagination_share_translation_cache() {
    let test_db = TestDatabase::create().await;
    let fake = Arc::new(FakeExternalContentAdapter::with_posts(vec![]));
    fake.set_pages(HashMap::from([
        (
            "foryou".to_string(),
            FeedPage {
                posts: vec![sample_post(
                    "p-shared",
                    "Async Rust without Deadlocks",
                    "https://example.com/async-rust",
                )],
                next_cursor: Some("cur-2".to_string()),
            },
        ),
        (
            "foryou@cur-2".to_string(),
            FeedPage {
                posts: vec![sample_post(
                    "p-page2",
                    "Understanding Zero-Copy Buffers",
                    "https://example.com/zero-copy",
                )],
                next_cursor: None,
            },
        ),
        (
            "popular".to_string(),
            FeedPage {
                posts: vec![sample_post(
                    "p-shared",
                    "Async Rust without Deadlocks",
                    "https://example.com/async-rust",
                )],
                next_cursor: Some("pop-cur-2".to_string()),
            },
        ),
        (
            "popular@pop-cur-2".to_string(),
            FeedPage {
                posts: vec![sample_post(
                    "p-pop2",
                    "Linux io_uring in Practice",
                    "https://example.com/io-uring",
                )],
                next_cursor: None,
            },
        ),
        (
            "discussed".to_string(),
            FeedPage {
                posts: vec![sample_post(
                    "p-disc",
                    "Why PostgreSQL Wins in 2026",
                    "https://example.com/pg-2026",
                )],
                next_cursor: None,
            },
        ),
        (
            "tag:rust".to_string(),
            FeedPage {
                posts: vec![sample_post(
                    "p-shared",
                    "Async Rust without Deadlocks",
                    "https://example.com/async-rust",
                )],
                next_cursor: None,
            },
        ),
        (
            "search:vacuum".to_string(),
            FeedPage {
                posts: vec![sample_post(
                    "p-search",
                    "PostgreSQL Vacuum Internals",
                    "https://example.com/pg-vacuum",
                )],
                next_cursor: None,
            },
        ),
    ]));
    fake.set_translations(HashMap::from([
        (
            "p-shared".to_string(),
            "Rust asincrono senza deadlock".to_string(),
        ),
        (
            "p-page2".to_string(),
            "Comprendere i buffer zero-copy".to_string(),
        ),
        (
            "p-disc".to_string(),
            "Perché PostgreSQL vince nel 2026".to_string(),
        ),
        (
            "p-search".to_string(),
            "Funzionamento interno del vacuum in PostgreSQL".to_string(),
        ),
    ]));

    let app = build_app(AppState::new(
        test_auth_config(),
        test_db.pool.clone(),
        fake.clone(),
    ));
    let cookie = login_cookie(&app).await;

    // 1. First page of Per te exposes nextCursor and translates p-shared
    let fy_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/foryou")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fy_res.status(), StatusCode::OK);
    let fy_body: Value =
        serde_json::from_slice(&fy_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(fy_body["nextCursor"], json!("cur-2"));

    // Cached reload of Per te preserves nextCursor
    tokio::time::sleep(Duration::from_millis(60)).await;
    let _ = fake.take_translated_ids();
    let fy_cached = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/foryou")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let fy_cached_body: Value = serde_json::from_slice(
        &fy_cached.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    assert_eq!(fy_cached_body["nextCursor"], json!("cur-2"));
    assert_eq!(
        fy_cached_body["articles"][0]["translatedTitle"],
        json!("Rust asincrono senza deadlock")
    );

    // 2. Cursor page 2 loads p-page2 with nextCursor = null
    let p2_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/foryou?cursor=cur-2")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(p2_res.status(), StatusCode::OK);
    let p2_body: Value =
        serde_json::from_slice(&p2_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(p2_body["articles"][0]["id"], json!("p-page2"));
    assert_eq!(p2_body["nextCursor"], Value::Null);
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(fake.take_translated_ids(), vec!["p-page2"]);

    // 3. Popolari and Tag "rust" immediately reuse cached translation of p-shared without calling LLM
    for uri in ["/api/feeds/popular", "/api/feeds/tag/rust"] {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "failed for {uri}");
        let body: Value =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(body["articles"][0]["translationStatus"], json!("ready"));
        assert_eq!(
            body["articles"][0]["translatedTitle"],
            json!("Rust asincrono senza deadlock")
        );
    }
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(
        fake.take_translated_ids().is_empty(),
        "shared cached article in popular/tag must not re-invoke LLM"
    );

    // Cursor pagination & explicit POST refresh also work on non-foryou views
    let pop_p2 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/popular?cursor=pop-cur-2")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pop_p2.status(), StatusCode::OK);
    let pop_p2_body: Value =
        serde_json::from_slice(&pop_p2.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(pop_p2_body["articles"][0]["id"], json!("p-pop2"));

    for refresh_uri in [
        "/api/feeds/popular/refresh",
        "/api/feeds/discussed/refresh",
        "/api/feeds/tag/rust/refresh",
        "/api/search/posts/refresh?q=vacuum",
    ] {
        let r = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(refresh_uri)
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK, "refresh failed on {refresh_uri}");
    }

    // 4. Discussed and Search work and enqueue translations for new items
    let disc_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/discussed")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(disc_res.status(), StatusCode::OK);

    let search_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/search/posts?q=vacuum")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(search_res.status(), StatusCode::OK);
    let search_body: Value = serde_json::from_slice(
        &search_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    assert_eq!(search_body["articles"][0]["id"], json!("p-search"));

    // Empty search returns empty list cleanly
    let empty_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/search/posts?q=inesistente")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(empty_res.status(), StatusCode::OK);
    let empty_body: Value = serde_json::from_slice(
        &empty_res.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    assert_eq!(empty_body["articles"], json!([]));

    // Unknown feed kind -> 404
    let invalid_res = app
        .oneshot(
            Request::builder()
                .uri("/api/feeds/sconosciuto")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invalid_res.status(), StatusCode::NOT_FOUND);

    tokio::time::sleep(Duration::from_millis(60)).await;
    test_db.cleanup().await;
}

#[tokio::test]
async fn http_adapter_requests_popular_discussed_tag_search_and_cursor_endpoints() {
    let stub = Router::new().fallback(|req: Request<Body>| async move {
        let path_and_query = req
            .uri()
            .path_and_query()
            .map(|pq| pq.as_str().to_string())
            .unwrap_or_default();
        (
            StatusCode::OK,
            Json(json!({
                "data": [
                    {
                        "id": path_and_query,
                        "title": "Stub Title",
                        "url": "https://example.com/article",
                        "createdAt": "2026-11-29T10:00:00.000Z",
                        "tags": ["rust"],
                        "numUpvotes": 10,
                        "numComments": 1
                    }
                ],
                "pagination": {
                    "hasNextPage": true,
                    "cursor": "next-cur-99"
                }
            })),
        )
            .into_response()
    });

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, stub).await.unwrap();
    });

    let adapter = HttpExternalContentAdapter::new(format!("http://{addr}/public/v1"), "dda_tok");

    let cases = [
        (
            FeedQuery {
                source: FeedSource::Popular,
                cursor: Some("c1".into()),
            },
            "/public/v1/feeds/popular?limit=24&cursor=c1",
        ),
        (
            FeedQuery {
                source: FeedSource::Discussed,
                cursor: None,
            },
            "/public/v1/feeds/discussed?limit=24",
        ),
        (
            FeedQuery {
                source: FeedSource::Tag("c#".into()),
                cursor: None,
            },
            "/public/v1/feeds/tag/c%23?limit=24",
        ),
        (
            FeedQuery {
                source: FeedSource::Search("zero copy".into()),
                cursor: Some("c2".into()),
            },
            "/public/v1/search/posts?q=zero+copy&limit=24&cursor=c2",
        ),
    ];

    for (query, expected_uri) in cases {
        let page = adapter.fetch_feed(query).await.unwrap();
        assert_eq!(page.posts[0].id, expected_uri);
        assert_eq!(page.next_cursor.as_deref(), Some("next-cur-99"));
    }
}

#[tokio::test]
async fn article_detail_translates_tldr_uses_fallback_synthesizes_comments_caches_and_retries() {
    let test_db = TestDatabase::create().await;
    let fake = Arc::new(FakeExternalContentAdapter::with_posts(vec![
        sample_post(
            "det-tldr",
            "Async Rust Cancellation Safety",
            "https://example.com/cancellation",
        ),
        sample_post(
            "det-fallback",
            "Minimal CSS Architecture",
            "https://example.com/minimal-css",
        ),
    ]));
    fake.set_translations(HashMap::from([
        (
            "det-tldr".to_string(),
            "Sicurezza alla cancellazione in Rust asincrono".to_string(),
        ),
        (
            "det-fallback".to_string(),
            "Architettura CSS minimale".to_string(),
        ),
    ]));
    fake.set_post_detail(
        "det-tldr",
        newsletter_dev_backend::UpstreamPostDetail {
            summary: Some("Explains select! pitfalls and how to design cancel-safe futures.".into()),
            comments_permalink: Some("https://app.daily.dev/posts/det-tldr".into()),
            comments: vec!["Great explanation of tokio::select! pitfalls.".into()],
        },
    );
    fake.set_post_detail(
        "det-fallback",
        newsletter_dev_backend::UpstreamPostDetail {
            summary: None,
            comments_permalink: Some("https://app.daily.dev/posts/det-fallback".into()),
            comments: vec![],
        },
    );
    fake.set_extracted_text(
        "https://example.com/minimal-css",
        "Native CSS custom properties eliminate most utility frameworks.",
    );

    let app = build_app(AppState::new(
        test_auth_config(),
        test_db.pool.clone(),
        fake.clone(),
    ));
    let cookie = login_cookie(&app).await;

    // Seed articles via feed first
    let feed_res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/feeds/foryou")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(feed_res.status(), StatusCode::OK);

    // 1. Detail with daily.dev TL;DR + comments
    let d1 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/articles/det-tldr/detail")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(d1.status(), StatusCode::OK);
    let d1_body: Value =
        serde_json::from_slice(&d1.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(d1_body["detailStatus"], json!("ready"));
    assert_eq!(d1_body["summarySource"], json!("daily_dev"));
    assert_eq!(
        d1_body["commentsPermalink"],
        json!("https://app.daily.dev/posts/det-tldr")
    );
    assert!(
        d1_body["translatedSummary"]
            .as_str()
            .unwrap_or_default()
            .contains("[IT]"),
        "expected Italian summary: {d1_body}"
    );
    assert!(
        d1_body["communitySummary"].as_str().is_some(),
        "expected community summary when comments exist: {d1_body}"
    );
    assert_eq!(fake.take_summarized_detail_ids(), vec!["det-tldr"]);

    // Second open serves from PostgreSQL cache without invoking LLM again
    let d1_cached = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/articles/det-tldr/detail")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(d1_cached.status(), StatusCode::OK);
    assert!(
        fake.take_summarized_detail_ids().is_empty(),
        "cached reading detail must not re-invoke LLM"
    );

    // 2. Detail without daily.dev TL;DR triggers article_fallback and hides communitySummary when no comments
    let d2 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/articles/det-fallback/detail")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(d2.status(), StatusCode::OK);
    let d2_body: Value =
        serde_json::from_slice(&d2.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(d2_body["detailStatus"], json!("ready"));
    assert_eq!(d2_body["summarySource"], json!("article_fallback"));
    assert_eq!(d2_body["communitySummary"], Value::Null);
    assert!(
        d2_body["originalSummary"]
            .as_str()
            .unwrap_or_default()
            .contains("Native CSS custom properties")
    );

    // 3. LLM failure degrades gracefully to originalSummary + detailStatus = "failed", then retry recovers
    fake.set_detail_llm_error(UpstreamError::Unavailable("llm down".into()));
    let retry_fail = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/articles/det-tldr/detail/retry")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(retry_fail.status(), StatusCode::OK);
    let fail_body: Value = serde_json::from_slice(
        &retry_fail.into_body().collect().await.unwrap().to_bytes(),
    )
    .unwrap();
    assert_eq!(fail_body["detailStatus"], json!("failed"));
    assert!(fail_body["originalSummary"].as_str().is_some());

    fake.clear_detail_llm_error();
    let retry_ok = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/articles/det-tldr/detail/retry")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(retry_ok.status(), StatusCode::OK);
    let ok_body: Value =
        serde_json::from_slice(&retry_ok.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(ok_body["detailStatus"], json!("ready"));
    assert!(ok_body["translatedSummary"].as_str().is_some());

    tokio::time::sleep(Duration::from_millis(50)).await;
    test_db.cleanup().await;
}
