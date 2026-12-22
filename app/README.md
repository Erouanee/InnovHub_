# Plume — dictée locale (MVP)

Outil de dictée vocale « zéro friction » : un raccourci global, on parle, le texte
apparaît. **Tout le traitement (audio et texte) s'exécute sur la machine.**

> État : **phases 1 à 3**. La dictée s'écrit directement à l'endroit où vous
> tapez, le texte est nettoyé et ponctué automatiquement, et toute reformulation
> par modèle de langue est vérifiée avant d'être retenue. Voir
> [Feuille de route](#feuille-de-route).

Ce que fait une dictée, de bout en bout :

1. **capture** du micro, en mémoire seulement ;
2. **transcription** par Whisper, en local sur le GPU ;
3. **ponctuation dictée** : « point », « à la ligne », « deux points »… deviennent
   des signes ;
4. **nettoyage** : hésitations retirées, espaces, typographie française,
   majuscules, lexique du profil ;
5. **reformulation** par modèle de langue — optionnelle, désactivée par défaut ;
6. **vérification de fidélité** : si la reformulation a bougé un chiffre, une
   unité, une négation ou un nom propre, elle est jetée et le texte nettoyé passe ;
7. **injection** : le texte s'écrit là où se trouve le curseur.

Les étapes 3, 4 et 7 ne peuvent rien inventer : elles sont actives par défaut.
L'étape 5 passe par un modèle, donc par le garde-fou de l'étape 6.

## Prérequis

| | |
|---|---|
| Machine | Mac Apple Silicon (référence : M5, 16 Go). macOS 13+ |
| Outils | Rust ≥ 1.80, Node ≥ 20, CMake, Xcode Command Line Tools |
| Disque | ~600 Mo pour le modèle Whisper |

```bash
xcode-select --install          # si besoin
brew install cmake node rust    # ou rustup
```

## Installation et lancement

```bash
npm install
./scripts/download-model.sh           # une seule fois : ~550 Mo, vérifié par SHA-256
npm run tauri dev                     # développement (rechargement à chaud du front)
npm test                              # tests Rust (144, dont 6 « zéro réseau »)
```

`./scripts/download-model.sh small` installe un modèle plus léger (~180 Mo, qualité
moindre en français), à déclarer ensuite dans `settings.json` (`whisper_model`).

### Installer Plume comme une vraie app

```bash
./scripts/build-app.sh --release --install
```

Le script construit le bundle, le signe avec un identifiant stable, puis le copie
dans `/Applications`. C'est la copie dans `/Applications` qui rend Plume visible
depuis Spotlight : les répertoires de build ne sont pas indexés.

Sans `--install`, le `.app` reste dans `src-tauri/target/<profil>/bundle/macos/`.
Sans `--release`, le build est en debug — utilisable, car les dépendances lourdes
(whisper.cpp, DSP) sont déjà compilées en `opt-level = 3`, mais plus lent.

Le modèle Whisper est **embarqué** dans l'app (`Contents/Resources/models/`),
après vérification de son SHA-256 et par clonage APFS, donc sans recopie. L'app
le prend en dernier recours : un modèle présent dans le dossier de données de
l'utilisateur reste prioritaire. `--no-model` construit l'app seule (11 Mo).

### Fabriquer le `.dmg` à distribuer

```bash
./scripts/build-app.sh --dmg          # → release/Plume-<version>.dmg (~515 Mo)
```

L'image contient `Plume.app` avec son modèle et un raccourci vers Applications,
dans une fenêtre Finder aux couleurs du site : fond `dmg/background.tiff` (1× et
2× Retina), grandes icônes posées sur leurs emplacements, icône de volume. La
mise en page est enregistrée par Finder via AppleScript : la première fois,
macOS demande d'autoriser le terminal à piloter Finder. Le fond se régénère
depuis `dmg/background.html` avec `./scripts/make-dmg-background.sh`. Le script affiche son
SHA-256, à recopier dans les notes de version. Une app installée depuis ce `.dmg`
n'a **jamais** besoin du réseau, pas même au premier lancement.

Tant que l'app n'est pas signée Developer ID et notarisée, macOS bloque sa
première ouverture : Réglages Système › Confidentialité et sécurité › « Ouvrir
quand même ». Le fond de la fenêtre du `.dmg` le rappelle.

Pourquoi passer par ce script plutôt que `npm run tauri build` : il force un
identifiant de signature stable. Sans lui, `codesign` en invente un nouveau à
chaque build et macOS révoque l'autorisation Accessibilité à chaque fois.

**Plume est un agent de barre des menus** (`LSUIElement`). La lancer depuis
Spotlight n'ouvre aucune fenêtre et ne pose rien dans le Dock : seule l'icône
plume apparaît dans la barre des menus. La fenêtre de résultat s'ouvre par
« Afficher » dans son menu. Le raccourci de dictée fonctionne dès le lancement.

Une seule instance à la fois : un `npm run tauri dev` laissé ouvert garde le
raccourci global et l'app installée ne pourra pas l'enregistrer.

### Si l'édition de liens échoue sur `tapi error: malformed file`

Les Command Line Tools installent parfois un SDK plus récent que le linker livré
avec eux ; `clang` le choisit par défaut et plus rien ne se lie, pas même un
`int main(void){}`. Le message cite `arm64e.x1` et un `.tbd` du SDK, et comme la
lib est un `cdylib`, cargo conclut par un trompeur `could not compile `dictee`
(lib)` : la vraie cause est plus haut, dans la sortie de `cc`.

Le dépôt pose déjà `SDKROOT` dans `src-tauri/.cargo/config.toml`, pour toute
commande cargo et donc aussi pour `npm run tauri dev`. Si le SDK qui y figure
n'existe pas sur votre machine, corrigez-y le chemin :

```toml
[env]
SDKROOT = "/Library/Developer/CommandLineTools/SDKs/MacOSX26.sdk"
```

Vérifier la version disponible avec `ls /Library/Developer/CommandLineTools/SDKs/`
et prendre celle qui correspond à `sw_vers`. Correctif durable : réinstaller les
Command Line Tools (`sudo rm -rf /Library/Developer/CommandLineTools` puis
`xcode-select --install`). Ce problème est indépendant du projet.

Mesurer la transcription sans micro ni interface :

```bash
say -v Thomas -o /tmp/t.aiff "Bonjour, ceci est un test de dictée."
afconvert -f WAVE -d LEI16@48000 /tmp/t.aiff /tmp/t.wav
cd src-tauri && cargo run --release --example transcribe_wav -- \
  "$HOME/Library/Application Support/com.erouanee.dictee/models/ggml-large-v3-turbo-q5_0.bin" /tmp/t.wav
```

## Utilisation

- **Alt+Espace** (par défaut) : maintenir pour dicter, relâcher pour transcrire.
  Le texte apparaît tout seul dans le champ où vous écriviez.
- Un appui de moins de 300 ms est ignoré (appui accidentel).
- Pastille flottante en bas de l'écran : « Écoute… » puis « Transcription… ».
- Icône micro dans la barre des menus : choisir le profil, activer ou couper
  l'écriture au curseur et la reformulation, afficher la dernière dictée, quitter.

Si le collage échoue — autorisation manquante, champ sécurisé, application qui
intercepte Cmd+V — le texte reste dans le presse-papiers et la fenêtre de
résultat s'ouvre. Une dictée n'est jamais perdue.

### Ponctuation dictée à voix haute

| À dire | Résultat |
|---|---|
| point | `.` |
| virgule | `,` |
| point d'interrogation | `?` |
| point d'exclamation | `!` |
| deux points | `:` |
| point virgule | `;` |
| points de suspension | `…` |
| à la ligne, nouvelle ligne, retour à la ligne | saut de ligne |
| nouveau paragraphe, « à la ligne » deux fois | ligne vide |
| ouvrez / fermez les guillemets | `«` `»` |
| ouvrez / fermez la parenthèse | `(` `)` |
| trait d'union, tiret | `-` |
| arobase | `@` |
| pour cent | `%` |

Deux garde-fous évitent de mutiler une phrase normale :

- un mot précédé d'un déterminant ou suivi d'un complément reste un mot :
  « revenons sur ce **point** demain », « c'est un **point de vue** », « la
  **virgule** est mal placée » ;
- « trois **virgule** cinq » et « 12 **virgule** 5 » donnent `3,5` et `12,5` :
  une virgule entre deux nombres est une décimale, pas une pause.

### Profils

Un profil porte un **lexique** (corrections d'orthographe sûres, appliquées même
sans modèle de langue) et une **consigne** de reformulation. Trois profils sont
fournis et modifiables dans `profiles.json` :

| Profil | Lexique | Consigne |
|---|---|---|
| `general` | — | corriger orthographe, grammaire, ponctuation ; retirer les hésitations |
| `email_pro` | RDV, PJ, CV, Cordialement | mettre en forme de message professionnel |
| `medical` | Doliprane, Dafalgan, ECG, IRM, NFS, CRP, TSH… | note clinique concise, posologies intactes |

Le profil se change dans la barre des menus ou dans la fenêtre de résultat, sans
redémarrer.

### Vérification de fidélité

Un modèle de langue améliore une phrase, mais il peut aussi inventer. Avant de
retenir une reformulation, l'app compare les **entités critiques** du texte
entrant et du texte sortant :

- **quantités** : `12`, `0,25`, `12/8` — et « douze », ramené à 12, pour qu'une
  mise en chiffres ne soit pas prise pour une altération ;
- **unités de dose** : mg, g, kg, mL, L, % — « 12 milligrammes » et « 12 mg »
  comptent pareil ;
- **négations** : perdre un « ne… pas » inverse le sens ;
- **noms propres** : un nom de patient ou de médicament ne s'invente pas ;
- **longueur** : une reformulation deux fois plus longue n'est plus un nettoyage.

Au moindre écart, la reformulation est jetée, le texte nettoyé est injecté, et la
fenêtre de résultat détaille ce qui clochait. Le choix est délibéré : **une phrase
brute vaut mieux qu'une phrase fausse.**

### Réglages

Deux fichiers dans `~/Library/Application Support/com.erouanee.dictee/`, créés au
premier lancement : `settings.json` et `profiles.json`.

Le profil, l'écriture au curseur, la reformulation et les options de nettoyage se
changent depuis l'app (barre des menus ou fenêtre de résultat) et sont
réenregistrés aussitôt. Le reste demande un redémarrage.

| Clé | Défaut | Rôle |
|---|---|---|
| `shortcut` | `"Alt+Space"` | Ex. `"CmdOrCtrl+Shift+D"`, `"F13"` |
| `mode` | `"push_to_talk"` | ou `"toggle"` (appuyer pour démarrer / arrêter) |
| `whisper_model` | `"ggml-large-v3-turbo-q5_0.bin"` | Fichier dans `models/` |
| `language` | `"fr"` | Langue imposée à Whisper |
| `input_device` | `null` | Nom du micro ; `null` = micro par défaut du système |
| `max_recording_secs` | `120` | Arrêt automatique au-delà |
| `show_result_window` | `false` | Ouvrir la fenêtre après chaque dictée. Elle vole le focus : inutile quand l'injection marche |
| `profile` | `"general"` | Profil actif, voir `profiles.json` |

`injection` — écriture au curseur :

| Clé | Défaut | Rôle |
|---|---|---|
| `enabled` | `true` | Coller dans l'application active |
| `preserve_clipboard` | `true` | Remettre le presse-papiers dans son état d'avant |
| `paste_settle_ms` | `250` | Délai laissé à l'application cible avant la restauration. Trop court, elle collerait l'ancien contenu |

`formatting` — nettoyage déterministe, incapable d'inventer :

| Clé | Défaut | Rôle |
|---|---|---|
| `spoken_punctuation` | `true` | Reconnaître « point », « à la ligne »… |
| `fillers` | `true` | Retirer les hésitations isolées (« euh », « hum ») |
| `auto_format` | `true` | Normaliser espaces, ponctuation et casse |
| `french_spacing` | `true` | Espace insécable avant `; : ! ?` et dans les guillemets |
| `capitalize` | `true` | Majuscule en début de phrase et de ligne |
| `lexicon` | `true` | Appliquer le lexique du profil |

`llm` — reformulation, voir [Reformulation](#reformulation-optionnelle) :

| Clé | Défaut | Rôle |
|---|---|---|
| `enabled` | `false` | Activer la reformulation |
| `command` | `""` | Exécutable du sidecar |
| `args` | `[]` | Arguments ; `{model}` est remplacé par `model` |
| `model` | `""` | Identifiant ou chemin du modèle |
| `timeout_ms` | `1200` | Budget de reformulation ; dépassé, la dictée part nettoyée |
| `startup_timeout_ms` | `30000` | Chargement du modèle au démarrage |
| `debug_stderr` | `false` | Laisser passer la sortie d'erreur du sidecar. **Elle peut contenir le texte dicté** |
| `check_fidelity` | `true` | Rejeter une reformulation infidèle. **Ne jamais désactiver en usage médical** |

**Périphérique matériel « push-to-talk »** : une pédale ou un bouton USB programmable
qui émet une touche F13–F20 fonctionne sans code supplémentaire (`"shortcut": "F13"`).

## Permissions macOS

- **Micro** : demandé au premier enregistrement. En `npm run tauri dev`, macOS
  l'attribue à l'application qui a lancé la commande (Terminal, VS Code…), pas à
  Plume. Si l'accès est refusé, macOS fournit un signal nul : l'app le détecte et
  affiche « Aucun signal micro ». Correction : Réglages Système › Confidentialité et
  sécurité › Micro.
- **Accessibilité** : **requise** pour que le texte s'écrive tout seul (l'app
  simule Cmd+V). Réglages Système › Confidentialité et sécurité › Accessibilité,
  cocher *Plume*. La fenêtre de résultat propose un bouton qui ouvre directement
  ce panneau, et la barre des menus une entrée « Autorisation Accessibilité… ».
  Sans cette autorisation l'app reste utilisable : chaque dictée atterrit dans le
  presse-papiers et un message le dit.
- En `npm run tauri dev`, le binaire change de signature à chaque recompilation :
  macOS redemande alors l'autorisation d'accessibilité. C'est normal et ça
  disparaît avec un `.app` signé.
- Le `.app` local est signé « ad hoc » : macOS peut redemander les autorisations
  après chaque recompilation. La signature Developer ID et la notarisation sont
  prévues en phase 5.

## Reformulation (optionnelle)

Désactivée par défaut. Sans elle, le nettoyage déterministe fait déjà l'essentiel
et la latence reste celle de la phase 1.

Le modèle de langue **ne tourne pas dans l'app**. whisper.cpp et llama.cpp
embarquent chacun leur copie de ggml et leurs symboles entrent en conflit à
l'édition de liens. L'app lance donc un processus voisin (« sidecar ») et lui
parle en JSON Lines sur stdin/stdout — des tubes anonymes, pas de socket, la
promesse « zéro réseau » tient.

```text
sidecar → app   {"ready":true}
app → sidecar   {"id":1,"profile":"medical","instructions":"…","text":"…"}
sidecar → app   {"id":1,"text":"…"}
sidecar → app   {"id":1,"error":"…"}
```

N'importe quel exécutable qui respecte ce protocole fait l'affaire.
`scripts/llm-sidecar.py` en est une implémentation de référence, sur mlx-lm
(natif Apple Silicon) :

```bash
pip install mlx-lm
```

```json
"llm": {
  "enabled": true,
  "command": "/usr/bin/python3",
  "args": ["/chemin/absolu/vers/scripts/llm-sidecar.py", "--model", "{model}"],
  "model": "mlx-community/Qwen2.5-3B-Instruct-4bit"
}
```

Pour éprouver la plomberie sans télécharger de modèle, remplacer `--model {model}`
par `--echo` : le sidecar renvoie le texte inchangé. La reformulation est sans
effet, mais le protocole, les délais et la vérification de fidélité sont bien
exercés.

En cas de problème — sidecar introuvable, modèle absent, délai dépassé, réponse
illisible — la dictée part avec le texte nettoyé et la fenêtre de résultat dit
pourquoi. Après trois échecs de lancement d'affilée, l'app arrête d'essayer
jusqu'au redémarrage.

## Architecture

```
 raccourci global ──► Controller (machine à états pure : dictation.rs)
 (global-shortcut)        │  Pressed / Released
                          ▼
                    audio::recorder ── thread dédié cpal, mono, en RAM uniquement
                          │ CapturedAudio (Zeroizing<Vec<f32>>)
                          ▼  canal mpsc
                    thread « stt-worker » (possède le modèle, chargé 1 fois)
                      1. dsp::resample      48 kHz → 16 kHz (sinc polyphase)
                      2. dsp::detect_speech VAD énergie : coupe les silences,
                                            rejette les prises vides
                      3. stt::Transcriber   whisper.cpp + Metal
                      4. stt::clean_transcript  filtre les hallucinations connues
                          │ texte brut
                          ▼
                    postprocess::Postprocessor
                      5. punctuation::apply  « point », « à la ligne » → signes
                      6. profiles::apply_lexicon  lexique du profil actif
                      7. format::tidy        typographie FR, majuscules, espaces
                          │ texte nettoyé ───────────────────┐
                          ▼ (si llm.enabled)                 │ repli
                      8. llm::Reformatter ──► sidecar (tubes, pas de socket)
                      9. fidelity::check    chiffres, unités, négations, noms
                          │ échec ───────────────────────────┘
                          ▼ succès
                    inject::insert  presse-papiers → Cmd+V (CoreGraphics)
                          │ DictationResult { textes, latences, fidélité }
                          ▼  évènements Tauri
             fenêtre principale (résultat)   indicateur flottant (état)
```

L'injection a lieu **avant** tout affichage : ouvrir une fenêtre volerait le
focus à l'application où l'utilisateur écrit.

| Module | Responsabilité | Testé unitairement |
|---|---|---|
| `settings.rs` | Chargement/validation/écriture atomique de `settings.json` | oui |
| `dictation.rs` | Machine à états push-to-talk / toggle | oui |
| `audio/dsp.rs` | Mixage mono, rééchantillonnage, VAD, gain | oui |
| `audio/recorder.rs` | Capture cpal dans un thread dédié | manuel |
| `stt.rs` | whisper.cpp, nettoyage du texte | partiel (logique pure) |
| `text.rs` | Repliage casse/accents, lecture des nombres en lettres | oui |
| `punctuation.rs` | Ponctuation dictée à voix haute, gardes anti-faux positifs | oui |
| `format.rs` | Typographie française, majuscules, espaces | oui |
| `profiles.rs` | Profils, lexiques, `profiles.json` | oui |
| `llm.rs` | Sidecar de reformulation, protocole, délais, relance | oui (faux sidecars) |
| `fidelity.rs` | Comparaison des entités critiques | oui |
| `postprocess.rs` | Enchaînement brut → nettoyé → reformulé → vérifié | oui (bout en bout) |
| `inject.rs` | Presse-papiers, Cmd+V, autorisation d'accessibilité | partiel (pas d'effet de bord en test) |
| `pipeline.rs` | Orchestration, mesures de latence, évènements UI | manuel |
| `tray.rs`, `ui.rs` | Barre des menus, fenêtres | manuel |

Les modules de texte (`text`, `punctuation`, `format`, `profiles`, `fidelity`)
sont des fonctions pures : pas d'I/O, pas d'état, donc testables sans micro ni
modèle. C'est là que vit presque toute la logique métier.

### Choix techniques

- **Tauri 2** plutôt qu'Electron : binaire d'environ 10 Mo et cœur en Rust (inférence
  native sans passer par Node), sans navigateur Chromium embarqué. Tauri 3 n'existe
  encore qu'en alpha.
- **whisper.cpp large-v3-turbo q5_0** : meilleur compromis qualité/latence en
  français sur Metal. Mesures sur M5 : **~550 ms pour 13 s de parole**, ~190 ms
  pour 3 s.
- **Fenêtre d'encodeur adaptée à la durée** (`audio_ctx`) : Whisper encode sinon
  toujours 30 s. Latence divisée par 2 sans perte visible sur nos essais. C'est une
  option expérimentale de whisper.cpp, à revalider sur le jeu d'évaluation.
- **VAD par énergie** plutôt que Silero en phase 1 : suffisant pour couper les
  silences en bord de prise, sans dépendance. whisper.cpp embarque Silero ; on
  basculera dessus si le jeu d'évaluation montre des coupures en milieu bruyant.
- **Indicateur toujours ouvert, transparent et traversé par la souris** : seul son
  contenu HTML change. Le montrer ou le cacher à chaque dictée pourrait voler le
  focus à l'application cible, ce qui casserait l'injection.
- **Rééchantillonneur maison** (~60 lignes testées) plutôt qu'une bibliothèque :
  besoin simple, 6 ms pour 13 s d'audio.
- **Nettoyage déterministe avant tout modèle de langue** : la ponctuation dictée,
  la typographie et le lexique couvrent l'essentiel du « texte propre » sans
  pouvoir inventer, pour quelques millisecondes. Le modèle ne sert qu'au reste.
- **LLM dans un processus voisin** plutôt que lié au binaire : évite le conflit
  de symboles ggml, isole les plantages, et laisse brancher n'importe quel moteur
  (mlx-lm, llama.cpp, autre) derrière un protocole de quatre lignes.
- **Tubes anonymes plutôt qu'un serveur HTTP local** : `llama-server` aurait été
  plus simple, mais ouvrir une socket, même sur la boucle locale, abîmerait la
  promesse « aucun trafic » que `lsof` doit pouvoir constater.
- **FFI CoreGraphics écrite à la main** (une trentaine de lignes) plutôt qu'une
  liaison Objective-C complète : deux fonctions suffisent pour simuler Cmd+V, et
  c'est une dépendance de moins à suivre à chaque version de macOS.
- **Comparaison d'entités plutôt qu'un second modèle vérificateur** : un
  vérificateur déterministe est instantané, explicable à l'utilisateur, et ne
  peut pas halluciner à son tour.

### Risques techniques et parades

| Risque | Parade |
|---|---|
| Budget de 1,5 s dépassé une fois le LLM ajouté (STT ≈ 0,55 s) | Modèle 3–4B Q4, prompt système en cache KV, sortie plafonnée, bench des candidats en phase 3 ; mode « brut » toujours disponible |
| Conflit de symboles ggml entre whisper.cpp et llama.cpp liés dans le même binaire | Écarté : le LLM tourne dans un processus voisin (fait) |
| Collage bloqué (champs sécurisés, applis qui interceptent Cmd+V) | Repli explicite sur le presse-papiers, message à l'utilisateur, fenêtre de résultat ouverte (fait). Saisie clavier caractère par caractère encore à faire |
| Modificateur encore enfoncé au moment du collage (le raccourci contient Alt) | Attente du relâchement des modificateurs, 400 ms maximum, avant d'envoyer Cmd+V (fait) |
| Restauration du presse-papiers plus rapide que le collage de l'application cible | Délai réglable `paste_settle_ms`, 250 ms par défaut (fait) |
| Gestionnaires d'historique du presse-papiers qui conservent le texte dicté | Restauration immédiate, et marqueurs `org.nspasteboard.ConcealedType` / `TransientType` / `RestoredType` posés avec le texte (fait) |
| Hallucinations Whisper sur silence (« Sous-titres réalisés par… ») | VAD + filtre de phrases connues (fait) |
| Ajouts ou omissions du LLM | Comparaison des entités critiques, repli sur le texte nettoyé (fait) |
| Faux positifs de la ponctuation dictée (« sur ce point ») | Gardes par déterminant et complément, cas décimal traité à part (fait) |
| Sidecar qui ne répond plus ou répond en retard | Délai par dictée, processus jeté et relancé, abandon après trois échecs (fait) |

## Garanties de confidentialité et leurs limites

Garanties **par conception**, vérifiables dans le code :

- **Aucun code réseau** dans l'application. Seul le script `download-model.sh`,
  lancé à la main, télécharge un modèle et vérifie son SHA-256. C'est **vérifié
  automatiquement** de deux façons :
  - `cargo test` (donc la CI) échoue si une source utilise une API réseau, si une
    crate réseau est compilée, si la CSP ou les permissions Tauri s'ouvrent à
    l'extérieur (`src-tauri/tests/zero_network.rs`) ;
  - `npm run check:offline` vérifie que le binaire n'importe aucune fonction
    réseau, transcrit une phrase avec le réseau **coupé par le noyau**
    (`sandbox-exec`), et surveille l'app lancée avec `lsof`.
- **Dictées hors des historiques du presse-papiers** : chaque écriture porte les
  marqueurs nspasteboard.org que respectent Maccy, Raycast, Alfred ou Paste.
- **Historique local, sous contrôle** : les 200 dernières dictées dans
  `history.json`, lisible par votre seul compte (`600`), désactivable (ce qui
  l'efface) et effaçable d'un clic. Les statistiques (`stats.json`) ne sont que
  des compteurs.
- **L'audio n'est jamais écrit sur disque** : buffers en mémoire, effacés
  (`zeroize`) à leur libération.
- **Aucun texte dicté dans les journaux** : les logs (stderr uniquement, aucun
  fichier) contiennent des durées et des nombres de mots, jamais de contenu. Les
  options de whisper.cpp qui impriment le texte sont désactivées.
- **Aucune télémétrie.**
- **CSP stricte** dans les fenêtres : aucune ressource externe chargeable.

Limites connues, en toute transparence :

- L'effacement mémoire est un « au mieux ». Les copies laissées par une
  réallocation de buffer et les tampons internes de whisper.cpp (spectrogramme)
  ne sont pas effacés ; ils sont écrasés à la dictée suivante ou libérés à la
  fermeture. Le système peut aussi paginer la mémoire vers le swap, qui est
  chiffré sous macOS.
- Le dernier texte transcrit reste en mémoire (fenêtre de résultat) jusqu'à la
  dictée suivante ou la fermeture.
- En mode développement (`tauri dev`), le front est servi par Vite sur
  `127.0.0.1:1420`. Ce serveur est local, mais c'est bien une socket. Le `.app` de
  production n'en ouvre aucune.
- **Le texte passe par le presse-papiers système** le temps du collage, puis le
  contenu précédent est restauré. Les gestionnaires d'historique qui respectent
  le standard nspasteboard.org l'ignorent ; un outil qui ne le respecte pas peut
  encore le capter.
- **L'historique conservé est du texte en clair** sur le disque, protégé par
  les permissions du fichier et par FileVault s'il est activé. Désactivez
  « Conserver l'historique » pour un usage où rien ne doit rester. Si le presse-papiers contenait
  autre chose que du texte (image, fichier), il ne peut pas être reconstitué :
  le texte dicté y reste plutôt que de le vider.
- **Le texte dicté est envoyé au sidecar de reformulation** quand celui-ci est
  activé : sur son entrée standard, et nulle part ailleurs. Sa sortie d'erreur
  est fermée par défaut, car llama.cpp y réaffiche son prompt. Le sidecar reste
  du code tiers : ce qu'il fait du texte dépend de lui, c'est à vous de le lire.
  `scripts/llm-sidecar.py` n'écrit rien sur disque et n'ouvre aucune socket.
- **Les écarts de fidélité affichés dans la fenêtre de résultat** citent les
  entités concernées, donc du contenu dicté. Les journaux, eux, ne reçoivent que
  des étiquettes (`nombre-ajoute`, `negation`), jamais les valeurs.
- Un test automatisé prouvant l'absence de trafic, où l'app tourne dans un bac à
  sable qui interdit le réseau, est prévu en phase 5.

Ce projet ne revendique **aucune conformité réglementaire**. Points à faire valider
par un juriste avant toute diffusion : qualification des traitements au sens du
RGPD (dont l'absence de sous-traitant), statut d'« outil de saisie » par rapport
aux dispositifs médicaux en cas d'usage en santé, licences des modèles
redistribués, et contenu des mentions d'information à l'utilisateur.

## Feuille de route

1. ✅ Squelette Tauri, barre des menus, raccourci global, capture, transcription brute affichée
2. ✅ Injection au curseur dans l'application active, ponctuation dictée, nettoyage déterministe
3. ✅ Reformulation LLM en processus voisin, profils, vérification de fidélité
4. Détection de l'application active (profil choisi tout seul), interface de réglages complète, gestion des modèles
5. Métriques locales, optimisation de la latence, test « zéro réseau », installeur signé et notarisé

Restes connus des phases 2 et 3 :

- repli par saisie clavier caractère par caractère quand Cmd+V est intercepté ;
- marqueurs de presse-papiers transitoire (`org.nspasteboard.*`) ;
- jeu d'évaluation de 20+ dictées pour mesurer fidélité et latence sur des cas
  réels, et régler les seuils de `fidelity` sur des données plutôt qu'au jugé ;
- mesure de la latence réelle de la reformulation sur un modèle 3B (le budget de
  1200 ms est une hypothèse, pas une mesure).
