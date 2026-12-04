#!/usr/bin/env bash
# Construit Plume.app et le signe avec un identifiant stable.
#
# Pourquoi ce script plutôt que `npm run tauri dev` : en développement, Tauri
# lance un exécutable nu signé ad hoc dont l'empreinte change à chaque
# recompilation. macOS rattache l'autorisation Accessibilité à cette empreinte,
# donc il la révoque à chaque build et le collage au curseur retombe sur le
# presse-papiers. Un bundle .app signé avec `--identifier com.erouanee.dictee`
# garde au moins un nom stable dans Réglages Système.
#
# Usage :
#   ./scripts/build-app.sh                      # build debug, reste dans target/
#   ./scripts/build-app.sh --release            # build optimisé
#   ./scripts/build-app.sh --release --install  # + copie dans /Applications
#
# --install est ce qui rend l'app visible dans Spotlight : Spotlight n'indexe
# pas les répertoires de build, seulement les emplacements d'applications.

set -euo pipefail
cd "$(dirname "$0")/.."

PROFILE=debug
BUILD_ARGS=(--bundles app --debug)
INSTALL=0
for arg in "$@"; do
  case "$arg" in
    --release) PROFILE=release; BUILD_ARGS=(--bundles app) ;;
    --install) INSTALL=1 ;;
    *) echo "Option inconnue : $arg" >&2; exit 2 ;;
  esac
done

npm run tauri build -- "${BUILD_ARGS[@]}"

APP="src-tauri/target/$PROFILE/bundle/macos/Plume.app"
ID=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$APP/Contents/Info.plist")

# Sans --identifier, codesign en invente un dérivé du nom de fichier, qui
# change d'un build à l'autre.
codesign --force --deep --sign - --identifier "$ID" "$APP"

if [ "$INSTALL" -eq 1 ]; then
  DEST=/Applications/Plume.app
  # Remplacer un bundle pendant que l'app tourne donne une app à moitié écrasée
  # qui plante au lancement suivant : on arrête l'instance d'abord.
  if pgrep -qf "/Applications/Plume.app/Contents/MacOS/"; then
    echo "Arrêt de l'instance en cours…"
    osascript -e 'quit app "Plume"' 2>/dev/null || pkill -f "/Applications/Plume.app/Contents/MacOS/" || true
    sleep 1
  fi
  rm -rf "$DEST"
  cp -R "$APP" "$DEST"
  # Spotlight indexe à la copie, mais un coup de mdimport évite d'attendre.
  mdimport "$DEST" 2>/dev/null || true
  APP="$DEST"
  echo
  echo "Installé : $DEST"
fi

echo
echo "Construit : $APP"
echo "Identifiant : $ID"
echo
echo "Première fois :"
echo "  1. open \"$APP\""
echo "  2. Réglages Système › Confidentialité et sécurité › Accessibilité"
echo "  3. Retirer toute ancienne entrée « Dictee » ou « Plume », puis ajouter ce .app"
echo "  4. Relancer l'app"
