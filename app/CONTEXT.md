# Contexte pour les prochaines fenêtres

## État actuel : phases 1 à 3 ✅

Phase 1 — socle
- ✅ Squelette Tauri 2 + barre des menus
- ✅ Raccourci global (Alt+Espace, configurable)
- ✅ Capture micro (mémoire uniquement, rééchantillonné vers 16 kHz mono)
- ✅ Transcription Whisper large-v3-turbo q5_0 via Metal
- ✅ Pastille flottante + fenêtre de résultat

Phase 2 — écrire au curseur
- ✅ `inject.rs` : presse-papiers + Cmd+V simulé (FFI CoreGraphics à la main)
- ✅ Attente du relâchement des modificateurs avant le collage
- ✅ Sauvegarde/restauration du presse-papiers (`paste_settle_ms`, 250 ms)
- ✅ Détection de l'autorisation Accessibilité + bouton vers les Réglages Système
- ✅ Repli explicite : presse-papiers + fenêtre de résultat si le collage échoue

Phase 2 bis — nettoyage déterministe
- ✅ `punctuation.rs` : « point », « à la ligne », « deux points »… avec gardes
- ✅ `format.rs` : typographie française (insécables), majuscules, espaces, hésitations
- ✅ `profiles.rs` : profils `general` / `email_pro` / `medical`, lexiques
- ✅ `text.rs` : repliage casse/accents, lecture des nombres en lettres

Phase 3 — reformulation vérifiée
- ✅ `llm.rs` : sidecar JSON Lines sur stdin/stdout, délais, relance, abandon
- ✅ `fidelity.rs` : chiffres, unités de dose, négations, noms propres, longueur
- ✅ `postprocess.rs` : enchaînement complet avec repli à chaque étape
- ✅ `scripts/llm-sidecar.py` : implémentation de référence (mlx-lm) + mode `--echo`

- ✅ **107 tests unitaires passants**, clippy silencieux
- ✅ Chaîne complète validée à la main jusqu'à la fenêtre de résultat
- ⏳ Collage réel au curseur : à revalider dans Mail / Word / TextEdit / champ de
  recherche (le chemin presse-papiers seul est confirmé fonctionnel)
- ⏳ Latence réelle de la reformulation sur un modèle 3B (jamais mesurée)

## Arborescence clé

```
app/
├── src-tauri/src/
│   ├── lib.rs              # point d'entrée, commandes Tauri, init app + tracing
│   ├── settings.rs         # settings.json (+ sections injection/formatting/llm)
│   ├── profiles.rs         # profiles.json : prompts + lexiques
│   ├── dictation.rs        # machine à états (push-to-talk / toggle)
│   ├── pipeline.rs         # orchestration, latences, évènements, options vivantes
│   ├── postprocess.rs      # chaîne brut → nettoyé → reformulé → vérifié
│   ├── text.rs             # repliage, nombres en lettres (partagé)
│   ├── punctuation.rs      # ponctuation dictée à voix haute
│   ├── format.rs           # typographie FR, majuscules, espaces
│   ├── llm.rs              # sidecar de reformulation (processus voisin)
│   ├── fidelity.rs         # vérification des entités critiques
│   ├── inject.rs           # presse-papiers + Cmd+V (CoreGraphics)
│   ├── audio/{mod,dsp,recorder}.rs
│   ├── stt.rs              # whisper.cpp, audio_ctx, nettoyage transcription
│   ├── tray.rs             # menu barre des menus (profil, bascules)
│   └── ui.rs               # fenêtres (main + indicator)
├── src-tauri/examples/
│   ├── clean_text.rs       # chaîne de nettoyage seule (ni micro ni modèle)
│   └── bench_stt.rs        # whisper seul sur un WAV : durées + texte produit
├── src/
│   ├── types.ts            # miroir des structures Rust sérialisées
│   ├── main.ts / .css      # fenêtre résultat (3 vues, réglages, fidélité)
│   └── indicator.ts / .css # pastille flottante
├── scripts/
│   ├── download-model.sh   # télécharge + SHA-256
│   └── llm-sidecar.py      # moteur de reformulation de référence
└── README.md               # guide complet
```

## Commandes essentielles

```bash
cd app

# OBLIGATOIRE sur cette machine, chemin complet (voir « Environnement cassé »)
export SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.sdk

npm run tauri dev                    # Vite hot-reload + app
npm test                             # 107 tests unitaires Rust
npm run build                        # front TypeScript → dist/ (tsc strict)
cd src-tauri && cargo clippy --all-targets

npm run tauri build -- --bundles app # .app complet

./scripts/download-model.sh turbo    # ~550 Mo, meilleure qualité FR

# Éprouver la chaîne de nettoyage sans micro ni modèle
cargo run --example clean_text -- medical "le patient prend 500 milligrammes virgule"

# Éprouver whisper seul, avec de la vraie parole générée par macOS
say --data-format=LEF32@16000 -o /tmp/t.wav "votre phrase de test"
cargo run --example bench_stt -- /tmp/t.wav [--no-adaptive]

# Éprouver la reformulation sans modèle : "args": [".../llm-sidecar.py", "--echo"]
python3 scripts/llm-sidecar.py --echo
```

## Latences mesurées (M5, Metal actif, octobre 2026)

| Étape | Temps |
|---|---|
| Prétraitement (resample + VAD) | ~6 ms |
| Transcription Whisper, 3,5 s de parole | ~340 ms |
| Transcription Whisper, 11,8 s de parole | ~570 ms |
| Chargement du modèle au démarrage (préchauffage compris) | ~740 ms |
| Nettoyage déterministe (ponctuation + typo + lexique) | < 1 ms |
| Reformulation LLM | **non mesurée** (budget 1200 ms) |
| Collage (hors budget, après affichage du texte) | ~250 ms dont la restauration du presse-papiers |

Le `total_ms` affiché s'arrête quand le texte est prêt, avant le collage : la
restauration du presse-papiers ne doit pas polluer la mesure de latence perçue.

## Invariants à ne pas casser

| Invariant | Où | Pourquoi |
|---|---|---|
| Aucun texte dicté dans les journaux | `pipeline::log_result`, `fidelity::Report::codes` | Promesse de confidentialité du README |
| `install_logging_hooks()` appelé au démarrage | `lib.rs::init_tracing` | Sans lui whisper.cpp écrit ses jetons décodés sur stderr — texte dicté compris |
| `audio_ctx` ne descend jamais sous 500 trames | `stt::audio_ctx_for` | Voir « Pièges déjà rencontrés » : le décodeur boucle |
| Aucun appel AppKit hors du thread principal | `inject.rs`, tout futur `app_detect.rs` | Voir « Pièges déjà rencontrés » : ça fige au lieu d'échouer |
| `format::tidy` ne crée jamais un espace absent de l'entrée | `format.rs` | Sinon `12.5` devient `12. 5` |
| Le nettoyage déterministe ne touche ni chiffres ni négations | `punctuation.rs`, `format.rs` | C'est ce qui le rend sûr sans vérification |
| La fidélité se mesure entre l'entrée et la sortie du LLM | `postprocess::run` | Le nettoyage change la ponctuation exprès |
| L'injection précède tout affichage de fenêtre | `pipeline::run_worker` | Une fenêtre vole le focus et casse le collage |
| La pastille reste non focalisable et toujours ouverte | `ui::create_indicator` | Même raison |
| Une dictée n'échoue jamais à cause d'une étape optionnelle | `postprocess.rs`, `inject.rs` | Le texte doit toujours atterrir quelque part |

## Pièges déjà rencontrés — ne pas les refaire

### 1. `audio_ctx` trop petit fait boucler le décodeur

`stt::audio_ctx_for` réduit la fenêtre de l'encodeur selon la durée, pour éviter
d'encoder 30 s de silence. **En dessous d'environ 500 trames, le décodeur n'a plus
assez de contexte croisé pour émettre un `[_EOT_]` fiable et répète la phrase**
jusqu'à épuiser son budget de jetons.

Mesuré : une dictée de 3,5 s donnait `audio_ctx = 243` et sortait le texte **répété
cinq fois**. Symptômes côté utilisateur : transcription anormalement longue et
résultat inutilisable. D'où `MIN_CTX = 500`, couvert par le test
`audio_ctx_never_drops_below_the_floor`. Ne pas abaisser ce plancher pour gagner
quelques millisecondes.

### 2. AppKit depuis un thread secondaire fige l'application

Tentative faite puis **annulée** : capturer le PID de l'app active via
`NSWorkspace.sharedWorkspace.frontmostApplication` pour cibler le collage avec
`CGEventPostToPid`, afin que le texte arrive au bon endroit même si le focus avait
changé.

Le code compilait et passait les tests, mais en usage réel le worker se bloquait
définitivement dans l'injection : pastille figée sur « Transcription… », aucun texte
ni au curseur ni dans la fenêtre. `NSWorkspace` est une API AppKit ; appelée depuis
le thread du raccourci clavier ou le worker, elle se fige au lieu d'échouer.

Deux leçons :
- **Si une app détection est nécessaire (phase 4), passer par `CGWindowListCopyWindowInfo`**
  (CoreGraphics, utilisable depuis n'importe quel thread) ou faire l'appel sur le
  thread principal via `AppHandle::run_on_main_thread`. Pas de `NSWorkspace` ailleurs.
- Le symptôme d'origine — « le collage rate souvent » — venait en réalité du piège
  n° 1 : la transcription durait, donc le focus avait le temps de changer. Corriger
  `audio_ctx` a supprimé le besoin. Chercher la cause avant d'ajouter un mécanisme.

### 3. L'erreur Metal au démarrage est bénigne

```
ERROR ggml_metal_library_init_from_source: error compiling source
WARN  ggml_metal_device_init: - the tensor API is not supported in this environment - disabling
```

Ce n'est **pas** une bascule sur CPU. Seule la sonde optionnelle « tensor API »
échoue sur le GPU du M5 ; la ligne suivante dit `using embedded metal library` et
l'inférence tourne bien sur GPU. Vérifiable avec `cargo run --example bench_stt`.

### 4. Environnement cassé : `SDKROOT` obligatoire, chemin complet

Les Command Line Tools ont installé un `MacOSX27.0.sdk` dont les `.tbd` déclarent
une architecture `arm64e.x1` que le linker livré avec ces mêmes CLT ne sait pas
lire (`tapi error: malformed file`). Le défaut de `cc` tombe sur ce SDK.

**C'est réglé dans le dépôt** : `src-tauri/.cargo/config.toml` pose la variable
pour toute commande cargo, `npm run tauri dev` compris. Il n'y a plus rien à
exporter à la main.

Le piège mérite d'être connu quand même, parce que son symptôme ne ressemble pas
à sa cause. La lib est un `cdylib`, donc elle est liée dès `cargo build` ; un
échec de lien se présente alors comme une erreur de compilation :

```
error: could not compile `dictee` (lib) due to 1 previous error
```

La vraie cause est une centaine de lignes plus haut, dans la sortie de `cc`.
Noter que `cargo check` ne lie rien : il passe même quand le lien est cassé, ce
qui peut faire croire à tort que l'arbre est sain.

Si le chemin doit changer (autre machine, CLT réinstallés), il est dans
`src-tauri/.cargo/config.toml` ; `ls /Library/Developer/CommandLineTools/SDKs/`
liste les SDK présents. Écrire le **chemin complet** : un `export SDKROOT=…`
copié depuis de la prose donne la chaîne littérale `…`, invalide, et le linker
retombe silencieusement sur le SDK cassé. Correctif durable : réinstaller les CLT.

### 5. Release : `___isPlatformVersionAtLeast` introuvable à l'édition de liens

`tauri build` (donc `scripts/build-app.sh --release`) échouait au lien :

```
Undefined symbols for architecture arm64: "___isPlatformVersionAtLeast",
  referenced from: ... ggml-metal-device.m.o
```

Le backend Metal de whisper.cpp teste la version de macOS avec `@available`.
Avec une cible minimale de 13.0 (`minimumSystemVersion`), clang en fait des
appels à `__isPlatformVersionAtLeast`, normalement fourni par
`libclang_rt.osx.a` — que rustc ne lie pas (`-nodefaultlibs`). La copie de la
bibliothèque standard Rust est éliminée par le LTO du profil release : aucun
code Rust ne l'appelle. Debug et tests (sans LTO) ne voient rien.

Correctif : `build.rs` lie explicitement `libclang_rt.osx.a`. Ne pas retirer
cette fonction en croyant le LTO en cause : couper le LTO marche aussi, mais
masque le problème au lieu de le régler.

## Lire les journaux d'une dictée

Trois lignes `info` jalonnent le parcours ; elles ne portent que des durées et des
compteurs, jamais de texte.

| Dernière ligne vue | Ce qui est en cause |
|---|---|
| `flux micro ouvert` (sample_rate, channels, format) | capture ou VAD |
| `transcription lancée` (audio_s, voiced_s) | whisper |
| `texte prêt, injection` (words, total_ms) | presse-papiers ou collage |
| `dictée traitée` (toutes les latences) | rien, le cycle est complet |

Test qui tranche vite : **décocher « Écrire au curseur »**. Le texte part alors au
presse-papiers sans passer par `paste()`, ce qui isole complètement le code
d'injection du reste de la chaîne.

## Phase 4 : détection de l'application active

But : choisir le profil tout seul (Mail → `email_pro`, logiciel métier → `medical`).

- `src-tauri/src/app_detect.rs` : identifiant de l'app au premier plan.
  **Lire d'abord le piège n° 2.** `NSWorkspace.frontmostApplication` est l'API
  évidente et c'est un piège hors du thread principal. Deux voies sûres :
  `CGWindowListCopyWindowInfo` (CoreGraphics, thread-safe, demande de parcourir
  un `CFArray` de `CFDictionary`), ou `AppHandle::run_on_main_thread` pour
  confiner l'appel AppKit.
- Ajouter à `settings.json` une table `profile_by_app` :
  `{"com.apple.mail": "email_pro"}`, consultée avant `settings.profile`.
- Important : relever l'app active **au début de l'enregistrement**, pas à la fin.
  À la fin, l'utilisateur a pu changer de fenêtre.
- Interface de réglages complète (raccourci, micro, modèles) : étendre le panneau
  « Réglages » de `index.html` ; `set_options` et `OptionsPatch` (pipeline.rs)
  montrent le motif à suivre.

## Phase 5 : métriques, packaging, évaluation

- Métriques locales dans `~/Library/Application Support/` (JSON ou sqlite) :
  latence par dictée, mots utiles par jour, taux de rejet de fidélité, rétention.
  Les compteurs existent déjà dans `DictationResult`, il reste à les persister.
- Test « zéro réseau » : lancer le `.app` avec le réseau bloqué, `lsof -nP` à vide.
  Attention : le sidecar de reformulation est un processus tiers, à surveiller à part.
- Jeu d'évaluation : 20+ dictées médicales fictives. C'est ce qui manque le plus —
  les seuils de `fidelity.rs` (`MIN_RATIO`, `MAX_RATIO`, liste `CRITICAL_UNITS`)
  sont posés au jugé et devraient être réglés sur des données.
- Installeur `.dmg`, signature Developer ID + notarisation (règle aussi le
  rappel d'autorisation Accessibilité à chaque recompilation).

## Points à surveiller

| Point | Action |
|---|---|
| Collage dans un champ sécurisé | Cmd+V est refusé sans erreur : vérifier le comportement, prévoir la saisie clavier caractère par caractère |
| Historique du presse-papiers | Ajouter `org.nspasteboard.ConcealedType` / `TransientType` avant restauration |
| Faux positifs de ponctuation | Enrichir `DETERMINERS` / `COMPLEMENTS` dans `punctuation.rs` à partir de vraies dictées |
| Rejets de fidélité trop fréquents | Regarder `codes()` dans les journaux ; une unité de temps mal classée suffit à tout rejeter |
| Budget latence | `cargo run --example bench_stt` après chaque changement de modèle ou de paramètre whisper |
| Permissions macOS | Après chaque recompilation en dev, macOS redemande Accessibilité (signature ad hoc) |
| Verbosité des journaux | `transcription lancée` et `texte prêt, injection` sont en `info` pour le diagnostic ; les repasser en `debug` une fois la chaîne stable |

## Configuration locale

```bash
# Modèle Whisper
$HOME/Library/Application\ Support/com.erouanee.dictee/models/ggml-large-v3-turbo-q5_0.bin

# Réglages et profils (créés au démarrage s'ils manquent)
$HOME/Library/Application\ Support/com.erouanee.dictee/settings.json
$HOME/Library/Application\ Support/com.erouanee.dictee/profiles.json

# Logs de développement (stderr uniquement, jamais de contenu dicté)
RUST_LOG=info npm run tauri dev
```

## Si crash ou build error

1. `export SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.sdk` — chemin
   complet, c'est la cause la plus probable
2. `cargo clean` (long mais radical)
3. `npm run tauri dev` relance la WebView après un edit TS : pas besoin de redémarrer cargo
4. `RUST_LOG=debug npm run tauri dev` (beaucoup de bruit venant de ggml)
5. Vérifier qu'aucun processus `dictee`, `cargo` ou sidecar ne traîne en arrière-plan
6. Isoler la couche en cause avec `bench_stt` (whisper) ou `clean_text` (texte) :
   les deux se passent du micro et de l'interface

---

**Prochaine étape :** revalider le collage au curseur dans Mail, Word, TextEdit et
un champ de recherche, puis phase 4 (détection de l'app active pour choisir le
profil tout seul) — en lisant le piège n° 2 avant d'écrire la moindre ligne.
