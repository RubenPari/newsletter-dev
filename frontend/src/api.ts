export interface Article {
  id: string;
  title: string;
  url: string;
  sourceName: string;
  sourceIconUrl: string | null;
  publishedAt: string;
  readTimeMinutes: number | null;
  tags: string[];
  upvotesCount: number;
  commentsCount: number;
}

export interface FeedResponse {
  articles: Article[];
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

export async function fetchForYouFeed(refresh = false): Promise<FeedResponse> {
  const endpoint = refresh ? "/api/feeds/foryou/refresh" : "/api/feeds/foryou";
  const method = refresh ? "POST" : "GET";
  let res: Response;
  try {
    res = await fetch(endpoint, {
      method,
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
    throw new Error(
      await parseError(
        res,
        "Impossibile recuperare le notizie da daily.dev in questo momento. Riprova tra poco.",
      ),
    );
  }

  return (await res.json()) as FeedResponse;
}
