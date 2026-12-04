//! Icône de barre des menus : seul point d'entrée visible de l'application.
//!
//! Le menu porte les réglages qu'on change en cours de route — profil, collage
//! au curseur, reformulation. Les cases à cocher sont conservées dans l'état
//! Tauri pour pouvoir être rafraîchies quand la fenêtre de résultat modifie la
//! même option.

use std::sync::Arc;

use tauri::image::Image;
use tauri::menu::{
    CheckMenuItem, CheckMenuItemBuilder, MenuBuilder, MenuItem, MenuItemBuilder, SubmenuBuilder,
};
use tauri::tray::TrayIconBuilder;
use tauri::{App, Manager, Wry};

use crate::inject;
use crate::pipeline::{Controller, LiveOptions, OptionsPatch};
use crate::profiles::ProfileSet;
use crate::settings::{Settings, ShortcutMode};
use crate::ui;

const TRAY_ICON: &[u8] = include_bytes!("../icons/tray.png");

/// Cases à cocher du menu, pour les remettre d'accord avec l'état réel.
pub struct TrayItems {
    profiles: Vec<(String, CheckMenuItem<Wry>)>,
    inject: CheckMenuItem<Wry>,
    llm: CheckMenuItem<Wry>,
    /// Première ligne du menu, grisée : elle rappelle le raccourci. Le mode ne
    /// change pas en cours de session, le raccourci si — d'où ce libellé gardé
    /// de côté pour pouvoir le réécrire.
    hint: MenuItem<Wry>,
    mode_label: &'static str,
}

impl TrayItems {
    pub fn sync(&self, options: &LiveOptions) {
        for (id, item) in &self.profiles {
            let _ = item.set_checked(*id == options.profile);
        }
        let _ = self.inject.set_checked(options.injection_enabled);
        let _ = self.llm.set_checked(options.use_llm);
        // Sans ça le menu annoncerait l'ancien raccourci après un changement.
        let _ = self.hint.set_text(hint_label(&options.shortcut, self.mode_label));
    }
}

fn hint_label(shortcut: &str, mode: &str) -> String {
    format!("Dicter : {shortcut} ({mode})")
}

pub fn create(app: &App, settings: &Settings, profiles: &ProfileSet) -> tauri::Result<()> {
    let mode = match settings.mode {
        ShortcutMode::PushToTalk => "maintenir",
        ShortcutMode::Toggle => "appuyer pour démarrer/arrêter",
    };
    let hint = MenuItemBuilder::with_id("hint", hint_label(&settings.shortcut, mode))
        .enabled(false)
        .build(app)?;

    let profile_items: Vec<(String, CheckMenuItem<Wry>)> = profiles
        .profiles
        .iter()
        .map(|p| {
            let item = CheckMenuItemBuilder::with_id(format!("profile:{}", p.id), &p.label)
                .checked(p.id == settings.profile)
                .build(app)?;
            Ok((p.id.clone(), item))
        })
        .collect::<tauri::Result<_>>()?;

    let mut profile_menu = SubmenuBuilder::new(app, "Profil");
    for (_, item) in &profile_items {
        profile_menu = profile_menu.item(item);
    }
    let profile_menu = profile_menu.build()?;

    let inject_item = CheckMenuItemBuilder::with_id("inject", "Écrire au curseur")
        .checked(settings.injection.enabled)
        .build(app)?;
    // Sans sidecar configuré, l'option n'aurait aucun effet : on la grise.
    let llm_item = CheckMenuItemBuilder::with_id("llm", "Reformuler (modèle de langue)")
        .checked(settings.llm.enabled)
        .enabled(!settings.llm.command.trim().is_empty())
        .build(app)?;
    let accessibility = MenuItemBuilder::with_id("accessibility", "Autorisation Accessibilité…").build(app)?;
    let show = MenuItemBuilder::with_id("show", "Afficher la dernière transcription…").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Quitter").build(app)?;

    let menu = MenuBuilder::new(app)
        .item(&hint)
        .separator()
        .item(&profile_menu)
        .item(&inject_item)
        .item(&llm_item)
        .separator()
        .item(&accessibility)
        .item(&show)
        .separator()
        .item(&quit)
        .build()?;

    app.manage(TrayItems {
        profiles: profile_items,
        inject: inject_item,
        llm: llm_item,
        hint,
        mode_label: mode,
    });

    TrayIconBuilder::with_id("main")
        .icon(Image::from_bytes(TRAY_ICON)?)
        .icon_as_template(true)
        .tooltip("Plume")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(handle_menu_event)
        .build(app)?;
    Ok(())
}

fn handle_menu_event(app: &tauri::AppHandle, event: tauri::menu::MenuEvent) {
    let id = event.id().as_ref().to_owned();
    match id.as_str() {
        "show" => return ui::show_main_window(app),
        "quit" => return app.exit(0),
        "accessibility" => {
            if let Err(e) = inject::open_accessibility_settings() {
                tracing::warn!("{e}");
            }
            return;
        }
        _ => {}
    }

    let Some(controller) = app.try_state::<Arc<Controller>>() else {
        return;
    };
    let patch = match id.as_str() {
        "inject" => OptionsPatch {
            injection_enabled: Some(!controller.options().injection_enabled),
            ..OptionsPatch::default()
        },
        "llm" => OptionsPatch {
            use_llm: Some(!controller.options().use_llm),
            ..OptionsPatch::default()
        },
        other => match other.strip_prefix("profile:") {
            Some(profile) => OptionsPatch {
                profile: Some(profile.to_owned()),
                ..OptionsPatch::default()
            },
            None => return,
        },
    };
    let options = controller.apply_patch(patch);
    if let Some(items) = app.try_state::<TrayItems>() {
        items.sync(&options);
    }
}
