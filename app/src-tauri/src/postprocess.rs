//! Chaîne de traitement du texte, de la transcription brute au texte injecté.
//!
//! ```text
//! brut ─ ponctuation ─ hésitations ─ lexique ─ mise en forme ─┬─> texte nettoyé
//!                                                               │
//!                                        reformulation LLM ──────┤
//!                                                               ▼
//!                                              vérification de fidélité
//!                                          réussie → texte reformulé
//!                                          échouée → texte nettoyé
//! ```
//!
//! Les trois premières étapes sont déterministes : elles ne peuvent rien
//! inventer, donc elles sont actives par défaut. La quatrième passe par un
//! modèle de langue, donc par `fidelity` : au moindre écart sur un chiffre, une
//! unité, une négation ou un nom propre, on garde le texte nettoyé.
//!
//! Une dictée n'échoue jamais ici. Chaque étape optionnelle qui tombe laisse
//! simplement le texte de l'étape précédente, avec un message court
//! (`notice`) pour le dire.

use std::time::Instant;

use crate::fidelity;
use crate::format::{self, FormatOptions};
use crate::llm::Reformatter;
use crate::profiles::{self, ProfileSet};
use crate::punctuation;
use crate::settings::{Formatting, Settings};

/// Options susceptibles de changer en cours de session (menu de la barre des
/// menus, fenêtre de résultat).
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub profile: String,
    pub formatting: Formatting,
    pub use_llm: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    /// Transcription Whisper, seulement normalisée en espaces.
    pub raw: String,
    /// Après ponctuation dictée, lexique et mise en forme : le filet de sécurité.
    pub cleaned: String,
    /// Texte retenu, celui qui part dans l'application active.
    pub text: String,
    pub reformatted: bool,
    pub fidelity: Option<fidelity::Report>,
    /// Message court et sans contenu dicté, pour la pastille.
    pub notice: Option<String>,
    pub format_ms: u64,
    pub llm_ms: u64,
}

pub struct Postprocessor {
    profiles: ProfileSet,
    llm: Reformatter,
    check_fidelity: bool,
}

impl Postprocessor {
    pub fn new(settings: &Settings, profiles: ProfileSet) -> Self {
        Self {
            profiles,
            llm: Reformatter::new(settings.llm.clone()),
            check_fidelity: settings.llm.check_fidelity,
        }
    }

    /// Charge le modèle de reformulation d'avance, comme Whisper.
    pub fn warm_up(&mut self) {
        self.llm.warm_up();
    }

    pub fn profiles(&self) -> &ProfileSet {
        &self.profiles
    }

    pub fn run(&mut self, raw: &str, opts: &Options) -> Outcome {
        let profile = self.profiles.get(&opts.profile).clone();
        let format_opts = FormatOptions {
            french_spacing: opts.formatting.french_spacing,
            capitalize: opts.formatting.capitalize,
        };

        let format_start = Instant::now();
        let mut text = raw.to_owned();
        if opts.formatting.spoken_punctuation {
            text = punctuation::apply(&text);
        }
        if opts.formatting.fillers {
            text = format::strip_fillers(&text);
        }
        if opts.formatting.lexicon {
            text = profiles::apply_lexicon(&text, &profile.lexicon);
        }
        if opts.formatting.auto_format {
            text = format::tidy(&text, format_opts);
        }
        let cleaned = text;
        let format_ms = format_start.elapsed().as_millis() as u64;

        let mut outcome = Outcome {
            raw: raw.to_owned(),
            text: cleaned.clone(),
            cleaned,
            format_ms,
            ..Outcome::default()
        };

        if !opts.use_llm || !self.llm.enabled() || outcome.cleaned.is_empty() {
            return outcome;
        }

        let llm_start = Instant::now();
        let reformulated = self.llm.reformat(&outcome.cleaned, &profile.prompt, &profile.id);
        outcome.llm_ms = llm_start.elapsed().as_millis() as u64;

        match reformulated {
            Ok(candidate) => {
                // Le LLM ponctue à sa façon : on repasse la mise en forme pour
                // que les deux textes se comparent sur les mêmes règles.
                let candidate = if opts.formatting.auto_format {
                    format::tidy(&candidate, format_opts)
                } else {
                    candidate.trim().to_owned()
                };
                if candidate.is_empty() {
                    outcome.notice = Some("Reformulation vide, texte nettoyé conservé".into());
                    return outcome;
                }
                if !self.check_fidelity {
                    outcome.text = candidate;
                    outcome.reformatted = true;
                    return outcome;
                }
                let report = fidelity::check(&outcome.cleaned, &candidate);
                if report.ok {
                    outcome.text = candidate;
                    outcome.reformatted = true;
                } else {
                    // `codes()` ne contient que des étiquettes : affichable et
                    // journalisable sans fuite de contenu dicté.
                    outcome.notice = Some(format!("Reformulation écartée ({})", report.codes()));
                }
                outcome.fidelity = Some(report);
            }
            Err(e) => outcome.notice = Some(format!("Reformulation indisponible : {e}")),
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::LlmConfig;
    use std::fs;
    use std::path::PathBuf;

    fn opts(profile: &str) -> Options {
        Options {
            profile: profile.into(),
            formatting: Formatting::default(),
            use_llm: false,
        }
    }

    fn plain(settings: &Settings) -> Postprocessor {
        Postprocessor::new(settings, ProfileSet::default())
    }

    /// Faux sidecar en shell qui renvoie toujours la même ligne.
    fn with_sidecar(name: &str, answer: &str) -> (Settings, PathBuf) {
        let path = std::env::temp_dir().join(format!("dictee-post-{name}-{}.sh", std::process::id()));
        let script = format!(
            "printf '{{\"ready\":true}}\\n'\nwhile IFS= read -r l; do printf '%s\\n' '{answer}'; done\n"
        );
        fs::write(&path, script).expect("écriture du faux sidecar");
        let settings = Settings {
            llm: LlmConfig {
                enabled: true,
                command: "/bin/sh".into(),
                args: vec![path.display().to_string()],
                timeout_ms: 2_000,
                startup_timeout_ms: 3_000,
                ..LlmConfig::default()
            },
            ..Settings::default()
        };
        (settings, path)
    }

    #[test]
    fn deterministic_chain_punctuates_formats_and_capitalises() {
        let settings = Settings::default();
        let out = plain(&settings).run("bonjour virgule comment ça va point d'interrogation", &opts("general"));
        assert_eq!(out.text, "Bonjour, comment ça va\u{a0}?");
        assert_eq!(out.text, out.cleaned);
        assert!(!out.reformatted);
        assert!(out.notice.is_none());
    }

    #[test]
    fn hesitations_are_removed_by_default() {
        let settings = Settings::default();
        let out = plain(&settings).run("alors euh le dossier est prêt point", &opts("general"));
        assert_eq!(out.text, "Alors le dossier est prêt.");
    }

    #[test]
    fn profile_lexicon_is_applied_without_any_llm() {
        let settings = Settings::default();
        let out = plain(&settings).run("prescrire du doliprane et faire un ecg", &opts("medical"));
        assert_eq!(out.text, "Prescrire du Doliprane et faire un ECG");
    }

    #[test]
    fn general_profile_leaves_words_alone() {
        let settings = Settings::default();
        let out = plain(&settings).run("prescrire du doliprane", &opts("general"));
        assert_eq!(out.text, "Prescrire du doliprane");
    }

    #[test]
    fn each_formatting_step_can_be_switched_off() {
        let settings = Settings::default();
        let mut o = opts("general");
        o.formatting = Formatting {
            spoken_punctuation: false,
            fillers: false,
            auto_format: false,
            french_spacing: false,
            capitalize: false,
            lexicon: false,
        };
        let out = plain(&settings).run("bonjour virgule le monde", &o);
        assert_eq!(out.text, "bonjour virgule le monde");
    }

    #[test]
    fn spoken_line_breaks_survive_the_whole_chain() {
        let settings = Settings::default();
        let out = plain(&settings).run(
            "bonjour nouveau paragraphe le dossier est prêt point",
            &opts("email_pro"),
        );
        assert_eq!(out.text, "Bonjour\n\nLe dossier est prêt.");
    }

    #[test]
    fn a_faithful_reformulation_is_accepted() {
        let (settings, path) = with_sidecar("ok", "{\"text\":\"Le patient prend 500 mg de Doliprane.\"}");
        let mut post = plain(&settings);
        let mut o = opts("medical");
        o.use_llm = true;
        let out = post.run("le patient prend 500 milligrammes de doliprane", &o);
        assert!(out.reformatted, "notice : {:?}", out.notice);
        assert_eq!(out.text, "Le patient prend 500 mg de Doliprane.");
        assert!(out.fidelity.as_ref().expect("rapport").ok);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn an_invented_dose_is_rejected_and_the_clean_text_is_kept() {
        let (settings, path) = with_sidecar("bad", "{\"text\":\"Le patient prend 1000 mg de Doliprane.\"}");
        let mut post = plain(&settings);
        let mut o = opts("medical");
        o.use_llm = true;
        let out = post.run("le patient prend 500 milligrammes de doliprane", &o);
        assert!(!out.reformatted);
        assert_eq!(out.text, out.cleaned);
        assert!(out.text.contains("500"), "la dose dictée doit survivre : {}", out.text);
        let notice = out.notice.expect("une notice doit expliquer le rejet");
        assert!(notice.contains("écartée"), "notice inattendue : {notice}");
        assert!(!notice.contains("Doliprane"), "la notice ne doit pas porter de contenu dicté");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn a_broken_sidecar_leaves_the_clean_text_untouched() {
        let (settings, path) = with_sidecar("broken", "pas du json");
        let mut post = plain(&settings);
        let mut o = opts("general");
        o.use_llm = true;
        let out = post.run("bonjour le monde point", &o);
        assert!(!out.reformatted);
        assert_eq!(out.text, "Bonjour le monde.");
        assert!(out.notice.expect("notice").contains("Reformulation indisponible"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn disabling_the_fidelity_check_accepts_the_reformulation_as_is() {
        let (mut settings, path) = with_sidecar("nocheck", "{\"text\":\"Le patient prend 1000 mg.\"}");
        settings.llm.check_fidelity = false;
        let mut post = plain(&settings);
        let mut o = opts("medical");
        o.use_llm = true;
        let out = post.run("le patient prend 500 milligrammes", &o);
        assert!(out.reformatted);
        assert_eq!(out.text, "Le patient prend 1000 mg.");
        assert!(out.fidelity.is_none());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn llm_is_not_called_when_the_option_is_off() {
        let (settings, path) = with_sidecar("unused", "{\"text\":\"jamais vu\"}");
        let mut post = plain(&settings);
        let out = post.run("bonjour point", &opts("general"));
        assert_eq!(out.text, "Bonjour.");
        assert_eq!(out.llm_ms, 0);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn empty_transcription_stays_empty() {
        let settings = Settings::default();
        let out = plain(&settings).run("", &opts("general"));
        assert!(out.text.is_empty());
        assert!(out.notice.is_none());
    }
}
