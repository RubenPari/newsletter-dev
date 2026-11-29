import { expect, test } from "@playwright/test";

const PASSCODE = "passcode-e2e-2026";
const E2E_API = "http://127.0.0.1:3100";

async function login(page: import("@playwright/test").Page) {
  await page.goto("/");
  await page.getByLabel("Passcode").fill(PASSCODE);
  await page.getByRole("button", { name: "Entra" }).click();
  await expect(page.getByRole("heading", { name: "Per te" })).toBeVisible();
}

test.describe("Scheda di lettura laterale (#6)", () => {
  test("apre e chiude con Esc/pulsante, mostra TL;DR in italiano, community, toggle lingua e link", async ({
    page,
    request,
  }) => {
    const res = await request.post(`${E2E_API}/__e2e/configure`, {
      data: {
        clearDb: true,
        articles: [
          {
            id: "drawer-tldr",
            title: "Rust Async Patterns in 2026",
            url: "https://blog.example.dev/rust-async-2026",
            sourceName: "Rust Blog",
            publishedAt: "2026-04-12T08:00:00Z",
            readTimeMinutes: 6,
            tags: ["rust", "async"],
            upvotesCount: 84,
            commentsCount: 19,
          },
          {
            id: "drawer-fallback",
            title: "Zero-Downtime Postgres Migrations",
            url: "https://db.example.dev/pg-migrations",
            sourceName: "DB Weekly",
            publishedAt: "2026-04-12T07:00:00Z",
            readTimeMinutes: 5,
            tags: ["postgres"],
            upvotesCount: 41,
            commentsCount: 0,
          },
        ],
        translations: {
          "drawer-tldr": "Pattern asincroni in Rust nel 2026",
          "drawer-fallback": "Migrazioni Postgres senza downtime",
        },
        postDetails: {
          "drawer-tldr": {
            summary: "- Structured concurrency simplifies cancellation\n- Fewer pinned futures needed",
            commentsPermalink: "https://app.daily.dev/posts/drawer-tldr",
            comments: [
              "Structured concurrency saved us from leaked tasks in production.",
            ],
          },
          "drawer-fallback": {
            summary: null,
            commentsPermalink: "https://app.daily.dev/posts/drawer-fallback",
            comments: [],
          },
        },
        extractedTexts: {
          "https://db.example.dev/pg-migrations":
            "Use expand-and-contract migrations to avoid locking tables.",
        },
      },
    });
    expect(res.ok()).toBeTruthy();

    await login(page);

    // 1. Open first card (with TL;DR + comments)
    await page
      .getByRole("button", { name: "Pattern asincroni in Rust nel 2026" })
      .click();

    const drawer = page.getByTestId("reading-drawer");
    await expect(drawer).toBeVisible();
    await expect(
      drawer.getByRole("heading", { name: "Pattern asincroni in Rust nel 2026" }),
    ).toBeVisible();
    await expect(
      drawer.getByText("[IT] - Structured concurrency simplifies cancellation"),
    ).toBeVisible();

    // Community box visible
    const community = drawer.getByTestId("community-summary");
    await expect(community).toBeVisible();
    await expect(community).toContainText("In sintesi dalla community");
    await expect(community).toContainText(
      "Structured concurrency saved us from leaked tasks in production.",
    );

    // Primary and secondary links
    const originalLink = drawer.getByRole("link", {
      name: "Leggi articolo originale ↗",
    });
    await expect(originalLink).toHaveAttribute(
      "href",
      "https://blog.example.dev/rust-async-2026",
    );
    await expect(originalLink).toHaveAttribute("target", "_blank");

    const discussionLink = drawer.getByRole("link", {
      name: "Discussione su daily.dev ↗",
    });
    await expect(discussionLink).toHaveAttribute(
      "href",
      "https://app.daily.dev/posts/drawer-tldr",
    );

    // 2. Toggle Italiano <-> Originale (Inglese)
    await drawer.getByRole("button", { name: "Originale (Inglese)" }).click();
    await expect(
      drawer.getByRole("heading", { name: "Rust Async Patterns in 2026" }),
    ).toBeVisible();
    await expect(
      drawer.getByText("Structured concurrency simplifies cancellation"),
    ).toBeVisible();

    await drawer.getByRole("button", { name: "Italiano" }).click();
    await expect(
      drawer.getByRole("heading", { name: "Pattern asincroni in Rust nel 2026" }),
    ).toBeVisible();

    // 3. Close with Esc
    await page.keyboard.press("Escape");
    await expect(drawer).toBeHidden();

    // 4. Open second card (fallback extraction, no comments)
    await page
      .getByRole("button", { name: "Migrazioni Postgres senza downtime" })
      .click();
    await expect(drawer).toBeVisible();
    await expect(
      drawer.getByText("Estratto dall'articolo originale"),
    ).toBeVisible();
    await expect(
      drawer.getByText(
        "[IT] Use expand-and-contract migrations to avoid locking tables.",
      ),
    ).toBeVisible();
    await expect(drawer.getByTestId("community-summary")).toHaveCount(0);

    // 5. Close via close button
    await drawer
      .getByRole("button", { name: "Chiudi scheda di lettura" })
      .click();
    await expect(drawer).toBeHidden();
  });

  test("degrada in modo grazioso se la traduzione fallisce e permette Riprova traduzione", async ({
    page,
    request,
  }) => {
    const res = await request.post(`${E2E_API}/__e2e/configure`, {
      data: {
        clearDb: true,
        articles: [
          {
            id: "drawer-retry",
            title: "Understanding HTTP/3 Congestion Control",
            url: "https://net.example.dev/http3",
            sourceName: "Net Journal",
            publishedAt: "2026-04-12T06:00:00Z",
            readTimeMinutes: 7,
            tags: ["networking"],
            upvotesCount: 25,
            commentsCount: 2,
          },
        ],
        translations: {
          "drawer-retry": "Capire il controllo congestione HTTP/3",
        },
        postDetails: {
          "drawer-retry": {
            summary: "QUIC implements congestion control at the transport layer.",
            commentsPermalink: "https://app.daily.dev/posts/drawer-retry",
            comments: [],
          },
        },
        detailLlmError: "LLM temporaneamente non raggiungibile",
      },
    });
    expect(res.ok()).toBeTruthy();

    await login(page);

    await page
      .getByRole("button", { name: "Capire il controllo congestione HTTP/3" })
      .click();

    const drawer = page.getByTestId("reading-drawer");
    await expect(drawer).toBeVisible();
    await expect(
      drawer.getByText("Traduzione non riuscita al momento"),
    ).toBeVisible();
    await expect(
      drawer.getByText(
        "QUIC implements congestion control at the transport layer.",
      ),
    ).toBeVisible();

    // Recover LLM and click "Riprova traduzione"
    const recoverRes = await request.post(`${E2E_API}/__e2e/configure`, {
      data: {
        translations: {
          "drawer-retry": "Capire il controllo congestione HTTP/3",
        },
        postDetails: {
          "drawer-retry": {
            summary: "QUIC implements congestion control at the transport layer.",
            commentsPermalink: "https://app.daily.dev/posts/drawer-retry",
            comments: [],
          },
        },
        detailLlmError: null,
      },
    });
    expect(recoverRes.ok()).toBeTruthy();

    await drawer.getByRole("button", { name: "Riprova traduzione" }).click();
    await expect(
      drawer.getByText(
        "[IT] QUIC implements congestion control at the transport layer.",
      ),
    ).toBeVisible();
    await expect(
      drawer.getByText("Traduzione non riuscita al momento"),
    ).toHaveCount(0);
  });
});
