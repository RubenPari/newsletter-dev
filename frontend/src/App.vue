<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import {
  type Article,
  type ArticleDetail,
  type FeedFilter,
  type FeedView,
  UnauthorizedError,
  fetchFeed,
  fetchSession,
} from "./api";
import ArticleCard from "./components/ArticleCard.vue";
import PasscodeGate from "./components/PasscodeGate.vue";
import ReadingDrawer from "./components/ReadingDrawer.vue";
import { useTranslationPolling } from "./composables/useTranslationPolling";

type FilterOverlay =
  | { kind: "tag"; tag: string }
  | { kind: "search"; query: string };

const VIEW_TABS: ReadonlyArray<{ view: FeedView; label: string }> = [
  { view: "foryou", label: "Per te" },
  { view: "popular", label: "Popolari" },
  { view: "discussed", label: "Più discussi" },
];

function viewLabel(view: FeedView): string {
  return VIEW_TABS.find((t) => t.view === view)?.label ?? "Per te";
}

const checkingSession = ref(true);
const authenticated = ref(false);

const baseView = ref<FeedView>("foryou");
const activeOverlay = ref<FilterOverlay | null>(null);
const searchInput = ref("");

const articles = ref<Article[]>([]);
const selectedArticle = ref<Article | null>(null);
const nextCursor = ref<string | null>(null);
const loadingFeed = ref(false);
const refreshing = ref(false);
const loadingMore = ref(false);
const feedError = ref<string | null>(null);
const loadMoreError = ref<string | null>(null);

let requestSeq = 0;

function handleUnauthorized() {
  authenticated.value = false;
  selectedArticle.value = null;
  articles.value = [];
  nextCursor.value = null;
}

function openArticle(article: Article) {
  selectedArticle.value = article;
}

function closeDrawer() {
  selectedArticle.value = null;
}

function syncArticleFromDetail(detail: ArticleDetail) {
  const match = articles.value.find((a) => a.id === detail.id);
  if (match && detail.translatedTitle) {
    match.translatedTitle = detail.translatedTitle;
    match.translationStatus = detail.translationStatus;
  }
}

const { startPolling, stopPolling } = useTranslationPolling(
  articles,
  handleUnauthorized,
);

const currentFilter = computed<FeedFilter>(
  () => activeOverlay.value ?? { kind: "view", view: baseView.value },
);

const activeTag = computed(() =>
  activeOverlay.value?.kind === "tag" ? activeOverlay.value.tag : null,
);

const currentHeading = computed(() => {
  if (!activeOverlay.value) return viewLabel(baseView.value);
  return activeOverlay.value.kind === "tag"
    ? `#${activeOverlay.value.tag}`
    : "Risultati ricerca";
});

const showSkeleton = computed(
  () => loadingFeed.value || (refreshing.value && articles.value.length === 0),
);

async function loadFeed(forceRefresh = false) {
  const seq = ++requestSeq;
  stopPolling();
  loadingMore.value = false;
  loadMoreError.value = null;
  feedError.value = null;

  if (forceRefresh) {
    loadingFeed.value = false;
    refreshing.value = true;
  } else {
    refreshing.value = false;
    loadingFeed.value = true;
  }

  try {
    const data = await fetchFeed(currentFilter.value, {
      refresh: forceRefresh,
    });
    if (seq !== requestSeq) return;
    articles.value = data.articles;
    nextCursor.value = data.nextCursor;
    startPolling();
  } catch (err) {
    if (seq !== requestSeq) return;
    if (err instanceof UnauthorizedError) {
      handleUnauthorized();
      return;
    }
    feedError.value =
      err instanceof Error
        ? err.message
        : "Impossibile recuperare le notizie da daily.dev in questo momento.";
    startPolling();
  } finally {
    if (seq === requestSeq) {
      loadingFeed.value = false;
      refreshing.value = false;
    }
  }
}

async function loadMore() {
  if (
    !nextCursor.value ||
    loadingMore.value ||
    loadingFeed.value ||
    refreshing.value
  ) {
    return;
  }
  const seq = ++requestSeq;
  loadingMore.value = true;
  loadMoreError.value = null;

  try {
    const data = await fetchFeed(currentFilter.value, {
      cursor: nextCursor.value,
    });
    if (seq !== requestSeq) return;

    const existingIds = new Set(articles.value.map((a) => a.id));
    for (const item of data.articles) {
      if (!existingIds.has(item.id)) {
        existingIds.add(item.id);
        articles.value.push(item);
      }
    }
    nextCursor.value = data.nextCursor;
    startPolling();
  } catch (err) {
    if (seq !== requestSeq) return;
    if (err instanceof UnauthorizedError) {
      handleUnauthorized();
      return;
    }
    loadMoreError.value =
      err instanceof Error
        ? err.message
        : "Impossibile caricare altre notizie in questo momento.";
  } finally {
    if (seq === requestSeq) {
      loadingMore.value = false;
    }
  }
}

async function switchContext(overlay: FilterOverlay | null) {
  activeOverlay.value = overlay;
  if (overlay?.kind !== "search") {
    searchInput.value = "";
  }
  articles.value = [];
  nextCursor.value = null;
  await loadFeed(false);
}

async function selectView(view: FeedView) {
  baseView.value = view;
  await switchContext(null);
}

async function selectTag(tag: string) {
  if (activeTag.value === tag) {
    await switchContext(null);
    return;
  }
  await switchContext({ kind: "tag", tag });
}

async function submitSearch() {
  const query = searchInput.value.trim();
  if (!query) {
    if (activeOverlay.value !== null) {
      await switchContext(null);
    }
    return;
  }
  await switchContext({ kind: "search", query });
}

async function clearFilters() {
  await switchContext(null);
}

async function handleAuthenticated() {
  authenticated.value = true;
  await loadFeed(false);
}

onMounted(async () => {
  try {
    authenticated.value = await fetchSession();
    if (authenticated.value) {
      await loadFeed(false);
    }
  } finally {
    checkingSession.value = false;
  }
});
</script>

<template>
  <div v-if="checkingSession" class="boot-placeholder" aria-busy="true">
    Verifica sessione…
  </div>

  <PasscodeGate
    v-else-if="!authenticated"
    @authenticated="handleAuthenticated"
  />

  <div v-else class="reader-layout">
    <header class="reader-header">
      <div class="header-inner">
        <div class="header-top-row">
          <div class="brand-group">
            <span class="brand-kicker">RASSEGNA DEV</span>
            <h1 class="section-heading">{{ currentHeading }}</h1>
          </div>

          <div class="header-actions">
            <button
              type="button"
              class="action-btn"
              :disabled="loadingFeed || refreshing"
              @click="loadFeed(true)"
            >
              {{ refreshing ? "Aggiornamento…" : "Aggiorna" }}
            </button>
          </div>
        </div>

        <div class="controls-row">
          <nav class="view-tabs" aria-label="Flussi principali">
            <button
              v-for="tab in VIEW_TABS"
              :key="tab.view"
              type="button"
              class="tab-btn"
              :class="{
                'is-active': !activeOverlay && baseView === tab.view,
              }"
              :aria-current="
                !activeOverlay && baseView === tab.view ? 'page' : undefined
              "
              @click="selectView(tab.view)"
            >
              {{ tab.label }}
            </button>
          </nav>

          <form class="search-form" role="search" @submit.prevent="submitSearch">
            <input
              v-model="searchInput"
              type="search"
              class="search-input"
              aria-label="Cerca notizie"
              placeholder="Cerca per parola chiave…"
            />
            <button type="submit" class="search-submit">Cerca</button>
          </form>
        </div>
      </div>
    </header>

    <main class="reader-main">
      <div v-if="activeOverlay" class="filter-banner">
        <span v-if="activeOverlay.kind === 'tag'" class="filter-label">
          Filtro attivo: <strong>#{{ activeOverlay.tag }}</strong>
        </span>
        <span v-else class="filter-label">
          Ricerca attiva: <strong>"{{ activeOverlay.query }}"</strong>
        </span>
        <button type="button" class="clear-filter-btn" @click="clearFilters">
          Rimuovi filtro
        </button>
      </div>

      <div
        v-if="showSkeleton"
        class="skeleton-list"
        data-testid="feed-skeleton"
        aria-busy="true"
        aria-label="Caricamento notizie in corso"
      >
        <div v-for="idx in 4" :key="idx" class="skeleton-card">
          <div class="sk-line sk-meta" />
          <div class="sk-line sk-title" />
          <div class="sk-line sk-title-short" />
          <div class="sk-line sk-tags" />
        </div>
      </div>

      <template v-else>
        <div v-if="feedError" class="error-banner" role="alert">
          <p class="error-text">{{ feedError }}</p>
          <button type="button" class="retry-btn" @click="loadFeed(true)">
            Riprova
          </button>
        </div>

        <template v-if="articles.length > 0">
          <ol class="article-list">
            <li v-for="item in articles" :key="item.id">
              <ArticleCard
                :article="item"
                :active-tag="activeTag"
                @select-tag="selectTag"
                @open-article="openArticle"
              />
            </li>
          </ol>

          <div v-if="nextCursor" class="pagination-row">
            <div v-if="loadMoreError" class="error-banner" role="alert">
              <p class="error-text">{{ loadMoreError }}</p>
              <button type="button" class="retry-btn" @click="loadMore">
                Riprova caricamento
              </button>
            </div>
            <button
              v-else
              type="button"
              class="load-more-btn"
              :disabled="loadingMore"
              @click="loadMore"
            >
              {{ loadingMore ? "Caricamento…" : "Carica altre notizie" }}
            </button>
          </div>
        </template>

        <div v-else-if="!feedError" class="empty-state">
          <template v-if="activeOverlay">
            <p class="empty-title">
              Nessuna notizia trovata per i filtri selezionati.
            </p>
            <p class="empty-hint">
              Prova con un'altra parola chiave oppure torna al flusso
              {{ viewLabel(baseView) }}.
            </p>
            <button type="button" class="action-btn" @click="clearFilters">
              Reimposta filtri
            </button>
          </template>
          <p v-else class="empty-title">
            Nessuna notizia disponibile al momento in questo flusso.
          </p>
        </div>
      </template>
    </main>

    <ReadingDrawer
      :article="selectedArticle"
      @close="closeDrawer"
      @unauthorized="handleUnauthorized"
      @detail-loaded="syncArticleFromDetail"
    />
  </div>
</template>

<style scoped>
.boot-placeholder {
  min-height: 100vh;
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--text-muted);
  font-size: 0.95rem;
}

.reader-layout {
  min-height: 100vh;
  display: flex;
  flex-direction: column;
}

.reader-header {
  position: sticky;
  top: 0;
  z-index: 10;
  background: rgba(250, 248, 245, 0.94);
  backdrop-filter: blur(8px);
  border-bottom: 1px solid var(--border-subtle);
}

.header-inner {
  max-width: 780px;
  margin: 0 auto;
  padding: var(--space-4) var(--space-6);
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}

.header-top-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-4);
}

.brand-group {
  display: flex;
  flex-direction: column;
}

.brand-kicker {
  font-size: 0.7rem;
  font-weight: 700;
  letter-spacing: 0.1em;
  color: var(--accent);
}

.section-heading {
  margin: 0;
  font-family: var(--font-serif);
  font-size: 1.55rem;
  line-height: 1.2;
}

.header-actions {
  display: flex;
  align-items: center;
  gap: var(--space-2);
}

.controls-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
}

.view-tabs {
  display: inline-flex;
  align-items: center;
  gap: var(--space-1);
  background: var(--bg-subtle);
  padding: 0.2rem;
  border-radius: var(--radius-sm);
}

.tab-btn {
  border: none;
  background: transparent;
  color: var(--text-secondary);
  padding: 0.38rem 0.75rem;
  border-radius: 5px;
  font-size: 0.85rem;
  font-weight: 600;
  cursor: pointer;
  transition:
    background-color 120ms ease,
    color 120ms ease;
}

.tab-btn:hover {
  color: var(--text-primary);
}

.tab-btn.is-active {
  background: var(--bg-surface);
  color: var(--accent);
  box-shadow: var(--shadow-card);
}

.search-form {
  display: flex;
  align-items: center;
  gap: var(--space-2);
  flex: 1 1 240px;
  max-width: 340px;
}

.search-input {
  flex: 1;
  min-width: 0;
  padding: 0.42rem 0.7rem;
  border: 1px solid var(--border-strong);
  border-radius: var(--radius-sm);
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 0.875rem;
}

.search-input::-webkit-search-cancel-button {
  -webkit-appearance: none;
  appearance: none;
}

.search-submit {
  padding: 0.42rem 0.8rem;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-strong);
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 0.85rem;
  font-weight: 600;
  cursor: pointer;
}

.search-submit:hover {
  border-color: var(--accent);
  color: var(--accent);
}

.action-btn {
  padding: 0.5rem 0.9rem;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-strong);
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 0.875rem;
  font-weight: 600;
  cursor: pointer;
}

.action-btn:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--accent);
}

.action-btn:disabled {
  opacity: 0.6;
  cursor: wait;
}

.reader-main {
  width: 100%;
  max-width: 780px;
  margin: 0 auto;
  padding: var(--space-6) var(--space-6) var(--space-10);
  display: flex;
  flex-direction: column;
  gap: var(--space-4);
}

.filter-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
  padding: 0.6rem var(--space-4);
  background: var(--accent-soft);
  border: 1px solid var(--border-strong);
  border-radius: var(--radius-sm);
  font-size: 0.875rem;
  color: var(--text-primary);
}

.clear-filter-btn {
  border: none;
  background: var(--bg-surface);
  color: var(--accent);
  padding: 0.3rem 0.65rem;
  border-radius: 5px;
  font-size: 0.8rem;
  font-weight: 600;
  cursor: pointer;
}

.article-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: var(--space-4);
}

.pagination-row {
  display: flex;
  flex-direction: column;
  align-items: center;
  padding-top: var(--space-2);
}

.load-more-btn {
  padding: 0.65rem 1.4rem;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-strong);
  background: var(--bg-surface);
  color: var(--text-primary);
  font-size: 0.9rem;
  font-weight: 600;
  cursor: pointer;
}

.load-more-btn:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--accent);
}

.load-more-btn:disabled {
  opacity: 0.65;
  cursor: wait;
}

.skeleton-list {
  display: flex;
  flex-direction: column;
  gap: var(--space-4);
}

.skeleton-card {
  background: var(--bg-surface);
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  padding: var(--space-5) var(--space-6);
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}

.sk-line {
  background: var(--bg-skeleton);
  border-radius: 4px;
  animation: skeleton-pulse 1.4s ease-in-out infinite;
}

.sk-meta {
  width: 38%;
  height: 0.8rem;
}

.sk-title {
  width: 88%;
  height: 1.25rem;
}

.sk-title-short {
  width: 55%;
  height: 1.25rem;
}

.sk-tags {
  width: 30%;
  height: 0.9rem;
}

.error-banner {
  width: 100%;
  background: var(--danger-bg);
  border: 1px solid var(--danger-border);
  border-radius: var(--radius-md);
  padding: var(--space-5) var(--space-6);
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--space-3);
}

.error-text {
  margin: 0;
  color: var(--danger-text);
  font-size: 0.95rem;
}

.retry-btn {
  padding: 0.55rem 1rem;
  border-radius: var(--radius-sm);
  border: none;
  background: var(--danger-text);
  color: #ffffff;
  font-size: 0.875rem;
  font-weight: 600;
  cursor: pointer;
}

.empty-state {
  text-align: center;
  padding: var(--space-10) var(--space-4);
  background: var(--bg-surface);
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: var(--space-2);
}

.empty-title {
  margin: 0;
  font-weight: 600;
  color: var(--text-primary);
}

.empty-hint {
  margin: 0 0 var(--space-2);
  font-size: 0.9rem;
  color: var(--text-muted);
}
</style>
