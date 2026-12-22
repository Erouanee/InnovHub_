#!/usr/bin/env bash
# Régénère app/dmg/background.tiff (1× et 2× Retina) depuis app/dmg/background.html.
# Le fichier produit est versionné : build-app.sh --dmg n'a jamais besoin du réseau.
# Ce script, lui, charge les polices du site (Google Fonts) le temps du rendu.
set -euo pipefail
cd "$(dirname "$0")/.."

CHROME="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"
[ -x "$CHROME" ] || { echo "Chrome introuvable (variable CHROME)" >&2; exit 1; }

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
SRC="file://$PWD/dmg/background.html"

for scale in 1 2; do
  "$CHROME" --headless=new --disable-gpu --hide-scrollbars --virtual-time-budget=4000 \
    --force-device-scale-factor=$scale --window-size=660,420 \
    --screenshot="$TMP/bg@$scale.png" "$SRC" >/dev/null 2>&1
done
# Chrome peut rendre une fenêtre un peu plus haute : on recadre au pixel près.
sips -c 420 660 "$TMP/bg@1.png" >/dev/null
sips -c 840 1320 "$TMP/bg@2.png" >/dev/null
sips -s dpiWidth 144 -s dpiHeight 144 "$TMP/bg@2.png" >/dev/null

tiffutil -cathidpicheck "$TMP/bg@1.png" "$TMP/bg@2.png" -out dmg/background.tiff >/dev/null
echo "Écrit : dmg/background.tiff"
