use crate::{
    AppState,
    upstream::{
        Article, DetailStatus, FeedQuery, FeedSource, ReadingDetailLlmInput, SummarySource,
        TitleTranslationInput, TranslationStatus, UpstreamError, UpstreamPost,
    },
};
use axum::{
    Json,
    extract::{Path, Query, State},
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

const SNAPSHOT_TTL_MINUTES: i64 = 5;
const MAX_POLL_IDS: usize = 100;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedResponse {
    pub articles: Vec<Article>,
    pub next_cursor: Option<String>,
    pub fetched_at: DateTime<Utc>,
}

#[derive(Deserialize, Default)]
pub struct CursorParams {
    pub cursor: Option<String>,
}

#[derive(Deserialize)]
pub struct SearchParams {
    pub q: Option<String>,
    pub cursor: Option<String>,
}

#[derive(Deserialize)]
pub struct SearchQueryOnly {
    pub q: Option<String>,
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
struct SnapshotMetaRow {
    next_cursor: Option<String>,
    fetched_at: DateTime<Utc>,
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

pub async fn get_for_you_feed(
    State(state): State<AppState>,
    Query(params): Query<CursorParams>,
) -> Response {
    serve_feed(&state, FeedSource::ForYou, params.cursor, false).await
}

pub async fn refresh_for_you_feed(State(state): State<AppState>) -> Response {
    serve_feed(&state, FeedSource::ForYou, None, true).await
}

pub async fn get_popular_feed(
    State(state): State<AppState>,
    Query(params): Query<CursorParams>,
) -> Response {
    serve_feed(&state, FeedSource::Popular, params.cursor, false).await
}

pub async fn refresh_popular_feed(State(state): State<AppState>) -> Response {
    serve_feed(&state, FeedSource::Popular, None, true).await
}

pub async fn get_discussed_feed(
    State(state): State<AppState>,
    Query(params): Query<CursorParams>,
) -> Response {
    serve_feed(&state, FeedSource::Discussed, params.cursor, false).await
}

pub async fn refresh_discussed_feed(State(state): State<AppState>) -> Response {
    serve_feed(&state, FeedSource::Discussed, None, true).await
}

fn parse_tag_source(raw: &str) -> Result<FeedSource, &'static str> {
    let clean = raw.trim();
    if clean.is_empty() {
        return Err("Specifica un tag valido.");
    }
    Ok(FeedSource::Tag(clean.to_string()))
}

fn parse_search_source(raw: Option<String>) -> Result<FeedSource, &'static str> {
    let clean = raw.unwrap_or_default().trim().to_string();
    if clean.is_empty() {
        return Err("Inserisci una parola chiave per la ricerca.");
    }
    Ok(FeedSource::Search(clean))
}

pub async fn get_tag_feed(
    State(state): State<AppState>,
    Path(tag): Path<String>,
    Query(params): Query<CursorParams>,
) -> Response {
    match parse_tag_source(&tag) {
        Ok(source) => serve_feed(&state, source, params.cursor, false).await,
        Err(msg) => bad_request(msg),
    }
}

pub async fn refresh_tag_feed(State(state): State<AppState>, Path(tag): Path<String>) -> Response {
    match parse_tag_source(&tag) {
        Ok(source) => serve_feed(&state, source, None, true).await,
        Err(msg) => bad_request(msg),
    }
}

pub async fn search_posts(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Response {
    match parse_search_source(params.q) {
        Ok(source) => serve_feed(&state, source, params.cursor, false).await,
        Err(msg) => bad_request(msg),
    }
}

pub async fn refresh_search_posts(
    State(state): State<AppState>,
    Query(params): Query<SearchQueryOnly>,
) -> Response {
    match parse_search_source(params.q) {
        Ok(source) => serve_feed(&state, source, None, true).await,
        Err(msg) => bad_request(msg),
    }
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ArticleDetailResponse {
    pub id: String,
    pub title: String,
    pub translated_title: Option<String>,
    pub translation_status: TranslationStatus,
    pub url: String,
    pub comments_permalink: Option<String>,
    pub source_name: String,
    pub source_icon_url: Option<String>,
    pub published_at: DateTime<Utc>,
    pub read_time_minutes: Option<i32>,
    pub tags: Vec<String>,
    pub upvotes_count: i32,
    pub comments_count: i32,
    pub original_summary: Option<String>,
    pub summary_source: Option<SummarySource>,
    pub translated_summary: Option<String>,
    pub community_summary: Option<String>,
    pub detail_status: DetailStatus,
}

pub async fn get_article_detail(
    State(state): State<AppState>,
    Path(article_id): Path<String>,
) -> Response {
    load_or_generate_detail(&state, &article_id, false).await
}

pub async fn retry_article_detail(
    State(state): State<AppState>,
    Path(article_id): Path<String>,
) -> Response {
    load_or_generate_detail(&state, &article_id, true).await
}

async fn fetch_article_detail_row(
    pool: &PgPool,
    article_id: &str,
) -> Result<Option<ArticleDetailResponse>, sqlx::Error> {
    sqlx::query_as(
        r#"
        select
            id,
            title,
            translated_title,
            translation_status,
            url,
            comments_permalink,
            source_name,
            source_icon_url,
            published_at,
            read_time_minutes,
            tags,
            upvotes_count,
            comments_count,
            original_summary,
            summary_source,
            translated_summary,
            community_summary,
            detail_status
        from articles
        where id = $1
        "#,
    )
    .bind(article_id)
    .fetch_optional(pool)
    .await
}

async fn load_or_generate_detail(
    state: &AppState,
    article_id: &str,
    force_retry: bool,
) -> Response {
    let existing = match fetch_article_detail_row(&state.db, article_id).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "Notizia non trovata." })),
            )
                .into_response();
        }
        Err(err) => {
            tracing::error!(?err, "failed loading article detail from PostgreSQL");
            return internal_db_error();
        }
    };

    if !force_retry && existing.detail_status == DetailStatus::Ready {
        return (StatusCode::OK, Json(existing)).into_response();
    }

    let upstream_detail = state.upstream.fetch_post_detail(article_id).await.ok();
    let comments_permalink = upstream_detail
        .as_ref()
        .and_then(|d| d.comments_permalink.clone())
        .or(existing.comments_permalink.clone());
    let comments = upstream_detail
        .as_ref()
        .map(|d| d.comments.clone())
        .unwrap_or_default();

    let (original_summary, summary_source) = match upstream_detail
        .as_ref()
        .and_then(|d| d.summary.clone())
        .filter(|s| !s.trim().is_empty())
    {
        Some(tldr) => (Some(tldr), Some(SummarySource::DailyDev)),
        None => {
            if let Some(prev) = existing.original_summary.clone().filter(|s| !s.is_empty()) {
                (Some(prev), existing.summary_source)
            } else {
                match state.upstream.extract_article_text(&existing.url).await {
                    Ok(extracted) => (Some(extracted), Some(SummarySource::ArticleFallback)),
                    Err(err) => {
                        tracing::warn!(?err, "fallback article text extraction failed");
                        (None, None)
                    }
                }
            }
        }
    };

    let Some(source_text) = original_summary.clone() else {
        let _ = sqlx::query(
            r#"
            update articles
            set comments_permalink = coalesce($2, comments_permalink),
                detail_status = 'failed',
                updated_at = now()
            where id = $1
            "#,
        )
        .bind(article_id)
        .bind(&comments_permalink)
        .execute(&state.db)
        .await;

        return match fetch_article_detail_row(&state.db, article_id).await {
            Ok(Some(row)) => (StatusCode::OK, Json(row)).into_response(),
            _ => internal_db_error(),
        };
    };

    let llm_result = state
        .upstream
        .summarize_reading_detail(ReadingDetailLlmInput {
            id: existing.id.clone(),
            title: existing.title.clone(),
            source_text,
            comments,
        })
        .await;

    let save_res = match llm_result {
        Ok(out) => {
            sqlx::query(
                r#"
                update articles
                set comments_permalink = coalesce($2, comments_permalink),
                    original_summary = $3,
                    summary_source = $4,
                    translated_summary = $5,
                    community_summary = $6,
                    translated_title = coalesce(translated_title, $7),
                    translation_status = case
                        when translated_title is null and $7 is not null then 'ready'
                        else translation_status
                    end,
                    detail_status = 'ready',
                    updated_at = now()
                where id = $1
                "#,
            )
            .bind(article_id)
            .bind(&comments_permalink)
            .bind(&original_summary)
            .bind(summary_source)
            .bind(&out.translated_summary)
            .bind(&out.community_summary)
            .bind(&out.translated_title)
            .execute(&state.db)
            .await
        }
        Err(err) => {
            tracing::warn!(?err, "LLM detail summarization failed, degrading gracefully");
            sqlx::query(
                r#"
                update articles
                set comments_permalink = coalesce($2, comments_permalink),
                    original_summary = $3,
                    summary_source = $4,
                    detail_status = 'failed',
                    updated_at = now()
                where id = $1
                "#,
            )
            .bind(article_id)
            .bind(&comments_permalink)
            .bind(&original_summary)
            .bind(summary_source)
            .execute(&state.db)
            .await
        }
    };

    if let Err(err) = save_res {
        tracing::error!(?err, "failed persisting article detail in PostgreSQL");
        return internal_db_error();
    }

    match fetch_article_detail_row(&state.db, article_id).await {
        Ok(Some(row)) => (StatusCode::OK, Json(row)).into_response(),
        _ => internal_db_error(),
    }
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

async fn serve_feed(
    state: &AppState,
    source: FeedSource,
    cursor: Option<String>,
    force_refresh: bool,
) -> Response {
    let clean_cursor = cursor
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty());
    let feed_key = source.cache_key();

    if clean_cursor.is_none() && !force_refresh {
        match load_fresh_snapshot(&state.db, &feed_key).await {
            Ok(Some(feed)) => {
                spawn_pending_translations(state, &feed.articles);
                return (StatusCode::OK, Json(feed)).into_response();
            }
            Ok(None) => {}
            Err(err) => {
                tracing::error!(?err, "failed reading cached snapshot from PostgreSQL");
                return internal_db_error();
            }
        }
    }

    let page = match state
        .upstream
        .fetch_feed(FeedQuery {
            source,
            cursor: clean_cursor.clone(),
        })
        .await
    {
        Ok(page) => page,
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
    let persisted = if clean_cursor.is_none() {
        persist_first_page_snapshot(
            &state.db,
            &feed_key,
            &page.posts,
            page.next_cursor.as_deref(),
            now,
        )
        .await
    } else {
        persist_cursor_page_articles(&state.db, &page.posts, page.next_cursor, now).await
    };

    match persisted {
        Ok(feed) => {
            spawn_pending_translations(state, &feed.articles);
            (StatusCode::OK, Json(feed)).into_response()
        }
        Err(err) => {
            tracing::error!(?err, "failed persisting feed articles in PostgreSQL");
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
    let meta: Option<SnapshotMetaRow> = sqlx::query_as(
        r#"
        select next_cursor, fetched_at
        from feed_snapshot_meta
        where feed_key = $1
        "#,
    )
    .bind(feed_key)
    .fetch_optional(pool)
    .await?;

    let Some(meta) = meta else {
        return Ok(None);
    };

    if Utc::now() - meta.fetched_at > Duration::minutes(SNAPSHOT_TTL_MINUTES) {
        return Ok(None);
    }

    let articles: Vec<Article> = sqlx::query_as(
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
            a.comments_count
        from feed_snapshots fs
        inner join articles a on a.id = fs.article_id
        where fs.feed_key = $1
        order by fs.position asc
        "#,
    )
    .bind(feed_key)
    .fetch_all(pool)
    .await?;

    Ok(Some(FeedResponse {
        articles,
        next_cursor: meta.next_cursor,
        fetched_at: meta.fetched_at,
    }))
}

async fn upsert_posts_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    posts: &[UpstreamPost],
    fetched_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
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
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn persist_first_page_snapshot(
    pool: &PgPool,
    feed_key: &str,
    posts: &[UpstreamPost],
    next_cursor: Option<&str>,
    fetched_at: DateTime<Utc>,
) -> Result<FeedResponse, sqlx::Error> {
    let mut tx = pool.begin().await?;
    upsert_posts_tx(&mut tx, posts, fetched_at).await?;

    sqlx::query(
        r#"
        insert into feed_snapshot_meta (feed_key, next_cursor, fetched_at)
        values ($1, $2, $3)
        on conflict (feed_key) do update set
            next_cursor = excluded.next_cursor,
            fetched_at = excluded.fetched_at
        "#,
    )
    .bind(feed_key)
    .bind(next_cursor)
    .bind(fetched_at)
    .execute(&mut *tx)
    .await?;

    sqlx::query("delete from feed_snapshots where feed_key = $1")
        .bind(feed_key)
        .execute(&mut *tx)
        .await?;

    let mut seen_ids = HashSet::with_capacity(posts.len());
    let mut position = 0_i32;
    for post in posts {
        if seen_ids.insert(post.id.as_str()) {
            sqlx::query(
                r#"
                insert into feed_snapshots (feed_key, position, article_id, fetched_at)
                values ($1, $2, $3, $4)
                "#,
            )
            .bind(feed_key)
            .bind(position)
            .bind(&post.id)
            .bind(fetched_at)
            .execute(&mut *tx)
            .await?;
            position += 1;
        }
    }

    tx.commit().await?;

    load_fresh_snapshot(pool, feed_key)
        .await?
        .ok_or(sqlx::Error::RowNotFound)
}

async fn persist_cursor_page_articles(
    pool: &PgPool,
    posts: &[UpstreamPost],
    next_cursor: Option<String>,
    fetched_at: DateTime<Utc>,
) -> Result<FeedResponse, sqlx::Error> {
    if posts.is_empty() {
        return Ok(FeedResponse {
            articles: vec![],
            next_cursor,
            fetched_at,
        });
    }

    let mut tx = pool.begin().await?;
    upsert_posts_tx(&mut tx, posts, fetched_at).await?;
    tx.commit().await?;

    let mut unique_ids = Vec::with_capacity(posts.len());
    let mut seen = HashSet::with_capacity(posts.len());
    for p in posts {
        if seen.insert(p.id.as_str()) {
            unique_ids.push(p.id.clone());
        }
    }

    let articles: Vec<Article> = sqlx::query_as(
        r#"
        select
            id,
            title,
            translated_title,
            translation_status,
            url,
            source_name,
            source_icon_url,
            published_at,
            read_time_minutes,
            tags,
            upvotes_count,
            comments_count
        from articles
        where id = any($1)
        order by array_position($1, id)
        "#,
    )
    .bind(&unique_ids)
    .fetch_all(pool)
    .await?;

    Ok(FeedResponse {
        articles,
        next_cursor,
        fetched_at,
    })
}

fn bad_request(message: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "error": message })),
    )
        .into_response()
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
