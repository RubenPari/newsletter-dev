<script setup lang="ts">
import { computed, ref } from "vue";
import type { Article } from "../api";
import { formatReadTimeIt, formatRelativeDateIt } from "../format";

const props = defineProps<{
  article: Article;
  activeTag?: string | null;
}>();

const emit = defineEmits<{
  selectTag: [tag: string];
  openArticle: [article: Article];
}>();

const iconFailed = ref(false);
const displayTitle = computed(() =>
  props.article.translationStatus === "ready" && props.article.translatedTitle
    ? props.article.translatedTitle
    : props.article.title,
);
const relativeDate = computed(() =>
  formatRelativeDateIt(props.article.publishedAt),
);
const readTime = computed(() =>
  formatReadTimeIt(props.article.readTimeMinutes),
);
const sourceInitial = computed(
  () => props.article.sourceName.trim().charAt(0).toUpperCase() || "D",
);
</script>

<template>
  <article class="article-card" @click="emit('openArticle', article)">
    <div class="card-meta">
      <span class="source-badge">
        <img
          v-if="article.sourceIconUrl && !iconFailed"
          :src="article.sourceIconUrl"
          alt=""
          class="source-icon"
          data-testid="source-icon"
          loading="lazy"
          @error="iconFailed = true"
        />
        <span v-else class="source-monogram" aria-hidden="true">{{
          sourceInitial
        }}</span>
        <span class="source-name">{{ article.sourceName }}</span>
      </span>

      <span class="meta-sep" aria-hidden="true">·</span>
      <time :datetime="article.publishedAt" class="meta-item">{{
        relativeDate
      }}</time>

      <template v-if="readTime">
        <span class="meta-sep" aria-hidden="true">·</span>
        <span class="meta-item">{{ readTime }}</span>
      </template>

      <span
        v-if="article.translationStatus === 'pending'"
        class="translation-status is-pending"
        aria-live="polite"
      >
        Traduzione in corso…
      </span>
      <span
        v-else-if="article.translationStatus === 'failed'"
        class="translation-status is-failed"
      >
        Traduzione non disponibile
      </span>
    </div>

    <div class="card-heading-row">
      <h2 class="card-title">
        <button
          type="button"
          class="title-link"
          @click.stop="emit('openArticle', article)"
        >
          {{ displayTitle }}
        </button>
      </h2>

      <a
        :href="article.url"
        target="_blank"
        rel="noopener noreferrer"
        class="direct-source-btn"
        :aria-label="`Apri articolo originale: ${displayTitle}`"
        title="Apri fonte originale"
        @click.stop
      >
        <span aria-hidden="true">↗</span>
      </a>
    </div>

    <div class="card-footer">
      <ul v-if="article.tags.length > 0" class="tag-list" aria-label="Tag">
        <li v-for="tag in article.tags" :key="tag">
          <button
            type="button"
            class="tag-pill"
            :class="{ 'is-active': activeTag === tag }"
            :aria-pressed="activeTag === tag"
            @click.stop="emit('selectTag', tag)"
          >
            #{{ tag }}
          </button>
        </li>
      </ul>

      <div class="counters" aria-label="Rilevanza nella community">
        <span class="counter-item" :title="`${article.upvotesCount} voti utili`">
          <span class="counter-symbol" aria-hidden="true">▲</span>
          <span>{{ article.upvotesCount }}</span>
        </span>
        <span
          class="counter-item"
          :title="`${article.commentsCount} commenti`"
        >
          <span class="counter-symbol" aria-hidden="true">💬</span>
          <span>{{ article.commentsCount }}</span>
        </span>
      </div>
    </div>
  </article>
</template>

<style scoped>
.article-card {
  background: var(--bg-surface);
  border: 1px solid var(--border-subtle);
  border-radius: var(--radius-md);
  padding: var(--space-5) var(--space-6);
  box-shadow: var(--shadow-card);
  display: flex;
  flex-direction: column;
  gap: var(--space-3);
  cursor: pointer;
  transition: border-color 140ms ease;
}

.article-card:hover {
  border-color: var(--border-strong);
}

.card-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--space-2);
  font-size: 0.82rem;
  color: var(--text-muted);
}

.source-badge {
  display: inline-flex;
  align-items: center;
  gap: 0.4rem;
  font-weight: 600;
  color: var(--text-secondary);
}

.source-icon {
  width: 16px;
  height: 16px;
  border-radius: 4px;
  object-fit: cover;
}

.source-monogram {
  width: 18px;
  height: 18px;
  border-radius: 4px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  font-size: 0.7rem;
  font-weight: 700;
}

.translation-status {
  margin-left: auto;
  font-size: 0.75rem;
  padding: 0.1rem 0.5rem;
  border-radius: 999px;
}

.translation-status.is-pending {
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 500;
}

.translation-status.is-failed {
  background: var(--bg-subtle);
  color: var(--text-muted);
}

.card-heading-row {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: var(--space-4);
}

.card-title {
  margin: 0;
  font-family: var(--font-serif);
  font-size: 1.25rem;
  font-weight: 600;
  line-height: 1.35;
}

.title-link {
  border: none;
  background: transparent;
  padding: 0;
  font: inherit;
  text-align: left;
  color: var(--text-primary);
  cursor: pointer;
}

.title-link:hover {
  color: var(--accent);
}

.direct-source-btn {
  flex-shrink: 0;
  width: 34px;
  height: 34px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
  background: var(--bg-canvas);
  color: var(--text-secondary);
  text-decoration: none;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  font-size: 1rem;
  transition:
    background-color 140ms ease,
    color 140ms ease,
    border-color 140ms ease;
}

.direct-source-btn:hover {
  background: var(--accent-soft);
  border-color: var(--accent);
  color: var(--accent);
}

.card-footer {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--space-3);
  padding-top: var(--space-1);
}

.tag-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-2);
}

.tag-pill {
  border: 1px solid transparent;
  font-size: 0.78rem;
  padding: 0.18rem 0.6rem;
  border-radius: 999px;
  background: var(--bg-subtle);
  color: var(--text-secondary);
  cursor: pointer;
  transition:
    background-color 120ms ease,
    color 120ms ease,
    border-color 120ms ease;
}

.tag-pill:hover {
  border-color: var(--accent);
  color: var(--accent);
}

.tag-pill.is-active {
  background: var(--accent-soft);
  border-color: var(--accent);
  color: var(--accent);
  font-weight: 600;
}

.counters {
  display: inline-flex;
  align-items: center;
  gap: var(--space-4);
  margin-left: auto;
  font-size: 0.8rem;
  color: var(--text-muted);
}

.counter-item {
  display: inline-flex;
  align-items: center;
  gap: 0.25rem;
}

.counter-symbol {
  font-size: 0.72rem;
}
</style>
