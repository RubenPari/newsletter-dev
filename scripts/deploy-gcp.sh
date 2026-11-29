#!/usr/bin/env bash
set -euo pipefail

: "${GCP_PROJECT_ID:?Imposta GCP_PROJECT_ID}"
: "${GCP_REGION:?Imposta GCP_REGION (es. europe-west8)}"
: "${CLOUD_SQL_CONNECTION_NAME:?Imposta CLOUD_SQL_CONNECTION_NAME (project:region:instance)}"

CLOUD_RUN_SERVICE="${CLOUD_RUN_SERVICE:-newsletter-dev}"
ARTIFACT_REPO="${ARTIFACT_REPO:-newsletter-dev}"
IMAGE_TAG="${IMAGE_TAG:-$(git rev-parse --short HEAD)}"

REGISTRY_PREFIX="${GCP_REGION}-docker.pkg.dev/${GCP_PROJECT_ID}/${ARTIFACT_REPO}"
APP_IMAGE="${REGISTRY_PREFIX}/app:${IMAGE_TAG}"
LITELLM_IMAGE="${REGISTRY_PREFIX}/litellm:${IMAGE_TAG}"

echo "==> Build e push immagine applicazione (linux/amd64): ${APP_IMAGE}"
docker build --platform linux/amd64 -f Dockerfile -t "${APP_IMAGE}" .
docker push "${APP_IMAGE}"

echo "==> Build e push sidecar LiteLLM Proxy (linux/amd64): ${LITELLM_IMAGE}"
docker build --platform linux/amd64 -f Dockerfile.litellm -t "${LITELLM_IMAGE}" .
docker push "${LITELLM_IMAGE}"

RENDERED_MANIFEST="$(mktemp)"
trap 'rm -f "${RENDERED_MANIFEST}"' EXIT

sed \
  -e "s|__CLOUD_RUN_SERVICE__|${CLOUD_RUN_SERVICE}|g" \
  -e "s|__CLOUD_SQL_CONNECTION_NAME__|${CLOUD_SQL_CONNECTION_NAME}|g" \
  -e "s|__APP_IMAGE__|${APP_IMAGE}|g" \
  -e "s|__LITELLM_IMAGE__|${LITELLM_IMAGE}|g" \
  deploy/cloudrun-service.yaml > "${RENDERED_MANIFEST}"

echo "==> Deploy servizio multi-container su Cloud Run (${CLOUD_RUN_SERVICE})"
gcloud run services replace "${RENDERED_MANIFEST}" \
  --project="${GCP_PROJECT_ID}" \
  --region="${GCP_REGION}"

SERVICE_URL="$(gcloud run services describe "${CLOUD_RUN_SERVICE}" \
  --project="${GCP_PROJECT_ID}" \
  --region="${GCP_REGION}" \
  --format='value(status.url)')"

echo "==> Verifica healthcheck e UI su ${SERVICE_URL}"
curl -fsS "${SERVICE_URL}/api/health" >/dev/null
curl -fsS "${SERVICE_URL}/" | grep -q 'id="app"'
echo "==> Rilascio completato: ${SERVICE_URL}"
