#!/bin/sh
# Refait les captures du README (docs/images/*.png) depuis docs/captures.html : l'interface avec un
# backend simulé et des données de démo, photographiée par Chrome sans fenêtre, en 1440 × 900 @2x.
# Il faut le serveur de développement lancé (`pnpm dev` ou `pnpm tauri dev`).
set -eu

CHROME="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"
URL="${URL:-http://localhost:1420/docs/captures.html}"
OUT="$(cd "$(dirname "$0")/.." && pwd)/docs/images"

for scene in session permission changes settings; do
  "$CHROME" --headless=new --force-device-scale-factor=2 --window-size=1440,900 \
    --virtual-time-budget=15000 --screenshot="$OUT/$scene.png" "$URL#$scene" >/dev/null 2>&1
  echo "$OUT/$scene.png"
done
