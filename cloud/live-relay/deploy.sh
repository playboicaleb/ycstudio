#!/bin/sh
# Deploys the live relay (worker.js): CLOUDFLARE_ACCOUNT_ID=… CLOUDFLARE_API_TOKEN=… cloud/live-relay/deploy.sh
set -eu
cd "$(dirname "$0")"
exec npx --yes wrangler@4 deploy
