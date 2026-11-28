use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode, header};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Article {
    pub id: String,
    pub title: String,
    pub url: String,
    pub source_name: String,
    pub source_icon_url: Option<String>,
    pub published_at: DateTime<Utc>,
    pub read_time_minutes: Option<i32>,
    pub tags: Vec<String>,
    pub upvotes_count: i32,
    pub comments_count: i32,
}

#[derive(Debug, Clone)]
pub enum UpstreamError {
    Unauthorized,
    Unavailable(String),
}

pub trait ExternalContentPort: Send + Sync {
    fn fetch_for_you_feed(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Article>, UpstreamError>> + Send + '_>>;
}

#[derive(Clone)]
pub struct FakeExternalContentAdapter {
    state: Arc<Mutex<FakeState>>,
}

#[derive(Clone)]
struct FakeState {
    response: Result<Vec<Article>, UpstreamError>,
    delay: Duration,
}

impl FakeExternalContentAdapter {
    pub fn with_articles(articles: Vec<Article>) -> Self {
        Self {
            state: Arc::new(Mutex::new(FakeState {
                response: Ok(articles),
                delay: Duration::ZERO,
            })),
        }
    }

    pub fn set_articles(&self, articles: Vec<Article>) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.response = Ok(articles);
    }

    pub fn set_error(&self, err: UpstreamError) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.response = Err(err);
    }

    pub fn set_delay(&self, delay: Duration) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.delay = delay;
    }
}

impl ExternalContentPort for FakeExternalContentAdapter {
    fn fetch_for_you_feed(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Article>, UpstreamError>> + Send + '_>> {
        let snapshot = self.state.lock().expect("lock fake upstream").clone();
        Box::pin(async move {
            if !snapshot.delay.is_zero() {
                tokio::time::sleep(snapshot.delay).await;
            }
            snapshot.response
        })
    }
}

pub struct DailyDevHttpAdapter {
    client: Client,
    base_url: String,
    token: String,
}

impl DailyDevHttpAdapter {
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("newsletter-dev/0.1")
            .build()
            .expect("build reqwest client");
        Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            token: token.into(),
        }
    }
}

#[derive(Deserialize)]
struct DailyDevFeedResponse {
    #[serde(default)]
    data: Vec<DailyDevPostItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DailyDevPostItem {
    id: String,
    title: String,
    #[serde(default)]
    url: String,
    published_at: Option<DateTime<Utc>>,
    created_at: Option<DateTime<Utc>>,
    source: Option<DailyDevSource>,
    #[serde(default)]
    tags: Vec<String>,
    read_time: Option<i32>,
    #[serde(default)]
    num_upvotes: i32,
    #[serde(default)]
    num_comments: i32,
}

#[derive(Deserialize)]
struct DailyDevSource {
    name: String,
    image: Option<String>,
}

fn is_external_publisher_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(parsed) = reqwest::Url::parse(trimmed) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    host != "daily.dev" && !host.ends_with(".daily.dev")
}

impl ExternalContentPort for DailyDevHttpAdapter {
    fn fetch_for_you_feed(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Article>, UpstreamError>> + Send + '_>> {
        Box::pin(async move {
            let token = self.token.trim();
            if token.is_empty() {
                return Err(UpstreamError::Unauthorized);
            }

            let endpoint = format!("{}/feeds/foryou?limit=24", self.base_url);
            let res = self
                .client
                .get(&endpoint)
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .send()
                .await
                .map_err(|e| UpstreamError::Unavailable(e.to_string()))?;

            if matches!(res.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                return Err(UpstreamError::Unauthorized);
            }
            if !res.status().is_success() {
                return Err(UpstreamError::Unavailable(format!(
                    "HTTP status {}",
                    res.status()
                )));
            }

            let parsed: DailyDevFeedResponse = res
                .json()
                .await
                .map_err(|e| UpstreamError::Unavailable(e.to_string()))?;

            let articles = parsed
                .data
                .into_iter()
                .filter(|item| is_external_publisher_url(&item.url))
                .map(|item| {
                    let (source_name, source_icon_url) = match item.source {
                        Some(src) => (src.name, src.image),
                        None => ("Fonte esterna".to_string(), None),
                    };
                    Article {
                        id: item.id,
                        title: item.title,
                        url: item.url,
                        source_name,
                        source_icon_url,
                        published_at: item
                            .published_at
                            .or(item.created_at)
                            .unwrap_or_else(Utc::now),
                        read_time_minutes: item.read_time,
                        tags: item.tags,
                        upvotes_count: item.num_upvotes,
                        comments_count: item.num_comments,
                    }
                })
                .collect();

            Ok(articles)
        })
    }
}
