//! Profils de dictée : consigne envoyée au LLM + lexique de corrections sûres.
//!
//! Un médecin et un commercial n'attendent pas la même mise en forme. Le profil
//! porte donc deux choses :
//!
//! - un **lexique** déterministe, appliqué toujours, même sans LLM : il remet
//!   les majuscules et les sigles d'usage (« doliprane » → « Doliprane ») ;
//! - un **prompt**, utilisé seulement si la reformulation LLM est activée.
//!
//! Le fichier `profiles.json` est créé avec ces valeurs au premier lancement et
//! destiné à être édité à la main.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::text::fold;

pub const PROFILES_FILE: &str = "profiles.json";
pub const DEFAULT_PROFILE: &str = "general";

#[derive(Debug, Error)]
pub enum ProfileError {
    #[error("lecture/écriture de {path} impossible : {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{path} n'est pas un JSON de profils valide : {source}")]
    Parse { path: PathBuf, source: serde_json::Error },
    #[error("profil invalide : {0}")]
    Invalid(String),
}

/// Remplacement appliqué mot à mot, insensible à la casse et aux accents.
/// `from` peut contenir plusieurs mots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

fn r(from: &str, to: &str) -> Replacement {
    Replacement { from: from.into(), to: to.into() }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    /// Nom affiché dans le menu de la barre des menus.
    pub label: String,
    /// Consigne de reformulation. Elle doit interdire explicitement l'ajout
    /// d'information : `fidelity` est un garde-fou, pas une excuse.
    pub prompt: String,
    pub lexicon: Vec<Replacement>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: DEFAULT_PROFILE.into(),
            label: "Général".into(),
            prompt: prompt(STYLE_GENERAL),
            lexicon: Vec::new(),
        }
    }
}

/// Socle commun à tous les profils : c'est lui qui interdit l'invention.
/// `fidelity` vérifie ensuite que la consigne a été respectée — la consigne
/// seule ne suffit pas, un LLM peut toujours déraper.
const PROMPT_COMMON: &str = "Tu corriges une dictée vocale française. Tu renvoies UNIQUEMENT le texte \
corrigé, sans commentaire, sans guillemets, sans préambule. Tu ne réponds jamais au contenu du texte \
et tu ne le traduis pas. Interdiction absolue d'ajouter, de retirer ou de modifier une information : \
les chiffres, dosages, unités, dates, heures, noms propres et négations doivent rester identiques.";

const STYLE_GENERAL: &str = "Corrige l'orthographe, la grammaire et la ponctuation. Supprime les \
hésitations (euh, hum) et les répétitions involontaires. Garde le niveau de langue et la longueur \
d'origine.";

const STYLE_EMAIL: &str = "Mets le texte en forme de message professionnel : phrases complètes, ton \
courtois et neutre, paragraphes séparés par une ligne vide. N'ajoute ni formule d'appel ni signature \
si le texte n'en contient pas.";

const STYLE_MEDICAL: &str = "Mets le texte en forme de note clinique concise. Conserve mot pour mot \
les posologies, dosages, unités, constantes et noms de médicaments. N'ajoute aucun diagnostic, aucune \
interprétation et aucune donnée absente du texte. N'utilise une abréviation médicale que si elle est \
déjà présente dans le texte.";

fn prompt(style: &str) -> String {
    format!("{PROMPT_COMMON}\n{style}")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileSet {
    pub profiles: Vec<Profile>,
}

impl Default for ProfileSet {
    fn default() -> Self {
        Self {
            profiles: vec![
                Profile::default(),
                Profile {
                    id: "email_pro".into(),
                    label: "Mail professionnel".into(),
                    prompt: prompt(STYLE_EMAIL),
                    lexicon: vec![r("rdv", "RDV"), r("pj", "PJ"), r("cv", "CV"), r("cordialement", "Cordialement")],
                },
                Profile {
                    id: "medical".into(),
                    label: "Note clinique".into(),
                    prompt: prompt(STYLE_MEDICAL),
                    lexicon: vec![
                        r("doliprane", "Doliprane"),
                        r("dafalgan", "Dafalgan"),
                        r("efferalgan", "Efferalgan"),
                        r("ventoline", "Ventoline"),
                        r("ecg", "ECG"),
                        r("irm", "IRM"),
                        r("nfs", "NFS"),
                        r("crp", "CRP"),
                        r("tsh", "TSH"),
                    ],
                },
            ],
        }
    }
}

impl ProfileSet {
    pub fn validate(&self) -> Result<(), ProfileError> {
        if self.profiles.is_empty() {
            return Err(ProfileError::Invalid("aucun profil défini".into()));
        }
        for p in &self.profiles {
            if p.id.trim().is_empty() {
                return Err(ProfileError::Invalid("un profil n'a pas d'identifiant".into()));
            }
            if p.prompt.trim().is_empty() {
                return Err(ProfileError::Invalid(format!("le profil {:?} n'a pas de consigne", p.id)));
            }
            if self.profiles.iter().filter(|o| o.id == p.id).count() > 1 {
                return Err(ProfileError::Invalid(format!("identifiant de profil en double : {:?}", p.id)));
            }
        }
        Ok(())
    }

    /// Profil demandé, ou le premier de la liste si l'identifiant est inconnu —
    /// une dictée ne doit jamais échouer à cause d'un réglage obsolète.
    pub fn get(&self, id: &str) -> &Profile {
        self.profiles
            .iter()
            .find(|p| p.id == id)
            .or_else(|| self.profiles.iter().find(|p| p.id == DEFAULT_PROFILE))
            .unwrap_or(&self.profiles[0])
    }

    pub fn contains(&self, id: &str) -> bool {
        self.profiles.iter().any(|p| p.id == id)
    }

    pub fn load_or_create(dir: &Path) -> Result<Self, ProfileError> {
        let path = dir.join(PROFILES_FILE);
        let set = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str::<Self>(&raw)
                .map_err(|source| ProfileError::Parse { path: path.clone(), source })?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let defaults = Self::default();
                defaults.save(dir)?;
                defaults
            }
            Err(source) => return Err(ProfileError::Io { path, source }),
        };
        set.validate()?;
        Ok(set)
    }

    pub fn save(&self, dir: &Path) -> Result<(), ProfileError> {
        let path = dir.join(PROFILES_FILE);
        let io_err = |source| ProfileError::Io { path: path.clone(), source };
        fs::create_dir_all(dir).map_err(io_err)?;
        let json = serde_json::to_string_pretty(self)
            .map_err(|source| ProfileError::Parse { path: path.clone(), source })?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(io_err)?;
        fs::rename(&tmp, &path).map_err(io_err)?;
        Ok(())
    }
}

/// Applique le lexique du profil : remplacement mot à mot, insensible à la
/// casse et aux accents, en conservant la ponctuation qui borde le mot.
///
/// Ne touche jamais aux chiffres : un lexique ne sert qu'à l'orthographe.
pub fn apply_lexicon(text: &str, lexicon: &[Replacement]) -> String {
    if lexicon.is_empty() {
        return text.to_owned();
    }
    // Pré-replié une fois : le lexique est relu à chaque dictée.
    let entries: Vec<(Vec<String>, &str)> = lexicon
        .iter()
        .map(|e| (e.from.split_whitespace().map(fold).collect::<Vec<String>>(), e.to.as_str()))
        .filter(|(from, _)| !from.is_empty())
        .collect();
    let longest = entries.iter().map(|(f, _)| f.len()).max().unwrap_or(1);

    let mut lines = Vec::new();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let folded: Vec<String> = tokens.iter().map(|t| fold(t)).collect();
        let mut out: Vec<String> = Vec::with_capacity(tokens.len());
        let mut i = 0usize;
        while i < tokens.len() {
            let mut matched = None;
            for len in (1..=longest.min(tokens.len() - i)).rev() {
                let window = &folded[i..i + len];
                if let Some((_, to)) = entries
                    .iter()
                    .find(|(from, _)| from.len() == len && from.iter().zip(window).all(|(a, b)| a == b))
                {
                    matched = Some((len, *to));
                    break;
                }
            }
            match matched {
                Some((len, to)) => {
                    // « doliprane. » garde son point, « (ecg » sa parenthèse.
                    let prefix = leading_marks(tokens[i]);
                    let suffix = trailing_marks(tokens[i + len - 1]);
                    out.push(format!("{prefix}{to}{suffix}"));
                    i += len;
                }
                None => {
                    out.push(tokens[i].to_owned());
                    i += 1;
                }
            }
        }
        lines.push(out.join(" "));
    }
    lines.join("\n")
}

fn is_edge(c: char) -> bool {
    !c.is_alphanumeric() && c != '\''
}

fn leading_marks(token: &str) -> &str {
    let end = token.find(|c: char| !is_edge(c)).unwrap_or(token.len());
    &token[..end]
}

fn trailing_marks(token: &str) -> &str {
    match token.rfind(|c: char| !is_edge(c)) {
        Some(i) => {
            let len = token[i..].chars().next().map_or(1, char::len_utf8);
            &token[i + len..]
        }
        None => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dictee-profiles-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn defaults_are_valid_and_include_the_three_profiles() {
        let set = ProfileSet::default();
        assert!(set.validate().is_ok());
        for id in ["general", "email_pro", "medical"] {
            assert!(set.contains(id), "profil manquant : {id}");
        }
    }

    #[test]
    fn every_prompt_forbids_adding_information() {
        for p in ProfileSet::default().profiles {
            assert!(p.prompt.contains("Interdiction absolue"), "profil {} trop permissif", p.id);
        }
        assert!(PROMPT_COMMON.contains("Interdiction absolue"));
    }

    #[test]
    fn unknown_id_falls_back_instead_of_failing() {
        let set = ProfileSet::default();
        assert_eq!(set.get("inexistant").id, DEFAULT_PROFILE);
        assert_eq!(set.get("medical").id, "medical");
    }

    #[test]
    fn duplicate_ids_are_rejected() {
        let set = ProfileSet { profiles: vec![Profile::default(), Profile::default()] };
        assert!(set.validate().is_err());
    }

    #[test]
    fn creates_file_on_first_load_then_reads_it_back() {
        let dir = temp_dir("create");
        let first = ProfileSet::load_or_create(&dir).expect("création");
        assert!(dir.join(PROFILES_FILE).exists());
        let second = ProfileSet::load_or_create(&dir).expect("relecture");
        assert_eq!(first, second);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lexicon_is_case_and_accent_insensitive() {
        let lex = vec![r("doliprane", "Doliprane"), r("ecg", "ECG")];
        assert_eq!(apply_lexicon("prendre du Doliprane", &lex), "prendre du Doliprane");
        assert_eq!(apply_lexicon("prendre du doliprane", &lex), "prendre du Doliprane");
        assert_eq!(apply_lexicon("faire un Ecg demain", &lex), "faire un ECG demain");
    }

    #[test]
    fn lexicon_keeps_surrounding_punctuation() {
        let lex = vec![r("doliprane", "Doliprane")];
        assert_eq!(apply_lexicon("prendre du doliprane.", &lex), "prendre du Doliprane.");
        assert_eq!(apply_lexicon("(doliprane)", &lex), "(Doliprane)");
        assert_eq!(apply_lexicon("doliprane, puis repos", &lex), "Doliprane, puis repos");
    }

    #[test]
    fn lexicon_handles_multi_word_entries() {
        let lex = vec![r("bien cordialement", "Bien cordialement")];
        assert_eq!(apply_lexicon("bien cordialement", &lex), "Bien cordialement");
        assert_eq!(apply_lexicon("très bien", &lex), "très bien");
    }

    #[test]
    fn lexicon_preserves_line_breaks() {
        let lex = vec![r("ecg", "ECG")];
        assert_eq!(apply_lexicon("ecg\npuis ecg", &lex), "ECG\npuis ECG");
    }

    #[test]
    fn empty_lexicon_is_a_no_op() {
        assert_eq!(apply_lexicon("texte  inchangé\nligne 2", &[]), "texte  inchangé\nligne 2");
    }
}
