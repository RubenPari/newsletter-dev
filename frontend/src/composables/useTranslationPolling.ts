import { onUnmounted, type Ref } from "vue";
import {
  type Article,
  UnauthorizedError,
  pollArticleTranslations,
} from "../api";

const POLL_INTERVAL_MS = 220;
const MAX_POLL_ATTEMPTS = 120;

export function useTranslationPolling(
  articles: Ref<Article[]>,
  onUnauthorized: () => void,
) {
  let pollTimer: ReturnType<typeof setTimeout> | null = null;
  let generation = 0;

  function stopPolling() {
    generation += 1;
    if (pollTimer !== null) {
      clearTimeout(pollTimer);
      pollTimer = null;
    }
  }

  function scheduleTick(expectedGen: number, attempt = 0) {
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
      if (expectedGen !== generation) return;

      try {
        const updates = await pollArticleTranslations(pendingIds);
        if (expectedGen !== generation) return;

        const byId = new Map(updates.map((u) => [u.id, u]));
        for (const item of articles.value) {
          const updated = byId.get(item.id);
          if (updated) {
            item.translatedTitle = updated.translatedTitle;
            item.translationStatus = updated.translationStatus;
          }
        }

        scheduleTick(expectedGen, attempt + 1);
      } catch (err) {
        if (err instanceof UnauthorizedError) {
          stopPolling();
          onUnauthorized();
          return;
        }
        scheduleTick(expectedGen, attempt + 1);
      }
    }, POLL_INTERVAL_MS);
  }

  function startPolling() {
    stopPolling();
    scheduleTick(generation, 0);
  }

  onUnmounted(() => {
    stopPolling();
  });

  return { startPolling, stopPolling };
}
