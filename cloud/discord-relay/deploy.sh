#!/bin/sh
# Deploys the Discord relay (worker.js): CLOUDFLARE_ACCOUNT_ID=… CLOUDFLARE_API_TOKEN=… cloud/discord-relay/deploy.sh
set -eu
cd "$(dirname "$0")"
exec npx --yes wrangler@4 deploy
