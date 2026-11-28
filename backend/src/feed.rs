use crate::{
    AppState,
    upstream::{Article, UpstreamError},
};
use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use serde_json::json;
use sqlx::{FromRow, PgPool};

const FOR_YOU_FEED_KEY: &str = "foryou";
const SNAPSHOT_TTL_MINUTES: i64 = 5;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedResponse {
    pub articles: Vec<Article>,
    pub fetched_at: DateTime<Utc>,
}

#[derive(FromRow)]
struct SnapshotRow {
    #[sqlx(flatten)]
    article: Article,
    snapshot_fetched_at: DateTime<Utc>,
}

pub async fn get_for_you_feed(State(state): State<AppState>) -> Response {
    match load_fresh_snapshot(&state.db, FOR_YOU_FEED_KEY).await {
        Ok(Some(feed)) => return (StatusCode::OK, Json(feed)).into_response(),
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

async fn fetch_and_persist_for_you(state: &AppState) -> Response {
    let articles = match state.upstream.fetch_for_you_feed().await {
        Ok(articles) => articles,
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
    if let Err(err) = persist_snapshot(&state.db, FOR_YOU_FEED_KEY, &articles, now).await {
        tracing::error!(?err, "failed persisting feed snapshot in PostgreSQL");
        return internal_db_error();
    }

    (
        StatusCode::OK,
        Json(FeedResponse {
            articles,
            fetched_at: now,
        }),
    )
        .into_response()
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
    articles: &[Article],
    fetched_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;

    for article in articles {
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
        .bind(&article.id)
        .bind(&article.title)
        .bind(&article.url)
        .bind(&article.source_name)
        .bind(&article.source_icon_url)
        .bind(article.published_at)
        .bind(article.read_time_minutes)
        .bind(&article.tags)
        .bind(article.upvotes_count)
        .bind(article.comments_count)
        .bind(fetched_at)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query("delete from feed_snapshots where feed_key = $1")
        .bind(feed_key)
        .execute(&mut *tx)
        .await?;

    for (position, article) in articles.iter().enumerate() {
        sqlx::query(
            r#"
            insert into feed_snapshots (feed_key, position, article_id, fetched_at)
            values ($1, $2, $3, $4)
            "#,
        )
        .bind(feed_key)
        .bind(position as i32)
        .bind(&article.id)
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
