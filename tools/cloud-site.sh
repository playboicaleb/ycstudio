#!/bin/sh
# The cloud site (Cloudflare Pages, see cloud/README.md) from a web build: `tools/cloud-site.sh <dist> <site>` makes
# <site> the library page at `/`, the editor at `/studio.html` (the build's index.html with cloud/site/studio-cloud.js
# loaded first), and the API in `functions/`. <dist> is tools/web-dist.sh's output; its content/ is copied too unless
# <site> already has it.
set -eu
cd "$(dirname "$0")/.."
dist=$1 site=$2
mkdir -p "$site"
find "$site" -maxdepth 1 -type f \( -name 'honeydew-*' -o -name 'yc-logo-*' -o -name '*.html' -o -name '*.html.gz' \) -delete
rm -rf "$site/snippets" "$site/functions"
for f in "$dist"/*; do
    case $(basename "$f") in
    content) [ -d "$site/content" ] || cp -r "$f" "$site/" ;;
    index.html | index.html.gz) ;;
    *) cp -r "$f" "$site/" ;;
    esac
done
# deploy/_headers caches every .js for good, but a snippet keeps its path when its content changes: an import map gives
# each one a URL with its content's hash.
imports=$(cd "$site" && find snippets -name '*.js' | sort | while read -r f; do
    printf '"./%s":"./%s?v=%s",' "$f" "$f" "$(sha256sum "$f" | cut -c1-12)"
done)
map="<script type=\"importmap\">{\"imports\":{${imports%,}}}</script>"
# The editor: the cloud hook inline, right after the charset, (deploy/_headers caches every .js for good) before the build's own scripts.
awk -v lib=cloud/site/yc-lib.js -v beats=cloud/site/beats.js -v bar=cloud/site/studio-bar.js -v plugins=cloud/site/plugins.js -v panels=cloud/site/panels.js -v win=cloud/site/mac-window.js -v hook=cloud/site/studio-cloud.js -v discord=cloud/site/discord.js -v map="$map" '
    /<meta charset/ && !done {
        print; print "    " map; print "    <script>"
        while ((getline line < lib) > 0) print line
        while ((getline line < beats) > 0) print line
        while ((getline line < bar) > 0) print line
        while ((getline line < plugins) > 0) print line
        while ((getline line < panels) > 0) print line
        while ((getline line < win) > 0) print line
        while ((getline line < hook) > 0) print line
        while ((getline line < discord) > 0) print line
        print "    </script>"; done = 1; next
    }
    { print }' "$dist/index.html" >"$site/studio.html"
grep -q 'ycstudioCloud' "$site/studio.html"
gzip -9 -k -n -f "$site/studio.html"
# The library page, with the shared code inline where it says <!-- yc-lib --> and <!-- yc-beats -->.
set -- "$dist"/*_bg.wasm
engine=$(basename "$1" _bg.wasm)
awk -v engine="$engine" -v lib=cloud/site/yc-lib.js -v beats=cloud/site/beats.js -v plugins=cloud/site/plugins.js -v panels=cloud/site/panels.js -v mac=cloud/site/mac.js -v win=cloud/site/mac-window.js -v files=cloud/site/mac-browser.js -v projects=cloud/site/projects.js -v map="$map" '
    /<!-- yc-plugins -->/ { print "<script>"; while ((getline line < plugins) > 0) print line; while ((getline line < panels) > 0) print line; while ((getline line < mac) > 0) print line; while ((getline line < win) > 0) print line; while ((getline line < files) > 0) print line; print "</script>"; next }
    /<!-- yc-projects -->/ { print "<script>"; while ((getline line < projects) > 0) print line; print "</script>"; next }
    /<!-- yc-beats -->/ { print map; print "<script>globalThis.ycEngineFile=\"./" engine "\";"; while ((getline line < beats) > 0) print line; print "</script>"; next }
    /<!-- yc-lib -->/ { print "<script>"; while ((getline line < lib) > 0) print line; print "</script>"; next }
    { print }' cloud/site/index.html >"$site/index.html"
grep -q 'const ycLib' "$site/index.html"
grep -q 'ycBeats = ' "$site/index.html"
grep -q 'ycPlugins = ' "$site/index.html"
grep -q 'ycProjects = ' "$site/index.html"
rm -rf "$site/drums"
cp -r cloud/site/drums "$site/drums"
cp cloud/site/privacidad.html cloud/site/terminos.html "$site/"
cp -r cloud/functions "$site/functions"
# Where browsers look without being told, and the former icon's addresses, which they may still remember.
cp cloud/site/favicon.ico "$site/favicon.ico"
cp assets/branding/yc-logo-180.png "$site/apple-touch-icon.png"
cp assets/branding/yc-logo-180.png "$site/apple-touch-icon-precomposed.png"
for n in 16 32; do cp "assets/branding/yc-logo-$n.png" "$site/honeydew-$n.png"; done
touch "$site/.nojekyll"
