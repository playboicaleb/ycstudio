#!/bin/sh
# Deploys the background import Worker (worker.js) with its D1 binding and its every-minute schedule.
#   CLOUDFLARE_ACCOUNT_ID=… CLOUDFLARE_API_TOKEN=… D1_ID=… cloud/import-cron/deploy.sh
set -eu
cd "$(dirname "$0")"
api=https://api.cloudflare.com/client/v4/accounts/$CLOUDFLARE_ACCOUNT_ID/workers/scripts/yc-import-cron
auth="Authorization: Bearer $CLOUDFLARE_API_TOKEN"
meta='{"main_module":"worker.js","compatibility_date":"2026-12-01","bindings":[{"type":"d1","name":"DB","id":"'$D1_ID'"}]}'
curl -sS --fail-with-body -X PUT -H "$auth" -F "metadata=$meta;type=application/json" \
    -F "worker.js=@worker.js;type=application/javascript+module" "$api"
curl -sS --fail-with-body -X PUT -H "$auth" -H "content-type: application/json" -d '[{"cron":"* * * * *"}]' "$api/schedules"
