# Stage 1: Build Vue 3 SPA
FROM node:22-alpine AS frontend-builder
RUN corepack enable
WORKDIR /build/frontend
COPY frontend/package.json frontend/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY frontend/ ./
RUN pnpm run build

# Stage 2: Build Rust Axum release binary
FROM rust:slim-bookworm AS backend-builder
WORKDIR /build/backend
COPY backend/Cargo.toml backend/Cargo.lock ./
RUN mkdir -p src \
    && printf "fn main() {}\n" > src/main.rs \
    && touch src/lib.rs \
    && cargo build --release --locked --bin newsletter-dev-backend \
    && rm -rf src
COPY backend/migrations ./migrations
COPY backend/src ./src
RUN touch src/lib.rs src/main.rs \
    && cargo build --release --locked --bin newsletter-dev-backend

# Stage 3: Minimal production runtime
FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home appuser

WORKDIR /app
COPY --from=backend-builder /build/backend/target/release/newsletter-dev-backend /app/newsletter-dev-backend
COPY --from=frontend-builder /build/frontend/dist /app/static

USER appuser
ENV HOST=0.0.0.0 \
    PORT=8080 \
    STATIC_DIR=/app/static \
    COOKIE_SECURE=true \
    LLM_BASE_URL=http://127.0.0.1:4000/v1 \
    LLM_MODEL=translator

EXPOSE 8080
CMD ["/app/newsletter-dev-backend"]
