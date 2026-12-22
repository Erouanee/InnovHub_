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

  # Contenu de l'image : l'app, un raccourci vers Applications pour l'installer
  # d'un glisser-déposer, et la marche à suivre tant que l'app n'est pas
  # notarisée (macOS bloque alors la première ouverture).
  cp -R "$APP" "$STAGE/Plume.app"
  ln -s /Applications "$STAGE/Applications"
  cat > "$STAGE/Lisez-moi.txt" <<EOF
Plume $VERSION — dictée vocale 100 % locale pour Mac (Apple Silicon, macOS 13+)

INSTALLER
  Glissez Plume dans le dossier Applications.

PREMIÈRE OUVERTURE
  Plume n'est pas encore notarisée par Apple : macOS bloque la première
  ouverture et affiche « Plume ne peut pas être ouvert ».
  1. Ouvrez Plume une première fois depuis Applications, puis fermez l'alerte.
  2. Réglages Système › Confidentialité et sécurité : en bas, « Plume a été
     bloquée… » › Ouvrir quand même. Confirmez.
  macOS ne le redemandera plus.

AUTORISATIONS
  - Micro : demandé à la première dictée.
  - Accessibilité (pour écrire au curseur) : Réglages Système ›
    Confidentialité et sécurité › Accessibilité › cochez Plume.

UTILISATION
  Plume vit dans la barre des menus. Maintenez ⌥ Espace, parlez, relâchez.

Le modèle de transcription est inclus : Plume n'a jamais besoin d'internet.
EOF

  rm -f "$OUT"
  # ULFO (LZFSE) : lisible depuis macOS 10.11, plus rapide à créer et à ouvrir
  # que zlib. Le modèle, déjà quantifié, ne se compresse presque pas.
  hdiutil create -volname "Plume $VERSION" -srcfolder "$STAGE" -fs HFS+ \
    -format ULFO -ov "$OUT" >/dev/null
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
