#!/usr/bin/env bash
# Vérifie à l'exécution que Plume ne touche pas au réseau.
#
# Complète `src-tauri/tests/zero_network.rs` (sources, configuration,
# dépendances, vérifiés à chaque `cargo test`) par trois preuves sur ce qui
# tourne vraiment :
#
#   1. Binaire : il n'importe aucune fonction réseau du système (socket,
#      connect, getaddrinfo, NSURLSession, Network.framework…).
#   2. Transcription réelle avec le réseau coupé par le noyau : la même chaîne
#      que l'app (Whisper compris) tourne sous `sandbox-exec (deny network*)`.
#   3. App lancée : `lsof` ne lui voit aucune socket réseau, échantillonné
#      pendant plusieurs secondes.
#
# Usage :
#   ./scripts/check-no-network.sh            # tout
#   ./scripts/check-no-network.sh --quick    # binaire et app seulement (pas de build)
#   SECONDS_TO_WATCH=30 ./scripts/check-no-network.sh
#
# Limite connue : l'interface est un WKWebView, dont macOS fait tourner le
# réseau dans un processus système à part (com.apple.WebKit.Networking). Il
# n'est pas surveillé ici ; c'est la CSP, testée dans zero_network.rs, qui
# interdit à l'interface toute origine externe.

set -uo pipefail
cd "$(dirname "$0")/.."

QUICK=0
for arg in "$@"; do
  case "$arg" in
    --quick) QUICK=1 ;;
    *) echo "Option inconnue : $arg" >&2; exit 2 ;;
  esac
done

WATCH=${SECONDS_TO_WATCH:-10}
MODEL="$HOME/Library/Application Support/com.erouanee.dictee/models/ggml-large-v3-turbo-q5_0.bin"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

FAILED=0
pass() { printf '  \033[32mOK\033[0m     %s\n' "$1"; }
fail() { printf '  \033[31mÉCHEC\033[0m  %s\n' "$1"; FAILED=1; }
skip() { printf '  \033[33mIGNORÉ\033[0m %s\n' "$1"; }

# Binaire à examiner : l'app installée, sinon le build de release.
BIN=/Applications/Plume.app/Contents/MacOS/dictee
[ -x "$BIN" ] || BIN=src-tauri/target/release/dictee

echo "1. Binaire : aucune fonction réseau importée"
if [ -x "$BIN" ]; then
  # Symboles non définis = fonctions que le binaire demande au système.
  HITS=$(nm -u "$BIN" | grep -E '^_(socket|connect|bind|listen|accept|getaddrinfo|gethostbyname|sendto|recvfrom|sendmsg|recvmsg)$|NSURLSession|NSURLConnection|CFSocket|CFStream|CFHTTP|^_nw_' || true)
  if [ -z "$HITS" ]; then
    pass "$BIN : $(nm -u "$BIN" | wc -l | tr -d ' ') fonctions importées, aucune réseau"
  else
    fail "fonctions réseau importées par $BIN :"
    echo "$HITS" | sed 's/^/           /'
  fi
  if otool -L "$BIN" | grep -qiE 'Network.framework|CFNetwork'; then
    fail "lien direct vers Network.framework ou CFNetwork"
  else
    pass "aucun lien direct vers Network.framework ni CFNetwork"
  fi
else
  skip "aucun binaire construit (./scripts/build-app.sh --release)"
fi

echo
echo "2. Transcription Whisper, réseau coupé par le noyau"
if [ "$QUICK" -eq 1 ]; then
  skip "--quick"
elif [ ! -f "$MODEL" ]; then
  skip "modèle absent (./scripts/download-model.sh)"
else
  # Témoin : le bac à sable doit vraiment couper le réseau, sinon la suite ne
  # prouverait rien.
  if sandbox-exec -p '(version 1)(allow default)(deny network*)' \
      /usr/bin/curl -sS -m 3 -o /dev/null https://www.apple.com 2>/dev/null; then
    fail "le bac à sable laisse passer le réseau : test non probant"
  else
    pass "témoin : curl échoue dans le bac à sable, le réseau y est bien coupé"
  fi
  # Construit hors bac à sable : cargo, lui, a le droit de lire son cache.
  if (cd src-tauri && cargo build --release --example transcribe_wav --quiet); then
    say -v Thomas -o "$WORK/t.aiff" "Bonjour, ceci est une dictée faite sans aucun accès au réseau."
    afconvert -f WAVE -d LEI16@48000 "$WORK/t.aiff" "$WORK/t.wav"
    # (deny network*) : toute socket réseau est refusée par le noyau, DNS compris.
    OUT=$(sandbox-exec -p '(version 1)(allow default)(deny network*)' \
      src-tauri/target/release/examples/transcribe_wav "$MODEL" "$WORK/t.wav" 1 2>"$WORK/err.log")
    STATUS=$?
    # L'exemple écrit « texte : … » sur stdout ; les journaux de whisper vont sur stderr.
    TEXT=$(printf '%s\n' "$OUT" | sed -n 's/^texte : //p' | head -1)
    if [ "$STATUS" -eq 0 ] && printf '%s' "$TEXT" | grep -qi 'bonjour'; then
      pass "transcrit sans réseau : « $TEXT »"
    else
      OUT="$OUT"$'\n'"$(cat "$WORK/err.log")"
      fail "transcription impossible sous sandbox (code $STATUS)"
      printf '%s\n' "$OUT" | tail -5 | sed 's/^/           /'
    fi
  else
    fail "construction de l'exemple transcribe_wav"
  fi
fi

echo
echo "3. App lancée : aucune socket réseau pendant ${WATCH} s"
PID=$(pgrep -f '/Plume.app/Contents/MacOS/dictee' | head -1 || true)
STARTED=0
if [ -z "$PID" ] && [ -d /Applications/Plume.app ]; then
  open -g /Applications/Plume.app
  STARTED=1
  for _ in $(seq 1 20); do
    sleep 0.5
    PID=$(pgrep -f '/Plume.app/Contents/MacOS/dictee' | head -1 || true)
    [ -n "$PID" ] && break
  done
fi
if [ -z "$PID" ]; then
  skip "Plume n'est ni lancée ni installée (./scripts/build-app.sh --release --install)"
else
  [ "$STARTED" -eq 1 ] && echo "         (lancée pour le test, PID $PID)" || echo "         (instance déjà ouverte, PID $PID)"
  SEEN=""
  for _ in $(seq 1 "$WATCH"); do
    # -i : fichiers réseau seulement (IPv4, IPv6) ; -a : ET avec le PID.
    SOCKS=$(lsof -nP -a -p "$PID" -i 2>/dev/null | tail -n +2)
    [ -n "$SOCKS" ] && SEEN="$SEEN$SOCKS"$'\n'
    sleep 1
  done
  if [ -z "$SEEN" ]; then
    pass "aucune socket réseau sur $WATCH échantillons"
  else
    fail "sockets réseau observées :"
    printf '%s' "$SEEN" | sort -u | sed 's/^/           /'
  fi
  # On ne ferme que ce qu'on a ouvert.
  [ "$STARTED" -eq 1 ] && osascript -e 'quit app "Plume"' >/dev/null 2>&1
fi

echo
if [ "$FAILED" -eq 0 ]; then
  echo "Zéro réseau : vérifié."
else
  echo "Zéro réseau : ÉCHEC (voir ci-dessus)."
fi
exit "$FAILED"
