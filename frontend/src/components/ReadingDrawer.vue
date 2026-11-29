<script setup lang="ts">
import { computed, ref, watch } from "vue";
import {
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
} from "reka-ui";
import {
  type Article,
  type ArticleDetail,
  UnauthorizedError,
  fetchArticleDetail,
  retryArticleDetail,
} from "../api";
import { formatReadTimeIt, formatRelativeDateIt } from "../format";

const props = defineProps<{
  article: Article | null;
}>();

const emit = defineEmits<{
  close: [];
  unauthorized: [];
  detailLoaded: [detail: ArticleDetail];
}>();

type DisplayLang = "it" | "original";

const detail = ref<ArticleDetail | null>(null);
const loading = ref(false);
const retrying = ref(false);
const loadError = ref<string | null>(null);
const lang = ref<DisplayLang>("it");

let loadSeq = 0;

const isOpen = computed(() => props.article !== null);

const activeTitle = computed(() => {
  const src = detail.value ?? props.article;
  if (!src) return "";
  if (lang.value === "original") return src.title;
  return src.translatedTitle && src.translationStatus === "ready"
    ? src.translatedTitle
    : src.title;
});

const activeSummaryText = computed(() => {
  if (!detail.value) return null;
  if (lang.value === "original") {
    return detail.value.originalSummary;
  }
  return detail.value.translatedSummary ?? detail.value.originalSummary;
});

interface SummaryBlock {
  kind: "paragraph" | "list";
  text?: string;
  items?: string[];
}

const summaryBlocks = computed<SummaryBlock[]>(() => {
  const raw = activeSummaryText.value?.trim();
  if (!raw) return [];

  const blocks: SummaryBlock[] = [];
  let currentList: string[] = [];

  const flushList = () => {
    if (currentList.length > 0) {
      blocks.push({ kind: "list", items: currentList });
      currentList = [];
    }
  };

  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) {
      flushList();
      continue;
    }
    if (trimmed.startsWith("- ") || trimmed.startsWith("• ")) {
      currentList.push(trimmed.slice(2).trim());
    } else {
      flushList();
      blocks.push({ kind: "paragraph", text: trimmed });
    }
  }
  flushList();
  return blocks;
});

const metaDate = computed(() => {
  const src = detail.value ?? props.article;
  return src ? formatRelativeDateIt(src.publishedAt) : "";
});

const metaReadTime = computed(() => {
  const src = detail.value ?? props.article;
  return src ? formatReadTimeIt(src.readTimeMinutes) : null;
});

const sourceName = computed(
  () => detail.value?.sourceName ?? props.article?.sourceName ?? "",
);

const externalUrl = computed(
  () => detail.value?.url ?? props.article?.url ?? "#",
);

async function loadDetail(articleId: string) {
  const seq = ++loadSeq;
  loading.value = true;
  retrying.value = false;
  loadError.value = null;
  detail.value = null;
  lang.value = "it";

  try {
    const loaded = await fetchArticleDetail(articleId);
    if (seq !== loadSeq) return;
    detail.value = loaded;
    emit("detailLoaded", loaded);
  } catch (err) {
    if (seq !== loadSeq) return;
    if (err instanceof UnauthorizedError) {
      emit("unauthorized");
      return;
    }
    loadError.value =
      err instanceof Error
        ? err.message
        : "Impossibile caricare la scheda di lettura.";
  } finally {
    if (seq === loadSeq) {
      loading.value = false;
    }
  }
}

async function handleRetryTranslation() {
  const articleId = detail.value?.id ?? props.article?.id;
  if (!articleId || retrying.value) return;

  const seq = ++loadSeq;
  retrying.value = true;
  loadError.value = null;

  try {
    const loaded = await retryArticleDetail(articleId);
    if (seq !== loadSeq) return;
    detail.value = loaded;
    lang.value = "it";
    emit("detailLoaded", loaded);
  } catch (err) {
    if (seq !== loadSeq) return;
    if (err instanceof UnauthorizedError) {
      emit("unauthorized");
      return;
    }
    loadError.value =
      err instanceof Error
        ? err.message
        : "Impossibile riprovare la traduzione in questo momento.";
  } finally {
    if (seq === loadSeq) {
      retrying.value = false;
    }
  }
}

watch(
  () => props.article?.id ?? null,
  (id) => {
    if (id) {
      void loadDetail(id);
    } else {
      loadSeq++;
      detail.value = null;
      loading.value = false;
      retrying.value = false;
      loadError.value = null;
    }
  },
  { immediate: true },
);

function handleOpenChange(open: boolean) {
  if (!open) {
    emit("close");
  }
}
</script>

<template>
  <DialogRoot :open="isOpen" @update:open="handleOpenChange">
    <DialogPortal>
      <DialogOverlay class="reading-drawer-overlay" />
      <DialogContent
        class="reading-drawer-panel"
        data-testid="reading-drawer"
        aria-label="Scheda di lettura"
      >
        <div class="reading-drawer-header">
          <div class="reading-drawer-meta">
            <span class="reading-drawer-source">{{ sourceName }}</span>
            <span aria-hidden="true">·</span>
            <span>{{ metaDate }}</span>
            <template v-if="metaReadTime">
              <span aria-hidden="true">·</span>
              <span>{{ metaReadTime }}</span>
            </template>
          </div>

          <DialogClose as-child>
            <button
              type="button"
              class="reading-drawer-close"
              aria-label="Chiudi scheda di lettura"
            >
              ✕
            </button>
          </DialogClose>
        </div>

        <div class="reading-drawer-body">
          <div class="reading-drawer-lang-row">
            <div
              class="reading-drawer-lang-toggle"
              role="group"
              aria-label="Lingua di lettura"
            >
              <button
                type="button"
                class="reading-drawer-lang-btn"
                :class="{ 'is-active': lang === 'it' }"
                :aria-pressed="lang === 'it'"
                @click="lang = 'it'"
              >
                Italiano
              </button>
              <button
                type="button"
                class="reading-drawer-lang-btn"
                :class="{ 'is-active': lang === 'original' }"
                :aria-pressed="lang === 'original'"
                @click="lang = 'original'"
              >
                Originale (Inglese)
              </button>
            </div>

            <span
              v-if="detail?.summarySource === 'article_fallback'"
              class="reading-drawer-source-pill"
            >
              Estratto dall'articolo originale
            </span>
          </div>

          <DialogTitle class="reading-drawer-title">
            {{ activeTitle }}
          </DialogTitle>
          <DialogDescription class="reading-drawer-sr-only">
            Riassunto strutturato e sintesi della discussione per l'articolo
            selezionato.
          </DialogDescription>

          <div
            v-if="loading"
            class="reading-drawer-skeleton"
            data-testid="drawer-skeleton"
            aria-busy="true"
            aria-label="Preparazione del riassunto in italiano"
          >
            <div class="sk-line sk-w-95" />
            <div class="sk-line sk-w-88" />
            <div class="sk-line sk-w-72" />
            <div class="sk-line sk-w-92" />
          </div>

          <div
            v-else-if="loadError"
            class="reading-drawer-alert"
            role="alert"
          >
            <p class="reading-drawer-alert-text">{{ loadError }}</p>
            <button
              type="button"
              class="reading-drawer-retry-btn"
              @click="article && loadDetail(article.id)"
            >
              Riprova
            </button>
          </div>

          <template v-else-if="detail">
            <div
              v-if="detail.detailStatus === 'failed'"
              class="reading-drawer-fallback-banner"
              role="status"
            >
              <p class="reading-drawer-fallback-text">
                Traduzione non riuscita al momento. Stai leggendo il contenuto
                originale disponibile.
              </p>
              <button
                type="button"
                class="reading-drawer-retry-btn"
                :disabled="retrying"
                @click="handleRetryTranslation"
              >
                {{ retrying ? "Nuovo tentativo…" : "Riprova traduzione" }}
              </button>
            </div>

            <section
              class="reading-drawer-summary"
              aria-label="Riassunto dell'articolo"
            >
              <template v-if="summaryBlocks.length > 0">
                <template v-for="(block, idx) in summaryBlocks" :key="idx">
                  <ul
                    v-if="block.kind === 'list'"
                    class="reading-drawer-list"
                  >
                    <li v-for="(item, itemIdx) in block.items" :key="itemIdx">
                      {{ item }}
                    </li>
                  </ul>
                  <p v-else class="reading-drawer-paragraph">
                    {{ block.text }}
                  </p>
                </template>
              </template>
              <p v-else class="reading-drawer-empty">
                Riassunto non disponibile per questo articolo. Apri la fonte
                originale per leggerlo per intero.
              </p>
            </section>

            <section
              v-if="detail.communitySummary"
              class="reading-drawer-community"
              data-testid="community-summary"
              aria-label="In sintesi dalla community"
            >
              <h3 class="reading-drawer-community-heading">
                In sintesi dalla community
              </h3>
              <p class="reading-drawer-community-text">
                {{ detail.communitySummary }}
              </p>
            </section>
          </template>
        </div>

        <footer class="reading-drawer-footer">
          <a
            :href="externalUrl"
            target="_blank"
            rel="noopener noreferrer"
            class="reading-drawer-primary-link"
          >
            Leggi articolo originale ↗
          </a>

          <a
            v-if="detail?.commentsPermalink"
            :href="detail.commentsPermalink"
            target="_blank"
            rel="noopener noreferrer"
            class="reading-drawer-secondary-link"
          >
            Discussione su daily.dev ↗
          </a>
        </footer>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>

<style>
.reading-drawer-overlay {
  position: fixed;
  inset: 0;
  z-index: 40;
  background: rgba(24, 22, 20, 0.36);
  backdrop-filter: blur(2px);
}

.reading-drawer-panel {
  position: fixed;
  top: 0;
  right: 0;
  bottom: 0;
  z-index: 50;
  width: min(560px, 100vw);
  background: var(--bg-surface);
  border-left: 1px solid var(--border-subtle);
  box-shadow: -12px 0 36px rgba(24, 22, 20, 0.14);
  display: flex;
  flex-direction: column;
  outline: none;
}

.reading-drawer-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
  padding: var(--space-4) var(--space-6);
  border-bottom: 1px solid var(--border-subtle);
}

.reading-drawer-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--space-2);
  font-size: 0.82rem;
  color: var(--text-muted);
}

.reading-drawer-source {
  font-weight: 600;
  color: var(--text-secondary);
}

.reading-drawer-close {
  flex-shrink: 0;
  width: 34px;
  height: 34px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-canvas);
  color: var(--text-secondary);
  font-size: 0.95rem;
  cursor: pointer;
}

.reading-drawer-close:hover {
  border-color: var(--accent);
  color: var(--accent);
}

.reading-drawer-body {
  flex: 1;
  overflow-y: auto;
  padding: var(--space-6);
  display: flex;
  flex-direction: column;
  gap: var(--space-5);
}

.reading-drawer-lang-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-2);
}

.reading-drawer-lang-toggle {
  display: inline-flex;
  align-items: center;
  gap: var(--space-1);
  padding: 0.2rem;
  background: var(--bg-subtle);
  border-radius: var(--radius-sm);
}

.reading-drawer-lang-btn {
  border: none;
  background: transparent;
  color: var(--text-secondary);
  padding: 0.32rem 0.7rem;
  border-radius: 5px;
  font-size: 0.8rem;
  font-weight: 600;
  cursor: pointer;
}

.reading-drawer-lang-btn.is-active {
  background: var(--bg-surface);
  color: var(--accent);
  box-shadow: var(--shadow-card);
}

.reading-drawer-source-pill {
  font-size: 0.74rem;
  color: var(--text-muted);
  background: var(--bg-subtle);
  padding: 0.2rem 0.55rem;
  border-radius: 999px;
}

.reading-drawer-title {
  margin: 0;
  font-family: var(--font-serif);
  font-size: 1.5rem;
  line-height: 1.3;
  color: var(--text-primary);
}

.reading-drawer-sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  padding: 0;
  margin: -1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
  white-space: nowrap;
  border: 0;
}

.reading-drawer-skeleton {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
}

.reading-drawer-skeleton .sk-line {
  height: 1rem;
  background: var(--bg-skeleton);
  border-radius: 4px;
  animation: skeleton-pulse 1.4s ease-in-out infinite;
}

.reading-drawer-skeleton .sk-w-95 {
  width: 95%;
}

.reading-drawer-skeleton .sk-w-92 {
  width: 92%;
}

.reading-drawer-skeleton .sk-w-88 {
  width: 88%;
}

.reading-drawer-skeleton .sk-w-72 {
  width: 72%;
}

.reading-drawer-alert,
.reading-drawer-fallback-banner {
  background: var(--danger-bg);
  border: 1px solid var(--danger-border);
  border-radius: var(--radius-sm);
  padding: var(--space-4);
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--space-3);
}

.reading-drawer-alert-text,
.reading-drawer-fallback-text {
  margin: 0;
  font-size: 0.9rem;
  color: var(--danger-text);
}

.reading-drawer-retry-btn {
  padding: 0.45rem 0.9rem;
  border-radius: var(--radius-sm);
  border: none;
  background: var(--danger-text);
  color: #ffffff;
  font-size: 0.85rem;
  font-weight: 600;
  cursor: pointer;
}

.reading-drawer-retry-btn:disabled {
  opacity: 0.65;
  cursor: wait;
}

.reading-drawer-summary {
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  color: var(--text-primary);
  font-size: 1rem;
  line-height: 1.65;
}

.reading-drawer-paragraph {
  margin: 0;
}

.reading-drawer-list {
  margin: 0;
  padding-left: 1.25rem;
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
}

.reading-drawer-empty {
  margin: 0;
  color: var(--text-muted);
  font-style: italic;
}

.reading-drawer-community {
  background: var(--bg-canvas);
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  padding: var(--space-4) var(--space-5);
  display: flex;
  flex-direction: column;
  gap: var(--space-2);
}

.reading-drawer-community-heading {
  margin: 0;
  font-size: 0.85rem;
  font-weight: 700;
  letter-spacing: 0.02em;
  color: var(--accent);
  text-transform: uppercase;
}

.reading-drawer-community-text {
  margin: 0;
  font-size: 0.94rem;
  line-height: 1.55;
  color: var(--text-secondary);
}

.reading-drawer-footer {
  padding: var(--space-4) var(--space-6);
  border-top: 1px solid var(--border-subtle);
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
  background: var(--bg-canvas);
}

.reading-drawer-primary-link {
  display: inline-flex;
  align-items: center;
  gap: 0.35rem;
  padding: 0.6rem 1.1rem;
  border-radius: var(--radius-sm);
  background: var(--accent);
  color: #ffffff;
  font-size: 0.9rem;
  font-weight: 600;
  text-decoration: none;
}

.reading-drawer-primary-link:hover {
  opacity: 0.92;
}

.reading-drawer-secondary-link {
  font-size: 0.84rem;
  color: var(--text-muted);
  text-decoration: none;
}

.reading-drawer-secondary-link:hover {
  color: var(--text-primary);
  text-decoration: underline;
}
</style>
