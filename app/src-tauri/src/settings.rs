//! Réglages utilisateur, stockés en JSON lisible dans le dossier de config de l'app.
//!
//! Phase 1 : pas d'interface, le fichier est créé avec les valeurs par défaut au
//! premier lancement et peut être édité à la main (redémarrage requis).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const SETTINGS_FILE: &str = "settings.json";

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("lecture/écriture de {path} impossible : {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{path} n'est pas un JSON de réglages valide : {source}")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("réglage invalide : {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutMode {
    /// Maintenir la touche pendant la dictée.
    PushToTalk,
    /// Appuyer une fois pour démarrer, une fois pour arrêter.
    Toggle,
}

/// Injection du texte à l'endroit où l'utilisateur écrit (phase 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Injection {
    /// Coller le texte dans l'application active. Désactivé, le texte reste
    /// dans le presse-papiers et la fenêtre de résultat s'ouvre.
    pub enabled: bool,
    /// Remettre le presse-papiers dans son état d'avant la dictée.
    pub preserve_clipboard: bool,
    /// Délai laissé à l'application cible pour traiter le Cmd+V avant de
    /// restaurer le presse-papiers. Trop court, elle collerait l'ancien contenu.
    pub paste_settle_ms: u64,
}

impl Default for Injection {
    fn default() -> Self {
        Self { enabled: true, preserve_clipboard: true, paste_settle_ms: 250 }
    }
}

/// Nettoyage déterministe, sans modèle de langue : toujours actif par défaut
/// car il ne peut rien inventer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Formatting {
    /// Reconnaître « point », « à la ligne », « deux points »…
    pub spoken_punctuation: bool,
    /// Retirer les hésitations isolées (« euh », « hum »).
    pub fillers: bool,
    /// Normaliser espaces, ponctuation et casse.
    pub auto_format: bool,
    /// Espace insécable avant `; : ! ?` et dans les guillemets.
    pub french_spacing: bool,
    /// Majuscule en début de phrase et de ligne.
    pub capitalize: bool,
    /// Appliquer le lexique du profil actif (orthographe des noms, sigles).
    pub lexicon: bool,
}

impl Default for Formatting {
    fn default() -> Self {
        Self {
            spoken_punctuation: true,
            fillers: true,
            auto_format: true,
            french_spacing: true,
            capitalize: true,
            lexicon: true,
        }
    }
}

/// Reformulation par modèle de langue, déléguée à un processus voisin
/// (« sidecar ») piloté en JSON Lines sur stdin/stdout.
///
/// Le modèle ne tourne pas dans l'app : whisper.cpp et llama.cpp embarquent
/// tous deux ggml et leurs symboles entrent en conflit à l'édition de liens.
/// Un processus séparé évite le problème, reste hors réseau et peut être tué
/// sans emporter la dictée. Voir `scripts/llm-sidecar.py` et le README.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LlmConfig {
    /// Désactivé par défaut : sans sidecar installé, le nettoyage déterministe
    /// suffit et la latence reste celle de la phase 1.
    pub enabled: bool,
    /// Exécutable à lancer (chemin absolu ou nom dans le PATH).
    pub command: String,
    /// Arguments ; toute occurrence de `{model}` est remplacée par `model`.
    pub args: Vec<String>,
    pub model: String,
    /// Budget de reformulation. Dépassé, la dictée part sans reformulation.
    pub timeout_ms: u64,
    /// Chargement du modèle au démarrage du sidecar.
    pub startup_timeout_ms: u64,
    /// Laisser passer la sortie d'erreur du sidecar. **Elle peut contenir le
    /// texte dicté** (llama.cpp réaffiche son prompt) : à n'activer que pour
    /// déboguer.
    pub debug_stderr: bool,
    /// Rejeter la reformulation si elle altère chiffres, unités, négations ou
    /// noms propres. Ne jamais désactiver en usage médical.
    pub check_fidelity: bool,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            command: String::new(),
            args: Vec::new(),
            model: String::new(),
            timeout_ms: 1200,
            startup_timeout_ms: 30_000,
            debug_stderr: false,
            check_fidelity: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Syntaxe du plugin global-shortcut : "Alt+Space", "CmdOrCtrl+Shift+D", "F13"…
    /// Une pédale ou un bouton matériel qui émet F13–F20 fonctionne sans code en plus.
    pub shortcut: String,
    pub mode: ShortcutMode,
    /// Nom de fichier du modèle whisper.cpp, cherché dans `<données de l'app>/models/`.
    pub whisper_model: String,
    /// Code langue ISO 639-1 imposé à Whisper (évite la détection automatique).
    pub language: String,
    /// Nom du micro ; `None` = périphérique d'entrée par défaut du système.
    pub input_device: Option<String>,
    /// Durée maximale d'une dictée ; au-delà, l'enregistrement s'arrête seul.
    pub max_recording_secs: u32,
    /// Affiche la fenêtre de résultat après chaque dictée. Depuis l'injection
    /// au curseur, elle n'est plus nécessaire : la montrer volerait le focus à
    /// l'application où l'utilisateur écrit.
    pub show_result_window: bool,
    /// Profil de mise en forme actif, voir `profiles.json`.
    pub profile: String,
    /// Conserve l'historique des dictées d'une session à l'autre
    /// (`history.json`, lisible par le seul compte de l'utilisateur).
    /// Le désactiver efface le fichier.
    pub keep_history: bool,
    pub injection: Injection,
    pub formatting: Formatting,
    pub llm: LlmConfig,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shortcut: "Alt+Space".into(),
            mode: ShortcutMode::PushToTalk,
            whisper_model: "ggml-large-v3-turbo-q5_0.bin".into(),
            language: "fr".into(),
            input_device: None,
            max_recording_secs: 120,
            show_result_window: false,
            profile: crate::profiles::DEFAULT_PROFILE.into(),
            keep_history: true,
            injection: Injection::default(),
            formatting: Formatting::default(),
            llm: LlmConfig::default(),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.shortcut.trim().is_empty() {
            return Err(SettingsError::Invalid("le raccourci est vide".into()));
        }
        if !(5..=600).contains(&self.max_recording_secs) {
            return Err(SettingsError::Invalid(
                "max_recording_secs doit être compris entre 5 et 600".into(),
            ));
        }
        let lang_ok = self.language.len() == 2 && self.language.chars().all(|c| c.is_ascii_lowercase());
        if !lang_ok {
            return Err(SettingsError::Invalid(format!(
                "code langue attendu sur 2 lettres minuscules, reçu {:?}",
                self.language
            )));
        }
        let model_path = Path::new(&self.whisper_model);
        if model_path.components().count() != 1 || !self.whisper_model.ends_with(".bin") {
            return Err(SettingsError::Invalid(
                "whisper_model doit être un simple nom de fichier .bin".into(),
            ));
        }
        if self.profile.trim().is_empty() {
            return Err(SettingsError::Invalid("le profil est vide".into()));
        }
        if self.injection.paste_settle_ms > 2_000 {
            return Err(SettingsError::Invalid(
                "injection.paste_settle_ms doit rester sous 2000 ms".into(),
            ));
        }
        if self.llm.enabled && self.llm.command.trim().is_empty() {
            return Err(SettingsError::Invalid(
                "llm.enabled demande un llm.command (voir README, « Reformulation »)".into(),
            ));
        }
        if self.llm.enabled && !(100..=10_000).contains(&self.llm.timeout_ms) {
            return Err(SettingsError::Invalid(
                "llm.timeout_ms doit être compris entre 100 et 10000".into(),
            ));
        }
        Ok(())
    }

    /// Charge les réglages ; crée le fichier avec les valeurs par défaut s'il n'existe pas.
    pub fn load_or_create(dir: &Path) -> Result<Self, SettingsError> {
        let path = dir.join(SETTINGS_FILE);
        let settings = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<Settings>(&raw).map_err(|source| SettingsError::Parse {
                path: path.clone(),
                source,
            })?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let defaults = Settings::default();
                defaults.save(dir)?;
                defaults
            }
            Err(source) => return Err(SettingsError::Io { path, source }),
        };
        settings.validate()?;
        Ok(settings)
    }

    pub fn save(&self, dir: &Path) -> Result<(), SettingsError> {
        let path = dir.join(SETTINGS_FILE);
        let io_err = |source| SettingsError::Io {
            path: path.clone(),
            source,
        };
        fs::create_dir_all(dir).map_err(io_err)?;
        let json = serde_json::to_string_pretty(self).map_err(|source| SettingsError::Parse {
            path: path.clone(),
            source,
        })?;
        // Écriture atomique : un crash en cours d'écriture ne corrompt pas le fichier.
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(io_err)?;
        fs::rename(&tmp, &path).map_err(io_err)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dictee-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn defaults_are_valid() {
        assert!(Settings::default().validate().is_ok());
    }

    #[test]
    fn creates_file_on_first_load_then_reads_it_back() {
        let dir = temp_dir("create");
        let first = Settings::load_or_create(&dir).expect("création");
        assert!(dir.join(SETTINGS_FILE).exists());
        let second = Settings::load_or_create(&dir).expect("relecture");
        assert_eq!(first, second);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{ "mode": "toggle", "shortcut": "F13" }"#).expect("parse");
        assert_eq!(s.mode, ShortcutMode::Toggle);
        assert_eq!(s.shortcut, "F13");
        assert_eq!(s.language, "fr");
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let r = serde_json::from_str::<Settings>(r#"{ "shortcutt": "F13" }"#);
        assert!(r.is_err());
    }

    #[test]
    fn rejects_path_traversal_in_model_name() {
        let s = Settings {
            whisper_model: "../../etc/model.bin".into(),
            ..Settings::default()
        };
        assert!(s.validate().is_err());
    }

    #[test]
    fn rejects_bad_language_and_duration() {
        let s = Settings {
            language: "français".into(),
            ..Settings::default()
        };
        assert!(s.validate().is_err());
        let s = Settings {
            max_recording_secs: 0,
            ..Settings::default()
        };
        assert!(s.validate().is_err());
    }

    #[test]
    fn new_sections_fall_back_to_defaults_on_a_phase_1_file() {
        // Un settings.json écrit avant la phase 2 doit continuer à se charger.
        let json = r#"{ "shortcut": "F13", "mode": "toggle", "max_recording_secs": 60 }"#;
        let s: Settings = serde_json::from_str(json).expect("parse");
        assert_eq!(s.profile, "general");
        assert!(s.injection.enabled);
        assert!(s.formatting.spoken_punctuation);
        assert!(!s.llm.enabled);
        assert!(s.validate().is_ok());
    }

    #[test]
    fn llm_enabled_without_a_command_is_rejected() {
        let s = Settings {
            llm: LlmConfig { enabled: true, ..LlmConfig::default() },
            ..Settings::default()
        };
        assert!(s.validate().is_err());
        let s = Settings {
            llm: LlmConfig { enabled: true, command: "sidecar".into(), ..LlmConfig::default() },
            ..Settings::default()
        };
        assert!(s.validate().is_ok());
    }

    #[test]
    fn unknown_fields_are_rejected_in_nested_sections_too() {
        let r = serde_json::from_str::<Settings>(r#"{ "injection": { "enabledd": true } }"#);
        assert!(r.is_err());
    }

    #[test]
    fn invalid_json_is_reported_not_overwritten() {
        let dir = temp_dir("invalid");
        fs::create_dir_all(&dir).expect("mkdir");
        fs::write(dir.join(SETTINGS_FILE), "{ pas du json").expect("write");
        assert!(matches!(Settings::load_or_create(&dir), Err(SettingsError::Parse { .. })));
        assert_eq!(fs::read_to_string(dir.join(SETTINGS_FILE)).expect("read"), "{ pas du json");
        let _ = fs::remove_dir_all(&dir);
    }
}
