#!/usr/bin/env bash
# Start the LiteLLM proxy for local Ontographia LLM E2E (Docker only).
#
# Usage:
#   ./scripts/litellm/start.sh              # Docker (only supported mode)
#   ./scripts/litellm/start.sh --docker     # same; kept as a no-op for compatibility
#
# Prerequisites:
#   - Docker (the proxy runs from a pinned image)
#   - 1Password CLI `op`, signed in
#   - Vault `ontographia-dev` with items litellm-upstream and neo4j-local
#   - Template: scripts/litellm/.env.op (override: LITELLM_OP_ENV_FILE)
#   See docs/litellm-local.md
#
# Then in another terminal:
#   source scripts/litellm/use-provider.sh openai   # or gemini-3.7 | gemini-3.8 | cursor
#   ./scripts/litellm/run-e2e.sh openai "..." --execute --password "$NEO4J_PASSWORD"

set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CONFIG="$DIR/config.yaml"
PORT="${LITELLM_PORT:-4000}"

case "${1:-}" in
  "" | --docker) ;;
  *)
    echo "usage: $0 [--docker]" >&2
    echo "  Docker is the only supported mode (see docs/litellm-local.md)" >&2
    exit 2
    ;;
esac

if ! command -v docker >/dev/null 2>&1; then
  echo "error: docker not found on PATH; required to run the LiteLLM image" >&2
  echo "  install: https://docs.docker.com/get-docker/" >&2
  exit 1
fi

# shellcheck disable=SC1091
source "$DIR/_lib.sh"

litellm_require_op_ready

export LITELLM_PORT="$PORT"

# Pin v1.106.5 by digest. Do not use main-stable/latest: those tags pointed at
# the compromised v1.107.0 image on 2026-10-21.
# `op run` injects provider keys into this process env; docker run -e forwards them.
echo "Starting LiteLLM on http://127.0.0.1:${PORT} (config: ${CONFIG})"
echo "  env template: $(litellm_op_env_file)"
exec op run --env-file "$(litellm_op_env_file)" \
  -- docker run --rm \
    -p "${PORT}:${PORT}" \
    -v "$CONFIG:/app/config.yaml:ro" \
    -e OPENAI_API_KEY \
    -e GEMINI_API_KEY \
    -e ANTHROPIC_API_KEY \
    -e CURSOR_API_KEY \
    -e LITELLM_MASTER_KEY \
    ghcr.io/berriai/litellm:v1.106.5@sha256:7d6ae6c8d73d1b6aea4cb75d07c4a8a953f0809b0764522b8eab693734c5e905 \
    --config /app/config.yaml --port "$PORT" --host 0.0.0.0
