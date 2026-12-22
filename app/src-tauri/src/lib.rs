pub mod audio;
pub mod dictation;
pub mod fidelity;
pub mod history;
pub mod format;
pub mod inject;
pub mod llm;
mod pipeline;
pub mod postprocess;
pub mod profiles;
pub mod punctuation;
pub mod settings;
pub mod stats;
pub mod stt;
pub mod text;
mod tray;
mod ui;

use std::sync::Arc;

use tauri::{Manager, RunEvent, State, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tracing_subscriber::EnvFilter;

use crate::dictation::KeyEvent;
use crate::pipeline::{Controller, LiveOptions, OptionsPatch, StatusSnapshot, Stored};
use crate::history::{Entry, HistoryBook};
use crate::profiles::ProfileSet;
use crate::settings::Settings;
use crate::stats::{StatsBook, Summary};
use crate::tray::TrayItems;

#[tauri::command]
fn get_status(controller: State<'_, Arc<Controller>>) -> StatusSnapshot {
    controller.snapshot()
}

/// Modifie une option en cours de session et la réenregistre. Le menu de la
/// barre des menus est remis d'accord, sinon ses cases mentiraient.
#[tauri::command]
fn set_options(
    app: tauri::AppHandle,
    controller: State<'_, Arc<Controller>>,
    patch: OptionsPatch,
) -> LiveOptions {
    let options = controller.apply_patch(patch);
    if let Some(items) = app.try_state::<TrayItems>() {
        items.sync(&options);
    }
    options
}

/// Récupère le contrôleur, sans paniquer si l'état n'est pas encore posé.
fn controller_of(app: &tauri::AppHandle) -> Result<Arc<Controller>, String> {
    app.try_state::<Arc<Controller>>()
        .map(|c| c.inner().clone())
        .ok_or_else(|| "contrôleur indisponible".to_owned())
}

/// Change le raccourci de dictée sans redémarrer, et l'enregistre.
///
/// `async` n'est pas cosmétique. `register` et `unregister_all` font leur
/// travail sur le thread principal et **attendent** la réponse ; or Tauri
/// exécute les commandes synchrones sur ce même thread, ce qui donnerait un
/// interblocage franc. Une commande `async` tourne sur le pool : elle peut
/// attendre le thread principal sans le bloquer.
#[tauri::command]
async fn set_shortcut(app: tauri::AppHandle, accelerator: String) -> Result<LiveOptions, String> {
    let wanted = accelerator
        .parse::<Shortcut>()
        .map_err(|_| format!("Raccourci « {accelerator} » illisible."))?;
    let controller = controller_of(&app)?;
    let previous = controller.options().shortcut;

    let shortcuts = app.global_shortcut();
    shortcuts.unregister_all().map_err(|e| e.to_string())?;
    if let Err(e) = shortcuts.register(wanted) {
        // Ne jamais laisser l'app sans raccourci : sans lui, plus aucune dictée
        // n'est possible et l'utilisateur n'aurait aucun moyen de s'en sortir.
        if let Ok(old) = previous.parse::<Shortcut>() {
            let _ = shortcuts.register(old);
        }
        return Err(format!("Raccourci refusé par le système : {e}"));
    }

    // L'écriture vient après l'enregistrement : on ne retient jamais un
    // raccourci qui ne déclenche rien.
    let options = controller.set_shortcut(accelerator);
    if let Some(items) = app.try_state::<TrayItems>() {
        items.sync(&options);
    }
    Ok(options)
}

/// Suspend le raccourci global le temps que l'utilisateur en frappe un nouveau.
///
/// Sans cette suspension, appuyer sur le raccourci courant pendant la capture
/// lancerait une dictée au lieu d'être enregistré comme une frappe.
#[tauri::command]
async fn capture_shortcut(app: tauri::AppHandle, active: bool) -> Result<(), String> {
    let shortcuts = app.global_shortcut();
    if active {
        return shortcuts.unregister_all().map_err(|e| e.to_string());
    }
    // Capture abandonnée : on remet celui d'avant, s'il n'est pas déjà là.
    let current = controller_of(&app)?.options().shortcut;
    let shortcut = current.parse::<Shortcut>().map_err(|e| e.to_string())?;
    if shortcuts.is_registered(shortcut) {
        return Ok(());
    }
    shortcuts.register(shortcut).map_err(|e| e.to_string())
}

/// Statistiques locales : compteurs seulement, jamais de texte.
#[tauri::command]
fn get_stats(controller: State<'_, Arc<Controller>>) -> Summary {
    controller.stats_summary()
}

/// Remet les statistiques à zéro, sur disque compris.
#[tauri::command]
fn reset_stats(controller: State<'_, Arc<Controller>>) -> Result<Summary, String> {
    controller.reset_stats()
}

/// Historique conservé, de la dictée la plus récente à la plus ancienne.
#[tauri::command]
fn get_history(controller: State<'_, Arc<Controller>>) -> Vec<Entry> {
    controller.history()
}

/// Efface l'historique, fichier compris.
#[tauri::command]
fn clear_history(controller: State<'_, Arc<Controller>>) -> Result<(), String> {
    controller.clear_history()
}

/// Ouvre le panneau Accessibilité des Réglages Système, requis pour le collage.
#[tauri::command]
fn open_accessibility_settings() -> Result<(), String> {
    inject::open_accessibility_settings()
}

fn init_tracing() {
    // Journaux techniques sur stderr uniquement, jamais dans un fichier, et
    // jamais de contenu dicté (voir README, « Garanties de confidentialité »).
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,whisper_rs=warn"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).with_target(false).try_init();
    // Redirige les logs C de whisper.cpp/ggml vers `tracing` (filtrés ci-dessus).
    whisper_rs::install_logging_hooks();
}

pub fn run() {
    init_tracing();

    let shortcut_plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            let key = match event.state() {
                ShortcutState::Pressed => KeyEvent::Pressed,
                ShortcutState::Released => KeyEvent::Released,
            };
            if let Some(controller) = app.try_state::<Arc<Controller>>() {
                controller.on_key(key);
            }
        })
        .build();

    let app = tauri::Builder::default()
        .plugin(shortcut_plugin)
        .invoke_handler(tauri::generate_handler![
            get_status,
            set_options,
            set_shortcut,
            capture_shortcut,
            open_accessibility_settings,
            get_stats,
            reset_stats,
            get_history,
            clear_history
        ])
        .setup(|app| {
            // Pas d'icône dans le Dock : l'app vit dans la barre des menus.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let config_dir = app.path().app_config_dir()?;
            let data_dir = app.path().app_data_dir()?;
            let (settings, settings_error) = match Settings::load_or_create(&config_dir) {
                Ok(s) => (s, None),
                Err(e) => (Settings::default(), Some(format!("Réglages ignorés : {e}"))),
            };
            // Un profils.json cassé ne doit pas empêcher de dicter : on repart
            // des profils d'usine et on le signale.
            let (profiles, profiles_error) = match ProfileSet::load_or_create(&config_dir) {
                Ok(p) => (p, None),
                Err(e) => (ProfileSet::default(), Some(format!("Profils ignorés : {e}"))),
            };
            // Le modèle de l'utilisateur d'abord, sinon celui embarqué dans
            // l'app par le .dmg (voir `stt::locate_model`).
            let bundled_models = app.path().resource_dir().ok().map(|d| d.join("models"));
            let model_path =
                stt::locate_model(&settings.whisper_model, &data_dir.join("models"), bundled_models.as_deref());
            tracing::info!(model = %model_path.display(), "modèle retenu");
            // Des statistiques perdues ne valent pas une fenêtre d'erreur : on
            // repart de zéro et on le note dans le journal.
            let (stats, stats_warning) = StatsBook::load(&data_dir);
            if let Some(w) = stats_warning {
                tracing::warn!("{w}");
            }
            // Historique désactivé : on ne le charge pas, et un fichier resté
            // d'avant (désactivation app fermée, à la main) est effacé.
            let history = if settings.keep_history {
                let (book, warning) = HistoryBook::load(&data_dir);
                if let Some(w) = warning {
                    tracing::warn!("{w}");
                }
                book
            } else {
                let _ = HistoryBook::delete_file(&data_dir);
                HistoryBook::default()
            };

            let controller = Controller::start(
                app.handle().clone(),
                settings.clone(),
                config_dir.clone(),
                profiles.clone(),
                model_path,
                Stored { data_dir: data_dir.clone(), stats, history },
            );
            app.manage(Arc::clone(&controller));

            tray::create(app, &settings, &profiles)?;
            if let Err(e) = ui::create_indicator(app.handle()) {
                tracing::warn!("indicateur flottant indisponible : {e}");
            }

            let registered = settings
                .shortcut
                .parse::<Shortcut>()
                .map_err(|e| e.to_string())
                .and_then(|s| app.global_shortcut().register(s).map_err(|e| e.to_string()));
            let shortcut_error = registered
                .err()
                .map(|e| format!("Raccourci « {} » inutilisable : {e}", settings.shortcut));

            if let Some(message) = settings_error.or(shortcut_error).or(profiles_error) {
                controller.report_error(message);
                ui::show_main_window(app.handle());
            }
            tracing::info!(config = %config_dir.display(), "application prête");
            Ok(())
        })
        .on_window_event(|window, event| {
            // Fermer la fenêtre principale la cache ; l'app reste dans la barre des menus.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!());

    let app = match app {
        Ok(app) => app,
        Err(e) => {
            tracing::error!("démarrage impossible : {e}");
            std::process::exit(1);
        }
    };
    app.run(|_app, event| {
        // Seul « Quitter » (code explicite) termine l'app.
        if let RunEvent::ExitRequested { code: None, api, .. } = event {
            api.prevent_exit();
        }
    });
}
