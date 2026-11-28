use crate::{
    AppState,
    upstream::{Article, TitleTranslationInput, TranslationStatus, UpstreamError, UpstreamPost},
};
use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, PgPool};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

const FOR_YOU_FEED_KEY: &str = "foryou";
const SNAPSHOT_TTL_MINUTES: i64 = 5;
const MAX_POLL_IDS: usize = 100;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedResponse {
    pub articles: Vec<Article>,
    pub fetched_at: DateTime<Utc>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslationsPollRequest {
    pub ids: Vec<String>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ArticleTranslationState {
    pub id: String,
    pub translated_title: Option<String>,
    pub translation_status: TranslationStatus,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslationsPollResponse {
    pub items: Vec<ArticleTranslationState>,
}

#[derive(FromRow)]
struct SnapshotRow {
    #[sqlx(flatten)]
    article: Article,
    snapshot_fetched_at: DateTime<Utc>,
}

struct InFlightGuard {
    set: Arc<Mutex<HashSet<(String, String)>>>,
    keys: Vec<(String, String)>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.set.lock() {
            for key in &self.keys {
                guard.remove(key);
            }
        }
    }
}

pub async fn get_for_you_feed(State(state): State<AppState>) -> Response {
    match load_fresh_snapshot(&state.db, FOR_YOU_FEED_KEY).await {
        Ok(Some(feed)) => {
            spawn_pending_translations(&state, &feed.articles);
            return (StatusCode::OK, Json(feed)).into_response();
        }
        Ok(None) => {}
        Err(err) => {
            tracing::error!(?err, "failed reading cached snapshot from PostgreSQL");
            return internal_db_error();
        }
    }

    fetch_and_persist_for_you(&state).await
}

pub async fn refresh_for_you_feed(State(state): State<AppState>) -> Response {
    fetch_and_persist_for_you(&state).await
}

pub async fn poll_article_translations(
    State(state): State<AppState>,
    Json(payload): Json<TranslationsPollRequest>,
) -> Response {
    if payload.ids.is_empty() {
        return (
            StatusCode::OK,
            Json(TranslationsPollResponse { items: vec![] }),
        )
            .into_response();
    }

    let capped_ids: Vec<String> = payload.ids.into_iter().take(MAX_POLL_IDS).collect();
    let rows: Result<Vec<ArticleTranslationState>, sqlx::Error> = sqlx::query_as(
        r#"
        select id, translated_title, translation_status
        from articles
        where id = any($1)
        order by array_position($1, id)
        "#,
    )
    .bind(&capped_ids)
    .fetch_all(&state.db)
    .await;

    match rows {
        Ok(items) => (StatusCode::OK, Json(TranslationsPollResponse { items })).into_response(),
        Err(err) => {
            tracing::error!(?err, "failed querying translation states");
            internal_db_error()
        }
    }
}

async fn fetch_and_persist_for_you(state: &AppState) -> Response {
    let posts = match state.upstream.fetch_for_you_feed().await {
        Ok(posts) => posts,
        Err(UpstreamError::Unauthorized) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({
                    "error": "Autenticazione rifiutata da daily.dev. Verifica il token configurato."
                })),
            )
                .into_response();
        }
        Err(UpstreamError::Unavailable(reason)) => {
            tracing::warn!(%reason, "upstream daily.dev unavailable");
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({
                    "error": "Impossibile recuperare le notizie da daily.dev in questo momento. Riprova tra poco."
                })),
            )
                .into_response();
        }
    };

    let now = Utc::now();
    if let Err(err) = persist_snapshot(&state.db, FOR_YOU_FEED_KEY, &posts, now).await {
        tracing::error!(?err, "failed persisting feed snapshot in PostgreSQL");
        return internal_db_error();
    }

    match load_fresh_snapshot(&state.db, FOR_YOU_FEED_KEY).await {
        Ok(Some(feed)) => {
            spawn_pending_translations(state, &feed.articles);
            (StatusCode::OK, Json(feed)).into_response()
        }
        Ok(None) => (
            StatusCode::OK,
            Json(FeedResponse {
                articles: vec![],
                fetched_at: now,
            }),
        )
            .into_response(),
        Err(err) => {
            tracing::error!(?err, "failed reloading snapshot from PostgreSQL");
            internal_db_error()
        }
    }
}

fn spawn_pending_translations(state: &AppState, articles: &[Article]) {
    let batch: Vec<TitleTranslationInput> = {
        let mut in_flight = state
            .in_flight_translations
            .lock()
            .expect("lock in-flight translations");
        articles
            .iter()
            .filter(|a| a.translation_status == TranslationStatus::Pending)
            .filter_map(|a| {
                let key = (a.id.clone(), a.title.clone());
                if in_flight.insert(key) {
                    Some(TitleTranslationInput {
                        id: a.id.clone(),
                        title: a.title.clone(),
                    })
                } else {
                    None
                }
            })
            .collect()
    };

    if batch.is_empty() {
        return;
    }

    let keys: Vec<(String, String)> = batch
        .iter()
        .map(|i| (i.id.clone(), i.title.clone()))
        .collect();
    let guard = InFlightGuard {
        set: state.in_flight_translations.clone(),
        keys,
    };
    let db = state.db.clone();
    let upstream = state.upstream.clone();

    tokio::spawn(async move {
        let _guard = guard;
        let items_snapshot = batch.clone();
        match upstream.translate_titles(batch).await {
            Ok(translations) => {
                if let Err(err) =
                    persist_batch_translations(&db, &items_snapshot, &translations).await
                {
                    tracing::warn!(?err, "failed saving batch translations in PostgreSQL");
                }
            }
            Err(err) => {
                tracing::warn!(?err, "LLM batch translation failed, degrading gracefully");
                let _ = mark_translations_failed(&db, &items_snapshot).await;
            }
        }
    });
}

async fn persist_batch_translations(
    pool: &PgPool,
    batch: &[TitleTranslationInput],
    translations: &HashMap<String, String>,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let now = Utc::now();

    for item in batch {
        match translations
            .get(&item.id)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            Some(translated) => {
                sqlx::query(
                    r#"
                    update articles
                    set translated_title = $3,
                        translation_status = 'ready',
                        updated_at = $4
                    where id = $1 and title = $2
                    "#,
                )
                .bind(&item.id)
                .bind(&item.title)
                .bind(translated)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            }
            None => {
                sqlx::query(
                    r#"
                    update articles
                    set translation_status = 'failed',
                        updated_at = $3
                    where id = $1 and title = $2 and translation_status = 'pending'
                    "#,
                )
                .bind(&item.id)
                .bind(&item.title)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            }
        }
    }

    tx.commit().await?;
    Ok(())
}

async fn mark_translations_failed(
    pool: &PgPool,
    batch: &[TitleTranslationInput],
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let now = Utc::now();

    for item in batch {
        sqlx::query(
            r#"
            update articles
            set translation_status = 'failed',
                updated_at = $3
            where id = $1 and title = $2 and translation_status = 'pending'
            "#,
        )
        .bind(&item.id)
        .bind(&item.title)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

async fn load_fresh_snapshot(
    pool: &PgPool,
    feed_key: &str,
) -> Result<Option<FeedResponse>, sqlx::Error> {
    let rows: Vec<SnapshotRow> = sqlx::query_as(
        r#"
        select
            a.id,
            a.title,
            a.translated_title,
            a.translation_status,
            a.url,
            a.source_name,
            a.source_icon_url,
            a.published_at,
            a.read_time_minutes,
            a.tags,
            a.upvotes_count,
            a.comments_count,
            fs.fetched_at as snapshot_fetched_at
        from feed_snapshots fs
        inner join articles a on a.id = fs.article_id
        where fs.feed_key = $1
        order by fs.position asc
        "#,
    )
    .bind(feed_key)
    .fetch_all(pool)
    .await?;

    let Some(first) = rows.first() else {
        return Ok(None);
    };

    let fetched_at = first.snapshot_fetched_at;
    if Utc::now() - fetched_at > Duration::minutes(SNAPSHOT_TTL_MINUTES) {
        return Ok(None);
    }

    let articles = rows.into_iter().map(|row| row.article).collect();
    Ok(Some(FeedResponse {
        articles,
        fetched_at,
    }))
}

async fn persist_snapshot(
    pool: &PgPool,
    feed_key: &str,
    posts: &[UpstreamPost],
    fetched_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;

    for post in posts {
        sqlx::query(
            r#"
            insert into articles (
                id,
                title,
                url,
                source_name,
                source_icon_url,
                published_at,
                read_time_minutes,
                tags,
                upvotes_count,
                comments_count,
                fetched_at,
                updated_at
            )
            values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $11)
            on conflict (id) do update set
                translated_title = case
                    when articles.title is distinct from excluded.title then null
                    else articles.translated_title
                end,
                translation_status = case
                    when articles.title is distinct from excluded.title then 'pending'
                    when articles.translation_status = 'failed' then 'pending'
                    else articles.translation_status
                end,
                title = excluded.title,
                url = excluded.url,
                source_name = excluded.source_name,
                source_icon_url = excluded.source_icon_url,
                published_at = excluded.published_at,
                read_time_minutes = excluded.read_time_minutes,
                tags = excluded.tags,
                upvotes_count = excluded.upvotes_count,
                comments_count = excluded.comments_count,
                updated_at = excluded.updated_at
            "#,
        )
        .bind(&post.id)
        .bind(&post.title)
        .bind(&post.url)
        .bind(&post.source_name)
        .bind(&post.source_icon_url)
        .bind(post.published_at)
        .bind(post.read_time_minutes)
        .bind(&post.tags)
        .bind(post.upvotes_count)
        .bind(post.comments_count)
        .bind(fetched_at)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query("delete from feed_snapshots where feed_key = $1")
        .bind(feed_key)
        .execute(&mut *tx)
        .await?;

    for (position, post) in posts.iter().enumerate() {
        sqlx::query(
            r#"
            insert into feed_snapshots (feed_key, position, article_id, fetched_at)
            values ($1, $2, $3, $4)
            "#,
        )
        .bind(feed_key)
        .bind(position as i32)
        .bind(&post.id)
        .bind(fetched_at)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

fn internal_db_error() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({
            "error": "Errore interno durante l'accesso ai dati."
        })),
    )
        .into_response()
}
