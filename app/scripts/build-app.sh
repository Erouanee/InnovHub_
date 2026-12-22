#!/usr/bin/env bash
# Construit Plume.app, y embarque le modèle Whisper, la signe avec un
# identifiant stable et, sur demande, l'installe ou en fait un .dmg.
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
#   ./scripts/build-app.sh --dmg                # build optimisé + release/Plume-<version>.dmg
#   ./scripts/build-app.sh --no-model           # sans embarquer le modèle (app de 11 Mo)
#
# Le modèle est embarqué dans Plume.app/Contents/Resources/models/ : une app
# installée depuis le .dmg n'a jamais besoin du réseau, pas même au premier
# lancement. Il n'est pas déclaré dans les ressources de Tauri, qui le
# recopieraient à chaque `cargo build` et feraient échouer la CI, où il n'est
# pas. La copie se fait ici, par clonage APFS (`cp -c`) : instantanée.
#
# --install est ce qui rend l'app visible dans Spotlight : Spotlight n'indexe
# pas les répertoires de build, seulement les emplacements d'applications.

set -euo pipefail
cd "$(dirname "$0")/.."

PROFILE=debug
BUILD_ARGS=(--bundles app --debug)
INSTALL=0
DMG=0
EMBED=1
for arg in "$@"; do
  case "$arg" in
    --release) PROFILE=release; BUILD_ARGS=(--bundles app) ;;
    --install) INSTALL=1 ;;
    --dmg) DMG=1; PROFILE=release; BUILD_ARGS=(--bundles app) ;;
    --no-model) EMBED=0 ;;
    *) echo "Option inconnue : $arg" >&2; exit 2 ;;
  esac
done

# Modèle à embarquer : celui des réglages par défaut, avec l'empreinte que
# vérifie download-model.sh. Un modèle corrompu ne part jamais dans un .dmg.
MODEL_NAME="ggml-large-v3-turbo-q5_0.bin"
MODEL_SHA256="394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2"
MODEL_SRC="${DICTEE_MODELS_DIR:-$HOME/Library/Application Support/com.erouanee.dictee/models}/$MODEL_NAME"

if [ "$EMBED" -eq 1 ]; then
  if [ ! -f "$MODEL_SRC" ]; then
    if [ "$DMG" -eq 1 ]; then
      echo "Modèle absent : $MODEL_SRC" >&2
      echo "Un .dmg sans modèle ne transcrirait rien. Lancez d'abord ./scripts/download-model.sh" >&2
      exit 1
    fi
    echo "Modèle absent, l'app sera construite sans (./scripts/download-model.sh pour l'ajouter)."
    EMBED=0
  else
    echo "Vérification SHA-256 du modèle…"
    if ! echo "$MODEL_SHA256  $MODEL_SRC" | shasum -a 256 -c --status; then
      echo "ÉCHEC : l'empreinte du modèle ne correspond pas. Retéléchargez-le avec ./scripts/download-model.sh" >&2
      exit 1
    fi
  fi
fi

npm run tauri build -- "${BUILD_ARGS[@]}"

APP="src-tauri/target/$PROFILE/bundle/macos/Plume.app"
ID=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$APP/Contents/Info.plist")
VERSION=$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$APP/Contents/Info.plist")

# Avant la signature : un fichier ajouté après invaliderait le sceau de l'app.
if [ "$EMBED" -eq 1 ]; then
  mkdir -p "$APP/Contents/Resources/models"
  rm -f "$APP/Contents/Resources/models/$MODEL_NAME"
  cp -c "$MODEL_SRC" "$APP/Contents/Resources/models/$MODEL_NAME" 2>/dev/null \
    || cp "$MODEL_SRC" "$APP/Contents/Resources/models/$MODEL_NAME"
  echo "Modèle embarqué : $(du -h "$APP/Contents/Resources/models/$MODEL_NAME" | cut -f1)"
fi

# Sans --identifier, codesign en invente un dérivé du nom de fichier, qui
# change d'un build à l'autre.
codesign --force --deep --sign - --identifier "$ID" "$APP"
codesign --verify --deep --strict "$APP"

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
  echo
  echo "Installé : $DEST"
fi

if [ "$DMG" -eq 1 ]; then
  OUT_DIR=release
  OUT="$OUT_DIR/Plume-$VERSION.dmg"
  STAGE=$(mktemp -d)
  trap 'rm -rf "$STAGE"' EXIT
  mkdir -p "$OUT_DIR"

  # Contenu de l'image : l'app et un raccourci vers Applications, posés sur un
  # fond aux couleurs du site (dmg/background.tiff, régénéré par
  # make-dmg-background.sh) qui rappelle aussi l'étape « Ouvrir quand même ».
  VOL="Plume $VERSION"
  if [ -e "/Volumes/$VOL" ]; then
    echo "Un volume « $VOL » est déjà monté : éjectez-le avant de refaire le .dmg." >&2
    exit 1
  fi
  cp -R "$APP" "$STAGE/Plume.app"
  ln -s /Applications "$STAGE/Applications"
  mkdir "$STAGE/.background"
  cp dmg/background.tiff "$STAGE/.background/background.tiff"

  # 1. Image modifiable, le temps que Finder enregistre la mise en page.
  RW="$STAGE.rw.dmg"
  trap 'hdiutil detach "/Volumes/$VOL" -force >/dev/null 2>&1 || true; rm -rf "$STAGE" "$RW"' EXIT
  hdiutil create -volname "$VOL" -srcfolder "$STAGE" -fs HFS+ -format UDRW -ov "$RW" >/dev/null
  hdiutil attach "$RW" -readwrite -noverify -noautoopen >/dev/null
  MNT="/Volumes/$VOL"

  # 2. Mise en page : fenêtre de 660 × 420 sans barre d'outils, grandes icônes
  #    posées sur les emplacements dessinés dans le fond. Les noms y sont
  #    dessinés en clair : Finder écrit les siens en noir sur un fond
  #    personnalisé, invisibles sur les cartes noires. Finder l'enregistre
  #    dans le .DS_Store du volume. Première fois : macOS demande d'autoriser
  #    le terminal à piloter Finder.
  osascript <<OSA
tell application "Finder"
  tell disk "$VOL"
    open
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set the bounds of container window to {200, 120, 860, 568}
    set opts to the icon view options of container window
    set arrangement of opts to not arranged
    set icon size of opts to 112
    set text size of opts to 13
    set label position of opts to bottom
    set shows item info of opts to false
    set background picture of opts to file ".background:background.tiff"
    set position of item "Plume.app" of container window to {170, 206}
    set position of item "Applications" of container window to {490, 206}
    close
    open
    update without registering applications
    delay 2
    close
  end tell
end tell
OSA
  # Icône du volume : posée après Finder, qui retire un .VolumeIcon.icns
  # présent avant son passage.
  cp src-tauri/icons/icon.icns "$MNT/.VolumeIcon.icns"
  SetFile -a C "$MNT" 2>/dev/null || true
  sync
  rm -rf "$MNT/.fseventsd"
  hdiutil detach "$MNT" >/dev/null

  # 3. Image finale compressée, en lecture seule.
  rm -f "$OUT"
  # ULFO (LZFSE) : lisible depuis macOS 10.11, plus rapide à créer et à ouvrir
  # que zlib. Le modèle, déjà quantifié, ne se compresse presque pas.
  hdiutil convert "$RW" -format ULFO -ov -o "$OUT" >/dev/null
  SHA=$(shasum -a 256 "$OUT" | cut -d' ' -f1)
  echo
  echo "Image disque : $OUT ($(du -h "$OUT" | cut -f1))"
  echo "SHA-256      : $SHA"
fi

echo
echo "Construit : $APP"
echo "Version : $VERSION · Identifiant : $ID"
if [ "$INSTALL" -eq 1 ]; then
  echo
  echo "Première fois :"
  echo "  1. open /Applications/Plume.app"
  echo "  2. Réglages Système › Confidentialité et sécurité › Accessibilité"
  echo "  3. Retirer toute ancienne entrée « Dictee » ou « Plume », puis ajouter ce .app"
  echo "  4. Relancer l'app"
fi
