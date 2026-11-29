use chrono::{DateTime, Utc};
use reqwest::{Client, StatusCode, Url, header};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::FromRow;
use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

const TITLE_TRANSLATION_SYSTEM_PROMPT: &str = "Sei un editor tecnico italiano per sviluppatori software. Traduci dall'inglese all'italiano naturale e scorrevole i titoli degli articoli forniti, mantenendo INVARIATI i termini tecnici informatici consolidati (es. hook, SSR, hydration, deadlock, zero-copy, runtime, crate, tree-shaking), i nomi propri di linguaggi, framework, librerie e gli identificatori di codice. Rispondi ESCLUSIVAMENTE con un oggetto JSON valido nella forma {\"translations\": [{\"id\": \"...\", \"translatedTitle\": \"...\"}]}.";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum TranslationStatus {
    Pending,
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FeedSource {
    ForYou,
    Popular,
    Discussed,
    Tag(String),
    Search(String),
}

impl FeedSource {
    pub fn cache_key(&self) -> String {
        match self {
            Self::ForYou => "foryou".to_string(),
            Self::Popular => "popular".to_string(),
            Self::Discussed => "discussed".to_string(),
            Self::Tag(tag) => format!("tag:{tag}"),
            Self::Search(query) => format!("search:{query}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FeedQuery {
    pub source: FeedSource,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FeedPage {
    pub posts: Vec<UpstreamPost>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpstreamPost {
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

#[derive(Debug, Clone, Serialize, Deserialize, FromRow, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Article {
    pub id: String,
    pub title: String,
    pub translated_title: Option<String>,
    pub translation_status: TranslationStatus,
    pub url: String,
    pub source_name: String,
    pub source_icon_url: Option<String>,
    pub published_at: DateTime<Utc>,
    pub read_time_minutes: Option<i32>,
    pub tags: Vec<String>,
    pub upvotes_count: i32,
    pub comments_count: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TitleTranslationInput {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct LlmConfig {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

#[derive(Debug, Clone)]
pub enum UpstreamError {
    Unauthorized,
    Unavailable(String),
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait ExternalContentPort: Send + Sync {
    fn fetch_feed(&self, query: FeedQuery) -> BoxFuture<'_, Result<FeedPage, UpstreamError>>;

    fn translate_titles(
        &self,
        items: Vec<TitleTranslationInput>,
    ) -> BoxFuture<'_, Result<HashMap<String, String>, UpstreamError>>;
}

#[derive(Clone)]
pub struct FakeExternalContentAdapter {
    state: Arc<Mutex<FakeState>>,
}

#[derive(Clone)]
struct FakeState {
    pages: HashMap<String, FeedPage>,
    feed_error: Option<UpstreamError>,
    feed_delay: Duration,
    translations: Result<HashMap<String, String>, UpstreamError>,
    translation_delay: Duration,
    translated_ids_log: Vec<String>,
}

impl FakeExternalContentAdapter {
    pub fn with_posts(posts: Vec<UpstreamPost>) -> Self {
        let mut pages = HashMap::new();
        pages.insert(
            "foryou".to_string(),
            FeedPage {
                posts,
                next_cursor: None,
            },
        );
        Self {
            state: Arc::new(Mutex::new(FakeState {
                pages,
                feed_error: None,
                feed_delay: Duration::ZERO,
                translations: Ok(HashMap::new()),
                translation_delay: Duration::ZERO,
                translated_ids_log: Vec::new(),
            })),
        }
    }

    pub fn set_posts(&self, posts: Vec<UpstreamPost>) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.feed_error = None;
        guard.pages.insert(
            "foryou".to_string(),
            FeedPage {
                posts,
                next_cursor: None,
            },
        );
    }

    pub fn set_pages(&self, pages: HashMap<String, FeedPage>) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.feed_error = None;
        guard.pages = pages;
    }

    pub fn set_error(&self, err: UpstreamError) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.feed_error = Some(err);
    }

    pub fn set_delay(&self, delay: Duration) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.feed_delay = delay;
    }

    pub fn set_translations(&self, translations: HashMap<String, String>) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.translations = Ok(translations);
    }

    pub fn set_translation_error(&self, err: UpstreamError) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.translations = Err(err);
    }

    pub fn set_translation_delay(&self, delay: Duration) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.translation_delay = delay;
    }

    pub fn take_translated_ids(&self) -> Vec<String> {
        let mut guard = self.state.lock().expect("lock fake upstream");
        std::mem::take(&mut guard.translated_ids_log)
    }
}

fn fake_query_key(query: &FeedQuery) -> String {
    let base = query.source.cache_key();
    match query.cursor.as_deref().filter(|c| !c.is_empty()) {
        Some(c) => format!("{base}@{c}"),
        None => base,
    }
}

impl ExternalContentPort for FakeExternalContentAdapter {
    fn fetch_feed(&self, query: FeedQuery) -> BoxFuture<'_, Result<FeedPage, UpstreamError>> {
        let (delay, outcome) = {
            let guard = self.state.lock().expect("lock fake upstream");
            let res = if let Some(err) = &guard.feed_error {
                Err(err.clone())
            } else {
                Ok(guard
                    .pages
                    .get(&fake_query_key(&query))
                    .cloned()
                    .unwrap_or(FeedPage {
                        posts: Vec::new(),
                        next_cursor: None,
                    }))
            };
            (guard.feed_delay, res)
        };
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            outcome
        })
    }

    fn translate_titles(
        &self,
        items: Vec<TitleTranslationInput>,
    ) -> BoxFuture<'_, Result<HashMap<String, String>, UpstreamError>> {
        let (delay, configured) = {
            let mut guard = self.state.lock().expect("lock fake upstream");
            guard
                .translated_ids_log
                .extend(items.iter().map(|i| i.id.clone()));
            (guard.translation_delay, guard.translations.clone())
        };
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            let map = configured?;
            let mut out = HashMap::new();
            for item in items {
                if let Some(translated) = map.get(&item.id).or_else(|| map.get(&item.title)) {
                    out.insert(item.id, translated.clone());
                } else {
                    out.insert(item.id, format!("[IT] {}", item.title));
                }
            }
            Ok(out)
        })
    }
}

pub struct HttpExternalContentAdapter {
    client: Client,
    daily_dev_base_url: String,
    daily_dev_token: String,
    llm: Option<LlmConfig>,
}

impl HttpExternalContentAdapter {
    pub fn new(daily_dev_base_url: impl Into<String>, daily_dev_token: impl Into<String>) -> Self {
        Self::with_llm(daily_dev_base_url, daily_dev_token, None)
    }

    pub fn with_llm(
        daily_dev_base_url: impl Into<String>,
        daily_dev_token: impl Into<String>,
        llm: Option<LlmConfig>,
    ) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent("newsletter-dev/0.1")
            .build()
            .expect("build reqwest client");
        Self {
            client,
            daily_dev_base_url: daily_dev_base_url
                .into()
                .trim_end_matches('/')
                .to_string(),
            daily_dev_token: daily_dev_token.into(),
            llm,
        }
    }
}

#[derive(Deserialize)]
struct DailyDevFeedResponse {
    #[serde(default)]
    data: Vec<DailyDevPostItem>,
    pagination: Option<DailyDevPagination>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DailyDevPagination {
    #[serde(default)]
    has_next_page: bool,
    cursor: Option<String>,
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

#[derive(Deserialize)]
struct ChatCompletionResponse {
    #[serde(default)]
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatMessageContent,
}

#[derive(Deserialize)]
struct ChatMessageContent {
    content: Option<String>,
}

#[derive(Deserialize)]
struct LlmBatchTranslations {
    #[serde(default)]
    translations: Vec<LlmTranslatedEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LlmTranslatedEntry {
    id: String,
    translated_title: String,
}

fn strip_markdown_json_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    let without_open = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .unwrap_or(trimmed);
    without_open
        .trim()
        .strip_suffix("```")
        .unwrap_or(without_open)
        .trim()
}

fn is_external_publisher_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    host != "daily.dev" && !host.ends_with(".daily.dev")
}

impl HttpExternalContentAdapter {
    fn build_feed_url(&self, query: &FeedQuery) -> Result<Url, UpstreamError> {
        let mut url = Url::parse(&self.daily_dev_base_url)
            .map_err(|e| UpstreamError::Unavailable(format!("URL base non valido: {e}")))?;

        {
            let mut segments = url.path_segments_mut().map_err(|_| {
                UpstreamError::Unavailable("URL base non supporta segmenti".to_string())
            })?;
            segments.pop_if_empty();
            match &query.source {
                FeedSource::ForYou => {
                    segments.extend(["feeds", "foryou"]);
                }
                FeedSource::Popular => {
                    segments.extend(["feeds", "popular"]);
                }
                FeedSource::Discussed => {
                    segments.extend(["feeds", "discussed"]);
                }
                FeedSource::Tag(tag) => {
                    segments.extend(["feeds", "tag", tag.as_str()]);
                }
                FeedSource::Search(_) => {
                    segments.extend(["search", "posts"]);
                }
            }
        }

        {
            let mut pairs = url.query_pairs_mut();
            if let FeedSource::Search(q) = &query.source {
                pairs.append_pair("q", q);
            }
            pairs.append_pair("limit", "24");
            if let Some(cursor) = query.cursor.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                pairs.append_pair("cursor", cursor);
            }
        }

        Ok(url)
    }
}

impl ExternalContentPort for HttpExternalContentAdapter {
    fn fetch_feed(&self, query: FeedQuery) -> BoxFuture<'_, Result<FeedPage, UpstreamError>> {
        Box::pin(async move {
            let token = self.daily_dev_token.trim();
            if token.is_empty() {
                return Err(UpstreamError::Unauthorized);
            }

            let endpoint = self.build_feed_url(&query)?;
            let res = self
                .client
                .get(endpoint)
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

            let posts = parsed
                .data
                .into_iter()
                .filter(|item| is_external_publisher_url(&item.url))
                .map(|item| {
                    let (source_name, source_icon_url) = match item.source {
                        Some(src) => (src.name, src.image),
                        None => ("Fonte esterna".to_string(), None),
                    };
                    UpstreamPost {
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

            let next_cursor = parsed.pagination.and_then(|p| {
                p.cursor
                    .map(|c| c.trim().to_string())
                    .filter(|c| p.has_next_page && !c.is_empty())
            });

            Ok(FeedPage { posts, next_cursor })
        })
    }

    fn translate_titles(
        &self,
        items: Vec<TitleTranslationInput>,
    ) -> BoxFuture<'_, Result<HashMap<String, String>, UpstreamError>> {
        Box::pin(async move {
            if items.is_empty() {
                return Ok(HashMap::new());
            }

            let Some(llm) = &self.llm else {
                return Err(UpstreamError::Unavailable(
                    "LLM non configurato".to_string(),
                ));
            };
            let api_key = llm.api_key.trim();
            let base_url = llm.base_url.trim().trim_end_matches('/');
            let model = llm.model.trim();
            if api_key.is_empty() || base_url.is_empty() || model.is_empty() {
                return Err(UpstreamError::Unavailable(
                    "Configurazione LLM incompleta".to_string(),
                ));
            }

            let user_payload = serde_json::to_string(&items)
                .map_err(|e| UpstreamError::Unavailable(e.to_string()))?;
            let endpoint = format!("{base_url}/chat/completions");

            let res = self
                .client
                .post(&endpoint)
                .header(header::AUTHORIZATION, format!("Bearer {api_key}"))
                .json(&json!({
                    "model": model,
                    "temperature": 0.2,
                    "response_format": { "type": "json_object" },
                    "messages": [
                        {
                            "role": "system",
                            "content": TITLE_TRANSLATION_SYSTEM_PROMPT
                        },
                        {
                            "role": "user",
                            "content": user_payload
                        }
                    ]
                }))
                .send()
                .await
                .map_err(|e| UpstreamError::Unavailable(e.to_string()))?;

            if matches!(res.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                return Err(UpstreamError::Unauthorized);
            }
            if !res.status().is_success() {
                return Err(UpstreamError::Unavailable(format!(
                    "LLM HTTP status {}",
                    res.status()
                )));
            }

            let completion: ChatCompletionResponse = res
                .json()
                .await
                .map_err(|e| UpstreamError::Unavailable(e.to_string()))?;
            let raw_content = completion
                .choices
                .first()
                .and_then(|c| c.message.content.as_deref())
                .ok_or_else(|| {
                    UpstreamError::Unavailable("Risposta LLM priva di contenuto".to_string())
                })?;

            let cleaned = strip_markdown_json_fence(raw_content);
            let batch: LlmBatchTranslations = serde_json::from_str(cleaned)
                .map_err(|e| UpstreamError::Unavailable(format!("JSON LLM non valido: {e}")))?;

            let mut out = HashMap::with_capacity(batch.translations.len());
            for entry in batch.translations {
                let text = entry.translated_title.trim();
                if !text.is_empty() {
                    out.insert(entry.id, text.to_string());
                }
            }
            Ok(out)
        })
    }
}
