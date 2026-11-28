use axum::{
    Json, Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use chrono::{TimeZone, Utc};
use http_body_util::BodyExt;
use newsletter_dev_backend::{
    AppState, Article, AuthConfig, DailyDevHttpAdapter, ExternalContentPort,
    FakeExternalContentAdapter, UpstreamError, build_app, run_migrations,
};
use serde_json::{Value, json};
use sqlx::{Connection, Executor, PgConnection, PgPool, postgres::PgPoolOptions};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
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
            "newsletter_test_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0) + id as i64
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

fn sample_article(id: &str, title: &str, url: &str) -> Article {
    Article {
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
    let fake = Arc::new(FakeExternalContentAdapter::with_articles(vec![]));
    let app = build_app(AppState {
        auth: test_auth_config(),
        db: test_db.pool.clone(),
        upstream: fake,
    });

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

    let refresh_res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/feeds/foryou/refresh")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(refresh_res.status(), StatusCode::UNAUTHORIZED);

    test_db.cleanup().await;
}

#[tokio::test]
async fn login_rejects_wrong_passcode_and_issues_90_day_signed_cookie_on_valid_passcode() {
    let test_db = TestDatabase::create().await;
    let fake = Arc::new(FakeExternalContentAdapter::with_articles(vec![]));
    let app = build_app(AppState {
        auth: test_auth_config(),
        db: test_db.pool.clone(),
        upstream: fake,
    });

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
    let fake = Arc::new(FakeExternalContentAdapter::with_articles(vec![
        sample_article(
            "post-1",
            "Async Rust in Production",
            "https://blog.rust-lang.org/2026/11/async-rust",
        ),
        sample_article(
            "post-2",
            "PostgreSQL Indexing Deep Dive",
            "https://postgresql.org/articles/indexing",
        ),
    ]));
    let app = build_app(AppState {
        auth: test_auth_config(),
        db: test_db.pool.clone(),
        upstream: fake.clone(),
    });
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

    fake.set_articles(vec![sample_article(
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

    test_db.cleanup().await;
}

#[tokio::test]
async fn upstream_failure_returns_clear_italian_error_message() {
    let test_db = TestDatabase::create().await;
    let fake = Arc::new(FakeExternalContentAdapter::with_articles(vec![]));
    fake.set_error(UpstreamError::Unavailable("connection reset".to_string()));

    let app = build_app(AppState {
        auth: test_auth_config(),
        db: test_db.pool.clone(),
        upstream: fake,
    });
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
async fn daily_dev_http_adapter_parses_official_openapi_payload_and_skips_non_external_urls() {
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

    let adapter = DailyDevHttpAdapter::new(format!("http://{addr}"), "dda_test_token_123");
    let articles = adapter
        .fetch_for_you_feed()
        .await
        .expect("fetch from stub daily.dev server");

    assert_eq!(articles.len(), 1);
    assert_eq!(articles[0].id, "dd-99");
    assert_eq!(
        articles[0].url,
        "https://fasterthanli.me/articles/zero-copy"
    );
    assert_eq!(articles[0].source_name, "fasterthanli.me");
    assert_eq!(articles[0].read_time_minutes, Some(11));
    assert_eq!(articles[0].upvotes_count, 310);
    assert_eq!(articles[0].comments_count, 27);
}
