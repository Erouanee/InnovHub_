# Plume — inventaire des fonctionnalités

Dictée vocale locale pour macOS. Un raccourci, on parle, le texte s'écrit à
l'endroit où l'on tape. Tout le traitement reste sur la machine.

Ce document recense **ce qui existe aujourd'hui** — l'application (phases 1 à 3,
puis refonte de l'interface) et sa landing page (`webApp/`) — séparé en
fonctionnalités majeures — celles qui portent la promesse produit — et
fonctionnalités mineures — celles qui la rendent tenable au quotidien. La
dernière section liste ce qui n'est pas encore fait, pour servir de base aux
prochains développements.

| | |
|---|---|
| Version | 0.9.0 bêta : phases 1 à 3, interface refondue, landing page, `.dmg` avec modèle embarqué |
| Plateforme | macOS 13+, Apple Silicon (référence M5) |
| Pile | Tauri 2, Rust, TypeScript, whisper.cpp (Metal) ; site en HTML statique |
| Code | ~6 700 lignes, 19 modules Rust |
| Tests | 144 tests unitaires (0 échec, 0,22 s), clippy silencieux, `tsc` strict, le tout rejoué en CI |
| Dernière mise à jour | 22 décembre 2026 |

**Légende des statuts**

| | |
|---|---|
| ✅ | fait, testé, utilisable |
| 🟡 | fait mais non validé en usage réel, ou partiel |
| ⬜ | prévu, pas commencé |

Les numéros sont stables : une mineure promue en majeure laisse un trou dans la
numérotation des mineures, et sa fiche majeure indique d'où elle vient.

---

## 1. Fonctionnalités majeures

Vingt-deux blocs. Chacun est une brique dont le retrait change ce que le produit est.

| # | Fonctionnalité | Statut | Code |
|---|---|---|---|
| MAJ-01 | Dictée déclenchée par raccourci global | ✅ | `dictation.rs`, `lib.rs` |
| MAJ-02 | Capture audio locale, en mémoire seule | ✅ | `audio/` |
| MAJ-03 | Transcription Whisper locale sur GPU | ✅ | `stt.rs` |
| MAJ-04 | Ponctuation dictée à voix haute | ✅ | `punctuation.rs` |
| MAJ-05 | Nettoyage déterministe et typographie française | ✅ | `format.rs`, `text.rs` |
| MAJ-06 | Profils métier (lexique + consigne) | ✅ | `profiles.rs` |
| MAJ-07 | Reformulation par modèle de langue, en processus voisin | 🟡 | `llm.rs` |
| MAJ-08 | Vérification de fidélité de la reformulation | ✅ | `fidelity.rs` |
| MAJ-09 | Écriture au curseur dans l'application active | 🟡 | `inject.rs` |
| MAJ-10 | Interface « hors du chemin » : barre des menus, pastille, fenêtre | ✅ | `tray.rs`, `ui.rs`, `src/` |
| MAJ-11 | Confidentialité par conception | ✅ | transversal |
| MAJ-12 | Configuration persistante et réglages à chaud | ✅ | `settings.rs`, `pipeline.rs` |
| MAJ-13 | Historique des dictées, conservé d'une session à l'autre | ✅ | `history.rs`, `src/main.ts` |
| MAJ-14 | Landing page du produit | ✅ | `webApp/index.html` |
| MAJ-15 | Identité visuelle commune : app, site, icônes | ✅ | `src/main.css`, `assets/`, `icons/` |
| MAJ-16 | Transparence du traitement : trois vues et écarts de fidélité | ✅ | `src/main.ts`, `postprocess.rs` |
| MAJ-17 | Latence mesurée étape par étape | ✅ | `pipeline.rs`, `src/main.ts` |
| MAJ-18 | Raccourci personnalisable par capture de frappe | ✅ | `lib.rs`, `src/main.ts` |
| MAJ-19 | Diagnostic et guidage intégrés | ✅ | `inject.rs`, `src/main.ts` |
| MAJ-20 | Intégration continue et build release | 🟡 | `.github/workflows/`, `build.rs`, `scripts/` |
| MAJ-21 | Statistiques locales : temps gagné, mots, série | ✅ | `stats.rs`, `src/main.ts` |
| MAJ-22 | « Zéro réseau » vérifié automatiquement | ✅ | `tests/zero_network.rs`, `scripts/check-no-network.sh` |

### MAJ-01 — Dictée déclenchée par raccourci global ✅

Un raccourci enregistré au niveau du système (`Alt+Espace` par défaut, modifiable
depuis les réglages sans redémarrer) démarre et arrête la dictée depuis n'importe
quelle application, sans jamais passer par une fenêtre de Plume. Deux modes : **push-to-talk** (maintenir pour parler) et
**toggle** (un appui démarre, un autre arrête). La logique est une machine à
états pure, testée sans matériel.

### MAJ-02 — Capture audio locale, en mémoire seule ✅

Thread `cpal` dédié, mono, jamais écrit sur disque, buffers effacés
(`Zeroizing`) à leur libération. En sortie de capture, une chaîne de traitement
du signal maison : mixage mono, rééchantillonnage 48 kHz → 16 kHz (sinc
polyphase, ~6 ms pour 13 s d'audio), détection d'activité vocale par énergie qui
coupe les silences de bord et rejette les prises vides.

### MAJ-03 — Transcription Whisper locale sur GPU ✅

whisper.cpp `large-v3-turbo` quantifié q5_0, exécuté sur Metal. Modèle chargé une
seule fois au démarrage (~740 ms, préchauffage compris) et conservé par un thread
propriétaire. Mesures sur M5 : **~340 ms pour 3,5 s de parole, ~570 ms pour
11,8 s**. Aucune requête réseau, aucun compte, aucune clé d'API.

### MAJ-04 — Ponctuation dictée à voix haute ✅

« point », « virgule », « à la ligne », « deux points », « ouvrez les
guillemets »… deviennent les signes correspondants — une vingtaine de tournures.
Deux garde-fous évitent de mutiler une phrase normale : un mot précédé d'un
déterminant ou suivi d'un complément reste un mot (« revenons sur ce **point**
demain »), et une virgule entre deux nombres est une décimale (« trois virgule
cinq » → `3,5`).

### MAJ-05 — Nettoyage déterministe et typographie française ✅

Hésitations isolées retirées, espaces et ponctuation normalisés, espaces
insécables devant `; : ! ?` et dans les guillemets, majuscules en début de phrase
et de ligne. Moins d'une milliseconde, et **structurellement incapable
d'inventer** : c'est ce qui permet de l'activer par défaut sans vérification.

### MAJ-06 — Profils métier ✅

Un profil porte un **lexique** de corrections sûres, appliquées même sans modèle
de langue, et une **consigne** de reformulation. Six profils fournis et
modifiables dans `profiles.json` : **Standard** (`general`), **Business**
(`email_pro` : RDV, PJ, CV, Cordialement), **Santé** (`medical` : Doliprane,
Dafalgan, ECG, IRM, NFS, CRP, TSH…), **Juridique** (`legal` : Code civil, Cour de
cassation, Conseil d'État, RGPD, CNIL…), **Management** (`meeting` : une idée par
ligne en tirets ; OK, KPI, OKR, Q1–Q4…) et **Tech** (`tech` : API, JSON, SQL,
GitHub, TypeScript, macOS…). L'historique et la fenêtre affichent ces noms, pas
les identifiants. Le lexique traverse les articles élidés
(« l'irm » → « l'IRM »). Un `profiles.json` créé par une version antérieure
reçoit au lancement les profils fournis qui lui manquent, et les noms restés à
une ancienne valeur par défaut sont mis à jour ; un nom, une consigne ou un
lexique modifiés à la main ne sont jamais touchés. Le profil se change depuis la barre des menus ou
la fenêtre de résultat, sans redémarrage.

### MAJ-07 — Reformulation par modèle de langue 🟡

Désactivée par défaut. Le modèle **ne tourne pas dans l'app** : whisper.cpp et
llama.cpp embarquent chacun leur copie de ggml et leurs symboles entrent en
conflit à l'édition de liens. Plume lance donc un processus voisin et lui parle en
JSON Lines sur des tubes anonymes — pas de socket, la promesse « zéro réseau »
tient. N'importe quel exécutable respectant ce protocole de quatre lignes
convient ; `scripts/llm-sidecar.py` en est l'implémentation de référence sur
mlx-lm.

*Pourquoi 🟡 :* la latence réelle sur un modèle 3B n'a jamais été mesurée. Le
budget de 1200 ms est une hypothèse.

### MAJ-08 — Vérification de fidélité ✅

Un modèle de langue améliore une phrase, mais il peut aussi inventer. Avant de
retenir une reformulation, Plume compare les **entités critiques** de l'entrée et
de la sortie : quantités (`12`, `0,25`, `12/8`, et « douze » ramené à 12), unités
de dose (mg, g, kg, mL, L, %), négations, noms propres, et ratio de longueur. Au
moindre écart, la reformulation est jetée, le texte nettoyé passe, et la fenêtre
de résultat détaille ce qui clochait. Le choix est délibéré : **une phrase brute
vaut mieux qu'une phrase fausse.**

### MAJ-09 — Écriture au curseur 🟡

Le texte arrive directement dans le champ où l'on écrivait : presse-papiers puis
Cmd+V simulé via une FFI CoreGraphics écrite à la main. Si le collage échoue —
autorisation manquante, champ sécurisé, application qui intercepte Cmd+V — le
texte reste dans le presse-papiers et la fenêtre de résultat s'ouvre avec
l'explication. **Une dictée n'est jamais perdue.**

*Pourquoi 🟡 :* le chemin presse-papiers seul est confirmé. Le collage réel reste
à revalider dans Mail, Word, TextEdit et un champ de recherche.

### MAJ-10 — Interface hors du chemin ✅

Plume est un **agent de barre des menus** (`LSUIElement`) : aucune icône dans le
Dock, aucune fenêtre à l'ouverture. Trois surfaces seulement — un menu de barre
des menus (profil, bascules, dernière dictée), une **pastille flottante** non
focalisable qui affiche l'état (« Écoute… », « Transcription… »), et une fenêtre
de résultat qui ne s'ouvre **jamais d'elle-même** après une dictée réussie. Cette
fenêtre, en 16:9, montre la dictée sélectionnée à gauche et l'historique de la
session à droite (MAJ-13) ; réglages et latence s'ouvrent en tiroir. L'injection
a lieu **avant** tout affichage : ouvrir une fenêtre volerait le focus à
l'application cible.

### MAJ-11 — Confidentialité par conception ✅

Cinq garanties vérifiables dans le code : **aucun code réseau** dans
l'application (vérifié automatiquement, MAJ-22), **l'audio n'est jamais écrit sur
disque**, **aucun texte dicté dans les journaux** (durées et compteurs
seulement), **aucune télémétrie**, et **aucune dictée dans les historiques du
presse-papiers** (Maccy, Raycast, Alfred, Paste : marqueurs nspasteboard.org,
MIN-83). Les limites connues — passage par le presse-papiers, effacement mémoire « au mieux », sidecar tiers — sont documentées
explicitement dans le README plutôt que passées sous silence.

### MAJ-12 — Configuration persistante et réglages à chaud ✅

`settings.json` et `profiles.json` créés au premier lancement, validés au
chargement, réécrits de façon atomique. Le raccourci, le profil, l'écriture au
curseur, la reformulation et les six options de nettoyage se changent depuis
l'app et sont réenregistrés aussitôt, sans redémarrage.

### MAJ-13 — Historique des dictées, conservé d'une session à l'autre ✅

*Ex-MIN-69, en partie.* La colonne de droite de la fenêtre liste les dictées de
la session, de la plus récente à la plus ancienne, comme une liste de
conversations : heure, profil, nombre de mots et deux lignes d'aperçu. Un clic
réaffiche une dictée passée avec ses trois vues et sa latence. Les dictées
faites fenêtre fermée sont récupérées à sa réouverture ; un même résultat relu
deux fois n'est pas dupliqué ; la liste est plafonnée à 200 entrées.

*Ex-IDEA-07.* L'historique est **conservé d'une session à l'autre** : le cœur
Rust ajoute chaque dictée à `history.json` (dossier de données de l'app), qui
garde les 200 dernières avec leurs trois vues et leurs mesures. Le fichier est
créé en `600` avant d'y écrire, pour n'être jamais lisible par un autre compte ;
l'écriture est atomique, un fichier illisible est mis de côté en
`history.json.bad`. Les dictées d'un autre jour sont datées (« hier 13:19 »,
« 21 déc. »). Le réglage **Conserver l'historique** (actif par défaut) le
désactive, et le désactiver **efface** le fichier, y compris s'il a été
désactivé app fermée ; le bouton **Effacer** (deux clics) vide la liste et le
fichier.

### MAJ-14 — Landing page du produit ✅

`webApp/index.html` : une page unique, statique, sans étape de build, qui
présente Plume et sert de référence visuelle à l'application. Elle déroule le
produit dans l'ordre où un visiteur se pose les questions : la promesse (héros),
la preuve (démo interactive sur trois cas réels, avec les **vraies sorties** de
`clean_text`), les bénéfices, le fonctionnement avec les durées mesurées, la
ponctuation dictée, la confidentialité, la FAQ, puis l'appel au téléchargement.
Le téléchargement est annoncé « Bientôt » et dit pourquoi (signature et
notarisation, TODO-11) plutôt que de mener à un lien mort. Détail en MIN-74 à
MIN-81.

### MAJ-15 — Identité visuelle commune : app, site, icônes ✅

*Ex-MIN-67 et MIN-68.* L'application reprend la direction artistique de la
landing page : thème sombre unique (#0A0A0B, grain et halo), filets zinc, **le
blanc comme seule couleur d'accent** (bouton principal, interrupteurs, coches).
Trois voix typographiques : Instrument Serif pour la marque, les titres et le
texte dicté ; Inter pour l'interface ; JetBrains Mono pour les mesures, les états
et les raccourcis. Les polices sont **embarquées** (`@fontsource`) : la CSP
interdit tout chargement externe et l'app n'a pas de code réseau.

Les icônes viennent toutes de Bootstrap Icons (MIT) : plume, chronomètre, roue,
croix, chevrons, coche. La même plume `bi-feather` donne l'icône de l'app
(Dock, Spotlight, Finder : tuile zinc, plume blanche) et l'icône template de la
barre des menus, régénérées depuis `assets/app-icon.svg` et
`assets/tray-icon.svg` par `tauri icon`.

### MAJ-16 — Transparence du traitement ✅

*Ex-MIN-38 et MIN-43.* La fenêtre montre ce que chaque étape a fait au texte :
trois vues du même résultat — **brut** (sortie de Whisper), **nettoyé** (règles
déterministes), **final** (après lexique et, le cas échéant, reformulation).
Quand la reformulation est rejetée, un encart détaille les écarts entité par
entité (« chiffre perdu — 500 »). L'utilisateur n'a jamais à croire Plume sur
parole.

### MAJ-17 — Latence mesurée étape par étape ✅

*Ex-MIN-40 et MIN-37.* Chaque dictée est chronométrée à chaque étape : arrêt du
micro, prétraitement, transcription, nettoyage, reformulation, collage, total.
Le chronomètre de l'en-tête ouvre le détail ; son infobulle donne le total sans
rien ouvrir. La restauration du presse-papiers est mesurée **hors** du total :
elle ne pollue pas la latence perçue. C'est la base de TODO-12 (optimisation).

### MAJ-18 — Raccourci personnalisable par capture de frappe ✅

*Ex-MIN-01, MIN-63, MIN-64 et MIN-65.* Le raccourci se change depuis les
réglages : on clique, on frappe la combinaison, elle est enregistrée aussitôt,
sans redémarrage. Pendant la capture, le raccourci global est suspendu pour ne
pas lancer de dictée. Un raccourci sans modificateur est refusé — il
confisquerait la touche partout — sauf les touches F, cas d'usage des pédales.
Si le système refuse l'enregistrement, l'ancien raccourci est remis et l'erreur
affichée : **l'app ne reste jamais sans raccourci**.

### MAJ-19 — Diagnostic et guidage intégrés ✅

*Ex-MIN-35, MIN-36, MIN-41 et MIN-42.* Quand quelque chose manque, Plume le dit
et montre la sortie. Un badge donne l'état du modèle (prêt, chargement, absent,
en erreur). Des encarts contextuels couvrent les trois blocages possibles :
modèle absent (avec la commande et le chemin attendu), autorisation
Accessibilité manquante (détectée par `AXIsProcessTrusted`, avec un bouton qui
ouvre directement le bon panneau des Réglages Système), erreur de dictée.

### MAJ-20 — Intégration continue et build release 🟡

*Ex-MIN-49, complété.* Trois chaînes outillées :

- **CI** (`.github/workflows/ci.yml`) : à chaque pull request et push sur `main`
  qui touche `app/`, build de l'interface (`tsc` + vite) sur Linux, puis
  `clippy -D warnings` et les 144 tests sur macOS Apple Silicon, `target/` en
  cache. Le SDK du runner remplace celui figé pour la machine de dev.
- **CD de la landing page** (`pages.yml`) : `webApp/` publiée sur GitHub Pages à
  chaque push sur `main` qui la touche.
- **Build release** (`scripts/build-app.sh --release --install`) : bundle,
  signature à identifiant **stable**, copie dans `/Applications` — sans quoi
  macOS révoque l'autorisation Accessibilité à chaque build.
- **Distribution** (`scripts/build-app.sh --dmg`) : `release/Plume-0.9.0.dmg`
  (~515 Mo), **modèle Whisper embarqué** dans `Contents/Resources/models/`
  après vérification SHA-256, raccourci vers Applications, fenêtre Finder
  aux couleurs du site (fond Retina `dmg/background.tiff` qui rappelle l'étape
  « Ouvrir quand même », icônes placées, icône de volume). L'app cherche le
  modèle chez l'utilisateur, puis dans ses ressources (`stt::locate_model`) :
  une app installée n'a jamais besoin du réseau. Vérifié en lançant l'app depuis
  l'image montée avec un dossier personnel vierge : modèle embarqué retenu et
  chargé.

*Pourquoi 🟡 :* l'app n'est ni signée Developer ID ni notarisée (programme
Apple payant), donc macOS bloque sa première ouverture ; `cargo fmt --check`
n'est pas dans la CI tant que le code n'a pas été reformaté. GitHub Pages est
activé et la landing page publiée.

### MAJ-22 — « Zéro réseau » vérifié automatiquement ✅

*Ex-TODO-10.* La promesse centrale devient une propriété testée, en deux couches :

- **À chaque `cargo test`, donc en CI** (`tests/zero_network.rs`, 6 tests) : aucune
  API réseau dans les sources (`std::net`, `NSURLSession`, `CFSocket`…) ; aucune
  crate réseau parmi les dépendances directes ni dans l'arbre **réellement
  compilé** (`cargo tree`) — `reqwest` et `hyper` figurent dans `Cargo.lock`, mais
  Tauri ne les tire que pour d'autres systèmes ; tokio compilé sans `net` ; CSP
  limitée à l'app et à l'IPC ; permissions Tauri toutes internes (`core:*`) ;
  interface embarquée, serveur de développement local seulement. Chaque test a été
  éprouvé en y injectant une faute (une ligne `std::net`, une origine externe dans
  la CSP) : il échoue avec un message qui nomme le fichier et la faute.
- **À la demande** (`npm run check:offline`) : le binaire n'importe aucune
  fonction réseau du système (`nm -u` : ni `socket`, ni `connect`, ni
  `getaddrinfo`, ni `NSURLSession`) ; une phrase est transcrite par Whisper avec
  le réseau **coupé par le noyau** (`sandbox-exec (deny network*)`, avec un témoin
  `curl` qui doit échouer) ; l'app lancée est surveillée par `lsof` pendant 10 s.

*Limite dite :* le WKWebView délègue son réseau à un processus système
(`com.apple.WebKit.Networking`) que `lsof` ne surveille pas ici ; c'est la CSP,
testée, qui interdit à l'interface toute origine externe.

### MAJ-21 — Statistiques locales ✅

*Ex-TODO-09.* Un panneau, ouvert par l'icône de graphique de l'en-tête, montre ce
que Plume fait gagner. Le chiffre mis en avant est le **temps gagné aujourd'hui** :
la frappe des mêmes mots à 40 mots/min, moins le temps passé à parler et à
attendre la transcription, jamais négatif. Viennent ensuite les mots, le nombre de
dictées et la latence moyenne du jour, un graphique en barres des sept derniers
jours, la **série** de jours consécutifs, et depuis le début : mots, temps gagné,
part des dictées collées au curseur, part des reformulations écartées par la
vérification de fidélité.

Seulement des **compteurs par jour** dans `stats.json` (dossier de données de
l'app) : jamais un mot du texte, ce que vérifie un test. Écriture atomique ; un
fichier illisible est mis de côté en `stats.json.bad` plutôt qu'écrasé. Les jours
sont comptés en heure locale (`localtime_r`, sans dépendance de dates), la série
survit à une matinée sans dictée. Remise à zéro en deux clics, sans boîte de
dialogue système, qui volerait le focus.

---

## 2. Fonctionnalités mineures

Le détail qui fait la différence entre une démo et un outil qu'on garde.

### Interaction et déclenchement

*MIN-01, MIN-63 à MIN-65 promues en MAJ-18.*

| # | Fonctionnalité | Statut |
|---|---|---|
| MIN-02 | Appui de moins de 300 ms ignoré (anti-déclenchement accidentel) | ✅ |
| MIN-03 | Arrêt automatique de l'enregistrement au-delà de 120 s (réglable) | ✅ |
| MIN-04 | Support d'une pédale ou d'un bouton USB « push-to-talk » (touches F13–F20), sans code dédié | ✅ |
| MIN-05 | Instance unique : un `tauri dev` ouvert empêche l'app installée de capter le raccourci (détecté, pas silencieux) | ✅ |

### Audio et signal

| # | Fonctionnalité | Statut |
|---|---|---|
| MIN-06 | Choix du micro d'entrée par nom, ou micro système par défaut | ✅ |
| MIN-07 | Détection du silence numérique → message « Aucun signal micro » plutôt qu'une transcription vide (cas d'une permission refusée, où macOS renvoie un signal nul) | ✅ |
| MIN-08 | Normalisation de gain pour les voix faibles | ✅ |
| MIN-09 | Marge de 300 ms conservée autour de la parole détectée, pour ne pas rogner les attaques | ✅ |
| MIN-10 | Rejet des prises de moins de 250 ms de voix | ✅ |

### Transcription

| # | Fonctionnalité | Statut |
|---|---|---|
| MIN-11 | Fenêtre d'encodeur adaptée à la durée (`audio_ctx`) : latence divisée par 2 au lieu d'encoder 30 s de silence | ✅ |
| MIN-12 | Plancher de contexte à 500 trames, sous lequel le décodeur boucle et répète la phrase (piège rencontré, couvert par un test) | ✅ |
| MIN-13 | Filtre des hallucinations connues de Whisper sur silence (« Sous-titres réalisés par… ») | ✅ |
| MIN-14 | Langue imposée au décodeur (`fr` par défaut) | ✅ |
| MIN-15 | Modèle Whisper interchangeable par configuration (`turbo` ~550 Mo, `small` ~180 Mo) | ✅ |
| MIN-16 | Préchauffage du modèle au démarrage : la première dictée n'est pas plus lente que les suivantes | ✅ |
| MIN-17 | Désactivation des sorties de whisper.cpp qui impriment les jetons décodés sur stderr | ✅ |

### Traitement du texte

| # | Fonctionnalité | Statut |
|---|---|---|
| MIN-18 | Lecture des nombres écrits en lettres (« douze » → 12) pour la comparaison de fidélité | ✅ |
| MIN-19 | Repliage casse et accents, partagé entre lexique, ponctuation et fidélité | ✅ |
| MIN-20 | Six bascules de nettoyage indépendantes (ponctuation dictée, hésitations, format auto, insécables, majuscules, lexique) | ✅ |
| MIN-21 | `format::tidy` ne crée jamais un espace absent de l'entrée, sinon `12.5` deviendrait `12. 5` | ✅ |

### Reformulation et garde-fous

| # | Fonctionnalité | Statut |
|---|---|---|
| MIN-22 | Budget de temps par dictée : dépassé, le texte nettoyé part quand même | ✅ |
| MIN-23 | Délai séparé pour le chargement du modèle au démarrage (30 s) | ✅ |
| MIN-24 | Sidecar qui ne répond plus : processus jeté et relancé | ✅ |
| MIN-25 | Abandon de la reformulation après trois échecs de lancement d'affilée | ✅ |
| MIN-26 | Substitution de `{model}` dans les arguments du sidecar | ✅ |
| MIN-27 | Mode `--echo` du sidecar de référence : éprouver protocole, délais et fidélité sans télécharger de modèle | ✅ |
| MIN-28 | Sortie d'erreur du sidecar fermée par défaut (llama.cpp y réaffiche le prompt), réouvrable pour le diagnostic | ✅ |
| MIN-29 | Écarts de fidélité réduits à des étiquettes dans les journaux (`nombre-ajoute`, `negation`), jamais les valeurs | ✅ |
| MIN-30 | Vérification de fidélité désactivable, avec avertissement explicite pour l'usage médical | ✅ |

### Injection

*MIN-35 et MIN-36 promues en MAJ-19, MIN-37 en MAJ-17.*

| # | Fonctionnalité | Statut |
|---|---|---|
| MIN-31 | Attente du relâchement des modificateurs avant d'envoyer Cmd+V (400 ms max) — sans quoi le `Alt` du raccourci parasite le collage | ✅ |
| MIN-32 | Sauvegarde et restauration du presse-papiers après collage | ✅ |
| MIN-33 | Délai réglable avant restauration (`paste_settle_ms`, 250 ms) : trop court, l'application cible collerait l'ancien contenu | ✅ |
| MIN-34 | Presse-papiers non textuel (image, fichier) non reconstituable : le texte dicté y reste plutôt que de le vider | ✅ |
| MIN-83 | Dictées exclues des gestionnaires d'historique du presse-papiers (standard nspasteboard.org) : `ConcealedType` sur tout texte dicté, `TransientType` en plus pendant un collage suivi d'une restauration, `RestoredType` sur le contenu remis en place. Texte et marqueurs déclarés ensemble, jamais le texte seul. Vérifié sur le presse-papiers réel | ✅ |

### Interface de l'application

*MIN-38 et MIN-43 promues en MAJ-16, MIN-40 en MAJ-17, MIN-41 et MIN-42 en
MAJ-19, MIN-67 et MIN-68 en MAJ-15, MIN-69 en MAJ-13 (sa partie mise en page
devient MIN-70 et MIN-71).*

| # | Fonctionnalité | Statut |
|---|---|---|
| MIN-39 | Bouton « Copier » | ✅ |
| MIN-44 | Sélecteur de profil et bascules dans la fenêtre, synchronisés avec la barre des menus | ✅ |
| MIN-45 | La fenêtre ne s'ouvre jamais d'elle-même après une dictée réussie : elle vole le focus. Seul un **échec** de collage l'ouvre, et une seule fois par session | ✅ |
| MIN-62 | Tous les réglages derrière une roue dentée, groupés en Dictée / Nettoyage / Reformulation / Langue | ✅ |
| MIN-66 | Section « Langue » dans les réglages : français actif, anglais et espagnol affichés « Bientôt » et désactivés (aucun effet pour l'instant) | 🟡 |
| MIN-46 | Pastille transparente, traversée par la souris, toujours ouverte — seul son contenu change | ✅ |
| MIN-47 | CSP stricte dans les deux fenêtres : aucune ressource externe chargeable | ✅ |
| MIN-70 | Fenêtre en 16:9 (960×540 par défaut, 800×450 au minimum) : la dictée occupe toute la hauteur, sans vide sous la carte ; pied de fenêtre sur une ligne | ✅ |
| MIN-71 | Réglages et latence en tiroirs ouverts depuis la droite, la dictée reste visible sous un voile ; un seul tiroir à la fois ; fermeture par la croix, Échap ou clic sur le voile | ✅ |
| MIN-72 | Pastilles de garanties en pied de fenêtre (« 100 % hors-ligne », « Audio en mémoire seule », « Aucun code réseau »), détail au survol | ✅ |
| MIN-73 | Pastille d'état redessinée dans la même DA : surface zinc, Inter, anneau blanc pendant le traitement. Pendant l'écoute, un petit oiseau dessiné pour Plume remplace le point rouge, penche la tête comme pour tendre l'oreille, et la pastille dit « Plume vous écoute… » | ✅ |

### Landing page (`webApp/`)

| # | Fonctionnalité | Statut |
|---|---|---|
| MIN-74 | Page unique en HTML statique, ouverte telle quelle, sans build. Contrairement à l'app, elle charge Tailwind et les polices depuis des CDN | ✅ |
| MIN-75 | Bandeau d'annonce et barre de navigation flottante ; les onglets Dictée / Confidentialité suivent la section visible (`IntersectionObserver`) | ✅ |
| MIN-76 | Démo interactive sur les **six profils** de l'app (Standard, Business, Santé, Juridique, Management, Tech) : ce que l'on dit, puis ce qui s'écrit, tapé à l'écran, avec les substitutions du lexique surlignées. Sorties réelles de `cargo run --example clean_text`, régénérées le 22 décembre. Onglets défilants sur mobile | ✅ |
| MIN-77 | Sections Fonctionnement (quatre étapes et durées mesurées sur M5), Lexique (ponctuation dictée, vocabulaire des six profils), **Au quotidien** (historique conservé, temps gagné, aperçu du panneau Statistiques avec des données d'exemple déclarées comme telles), **Confidentialité** (six garanties et sortie réelle de `npm run check:offline`) | ✅ |
| MIN-78 | FAQ dépliable : réseau, compatibilité, applications, IA, **preuve du zéro réseau**, **conservation des dictées**, langues, date de sortie | ✅ |
| MIN-79 | Boutons de téléchargement reliés au `.dmg` de la version 0.9.0 bêta (GitHub Releases, lien direct par tag car `/latest` ignore les pré-versions), guide d'installation en quatre étapes (Gatekeeper « Ouvrir quand même ») et lien vers les notes de version et l'empreinte SHA-256 | ✅ |
| MIN-80 | Menu des langues dans la barre : français actif, English et Español annoncés « Bientôt », fermeture au clic extérieur et sur Échap | 🟡 |
| MIN-81 | Animations coupées si `prefers-reduced-motion` (la démo s'affiche d'un coup), focus visible, marges de sécurité des écrans à encoche | ✅ |

### Outillage et exploitation

*MIN-49 promue en MAJ-20.*

| # | Fonctionnalité | Statut |
|---|---|---|
| MIN-48 | `download-model.sh` : téléchargement du modèle et vérification SHA-256 | ✅ |
| MIN-50 | Exemple `clean_text` : éprouver toute la chaîne de texte sans micro ni modèle | ✅ |
| MIN-51 | Exemple `bench_stt` : éprouver Whisper seul sur un WAV, durées et texte produit | ✅ |
| MIN-52 | Trois lignes de journal qui jalonnent une dictée, et une table qui dit quelle couche est en cause selon la dernière ligne vue | ✅ |
| MIN-82 | `build.rs` lie `libclang_rt.osx.a` : sans elle, le build release (LTO) échoue au lien sur `___isPlatformVersionAtLeast`, appelé par le backend Metal de whisper.cpp quand la cible est macOS 13 (piège n° 5 de `CONTEXT.md`) | ✅ |
| MIN-53 | `SDKROOT` posé dans `.cargo/config.toml` : contourne un SDK cassé des Command Line Tools dont le symptôme ne ressemble pas à sa cause. Cargo lit ce fichier depuis le **répertoire courant**, pas depuis le manifeste : toute commande cargo doit donc partir de `src-tauri/`, ce que `npm test` fait désormais | ✅ |

### Qualité et tests

**144 tests unitaires, 0 échec, exécutés en 0,22 s** — sans micro, sans modèle,
sans interface. C'est ce qui permet de refactoriser sans peur et de vérifier une
régression en moins d'une seconde.

| # | Fonctionnalité | Statut |
|---|---|---|
| MIN-54 | Suite de 144 tests unitaires, lancée par `npm test` | ✅ |
| MIN-55 | Toute la logique métier en fonctions pures (`text`, `punctuation`, `format`, `profiles`, `fidelity`) : ni I/O ni état, donc testable sans matériel | ✅ |
| MIN-56 | Faux sidecars en test : un sidecar mort, muet ou bavard est éprouvé sans lancer de modèle de langue | ✅ |
| MIN-57 | Les pièges rencontrés sont verrouillés par un test (`audio_ctx_never_drops_below_the_floor`), pas seulement documentés | ✅ |
| MIN-58 | Validation des réglages couverte : champs inconnus rejetés, JSON invalide signalé sans être écrasé, traversée de chemin dans le nom de modèle bloquée | ✅ |
| MIN-59 | `cargo clippy --all-targets` silencieux, zéro warning — imposé en CI (`-D warnings`) | ✅ |
| MIN-60 | Front en `tsc` strict : le build échoue sur une erreur de type | ✅ |
| MIN-84 | Six tests « zéro réseau » (`tests/zero_network.rs`) et un script de preuve à l'exécution (`check-no-network.sh`), voir MAJ-22 | ✅ |
| MIN-61 | Deux exemples exécutables (`clean_text`, `bench_stt`) pour éprouver une couche isolée à la main | ✅ |

**Répartition mesurée** (`cargo test`, 4 décembre 2026) :

| Module | Tests | Ce qui est couvert |
|---|---|---|
| `format` | 14 | typographie FR, insécables, majuscules, espaces jamais créés |
| `postprocess` | 12 | enchaînement bout en bout, repli à chaque étape |
| `fidelity` | 12 | chiffres, unités de dose, négations, noms propres, longueur |
| `audio` | 11 | mixage mono, rééchantillonnage, VAD, silence numérique |
| `settings` | 10 | chargement, validation, écriture, rétrocompatibilité phase 1 |
| `punctuation` | 10 | ponctuation dictée et gardes anti-faux-positifs |
| `profiles` | 16 | six profils, lexiques, élisions, `profiles.json` et sa mise à niveau |
| `llm` | 8 | protocole, délais, sidecar mort ou muet |
| `stt` | 9 | `audio_ctx`, filtre d'hallucinations, comptage de mots, emplacement du modèle |
| `text` | 5 | repliage casse/accents, nombres en lettres |
| `dictation` | 5 | machine à états push-to-talk / toggle |
| `inject` | 6 | logique sans effet de bord, marqueurs d'historique (pas de collage réel en test) |
| `stats` | 13 | dates locales, temps gagné, série, fichier corrompu, aucun texte enregistré |
| `history` | 7 | ordre, plafond, identifiants, fichier en `600`, fichier corrompu, effacement |
| `zero_network` | 6 | sources, dépendances compilées, CSP, permissions (test d'intégration) |
| **Total** | **144** | |

**Limites assumées de la couverture :** aucun test automatisé ne couvre la capture
micro, le collage réel, la barre des menus ni les fenêtres — ces quatre couches
sont vérifiées à la main, tout comme l'historique et la landing page. Il n'y a ni
test d'intégration bout en bout ni jeu d'évaluation sur de vraies dictées (voir
`TODO-05`, `TODO-14`).

---

## 3. Ce qui n'est pas encore fait

Base de départ pour les prochaines fonctionnalités.

### Restes des phases 2 et 3

| # | Sujet | Statut |
|---|---|---|
| TODO-01 | Validation du collage réel dans Mail, Word, TextEdit, champ de recherche | 🟡 |
| TODO-02 | Mesure de la latence réelle de la reformulation sur un modèle 3B | ⬜ |
| TODO-03 | Repli par saisie clavier caractère par caractère quand Cmd+V est intercepté (champs sécurisés) | ⬜ |
| TODO-05 | Jeu d'évaluation de 20+ dictées, pour régler les seuils de `fidelity.rs` sur des données plutôt qu'au jugé | ⬜ |

### Phase 4 — automatiser le contexte

| # | Sujet | Statut |
|---|---|---|
| TODO-06 | Détection de l'application active pour choisir le profil tout seul (Mail → `email_pro`) | ⬜ |
| TODO-07 | Table `profile_by_app` dans les réglages | ⬜ |
| TODO-08 | Interface de réglages complète : micro, gestion des modèles (le raccourci est fait, MAJ-18) | ⬜ |
| TODO-15 | Anglais et espagnol, déjà annoncés « Bientôt » dans les réglages et sur le site (voir détail ci-dessous) | ⬜ |

**Contrainte connue :** `NSWorkspace.frontmostApplication` est l'API évidente et
c'est un piège — appelée hors du thread principal, elle **fige** l'application au
lieu d'échouer (tentative déjà faite et annulée). Deux voies sûres :
`CGWindowListCopyWindowInfo` ou `AppHandle::run_on_main_thread`.

**Ce qu'il faudra pour TODO-15.** La langue touche toute la chaîne, pas seulement
l'affichage :

- `transcription.language` (`settings.rs`) est déjà un code ISO 639-1 validé, mais
  le modèle installé doit être multilingue (pas une variante `.en`).
- Ponctuation dictée (`punctuation.rs`) et hésitations : tables de mots propres à
  chaque langue (« comma », « coma »…), avec leurs propres gardes anti-faux-positifs.
- Typographie : l'espace insécable avant `; : ! ?` est française ; l'option
  `french_spacing` doit s'effacer hors français.
- Lexiques des profils (`profiles.rs`) et vérification de fidélité (`fidelity.rs` :
  négations, nombres écrits en lettres) à décliner par langue.
- Interface : sortir les textes de `index.html` / `main.ts` et du menu de la barre
  (`tray.rs`) dans des fichiers de traduction, puis activer les boutons radio
  `name="lang"` déjà présents dans les réglages.
- Site : versions `/en/` et `/es/` de `webApp/index.html`, puis activer le menu
  des langues de la barre de navigation.

### Phase 5 — mesurer et distribuer

| # | Sujet | Statut |
|---|---|---|
| TODO-11 | Signature Developer ID et notarisation (règle aussi le rappel d'autorisation à chaque recompilation). Le `.dmg` avec modèle embarqué est fait (MAJ-20) | 🟡 |
| TODO-12 | Optimisation de la latence de bout en bout | ⬜ |
| TODO-13 | Intégration continue : tests, clippy et build front à chaque push (`.github/workflows/ci.yml`, macOS Apple Silicon) ; landing page publiée sur GitHub Pages (`pages.yml`). Reste : activer Pages sur le dépôt, et `cargo fmt --check` une fois le code reformaté | 🟡 |
| TODO-14 | Test d'intégration bout en bout (WAV en entrée → texte injecté), sans micro | ⬜ |

### Pistes non engagées

| # | Sujet |
|---|---|
| IDEA-01 | VAD Silero (embarqué dans whisper.cpp) si l'évaluation montre des coupures en milieu bruyant |
| IDEA-02 | Enrichissement des gardes anti-faux-positifs de ponctuation à partir de vraies dictées |
| IDEA-03 | Commandes d'édition à la voix (« corrige le dernier mot », « efface la phrase ») |
| IDEA-04 | Dictée multilingue ou détection automatique de langue |
| IDEA-06 | Portage Windows / Linux (la couche injection est entièrement spécifique à macOS) |

---

## 4. Ce que le produit ne fait pas, volontairement

Utile à dire aussi clairement que ce qu'il fait.

- **Aucun envoi réseau, aucun compte, aucune clé d'API.** Pas une option : il n'y
  a pas de code réseau dans l'application.
- **Aucune conformité réglementaire revendiquée.** RGPD, statut par rapport aux
  dispositifs médicaux, licences des modèles : à faire valider par un juriste
  avant toute diffusion.
- **Pas de synchronisation, ni d'historique hors de la machine.** L'historique
  (MAJ-13) reste sur ce Mac, désactivable et effaçable ; les statistiques
  (MAJ-21) ne sont que des compteurs. Rien n'est jamais envoyé.
- **Pas d'icône dans le Dock, pas de fenêtre au lancement.** L'outil se veut
  invisible jusqu'à ce qu'on appuie sur le raccourci.
