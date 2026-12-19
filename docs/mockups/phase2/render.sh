#!/usr/bin/env bash
# Render every mockup page to a PNG next to it: ./render.sh [page.html...]
# Each page sets its own size with <meta name="size" content="WxH">.
set -euo pipefail
cd "$(dirname "$0")"
pages=("$@"); [ ${#pages[@]} -gt 0 ] || pages=(*.html)
for page in "${pages[@]}"; do
  size=$(sed -n 's/.*<meta name="size" content="\([0-9]*x[0-9]*\)".*/\1/p' "$page")
  chromium --headless=new --disable-gpu --hide-scrollbars --force-device-scale-factor=2 \
    --virtual-time-budget=4000 --window-size="${size/x/,}" \
    --screenshot="${page%.html}.png" "file://$PWD/$page" 2>/dev/null
  echo "${page%.html}.png ($size)"
done
