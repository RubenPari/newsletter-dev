export type TranslationStatus = "pending" | "ready" | "failed";
export type DetailStatus = "none" | "ready" | "failed";
export type SummarySource = "daily_dev" | "article_fallback";
export type FeedView = "foryou" | "popular" | "discussed";

export type FeedFilter =
  | { kind: "view"; view: FeedView }
  | { kind: "tag"; tag: string }
  | { kind: "search"; query: string };

export interface Article {
  id: string;
  title: string;
  translatedTitle: string | null;
  translationStatus: TranslationStatus;
  url: string;
  sourceName: string;
  sourceIconUrl: string | null;
  publishedAt: string;
  readTimeMinutes: number | null;
  tags: string[];
  upvotesCount: number;
  commentsCount: number;
}

export interface ArticleTranslationState {
  id: string;
  translatedTitle: string | null;
  translationStatus: TranslationStatus;
}

export interface ArticleDetail {
  id: string;
  title: string;
  translatedTitle: string | null;
  translationStatus: TranslationStatus;
  url: string;
  sourceName: string;
  sourceIconUrl: string | null;
  publishedAt: string;
  readTimeMinutes: number | null;
  tags: string[];
  upvotesCount: number;
  commentsCount: number;
  commentsPermalink: string | null;
  originalSummary: string | null;
  summarySource: SummarySource | null;
  translatedSummary: string | null;
  communitySummary: string | null;
  detailStatus: DetailStatus;
}

export interface FeedResponse {
  articles: Article[];
  nextCursor: string | null;
  fetchedAt: string;
}

export class UnauthorizedError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "UnauthorizedError";
  }
}

async function parseError(res: Response, fallback: string): Promise<string> {
  try {
    const body = (await res.json()) as { error?: string };
    return body.error ?? fallback;
  } catch {
    return fallback;
  }
}

async function authenticatedFetch(
  endpoint: string,
  init: RequestInit,
  fallbackError: string,
): Promise<Response> {
  let res: Response;
  try {
    res = await fetch(endpoint, {
      ...init,
      credentials: "same-origin",
    });
  } catch {
    throw new Error(
      "Impossibile contattare il server. Controlla la connessione e riprova.",
    );
  }

  if (res.status === 401) {
    throw new UnauthorizedError(
      await parseError(
        res,
        "Sessione scaduta. Inserisci di nuovo il passcode.",
      ),
    );
  }

  if (!res.ok) {
    throw new Error(await parseError(res, fallbackError));
  }

  return res;
}

export async function fetchSession(): Promise<boolean> {
  const res = await fetch("/api/auth/session", { credentials: "same-origin" });
  if (!res.ok) return false;
  const data = (await res.json()) as { authenticated?: boolean };
  return Boolean(data.authenticated);
}

export async function loginWithPasscode(passcode: string): Promise<void> {
  let res: Response;
  try {
    res = await fetch("/api/auth/login", {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ passcode }),
    });
  } catch {
    throw new Error("Connessione al server non riuscita. Riprova.");
  }

  if (!res.ok) {
    throw new Error(await parseError(res, "Passcode non valido."));
  }
}

function buildFeedEndpoint(
  filter: FeedFilter,
  cursor: string | null | undefined,
  refresh: boolean,
): { url: string; method: "GET" | "POST" } {
  const isRefresh = refresh && !cursor;
  const method = isRefresh ? "POST" : "GET";
  const params = new URLSearchParams();

  let path: string;
  switch (filter.kind) {
    case "view":
      path = `/api/feeds/${filter.view}${isRefresh ? "/refresh" : ""}`;
      break;
    case "tag":
      path = `/api/feeds/tag/${encodeURIComponent(filter.tag)}${isRefresh ? "/refresh" : ""}`;
      break;
    case "search":
      path = `/api/search/posts${isRefresh ? "/refresh" : ""}`;
      params.set("q", filter.query);
      break;
  }

  if (cursor) {
    params.set("cursor", cursor);
  }

  const qs = params.toString();
  return { url: qs ? `${path}?${qs}` : path, method };
}

export async function fetchFeed(
  filter: FeedFilter,
  options: { cursor?: string | null; refresh?: boolean } = {},
): Promise<FeedResponse> {
  const { url, method } = buildFeedEndpoint(
    filter,
    options.cursor,
    Boolean(options.refresh),
  );
  const res = await authenticatedFetch(
    url,
    { method },
    "Impossibile recuperare le notizie da daily.dev in questo momento. Riprova tra poco.",
  );
  return (await res.json()) as FeedResponse;
}

export async function pollArticleTranslations(
  ids: string[],
): Promise<ArticleTranslationState[]> {
  if (ids.length === 0) return [];

  const res = await authenticatedFetch(
    "/api/articles/translations",
    {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ ids }),
    },
    "Impossibile verificare lo stato delle traduzioni.",
  );

  const body = (await res.json()) as { items: ArticleTranslationState[] };
  return body.items;
}

export async function fetchArticleDetail(id: string): Promise<ArticleDetail> {
  const res = await authenticatedFetch(
    `/api/articles/${encodeURIComponent(id)}/detail`,
    { method: "GET" },
    "Impossibile caricare la scheda di lettura. Riprova tra poco.",
  );
  return (await res.json()) as ArticleDetail;
}

export async function retryArticleDetail(id: string): Promise<ArticleDetail> {
  const res = await authenticatedFetch(
    `/api/articles/${encodeURIComponent(id)}/detail/retry`,
    { method: "POST" },
    "Impossibile riprovare la traduzione in questo momento.",
  );
  return (await res.json()) as ArticleDetail;
}
