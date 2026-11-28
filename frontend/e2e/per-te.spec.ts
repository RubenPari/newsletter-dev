import { expect, test } from "@playwright/test";

const TOKIO_SVG_ICON =
  "data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16'><rect width='16' height='16' fill='%239a3412'/></svg>";

const SAMPLE_ARTICLES = [
  {
    id: "art-1",
    title: "Structured Concurrency in Axum Services",
    url: "https://tokio.rs/blog/2026-11-structured-concurrency",
    sourceName: "Tokio Blog",
    sourceIconUrl: TOKIO_SVG_ICON,
    publishedAt: new Date(Date.now() - 2 * 60 * 60 * 1000).toISOString(),
    readTimeMinutes: 7,
    tags: ["rust", "tokio", "backend", "axum", "async"],
    upvotesCount: 218,
    commentsCount: 34,
  },
  {
    id: "art-2",
    title: "Designing Calm Interfaces Without Visual Noise",
    url: "https://alistapart.com/article/calm-interfaces",
    sourceName: "A List Apart",
    sourceIconUrl: null,
    publishedAt: new Date(Date.now() - 26 * 60 * 60 * 1000).toISOString(),
    readTimeMinutes: 5,
    tags: ["design", "css"],
    upvotesCount: 95,
    commentsCount: 11,
  },
];

const SAMPLE_TRANSLATIONS = {
  "art-1": "Concorrenza strutturata nei servizi Axum",
  "art-2": "Progettare interfacce silenziose senza rumore visivo",
};

test("richiede il passcode in italiano, rifiuta passcode errati e mantiene la sessione", async ({
  page,
  request,
}) => {
  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: {
      clearDb: true,
      articles: SAMPLE_ARTICLES,
      translations: SAMPLE_TRANSLATIONS,
    },
  });

  await page.goto("/");
  await expect(
    page.getByRole("heading", { name: /Accesso riservato/i }),
  ).toBeVisible();
  await expect(
    page.getByText("Concorrenza strutturata nei servizi Axum"),
  ).toHaveCount(0);

  await page.getByLabel(/Passcode/i).fill("passcode-sbagliato");
  await page.getByRole("button", { name: /Entra/i }).click();
  await expect(page.getByText("Passcode non valido.")).toBeVisible();

  await page.getByLabel(/Passcode/i).fill("passcode-e2e-2026");
  await page.getByRole("button", { name: /Entra/i }).click();

  await expect(page.getByRole("heading", { name: "Per te" })).toBeVisible();
  await expect(
    page.getByText("Concorrenza strutturata nei servizi Axum"),
  ).toBeVisible();

  await page.reload();
  await expect(
    page.getByText("Concorrenza strutturata nei servizi Axum"),
  ).toBeVisible();
});

test("mostra scheletri di caricamento, metadati in italiano, icona fonte, link diretto e pulsante Aggiorna", async ({
  page,
  request,
}) => {
  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: {
      clearDb: true,
      delayMs: 400,
      articles: SAMPLE_ARTICLES,
      translations: SAMPLE_TRANSLATIONS,
    },
  });

  await page.goto("/");
  await page.getByLabel(/Passcode/i).fill("passcode-e2e-2026");
  await page.getByRole("button", { name: /Entra/i }).click();

  await expect(page.getByTestId("feed-skeleton")).toBeVisible();

  await expect(
    page.getByText("Concorrenza strutturata nei servizi Axum"),
  ).toBeVisible();
  await expect(page.getByText("Tokio Blog")).toBeVisible();
  await expect(page.getByTestId("source-icon")).toHaveCount(1);
  await expect(page.getByText(/2 ore fa/i)).toBeVisible();
  await expect(page.getByText("7 min di lettura")).toBeVisible();
  await expect(page.getByText("#rust")).toBeVisible();
  await expect(page.getByText("#async")).toBeVisible();
  await expect(page.getByText("218")).toBeVisible();
  await expect(page.getByText("34")).toBeVisible();

  const directLink = page.getByRole("link", {
    name: /Apri articolo originale.*Concorrenza strutturata nei servizi Axum/i,
  });
  await expect(directLink).toHaveAttribute(
    "href",
    "https://tokio.rs/blog/2026-11-structured-concurrency",
  );
  await expect(directLink).toHaveAttribute("target", "_blank");

  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: {
      clearDb: false,
      delayMs: 0,
      articles: [
        {
          id: "art-3",
          title: "PostgreSQL 18 Vacuum Improvements",
          url: "https://postgresql.org/about/news/pg18",
          sourceName: "PostgreSQL News",
          sourceIconUrl: null,
          publishedAt: new Date(Date.now() - 30 * 60 * 1000).toISOString(),
          readTimeMinutes: 4,
          tags: ["postgresql"],
          upvotesCount: 310,
          commentsCount: 42,
        },
      ],
      translations: {
        "art-3": "Miglioramenti al vacuum in PostgreSQL 18",
      },
    },
  });

  await page.getByRole("button", { name: /Aggiorna/i }).click();
  await expect(
    page.getByText("Miglioramenti al vacuum in PostgreSQL 18"),
  ).toBeVisible();
});

test("mostra subito i nuovi articoli con Traduzione in corso, li aggiorna da soli in italiano e riusa la cache PostgreSQL", async ({
  page,
  request,
}) => {
  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: {
      clearDb: true,
      articles: SAMPLE_ARTICLES,
      translationDelayMs: 650,
      translations: SAMPLE_TRANSLATIONS,
    },
  });

  await page.goto("/");
  await page.getByLabel(/Passcode/i).fill("passcode-e2e-2026");
  await page.getByRole("button", { name: /Entra/i }).click();

  // Phase 1: Original English title + "Traduzione in corso…" rendered immediately
  await expect(
    page.getByText("Structured Concurrency in Axum Services"),
  ).toBeVisible();
  await expect(page.getByText("Traduzione in corso…").first()).toBeVisible();

  // Phase 2: Card updates automatically in Italian without manual reload
  await expect(
    page.getByText("Concorrenza strutturata nei servizi Axum"),
  ).toBeVisible();
  await expect(page.getByText("Traduzione in corso…")).toHaveCount(0);

  // Break the LLM and reload: cached translations on PostgreSQL are served immediately
  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: {
      clearDb: false,
      articles: SAMPLE_ARTICLES,
      translationError: "llm unreachable",
    },
  });

  await page.reload();
  await expect(
    page.getByText("Concorrenza strutturata nei servizi Axum"),
  ).toBeVisible();
  await expect(page.getByText("Traduzione in corso…")).toHaveCount(0);
  await expect(page.getByText("Traduzione non disponibile")).toHaveCount(0);

  // Mixed feed on refresh: cached art-1 stays immediately in Italian while brand-new art-4 shows "Traduzione in corso…" then updates
  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: {
      clearDb: false,
      articles: [
        SAMPLE_ARTICLES[0],
        {
          id: "art-4",
          title: "Avoiding Deadlocks in Async Rust",
          url: "https://tokio.rs/blog/avoiding-deadlocks",
          sourceName: "Tokio Blog",
          sourceIconUrl: null,
          publishedAt: new Date(Date.now() - 15 * 60 * 1000).toISOString(),
          readTimeMinutes: 6,
          tags: ["rust"],
          upvotesCount: 88,
          commentsCount: 9,
        },
      ],
      translationDelayMs: 650,
      translations: {
        "art-4": "Evitare i deadlock in Rust asincrono",
      },
    },
  });

  await page.getByRole("button", { name: /Aggiorna/i }).click();
  await expect(
    page.getByText("Concorrenza strutturata nei servizi Axum"),
  ).toBeVisible();
  await expect(
    page.getByText("Avoiding Deadlocks in Async Rust"),
  ).toBeVisible();
  await expect(page.getByText("Traduzione in corso…")).toHaveCount(1);

  await expect(
    page.getByText("Evitare i deadlock in Rust asincrono"),
  ).toBeVisible();
  await expect(page.getByText("Traduzione in corso…")).toHaveCount(0);
});

test("degrada con grazia mostrando il titolo inglese e Traduzione non disponibile se il provider LLM fallisce", async ({
  page,
  request,
}) => {
  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: {
      clearDb: true,
      articles: SAMPLE_ARTICLES,
      translationDelayMs: 120,
      translationError: "llm timeout",
    },
  });

  await page.goto("/");
  await page.getByLabel(/Passcode/i).fill("passcode-e2e-2026");
  await page.getByRole("button", { name: /Entra/i }).click();

  await expect(
    page.getByText("Structured Concurrency in Axum Services"),
  ).toBeVisible();
  await expect(
    page.getByText("Traduzione non disponibile").first(),
  ).toBeVisible();
});

test("mostra un messaggio d'errore chiaro in italiano con azione Riprova e preserva le notizie se Aggiorna fallisce", async ({
  page,
  request,
}) => {
  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: { clearDb: true, error: "upstream timeout", articles: [] },
  });

  await page.goto("/");
  await page.getByLabel(/Passcode/i).fill("passcode-e2e-2026");
  await page.getByRole("button", { name: /Entra/i }).click();

  await expect(
    page.getByText(/Impossibile recuperare le notizie da daily\.dev/i),
  ).toBeVisible();

  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: {
      clearDb: false,
      articles: SAMPLE_ARTICLES,
      translations: SAMPLE_TRANSLATIONS,
    },
  });

  await page.getByRole("button", { name: /Riprova/i }).click();
  await expect(
    page.getByText("Concorrenza strutturata nei servizi Axum"),
  ).toBeVisible();

  await request.post("http://127.0.0.1:3100/__e2e/configure", {
    data: { clearDb: false, error: "temporary outage", articles: [] },
  });
  await page.getByRole("button", { name: /Aggiorna/i }).click();
  await expect(
    page.getByText(/Impossibile recuperare le notizie da daily\.dev/i),
  ).toBeVisible();
  await expect(
    page.getByText("Concorrenza strutturata nei servizi Axum"),
  ).toBeVisible();
});
