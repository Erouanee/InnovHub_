pub mod audio;
pub mod dictation;
pub mod fidelity;
pub mod format;
pub mod inject;
pub mod llm;
mod pipeline;
pub mod postprocess;
pub mod profiles;
pub mod punctuation;
pub mod settings;
pub mod stt;
pub mod text;
mod tray;
mod ui;

use std::sync::Arc;

use tauri::{Manager, RunEvent, State, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tracing_subscriber::EnvFilter;

use crate::dictation::KeyEvent;
use crate::pipeline::{Controller, LiveOptions, OptionsPatch, StatusSnapshot};
use crate::profiles::ProfileSet;
use crate::settings::Settings;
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
            open_accessibility_settings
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
            let model_path = data_dir.join("models").join(&settings.whisper_model);

            let controller = Controller::start(
                app.handle().clone(),
                settings.clone(),
                config_dir.clone(),
                profiles.clone(),
                model_path,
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
