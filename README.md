# Rassegna Dev (`newsletter-dev`)

Wrapper editoriale single-user in italiano per `daily.dev` ("Calm Reader"), costruito con **Rust (Axum)**, **Vue 3**, **PostgreSQL** e **LiteLLM Proxy** (`gemini/gemini-2.5-flash`).

## Sviluppo locale

1. Copia `.env.example` in `.env` e valorizza `APP_PASSWORD`, `SESSION_SECRET`, `DAILY_DEV_TOKEN` e `GEMINI_API_KEY`.
2. Avvia PostgreSQL e LiteLLM Proxy:
   ```bash
   docker compose up -d
   ```
3. Avvia il backend Rust (applica automaticamente le migrazioni SQL all'avvio):
   ```bash
   cargo run --manifest-path backend/Cargo.toml
   ```
4. In un secondo terminale avvia il frontend Vue con proxy verso `:3000`:
   ```bash
   pnpm --dir frontend install
   pnpm --dir frontend run dev
   ```

## Test automatici

```bash
# Test integrazione backend su PostgreSQL reale
cargo test --manifest-path backend/Cargo.toml

# Suite end-to-end Playwright (avvia e2e_server + Vite + browser)
pnpm --dir frontend run test:e2e
```

## Deploy su Google Cloud (Cloud Run + Cloud SQL + Secret Manager)

In produzione, un singolo servizio **Cloud Run** esegue:
- **Container `app`** (`Dockerfile`): binario Axum che serve sia `/api/*` e `/api/health` sia il bundle statico compilato di Vue (`/app/static`).
- **Sidecar `litellm`** (`Dockerfile.litellm`): istanza locale di LiteLLM Proxy su `127.0.0.1:4000` configurata con `litellm_config.yaml` (`gemini/gemini-2.5-flash`).

### Segreti richiesti in Google Secret Manager

Crea i seguenti segreti nel progetto GCP (con permesso `roles/secretmanager.secretAccessor` assegnato al Service Account di Cloud Run, più `roles/cloudsql.client`):

- `newsletter-dev-database-url` (es. `postgres://USER:PASS@localhost/newsletter_dev?host=/cloudsql/PROJECT:REGION:INSTANCE`)
- `newsletter-dev-daily-dev-token`
- `newsletter-dev-litellm-master-key`
- `newsletter-dev-gemini-api-key`
- `newsletter-dev-app-password`
- `newsletter-dev-session-secret`

### Rilascio rapido via `gcloud`

```bash
export GCP_PROJECT_ID="il-tuo-progetto"
export GCP_REGION="europe-west8"
export CLOUD_SQL_CONNECTION_NAME="il-tuo-progetto:europe-west8:newsletter-db"

./scripts/deploy-gcp.sh

# Solo al primo deploy, abilita l'invocazione HTTPS pubblica (protetta dal passcode applicativo):
gcloud run services add-iam-policy-binding newsletter-dev \
  --project="${GCP_PROJECT_ID}" \
  --region="${GCP_REGION}" \
  --member="allUsers" \
  --role="roles/run.invoker"
```

### CI/CD automatico (GitHub Actions)

Il workflow `.github/workflows/ci-cd.yml` esegue `clippy`, `cargo test`, `vue-tsc`, build Vite, Playwright E2E e build delle immagini Docker ad ogni push/PR, e pubblica automaticamente su Cloud Run al push su `master`. Configura sul repository GitHub:

- **Secrets**: `GCP_WORKLOAD_IDENTITY_PROVIDER`, `GCP_SERVICE_ACCOUNT`
- **Variables**: `GCP_PROJECT_ID`, `GCP_REGION`, `CLOUD_SQL_CONNECTION_NAME` (opzionali: `CLOUD_RUN_SERVICE`, `ARTIFACT_REPO`)
