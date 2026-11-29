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

const READING_DETAIL_SYSTEM_PROMPT: &str = "Sei un editor tecnico italiano per sviluppatori software. Dato un articolo in inglese (titolo e testo/TL;DR) e gli eventuali commenti della community, produci: (1) \"translatedTitle\": titolo tradotto in italiano tecnico naturale; (2) \"translatedSummary\": un riassunto chiaro e ben strutturato in italiano (2-4 frasi o punti brevi) mantenendo INVARIATI i termini tecnici consolidati (es. hook, SSR, hydration, deadlock, zero-copy, runtime, crate); (3) \"communitySummary\": se sono forniti commenti significativi, una breve sintesi in italiano (1-3 frasi) delle osservazioni tecniche principali della community, altrimenti null. Rispondi ESCLUSIVAMENTE con un oggetto JSON valido: {\"translatedTitle\": \"...\", \"translatedSummary\": \"...\", \"communitySummary\": \"...\" | null}.";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum TranslationStatus {
    Pending,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum DetailStatus {
    None,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum SummarySource {
    DailyDev,
    ArticleFallback,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpstreamPostDetail {
    pub summary: Option<String>,
    pub comments_permalink: Option<String>,
    #[serde(default)]
    pub comments: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReadingDetailLlmInput {
    pub id: String,
    pub title: String,
    pub source_text: String,
    pub comments: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReadingDetailLlmOutput {
    pub translated_title: Option<String>,
    pub translated_summary: String,
    pub community_summary: Option<String>,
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

    fn fetch_post_detail(
        &self,
        post_id: &str,
    ) -> BoxFuture<'_, Result<UpstreamPostDetail, UpstreamError>>;

    fn extract_article_text(&self, url: &str) -> BoxFuture<'_, Result<String, UpstreamError>>;

    fn summarize_reading_detail(
        &self,
        input: ReadingDetailLlmInput,
    ) -> BoxFuture<'_, Result<ReadingDetailLlmOutput, UpstreamError>>;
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
    post_details: HashMap<String, UpstreamPostDetail>,
    extracted_texts: HashMap<String, String>,
    detail_llm_error: Option<UpstreamError>,
    summarized_detail_ids_log: Vec<String>,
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
                post_details: HashMap::new(),
                extracted_texts: HashMap::new(),
                detail_llm_error: None,
                summarized_detail_ids_log: Vec::new(),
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

    pub fn set_post_detail(&self, post_id: impl Into<String>, detail: UpstreamPostDetail) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.post_details.insert(post_id.into(), detail);
    }

    pub fn set_post_details(&self, details: HashMap<String, UpstreamPostDetail>) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.post_details = details;
    }

    pub fn set_extracted_text(&self, url: impl Into<String>, text: impl Into<String>) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.extracted_texts.insert(url.into(), text.into());
    }

    pub fn set_extracted_texts(&self, texts: HashMap<String, String>) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.extracted_texts = texts;
    }

    pub fn set_detail_llm_error(&self, err: UpstreamError) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.detail_llm_error = Some(err);
    }

    pub fn clear_detail_llm_error(&self) {
        let mut guard = self.state.lock().expect("lock fake upstream");
        guard.detail_llm_error = None;
    }

    pub fn take_summarized_detail_ids(&self) -> Vec<String> {
        let mut guard = self.state.lock().expect("lock fake upstream");
        std::mem::take(&mut guard.summarized_detail_ids_log)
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

    fn fetch_post_detail(
        &self,
        post_id: &str,
    ) -> BoxFuture<'_, Result<UpstreamPostDetail, UpstreamError>> {
        let id = post_id.to_string();
        let detail = {
            let guard = self.state.lock().expect("lock fake upstream");
            guard
                .post_details
                .get(&id)
                .cloned()
                .unwrap_or(UpstreamPostDetail {
                    summary: None,
                    comments_permalink: Some(format!("https://app.daily.dev/posts/{id}")),
                    comments: Vec::new(),
                })
        };
        Box::pin(async move { Ok(detail) })
    }

    fn extract_article_text(&self, url: &str) -> BoxFuture<'_, Result<String, UpstreamError>> {
        let text = {
            let guard = self.state.lock().expect("lock fake upstream");
            guard.extracted_texts.get(url).cloned()
        };
        Box::pin(async move {
            text.ok_or_else(|| {
                UpstreamError::Unavailable("Testo della pagina originale non disponibile".into())
            })
        })
    }

    fn summarize_reading_detail(
        &self,
        input: ReadingDetailLlmInput,
    ) -> BoxFuture<'_, Result<ReadingDetailLlmOutput, UpstreamError>> {
        let (delay, err, title_map) = {
            let mut guard = self.state.lock().expect("lock fake upstream");
            guard.summarized_detail_ids_log.push(input.id.clone());
            (
                guard.translation_delay,
                guard.detail_llm_error.clone(),
                guard.translations.clone().ok(),
            )
        };
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            if let Some(err) = err {
                return Err(err);
            }
            let translated_title = title_map
                .and_then(|m| m.get(&input.id).cloned())
                .or_else(|| Some(format!("[IT] {}", input.title)));
            let translated_summary = format!("[IT] {}", input.source_text);
            let community_summary = if input.comments.is_empty() {
                None
            } else {
                Some(format!(
                    "La community evidenzia: {}",
                    input.comments.join(" ")
                ))
            };
            Ok(ReadingDetailLlmOutput {
                translated_title,
                translated_summary,
                community_summary,
            })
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
struct DailyDevPostDetailResponse {
    data: DailyDevPostDetailData,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DailyDevPostDetailData {
    summary: Option<String>,
    comments_permalink: Option<String>,
}

#[derive(Deserialize)]
struct DailyDevCommentsResponse {
    #[serde(default)]
    data: Vec<DailyDevCommentItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DailyDevCommentItem {
    #[serde(default)]
    content: String,
}

fn extract_readable_text_from_html(html: &str) -> String {
    let mut cleaned = String::with_capacity(html.len().min(8192));
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut in_tag = false;

    while i < bytes.len() {
        if !in_tag && bytes[i] == b'<' {
            let rest = &lower[i..];
            if let Some(end_tag) = ["<script", "<style", "<noscript"]
                .iter()
                .find(|tag| rest.starts_with(*tag))
                .map(|tag| format!("</{}", &tag[1..]))
                && let Some(pos) = rest.find(&end_tag)
            {
                i += pos + end_tag.len();
                if let Some(gt) = lower[i..].find('>') {
                    i += gt + 1;
                }
                cleaned.push(' ');
                continue;
            }
            in_tag = true;
            cleaned.push(' ');
            i += 1;
        } else if in_tag {
            if bytes[i] == b'>' {
                in_tag = false;
            }
            i += 1;
        } else {
            let ch = html[i..].chars().next().unwrap_or(' ');
            cleaned.push(ch);
            i += ch.len_utf8();
        }
    }

    let decoded = cleaned
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");

    let normalized: String = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    normalized.chars().take(4000).collect()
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

fn is_safe_public_http_url(raw: &str) -> bool {
    let Ok(parsed) = Url::parse(raw.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".local") || lower.ends_with(".internal") {
        return false;
    }
    if let Ok(ip) = lower.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                !v4.is_private()
                    && !v4.is_loopback()
                    && !v4.is_link_local()
                    && !v4.is_unspecified()
                    && !v4.is_multicast()
            }
            std::net::IpAddr::V6(v6) => {
                !v6.is_loopback()
                    && !v6.is_unspecified()
                    && !v6.is_multicast()
                    && !v6.is_unique_local()
                    && !v6.is_unicast_link_local()
            }
        };
    }
    true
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

    fn fetch_post_detail(
        &self,
        post_id: &str,
    ) -> BoxFuture<'_, Result<UpstreamPostDetail, UpstreamError>> {
        let post_id = post_id.to_string();
        Box::pin(async move {
            let token = self.daily_dev_token.trim();
            if token.is_empty() {
                return Err(UpstreamError::Unauthorized);
            }

            let mut post_url = Url::parse(&self.daily_dev_base_url)
                .map_err(|e| UpstreamError::Unavailable(format!("URL base non valido: {e}")))?;
            {
                let mut segments = post_url.path_segments_mut().map_err(|_| {
                    UpstreamError::Unavailable("URL base non supporta segmenti".to_string())
                })?;
                segments.pop_if_empty();
                segments.extend(["posts", post_id.as_str()]);
            }

            let res = self
                .client
                .get(post_url)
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

            let parsed: DailyDevPostDetailResponse = res
                .json()
                .await
                .map_err(|e| UpstreamError::Unavailable(e.to_string()))?;

            let summary = parsed
                .data
                .summary
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let comments_permalink = parsed
                .data
                .comments_permalink
                .map(|s| s.trim().to_string())
                .filter(|s| {
                    Url::parse(s)
                        .ok()
                        .is_some_and(|u| matches!(u.scheme(), "http" | "https"))
                });

            let mut comments = Vec::new();
            if let Ok(mut comments_url) = Url::parse(&self.daily_dev_base_url) {
                if let Ok(mut segments) = comments_url.path_segments_mut() {
                    segments.pop_if_empty();
                    segments.extend(["posts", post_id.as_str(), "comments"]);
                }
                comments_url.query_pairs_mut().append_pair("limit", "10");

                if let Ok(c_res) = self
                    .client
                    .get(comments_url)
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .send()
                    .await
                    && c_res.status().is_success()
                    && let Ok(c_parsed) = c_res.json::<DailyDevCommentsResponse>().await
                {
                    comments = c_parsed
                        .data
                        .into_iter()
                        .filter_map(|c| {
                            let text = c.content.trim().to_string();
                            if text.len() >= 15 { Some(text) } else { None }
                        })
                        .take(8)
                        .collect();
                }
            }

            Ok(UpstreamPostDetail {
                summary,
                comments_permalink,
                comments,
            })
        })
    }

    fn extract_article_text(&self, url: &str) -> BoxFuture<'_, Result<String, UpstreamError>> {
        let url = url.to_string();
        Box::pin(async move {
            if !is_safe_public_http_url(&url) {
                return Err(UpstreamError::Unavailable(
                    "URL articolo non consentito".to_string(),
                ));
            }

            let mut res = self
                .client
                .get(&url)
                .header(
                    header::USER_AGENT,
                    "Mozilla/5.0 (compatible; NewsletterDevReader/1.0)",
                )
                .send()
                .await
                .map_err(|e| UpstreamError::Unavailable(e.to_string()))?;

            if !is_safe_public_http_url(res.url().as_str()) {
                return Err(UpstreamError::Unavailable(
                    "Redirect verso URL non consentito".to_string(),
                ));
            }

            if !res.status().is_success() {
                return Err(UpstreamError::Unavailable(format!(
                    "HTTP status {}",
                    res.status()
                )));
            }

            const MAX_HTML_BYTES: usize = 512 * 1024;
            let mut buf = Vec::with_capacity(16 * 1024);
            while let Some(chunk) = res
                .chunk()
                .await
                .map_err(|e| UpstreamError::Unavailable(e.to_string()))?
            {
                let remaining = MAX_HTML_BYTES.saturating_sub(buf.len());
                if remaining == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
            }

            let html = String::from_utf8_lossy(&buf);
            let text = extract_readable_text_from_html(&html);
            if text.is_empty() {
                return Err(UpstreamError::Unavailable(
                    "Contenuto leggibile non trovato".to_string(),
                ));
            }
            Ok(text)
        })
    }

    fn summarize_reading_detail(
        &self,
        input: ReadingDetailLlmInput,
    ) -> BoxFuture<'_, Result<ReadingDetailLlmOutput, UpstreamError>> {
        Box::pin(async move {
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

            let user_payload = serde_json::to_string(&json!({
                "title": input.title,
                "sourceText": input.source_text,
                "comments": input.comments,
            }))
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
                            "content": READING_DETAIL_SYSTEM_PROMPT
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
            let parsed: LlmReadingDetailResponse = serde_json::from_str(cleaned)
                .map_err(|e| UpstreamError::Unavailable(format!("JSON LLM non valido: {e}")))?;

            let translated_summary = parsed.translated_summary.trim().to_string();
            if translated_summary.is_empty() {
                return Err(UpstreamError::Unavailable(
                    "Riassunto LLM vuoto".to_string(),
                ));
            }

            let translated_title = parsed
                .translated_title
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let community_summary = parsed
                .community_summary
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());

            Ok(ReadingDetailLlmOutput {
                translated_title,
                translated_summary,
                community_summary,
            })
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LlmReadingDetailResponse {
    translated_title: Option<String>,
    translated_summary: String,
    community_summary: Option<String>,
}
