//! Injection du texte là où l'utilisateur écrit.
//!
//! # Comment
//!
//! Il n'existe pas d'API macOS pour « écrire dans le champ actif » d'une
//! application tierce. La voie fiable, celle que prennent tous les outils de
//! ce genre, est le presse-papiers :
//!
//! 1. sauvegarder le presse-papiers courant ;
//! 2. y écrire le texte dicté ;
//! 3. simuler Cmd+V dans l'application active ;
//! 4. attendre que la cible ait collé, puis restaurer la sauvegarde.
//!
//! La simulation clavier passe par CoreGraphics. L'app doit pour cela être
//! autorisée dans Réglages Système › Confidentialité et sécurité ›
//! Accessibilité. Sans autorisation, on s'arrête après l'étape 2 et on le dit
//! clairement : le texte est dans le presse-papiers, Cmd+V suffit.
//!
//! # Rester hors des historiques du presse-papiers
//!
//! Une dictée peut contenir une note médicale ou un mot de passe : elle ne doit
//! pas finir dans Maccy, Raycast, Alfred ou Paste, qui gardent tout ce qui passe
//! par le presse-papiers. Chaque écriture porte donc les marqueurs du standard
//! communautaire <http://nspasteboard.org>, que ces outils respectent :
//!
//! - `ConcealedType` sur tout texte dicté : à ne jamais enregistrer ;
//! - `TransientType` en plus quand le texte ne fait que passer, le temps du
//!   collage, avant restauration ;
//! - `RestoredType` sur le contenu remis en place : l'utilisateur l'avait déjà,
//!   l'historique ne doit pas le compter une seconde fois.
//!
//! # Garder le focus
//!
//! L'app est « Accessory » (pas d'icône dans le Dock) et la pastille flottante
//! est créée non focalisable une fois pour toutes, précisément pour que
//! l'application où l'utilisateur écrit garde le focus. Ouvrir la fenêtre de
//! résultat le volerait : `pipeline` ne le fait donc qu'après l'injection.

use std::time::Duration;

use serde::Serialize;

use crate::settings::Injection;

/// Ce qu'il est advenu du texte, pour l'afficher sans ambiguïté.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    /// Collé dans l'application active.
    Pasted,
    /// Repli : le collage était demandé mais a échoué, `reason` dit pourquoi.
    /// C'est le seul cas qui mérite d'interrompre l'utilisateur.
    Clipboard { reason: String },
    /// « Écrire au curseur » décoché : le presse-papiers est la destination
    /// voulue, pas un repli. Il n'y a rien à signaler.
    ClipboardOnly,
    /// Rien à injecter (texte vide).
    Disabled,
}

const NEEDS_PERMISSION: &str = "Autorisation Accessibilité manquante : Réglages Système › \
Confidentialité et sécurité › Accessibilité, puis cochez Plume. Le texte est dans le \
presse-papiers (Cmd+V).";

/// Place `text` dans l'application active.
///
/// `Err` est réservé au cas où même le presse-papiers est inaccessible : là, le
/// texte serait perdu et l'utilisateur doit le savoir.
pub fn insert(text: &str, cfg: &Injection) -> Result<Outcome, String> {
    if !cfg.enabled {
        return Ok(Outcome::Disabled);
    }
    if text.is_empty() {
        return Ok(Outcome::Disabled);
    }

    // Instrumentation temporaire : chaque appel ci-dessous touche une API
    // système qui peut se figer. Ces traces ne portent aucun texte dicté.
    tracing::info!("inject: lecture du presse-papiers");
    let backup = if cfg.preserve_clipboard { clipboard::read() } else { None };
    tracing::info!(had_text = backup.is_some(), "inject: écriture du texte");
    // Restauration prévue : le texte ne fait que passer.
    let mark = if backup.is_some() { Mark::Transient } else { Mark::Dictation };
    clipboard::write(text, mark)?;

    tracing::info!("inject: collage");
    if let Err(reason) = paste() {
        tracing::info!("inject: collage refusé, repli presse-papiers");
        return Ok(Outcome::Clipboard { reason });
    }
    tracing::info!("inject: collage envoyé");

    if cfg.preserve_clipboard {
        // La cible colle de façon asynchrone : restaurer trop tôt lui ferait
        // coller l'ancien contenu du presse-papiers.
        std::thread::sleep(Duration::from_millis(cfg.paste_settle_ms));
        // Si le presse-papiers ne contenait pas de texte (image, fichier), on ne
        // peut pas le reconstituer : mieux vaut y laisser le texte dicté que de
        // vider le presse-papiers de l'utilisateur.
        if let Some(previous) = backup {
            tracing::info!("inject: restauration du presse-papiers");
            let _ = clipboard::write(&previous, Mark::Restored);
        }
    }
    tracing::info!("inject: terminé");
    Ok(Outcome::Pasted)
}

/// Dépose `text` dans le presse-papiers sans rien coller.
///
/// Utilisé quand l'utilisateur a décoché « Écrire au curseur » : le texte doit
/// rester récupérable d'un Cmd+V, sinon la dictée serait perdue.
pub fn clipboard_only(text: &str) -> Result<Outcome, String> {
    clipboard::write(text, Mark::Dictation)?;
    Ok(Outcome::ClipboardOnly)
}

/// Vrai si l'app peut simuler des évènements clavier.
pub fn accessibility_granted() -> bool {
    platform::accessibility_granted()
}

/// Ouvre directement le panneau Accessibilité des Réglages Système.
pub fn open_accessibility_settings() -> Result<(), String> {
    platform::open_accessibility_settings()
}

fn paste() -> Result<(), String> {
    platform::paste()
}

/// Ce que l'on dit aux gestionnaires d'historique du presse-papiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// Texte dicté qui reste dans le presse-papiers : à ne pas enregistrer.
    Dictation,
    /// Texte dicté posé le temps d'un collage, puis remplacé.
    Transient,
    /// Ancien contenu de l'utilisateur, remis en place après le collage.
    Restored,
}

const CONCEALED: &str = "org.nspasteboard.ConcealedType";
const TRANSIENT: &str = "org.nspasteboard.TransientType";
const RESTORED: &str = "org.nspasteboard.RestoredType";

impl Mark {
    /// Types de marqueur à déclarer à côté du texte.
    fn markers(self) -> &'static [&'static str] {
        match self {
            Mark::Dictation => &[CONCEALED],
            Mark::Transient => &[CONCEALED, TRANSIENT],
            Mark::Restored => &[RESTORED],
        }
    }
}

mod clipboard {
    use super::Mark;

    /// Lit le presse-papiers. `None` s'il ne contient pas de texte : ce n'est
    /// pas une erreur, seulement une sauvegarde impossible.
    pub fn read() -> Option<String> {
        arboard::Clipboard::new().ok()?.get_text().ok()
    }

    /// Écrit le texte et ses marqueurs en une seule déclaration de types : un
    /// gestionnaire d'historique qui lit pendant l'écriture voit déjà les
    /// marqueurs, jamais le texte seul.
    #[cfg(target_os = "macos")]
    pub fn write(text: &str, mark: Mark) -> Result<(), String> {
        use objc2::rc::autoreleasepool;
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        use objc2_foundation::{NSArray, NSString};

        autoreleasepool(|_| {
            let pasteboard = NSPasteboard::generalPasteboard();
            // SAFETY : constante AppKit, initialisée au chargement du framework.
            let string_type = unsafe { NSPasteboardTypeString };
            let markers: Vec<_> = mark.markers().iter().map(|m| NSString::from_str(m)).collect();
            let mut types: Vec<&NSString> = vec![string_type];
            types.extend(markers.iter().map(|m| &**m));
            // SAFETY : aucun propriétaire, donc aucun rappel à fournir.
            unsafe { pasteboard.declareTypes_owner(&NSArray::from_slice(&types), None) };
            if !pasteboard.setString_forType(&NSString::from_str(text), string_type) {
                return Err("écriture dans le presse-papiers impossible".to_owned());
            }
            // Un marqueur sans contenu suffit : c'est sa présence qui compte.
            let empty = NSString::from_str("");
            for marker in &markers {
                pasteboard.setString_forType(&empty, marker);
            }
            Ok(())
        })
    }

    #[cfg(not(target_os = "macos"))]
    pub fn write(text: &str, _mark: Mark) -> Result<(), String> {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| format!("presse-papiers inaccessible : {e}"))?;
        clipboard
            .set_text(text.to_owned())
            .map_err(|e| format!("écriture dans le presse-papiers impossible : {e}"))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::time::{Duration, Instant};

    use super::NEEDS_PERMISSION;

    /// Déclarations CoreGraphics / ApplicationServices.
    ///
    /// Écrites à la main : les deux fonctions utiles tiennent en six lignes, et
    /// une dépendance de plus sur une liaison Objective-C serait un risque de
    /// rupture à chaque mise à jour de macOS.
    mod ffi {
        /// Pointeur opaque CFTypeRef.
        pub type Ref = *const std::ffi::c_void;

        /// `kCGEventSourceStateHIDSystemState` : la source la mieux acceptée
        /// par les applications tierces.
        pub const HID_SYSTEM_STATE: u32 = 2;
        /// `kCGEventSourceStateCombinedSessionState` : état clavier réel, pour
        /// savoir si l'utilisateur tient encore une touche morte.
        pub const COMBINED_SESSION_STATE: u32 = 1;
        /// `kCGHIDEventTap`, au plus bas niveau de la pile d'évènements.
        pub const HID_EVENT_TAP: u32 = 0;

        pub const FLAG_SHIFT: u64 = 1 << 17;
        pub const FLAG_CONTROL: u64 = 1 << 18;
        pub const FLAG_ALTERNATE: u64 = 1 << 19;
        pub const FLAG_COMMAND: u64 = 1 << 20;

        /// Code matériel de la touche V sur un clavier ANSI ; il ne dépend pas
        /// de la disposition (AZERTY comprise), seulement de la position.
        pub const KEY_V: u16 = 9;

        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            pub fn CGEventSourceCreate(state: u32) -> Ref;
            pub fn CGEventSourceFlagsState(state: u32) -> u64;
            pub fn CGEventCreateKeyboardEvent(source: Ref, key: u16, key_down: bool) -> Ref;
            pub fn CGEventSetFlags(event: Ref, flags: u64);
            pub fn CGEventPost(tap: u32, event: Ref);
        }

        #[link(name = "ApplicationServices", kind = "framework")]
        unsafe extern "C" {
            pub fn AXIsProcessTrusted() -> u8;
        }

        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            pub fn CFRelease(obj: Ref);
        }
    }

    const MODIFIERS: u64 = ffi::FLAG_SHIFT | ffi::FLAG_CONTROL | ffi::FLAG_ALTERNATE | ffi::FLAG_COMMAND;
    /// Au-delà, on colle quand même : une touche bloquée ne doit pas perdre la dictée.
    const MODIFIER_WAIT: Duration = Duration::from_millis(400);
    const MODIFIER_POLL: Duration = Duration::from_millis(10);
    /// Laisse la cible voir la touche enfoncée avant le relâchement.
    const KEY_HOLD: Duration = Duration::from_millis(8);

    pub fn accessibility_granted() -> bool {
        unsafe { ffi::AXIsProcessTrusted() != 0 }
    }

    pub fn open_accessibility_settings() -> Result<(), String> {
        std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("ouverture des Réglages Système impossible : {e}"))
    }

    pub fn paste() -> Result<(), String> {
        tracing::info!("paste: vérification de l'autorisation");
        if !accessibility_granted() {
            return Err(NEEDS_PERMISSION.to_owned());
        }
        tracing::info!("paste: attente du relâchement des modificateurs");
        wait_for_modifiers_released();
        tracing::info!("paste: création de la source d'évènements");

        // Chaque Ref créé est libéré avant de sortir ; un échec de création
        // rend un pointeur nul, qu'on teste.
        let source = unsafe { ffi::CGEventSourceCreate(ffi::HID_SYSTEM_STATE) };
        if source.is_null() {
            return Err("source d'évènements clavier indisponible".into());
        }
        let result = post_cmd_v(source);
        unsafe { ffi::CFRelease(source) };
        result
    }

    fn post_cmd_v(source: ffi::Ref) -> Result<(), String> {
        for (index, key_down) in [(0, true), (1, false)] {
            let event = unsafe { ffi::CGEventCreateKeyboardEvent(source, ffi::KEY_V, key_down) };
            if event.is_null() {
                return Err("évènement clavier non créé".into());
            }
            // Le drapeau est posé sur l'évènement lui-même : on n'envoie pas de
            // vrai appui sur Cmd, donc rien ne reste enfoncé si l'app meurt
            // entre les deux évènements.
            unsafe {
                ffi::CGEventSetFlags(event, ffi::FLAG_COMMAND);
                ffi::CGEventPost(ffi::HID_EVENT_TAP, event);
                ffi::CFRelease(event);
            }
            if index == 0 {
                std::thread::sleep(KEY_HOLD);
            }
        }
        Ok(())
    }

    /// Le raccourci de dictée contient souvent Alt ou Cmd. Si l'utilisateur
    /// tient encore la touche au moment du collage, macOS fusionne son état
    /// clavier réel avec notre drapeau et la cible reçoit Cmd+Alt+V, qui ne
    /// colle rien. On attend donc le relâchement.
    fn wait_for_modifiers_released() {
        let deadline = Instant::now() + MODIFIER_WAIT;
        while Instant::now() < deadline {
            let flags = unsafe { ffi::CGEventSourceFlagsState(ffi::COMBINED_SESSION_STATE) };
            if flags & MODIFIERS == 0 {
                return;
            }
            std::thread::sleep(MODIFIER_POLL);
        }
        tracing::debug!("modificateurs encore enfoncés, collage malgré tout");
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    pub fn accessibility_granted() -> bool {
        false
    }

    pub fn open_accessibility_settings() -> Result<(), String> {
        Err("réglage disponible sur macOS seulement".into())
    }

    pub fn paste() -> Result<(), String> {
        Err("Collage automatique disponible sur macOS seulement. Le texte est dans le presse-papiers (Cmd+V).".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ces tests ne touchent jamais le presse-papiers ni le clavier : les
    // effets de bord appartiennent à la machine de l'utilisateur, pas à
    // `cargo test`. La validation du collage est manuelle (voir README).

    #[test]
    fn disabled_injection_does_nothing() {
        let cfg = Injection { enabled: false, ..Injection::default() };
        assert_eq!(insert("texte", &cfg), Ok(Outcome::Disabled));
    }

    #[test]
    fn empty_text_does_not_touch_the_clipboard() {
        assert_eq!(insert("", &Injection::default()), Ok(Outcome::Disabled));
    }

    #[test]
    fn outcome_serialises_with_a_status_tag() {
        let json = serde_json::to_string(&Outcome::Pasted).expect("sérialisation");
        assert_eq!(json, r#"{"status":"pasted"}"#);
        let json = serde_json::to_string(&Outcome::Clipboard { reason: "x".into() }).expect("sérialisation");
        assert_eq!(json, r#"{"status":"clipboard","reason":"x"}"#);
    }

    #[test]
    fn every_dictation_is_hidden_from_clipboard_history() {
        assert!(Mark::Dictation.markers().contains(&CONCEALED));
        assert!(Mark::Transient.markers().contains(&CONCEALED));
        assert!(Mark::Transient.markers().contains(&TRANSIENT));
    }

    #[test]
    fn restored_content_is_not_concealed_but_flagged_as_restored() {
        // L'utilisateur avait copié ce contenu lui-même : le masquer après coup
        // le ferait disparaître de son historique.
        assert_eq!(Mark::Restored.markers(), &[RESTORED]);
    }

    #[test]
    fn the_permission_message_tells_the_user_what_to_do() {
        assert!(NEEDS_PERMISSION.contains("Accessibilité"));
        assert!(NEEDS_PERMISSION.contains("Cmd+V"));
    }
}
