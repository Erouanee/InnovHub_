# Plume

Dictée vocale 100 % locale pour macOS : vous parlez, le texte s'écrit là où vous tapez.

| Dossier | Contenu |
|---|---|
| [`app/`](app/) | L'application macOS (Tauri 2, Rust, whisper.cpp). Voir [app/README.md](app/README.md). |
| [`webApp/`](webApp/) | La landing page, en une seule page HTML statique. |

```bash
# Application
cd app && npm install && npm run tauri dev

# Landing page : aucun build, il suffit de l'ouvrir
open webApp/index.html
```
