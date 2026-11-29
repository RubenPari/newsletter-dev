import { expect, test } from "@playwright/test";

function makePost(id: string, title: string, tags: string[]) {
  return {
    id,
    title,
    url: `https://example.com/${id}`,
    sourceName: "Dev Journal",
    sourceIconUrl: null,
    publishedAt: new Date(Date.now() - 60 * 60 * 1000).toISOString(),
    readTimeMinutes: 5,
    tags,
    upvotesCount: 120,
    commentsCount: 14,
  };
}

const PAGE_ONE_POSTS = Array.from({ length: 8 }, (_, idx) =>
  makePost(
    `fy-${idx + 1}`,
    idx === 0 ? "Async Channels in Tokio" : `Rust Engineering Note ${idx + 1}`,
    ["rust", "tokio"],
  ),
);

const DISCOVERY_PAGES = {
  foryou: {
    posts: PAGE_ONE_POSTS,
    nextCursor: "fy-cur-2",
  },
  "foryou@fy-cur-2": {
    posts: [makePost("fy-9", "Zero-Allocation Parsers", ["rust", "parsing"])],
    nextCursor: null,
  },
  popular: {
    posts: [makePost("pop-1", "Why CSS Variables Scale", ["css", "rust"])],
    nextCursor: "pop-cur-2",
  },
  "popular@pop-cur-2": {
    posts: [makePost("pop-2", "Modern SQL Window Functions", ["sql"])],
    nextCursor: null,
  },
  discussed: {
    posts: [
      makePost("disc-1", "Monoliths vs Microservices in 2026", ["architecture"]),
    ],
    nextCursor: null,
  },
  "tag:rust": {
    posts: [makePost("tag-1", "Pin and Unpin Explained Clearly", ["rust"])],
    nextCursor: null,
  },
  "search:vacuum": {
    posts: [makePost("srch-1", "Autovacuum Tuning Guide", ["postgresql"])],
    nextCursor: null,
  },
  "search:introvabile": {
    posts: [],
    nextCursor: null,
  },
};

const DISCOVERY_TRANSLATIONS: Record<string, string> = {
  "fy-1": "Canali asincroni in Tokio",
  "fy-9": "Parser a zero allocazioni",
  "pop-1": "Perché le variabili CSS scalano bene",
  "pop-2": "Funzioni finestra SQL moderne",
  "disc-1": "Monoliti contro microservizi nel 2026",
  "tag-1": "Pin e Unpin spiegati con chiarezza",
  "srch-1": "Guida al tuning di autovacuum",
};

test("commuta tra Per te, Popolari e Più discussi e carica pagine successive preservando lo scorrimento", async ({
  page,
  request,
}) => {
  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: {
      clearDb: true,
      pages: DISCOVERY_PAGES,
      translationDelayMs: 120,
      translations: DISCOVERY_TRANSLATIONS,
    },
  });

  await page.goto("/");
  await page.getByLabel(/Passcode/i).fill("passcode-e2e-2026");
  await page.getByRole("button", { name: /Entra/i }).click();

  await expect(page.getByText("Canali asincroni in Tokio")).toBeVisible();

  // Scroll down to the pagination button and verify scrollY is preserved when appending page 2
  const loadMoreBtn = page.getByRole("button", {
    name: /Carica altre notizie/i,
  });
  await loadMoreBtn.scrollIntoViewIfNeeded();
  const scrollBefore = await page.evaluate(() => window.scrollY);
  expect(scrollBefore).toBeGreaterThan(150);

  await loadMoreBtn.click();
  await expect(page.getByText("Parser a zero allocazioni")).toBeVisible();
  const scrollAfter = await page.evaluate(() => window.scrollY);
  expect(scrollAfter).toBeGreaterThanOrEqual(scrollBefore - 10);
  await expect(loadMoreBtn).toHaveCount(0);

  // Switch to Popolari and verify cursor pagination there too
  await page.getByRole("button", { name: "Popolari" }).click();
  await expect(
    page.getByRole("heading", { name: "Popolari" }),
  ).toBeVisible();
  await expect(
    page.getByText("Perché le variabili CSS scalano bene"),
  ).toBeVisible();
  await page.getByRole("button", { name: /Carica altre notizie/i }).click();
  await expect(
    page.getByText("Funzioni finestra SQL moderne"),
  ).toBeVisible();

  // Switch to Più discussi
  await page.getByRole("button", { name: "Più discussi" }).click();
  await expect(
    page.getByRole("heading", { name: "Più discussi" }),
  ).toBeVisible();
  await expect(
    page.getByText("Monoliti contro microservizi nel 2026"),
  ).toBeVisible();
});

test("filtra per tag, cerca per parola chiave, mostra lo stato vuoto in italiano e ripristina il feed precedente", async ({
  page,
  request,
}) => {
  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: {
      clearDb: true,
      pages: DISCOVERY_PAGES,
      translationDelayMs: 100,
      translations: DISCOVERY_TRANSLATIONS,
    },
  });

  await page.goto("/");
  await page.getByLabel(/Passcode/i).fill("passcode-e2e-2026");
  await page.getByRole("button", { name: /Entra/i }).click();

  await page.getByRole("button", { name: "Popolari" }).click();
  await expect(
    page.getByText("Perché le variabili CSS scalano bene"),
  ).toBeVisible();

  // Click tag #rust on the card
  await page.getByRole("button", { name: "#rust" }).click();
  await expect(page.getByText(/Filtro attivo:.*#rust/i)).toBeVisible();
  await expect(
    page.getByText("Pin e Unpin spiegati con chiarezza"),
  ).toBeVisible();

  // Remove filter -> restores Popolari
  await page.getByRole("button", { name: /Rimuovi filtro/i }).click();
  await expect(
    page.getByRole("heading", { name: "Popolari" }),
  ).toBeVisible();
  await expect(
    page.getByText("Perché le variabili CSS scalano bene"),
  ).toBeVisible();

  // Keyword search
  const searchBox = page.getByRole("searchbox", { name: /Cerca notizie/i });
  await searchBox.fill("vacuum");
  await page.getByRole("button", { name: /^Cerca$/i }).click();

  await expect(page.getByText(/Ricerca attiva:.*vacuum/i)).toBeVisible();
  await expect(
    page.getByText("Guida al tuning di autovacuum"),
  ).toBeVisible();

  // Empty state on unmatched search + quick reset back to Popolari
  await searchBox.fill("introvabile");
  await page.getByRole("button", { name: /^Cerca$/i }).click();

  await expect(page.getByText(/Nessuna notizia trovata/i)).toBeVisible();
  await page.getByRole("button", { name: /Reimposta filtri/i }).click();

  await expect(
    page.getByRole("heading", { name: "Popolari" }),
  ).toBeVisible();
  await expect(
    page.getByText("Perché le variabili CSS scalano bene"),
  ).toBeVisible();
});
