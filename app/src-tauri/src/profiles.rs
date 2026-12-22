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
//! destiné à être édité à la main. Un profil fourni par une version plus récente
//! y est ajouté au chargement suivant, sans toucher aux profils existants.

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
            label: "Standard".into(),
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

const STYLE_LEGAL: &str = "Mets le texte en forme de rédaction juridique : phrases complètes, \
registre soutenu, vocabulaire juridique conservé à l'identique. Conserve mot pour mot les références \
d'articles, de textes, de décisions et de juridictions, ainsi que les montants, délais et dates. \
N'ajoute aucune qualification juridique, aucune référence et aucune conclusion absentes du texte.";

const STYLE_MEETING: &str = "Mets le texte en forme de compte rendu de réunion : une idée par ligne, \
chaque ligne précédée d'un tiret, dans l'ordre d'origine. Phrases courtes au style télégraphique \
autorisé. Ne crée ni titre, ni rubrique, ni responsable, ni échéance, ni décision absents du texte.";

const STYLE_TECH: &str = "Mets le texte en forme de note technique claire. Conserve tels quels les \
noms de fonctions, de variables, de fichiers, de commandes, les numéros de version et le jargon \
anglais : ne les traduis pas et n'en change pas la casse. N'ajoute aucune explication, aucun exemple \
de code et aucune étape absents du texte.";

/// Noms par défaut des versions précédentes, par identifiant : un profil qui
/// porte encore l'un d'eux n'a pas été renommé par l'utilisateur.
const PREVIOUS_LABELS: [(&str, &str); 5] = [
    ("general", "Général"),
    ("email_pro", "Mail professionnel"),
    ("medical", "Note clinique"),
    ("meeting", "Compte rendu de réunion"),
    ("tech", "Note technique"),
];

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
                    label: "Business".into(),
                    prompt: prompt(STYLE_EMAIL),
                    lexicon: vec![r("rdv", "RDV"), r("pj", "PJ"), r("cv", "CV"), r("cordialement", "Cordialement")],
                },
                Profile {
                    id: "medical".into(),
                    label: "Santé".into(),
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
                Profile {
                    id: "legal".into(),
                    label: "Juridique".into(),
                    prompt: prompt(STYLE_LEGAL),
                    lexicon: vec![
                        r("code civil", "Code civil"),
                        r("code pénal", "Code pénal"),
                        r("code du travail", "Code du travail"),
                        r("code de commerce", "Code de commerce"),
                        r("cour de cassation", "Cour de cassation"),
                        r("cour d'appel", "cour d'appel"),
                        r("conseil d'état", "Conseil d'État"),
                        r("conseil constitutionnel", "Conseil constitutionnel"),
                        r("tribunal judiciaire", "tribunal judiciaire"),
                        r("rgpd", "RGPD"),
                        r("cnil", "CNIL"),
                        r("cedh", "CEDH"),
                        r("sarl", "SARL"),
                        r("urssaf", "Urssaf"),
                    ],
                },
                Profile {
                    id: "meeting".into(),
                    label: "Management".into(),
                    prompt: prompt(STYLE_MEETING),
                    lexicon: vec![
                        r("ok", "OK"),
                        r("kpi", "KPI"),
                        r("okr", "OKR"),
                        r("rh", "RH"),
                        r("asap", "ASAP"),
                        r("q1", "Q1"),
                        r("q2", "Q2"),
                        r("q3", "Q3"),
                        r("q4", "Q4"),
                    ],
                },
                Profile {
                    id: "tech".into(),
                    label: "Tech".into(),
                    prompt: prompt(STYLE_TECH),
                    lexicon: vec![
                        r("api", "API"),
                        r("json", "JSON"),
                        r("sql", "SQL"),
                        r("html", "HTML"),
                        r("css", "CSS"),
                        r("url", "URL"),
                        r("http", "HTTP"),
                        r("https", "HTTPS"),
                        r("ssh", "SSH"),
                        r("cpu", "CPU"),
                        r("gpu", "GPU"),
                        r("sdk", "SDK"),
                        r("github", "GitHub"),
                        r("javascript", "JavaScript"),
                        r("typescript", "TypeScript"),
                        r("python", "Python"),
                        r("docker", "Docker"),
                        r("kubernetes", "Kubernetes"),
                        r("postgresql", "PostgreSQL"),
                        r("linux", "Linux"),
                        r("macos", "macOS"),
                        r("ios", "iOS"),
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

    /// Met un fichier ancien au niveau des profils fournis :
    ///
    /// - ajoute à la fin les profils fournis dont l'identifiant est absent ;
    /// - renomme un profil fourni dont le nom est resté à une ancienne valeur
    ///   par défaut (« Général » → « Standard »).
    ///
    /// Un nom choisi par l'utilisateur, une consigne ou un lexique modifiés ne
    /// sont jamais touchés. Renvoie `true` si quelque chose a changé.
    ///
    /// Contrepartie assumée : un profil fourni que l'utilisateur a supprimé du
    /// fichier revient au lancement suivant.
    pub fn upgrade_defaults(&mut self) -> bool {
        let defaults = Self::default().profiles;
        let mut changed = false;
        for p in &mut self.profiles {
            let Some(d) = defaults.iter().find(|d| d.id == p.id) else { continue };
            let stale = PREVIOUS_LABELS.iter().any(|(id, old)| *id == p.id && *old == p.label);
            if stale && p.label != d.label {
                p.label = d.label.clone();
                changed = true;
            }
        }
        let missing: Vec<Profile> = defaults.into_iter().filter(|d| !self.contains(&d.id)).collect();
        changed |= !missing.is_empty();
        self.profiles.extend(missing);
        changed
    }

    pub fn load_or_create(dir: &Path) -> Result<Self, ProfileError> {
        let path = dir.join(PROFILES_FILE);
        let set = match fs::read_to_string(&path) {
            Ok(raw) => {
                let mut set = serde_json::from_str::<Self>(&raw)
                    .map_err(|source| ProfileError::Parse { path: path.clone(), source })?;
                // Valider avant d'écrire : un fichier invalide ne doit pas être réécrit.
                set.validate()?;
                if set.upgrade_defaults() {
                    set.save(dir)?;
                }
                set
            }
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
            // Le mot tel quel, puis sans son article élidé : « l'irm » → « irm ».
            let elided = split_elision(tokens[i]);
            let mut matched = None;
            'search: for (first, elision) in [(folded[i].clone(), ""), elided.map_or((String::new(), ""), |(e, rest)| (fold(rest), e))] {
                if first.is_empty() {
                    continue;
                }
                for len in (1..=longest.min(tokens.len() - i)).rev() {
                    let window = &folded[i + 1..i + len];
                    if let Some((_, to)) = entries.iter().find(|(from, _)| {
                        from.len() == len && from[0] == first && from[1..].iter().zip(window).all(|(a, b)| a == b)
                    }) {
                        matched = Some((len, *to, elision));
                        break 'search;
                    }
                }
            }
            match matched {
                Some((len, to, elision)) => {
                    // « doliprane. » garde son point, « (ecg » sa parenthèse.
                    let prefix = if elision.is_empty() { leading_marks(tokens[i]) } else { elision };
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

/// Sépare un article ou pronom élidé du mot qui le suit : « l'irm » donne
/// `("l'", "irm")`, « (qu'il » donne `("(qu'", "il")`. Ponctuation d'ouverture
/// et apostrophe typographique restent dans la première partie, telles quelles.
fn split_elision(token: &str) -> Option<(&str, &str)> {
    const ELISIONS: [&str; 12] =
        ["l", "d", "j", "m", "n", "s", "t", "c", "qu", "jusqu", "lorsqu", "puisqu"];
    let start = leading_marks(token).len();
    let (pos, apostrophe) = token[start..].char_indices().find(|&(_, c)| c == '\'' || c == '\u{2019}')?;
    let head = &token[start..start + pos];
    let cut = start + pos + apostrophe.len_utf8();
    let rest = &token[cut..];
    let is_elision = ELISIONS.iter().any(|e| head.eq_ignore_ascii_case(e));
    (is_elision && rest.chars().next().is_some_and(char::is_alphanumeric)).then(|| (&token[..cut], rest))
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
    fn defaults_are_valid_and_include_every_profile() {
        let set = ProfileSet::default();
        assert!(set.validate().is_ok());
        for id in ["general", "email_pro", "medical", "legal", "meeting", "tech"] {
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
    fn older_file_gains_new_profiles_and_keeps_user_edits() {
        let dir = temp_dir("upgrade");
        let edited = Profile { label: "Mon profil".into(), ..Profile::default() };
        let old = ProfileSet { profiles: vec![edited.clone()] };
        old.save(&dir).expect("écriture");

        let set = ProfileSet::load_or_create(&dir).expect("chargement");
        assert_eq!(set.profiles[0], edited, "le profil édité doit rester tel quel");
        for id in ["email_pro", "medical", "legal", "meeting", "tech"] {
            assert!(set.contains(id), "profil non ajouté : {id}");
        }
        // Le fichier complété est réécrit, et le recharger ne change plus rien.
        assert_eq!(ProfileSet::load_or_create(&dir).expect("relecture"), set);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn complete_file_is_left_unchanged() {
        let mut set = ProfileSet::default();
        assert!(!set.upgrade_defaults());
        assert_eq!(set, ProfileSet::default());
    }

    #[test]
    fn default_labels_are_the_six_categories() {
        let labels: Vec<String> = ProfileSet::default().profiles.into_iter().map(|p| p.label).collect();
        assert_eq!(labels, ["Standard", "Business", "Santé", "Juridique", "Management", "Tech"]);
    }

    #[test]
    fn old_default_labels_are_renamed_but_custom_ones_kept() {
        let mut set = ProfileSet::default();
        set.profiles[0].label = "Général".into();
        set.profiles[2].label = "Mon cabinet".into();
        set.profiles[4].label = "Compte rendu de réunion".into();
        assert!(set.upgrade_defaults());
        assert_eq!(set.get("general").label, "Standard");
        assert_eq!(set.get("medical").label, "Mon cabinet", "nom choisi par l'utilisateur");
        assert_eq!(set.get("meeting").label, "Management");
        assert!(!set.upgrade_defaults(), "une seconde passe ne change plus rien");
    }

    #[test]
    fn new_lexicons_fix_terms_without_touching_ordinary_words() {
        let set = ProfileSet::default();
        let legal = &set.get("legal").lexicon;
        assert_eq!(
            apply_lexicon("selon l'article 1240 du code civil et le rgpd", legal),
            "selon l'article 1240 du Code civil et le RGPD"
        );
        assert_eq!(apply_lexicon("le conseil d'état a statué", legal), "le Conseil d'État a statué");
        let tech = &set.get("tech").lexicon;
        assert_eq!(
            apply_lexicon("appeler l'api en json depuis typescript", tech),
            "appeler l'API en JSON depuis TypeScript"
        );
        let meeting = &set.get("meeting").lexicon;
        assert_eq!(apply_lexicon("ok pour les kpi du q3", meeting), "OK pour les KPI du Q3");
        // Aucun mot courant du français ne doit être réécrit.
        for lex in [legal, tech, meeting] {
            assert_eq!(apply_lexicon("le roi a fait un code de cas", lex), "le roi a fait un code de cas");
        }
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
    fn lexicon_sees_through_elided_articles() {
        let lex = vec![r("irm", "IRM"), r("api", "API"), r("conseil d'état", "Conseil d'État")];
        assert_eq!(apply_lexicon("passer l'irm demain", &lex), "passer l'IRM demain");
        assert_eq!(apply_lexicon("L\u{2019}api.", &lex), "L\u{2019}API.");
        assert_eq!(apply_lexicon("(d'api)", &lex), "(d'API)");
        assert_eq!(apply_lexicon("avis du conseil d'état", &lex), "avis du Conseil d'État");
        assert_eq!(apply_lexicon("l'avis rendu", &lex), "l'avis rendu");
        assert_eq!(apply_lexicon("aujourd'hui", &lex), "aujourd'hui");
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
