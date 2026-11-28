<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import {
  type Article,
  UnauthorizedError,
  fetchForYouFeed,
  fetchSession,
  pollArticleTranslations,
} from "./api";
import ArticleCard from "./components/ArticleCard.vue";
import PasscodeGate from "./components/PasscodeGate.vue";

const POLL_INTERVAL_MS = 220;
const MAX_POLL_ATTEMPTS = 120;

const checkingSession = ref(true);
const authenticated = ref(false);

const articles = ref<Article[]>([]);
const loadingFeed = ref(false);
const refreshing = ref(false);
const feedError = ref<string | null>(null);

let pollTimer: ReturnType<typeof setTimeout> | null = null;
let pollGeneration = 0;

const showSkeleton = computed(
  () => loadingFeed.value || (refreshing.value && articles.value.length === 0),
);

function stopTranslationPolling() {
  pollGeneration += 1;
  if (pollTimer !== null) {
    clearTimeout(pollTimer);
    pollTimer = null;
  }
}

function scheduleTranslationPoll(generation: number, attempt = 0) {
  const pendingIds = articles.value
    .filter((a) => a.translationStatus === "pending")
    .map((a) => a.id);

  if (pendingIds.length === 0) {
    return;
  }

  if (attempt >= MAX_POLL_ATTEMPTS) {
    for (const item of articles.value) {
      if (item.translationStatus === "pending") {
        item.translationStatus = "failed";
      }
    }
    return;
  }

  pollTimer = setTimeout(async () => {
    if (generation !== pollGeneration) return;

    try {
      const updates = await pollArticleTranslations(pendingIds);
      if (generation !== pollGeneration) return;

      const byId = new Map(updates.map((u) => [u.id, u]));
      for (const item of articles.value) {
        const updated = byId.get(item.id);
        if (updated) {
          item.translatedTitle = updated.translatedTitle;
          item.translationStatus = updated.translationStatus;
        }
      }

      scheduleTranslationPoll(generation, attempt + 1);
    } catch (err) {
      if (err instanceof UnauthorizedError) {
        stopTranslationPolling();
        authenticated.value = false;
        articles.value = [];
        return;
      }
      scheduleTranslationPoll(generation, attempt + 1);
    }
  }, POLL_INTERVAL_MS);
}

async function loadFeed(forceRefresh = false) {
  stopTranslationPolling();
  const currentGen = pollGeneration;

  if (forceRefresh) {
    refreshing.value = true;
  } else {
    loadingFeed.value = true;
  }
  feedError.value = null;

  try {
    const data = await fetchForYouFeed(forceRefresh);
    articles.value = data.articles;
    scheduleTranslationPoll(currentGen);
  } catch (err) {
    if (err instanceof UnauthorizedError) {
      authenticated.value = false;
      articles.value = [];
      return;
    }
    feedError.value =
      err instanceof Error
        ? err.message
        : "Impossibile recuperare le notizie da daily.dev in questo momento.";
    scheduleTranslationPoll(currentGen);
  } finally {
    loadingFeed.value = false;
    refreshing.value = false;
  }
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

onUnmounted(() => {
  stopTranslationPolling();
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
        <div class="brand-group">
          <span class="brand-kicker">RASSEGNA DEV</span>
          <h1 class="section-heading">Per te</h1>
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
    </header>

    <main class="reader-main">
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

        <ol v-if="articles.length > 0" class="article-list">
          <li v-for="item in articles" :key="item.id">
            <ArticleCard :article="item" />
          </li>
        </ol>

        <p v-else-if="!feedError" class="empty-state">
          Nessuna notizia disponibile al momento nel tuo flusso Per te.
        </p>
      </template>
    </main>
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
  background: rgba(250, 248, 245, 0.92);
  backdrop-filter: blur(8px);
  border-bottom: 1px solid var(--border-subtle);
}

.header-inner {
  max-width: 780px;
  margin: 0 auto;
  padding: var(--space-4) var(--space-6);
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

.article-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: var(--space-4);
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
  color: var(--text-muted);
}
</style>
