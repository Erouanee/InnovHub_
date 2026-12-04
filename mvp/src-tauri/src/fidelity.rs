//! Vérification de fidélité : la reformulation n'a-t-elle rien inventé ?
//!
//! Le LLM peut améliorer une phrase, il ne doit pas toucher aux faits. On
//! compare donc les *entités critiques* du texte entrant et du texte sortant :
//!
//! - **quantités** : « 12 », « 0,25 », « 12/8 » — et « douze », ramené à 12 ;
//! - **unités** : mg, mL, %, jours… normalisées, pour que « 12 milligrammes »
//!   et « 12 mg » comptent pareil ;
//! - **négations** : perdre un « ne… pas » inverse le sens ;
//! - **noms propres** : un nom de patient ou de médicament ne s'invente pas.
//!
//! Au moindre écart, `pipeline` garde le texte d'avant la reformulation. Mieux
//! vaut une phrase brute qu'une phrase fausse.
//!
//! Logique pure, sans I/O. Les détails d'un écart contiennent du texte dicté :
//! ils vont à la fenêtre de résultat, **jamais** aux journaux.

use serde::Serialize;

use crate::text::{fold, fold_keep, parse_number_sequence};

/// En dessous / au-dessus de ces ratios de longueur, la reformulation a trop
/// dérivé pour être un simple nettoyage.
const MIN_RATIO: f32 = 0.6;
const MAX_RATIO: f32 = 1.8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    /// Une quantité du texte d'origine a disparu.
    NumberMissing,
    /// Une quantité absente du texte d'origine est apparue.
    NumberAdded,
    UnitMissing,
    UnitAdded,
    /// Le nombre de marques de négation a changé.
    NegationChanged,
    NameMissing,
    NameAdded,
    /// Le texte a trop raccourci ou trop gonflé.
    LengthDrift,
}

impl IssueKind {
    /// Libellé court, sans contenu dicté : utilisable dans les journaux.
    pub fn code(self) -> &'static str {
        match self {
            Self::NumberMissing => "nombre-absent",
            Self::NumberAdded => "nombre-ajoute",
            Self::UnitMissing => "unite-absente",
            Self::UnitAdded => "unite-ajoutee",
            Self::NegationChanged => "negation",
            Self::NameMissing => "nom-absent",
            Self::NameAdded => "nom-ajoute",
            Self::LengthDrift => "longueur",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Issue {
    pub kind: IssueKind,
    /// Entité concernée. **Contenu dicté** : affichage seulement.
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub ok: bool,
    pub issues: Vec<Issue>,
}

impl Report {
    /// Résumé sans contenu dicté, pour `tracing`.
    pub fn codes(&self) -> String {
        let mut codes: Vec<&str> = self.issues.iter().map(|i| i.kind.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        codes.join(",")
    }
}

/// Compare `before` (ce qui est entré dans le LLM) et `after` (ce qui en est
/// sorti). `ok == true` signifie : aucune information critique n'a bougé.
pub fn check(before: &str, after: &str) -> Report {
    let src = Entities::extract(before);
    let dst = Entities::extract(after);
    let mut issues = Vec::new();

    diff_multiset(&src.numbers, &dst.numbers, IssueKind::NumberMissing, IssueKind::NumberAdded, &mut issues);
    diff_multiset(&src.units, &dst.units, IssueKind::UnitMissing, IssueKind::UnitAdded, &mut issues);

    if src.negations != dst.negations {
        issues.push(Issue {
            kind: IssueKind::NegationChanged,
            detail: format!("{} → {}", src.negations, dst.negations),
        });
    }

    // Un nom seulement recapitalisé n'est pas une invention : on cherche le mot
    // n'importe où dans l'autre texte, quelle que soit sa casse.
    for name in &src.names {
        if !dst.tokens.contains(name) {
            issues.push(Issue { kind: IssueKind::NameMissing, detail: name.clone() });
        }
    }
    for name in &dst.names {
        if !src.tokens.contains(name) {
            issues.push(Issue { kind: IssueKind::NameAdded, detail: name.clone() });
        }
    }

    if src.words > 0 {
        let ratio = dst.words as f32 / src.words as f32;
        if ratio < MIN_RATIO || ratio > MAX_RATIO {
            issues.push(Issue {
                kind: IssueKind::LengthDrift,
                detail: format!("{} mots → {} mots", src.words, dst.words),
            });
        }
    }

    Report { ok: issues.is_empty(), issues }
}

/// Entités comparables extraites d'un texte.
struct Entities {
    numbers: Vec<String>,
    units: Vec<String>,
    negations: usize,
    names: Vec<String>,
    /// Tous les mots repliés, pour savoir si un nom existe « quelque part ».
    tokens: Vec<String>,
    words: usize,
}

impl Entities {
    fn extract(text: &str) -> Self {
        let mut numbers = Vec::new();
        let mut units = Vec::new();
        let mut negations = 0usize;
        let mut names = Vec::new();
        let mut tokens = Vec::new();
        let mut words = 0usize;

        // Ligne par ligne : le premier mot d'une ligne porte une majuscule de
        // position, pas un nom propre.
        for line in text.lines() {
            let raw: Vec<&str> = line.split_whitespace().collect();
            let tight: Vec<String> = raw.iter().map(|t| fold(t)).collect();

            for (i, token) in raw.iter().enumerate() {
                if !tight[i].is_empty() {
                    tokens.push(tight[i].clone());
                }
                if token.chars().any(char::is_alphanumeric) {
                    words += 1;
                }
                if is_negation(&tight[i]) {
                    negations += 1;
                }
                let sentence_start = i == 0 || ends_sentence(raw[i - 1]);
                if !sentence_start && looks_like_name(token, &tight[i]) {
                    names.push(tight[i].clone());
                }
            }

            let normalized = normalize_numbers(&raw, &tight);
            for token in &normalized {
                numbers.extend(numeric_runs(token));
            }
            units.extend(units_in(&normalized).into_iter().map(str::to_owned));
        }

        numbers.sort();
        units.sort();
        units.dedup();
        names.sort();
        names.dedup();
        tokens.sort();
        Self { numbers, units, negations, names, tokens, words }
    }
}

/// Réécrit les nombres en lettres sous forme de chiffres et replie le reste,
/// pour que « douze milligrammes » et « 12 mg » donnent les mêmes entités.
fn normalize_numbers(raw: &[&str], tight: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0usize;
    while i < raw.len() {
        let already_digits = !tight[i].is_empty() && tight[i].chars().all(|c| c.is_ascii_digit());
        match parse_number_sequence(&tight[i..]) {
            Some((value, used)) if used > 0 && !already_digits => {
                out.push(value.to_string());
                i += used;
            }
            _ => {
                out.push(fold_keep(raw[i]));
                i += 1;
            }
        }
    }
    out
}

/// Extrait les suites numériques d'un jeton : `12,5` → `12.5`, `12/8` → `12/8`,
/// `500mg` → `500`.
fn numeric_runs(token: &str) -> Vec<String> {
    let chars: Vec<char> = token.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_digit() || matches!(chars[i], '.' | ',' | '/' | ':')) {
            i += 1;
        }
        let mut end = i;
        while end > start && !chars[end - 1].is_ascii_digit() {
            end -= 1;
        }
        let run: String = chars[start..end].iter().collect();
        // Virgule et point décimaux désignent la même valeur.
        out.push(run.replace(',', "."));
    }
    out
}

/// Unités en toutes lettres → abréviation canonique.
const UNIT_WORDS: &[(&str, &str)] = &[
    ("microgramme", "ug"),
    ("microgrammes", "ug"),
    ("milligramme", "mg"),
    ("milligrammes", "mg"),
    ("gramme", "g"),
    ("grammes", "g"),
    ("kilogramme", "kg"),
    ("kilogrammes", "kg"),
    ("kilo", "kg"),
    ("kilos", "kg"),
    ("millilitre", "ml"),
    ("millilitres", "ml"),
    ("centilitre", "cl"),
    ("centilitres", "cl"),
    ("litre", "l"),
    ("litres", "l"),
    ("millimetre", "mm"),
    ("millimetres", "mm"),
    ("centimetre", "cm"),
    ("centimetres", "cm"),
    ("metre", "m"),
    ("metres", "m"),
    ("kilometre", "km"),
    ("kilometres", "km"),
    ("seconde", "s"),
    ("secondes", "s"),
    ("minute", "min"),
    ("minutes", "min"),
    ("heure", "h"),
    ("heures", "h"),
    ("jour", "j"),
    ("jours", "j"),
    ("semaine", "sem"),
    ("semaines", "sem"),
    ("mois", "mois"),
    ("an", "an"),
    ("ans", "an"),
    ("annee", "an"),
    ("annees", "an"),
    ("comprime", "cp"),
    ("comprimes", "cp"),
    ("gelule", "gel"),
    ("gelules", "gel"),
    ("goutte", "gtt"),
    ("gouttes", "gtt"),
    ("ampoule", "amp"),
    ("ampoules", "amp"),
    ("sachet", "sach"),
    ("sachets", "sach"),
    ("fois", "fois"),
    ("euro", "eur"),
    ("euros", "eur"),
    ("pourcent", "%"),
    ("pourcents", "%"),
    ("degre", "deg"),
    ("degres", "deg"),
];

/// Abréviations déjà canoniques, reconnues telles quelles.
const UNIT_ABBR: &[&str] = &[
    "ug", "mcg", "mg", "g", "kg", "ml", "cl", "dl", "l", "mm", "cm", "m", "km", "s", "min", "h", "j", "sem", "cp",
    "gel", "gtt", "amp", "sach", "mmhg", "bpm", "eur",
];

/// Unités dont une confusion change une posologie ou un montant. Les unités de
/// temps sont volontairement exclues : « par jour » et « /j » disent la même
/// chose sans s'écrire pareil, et les signaler noierait les vrais écarts.
const CRITICAL_UNITS: &[&str] = &["ug", "mg", "g", "kg", "ml", "cl", "dl", "l", "mmhg", "%"];

/// Unités critiques présentes dans une suite de jetons normalisés.
///
/// Une abréviation seule (`l'`, `M.`, `s`) ne compte que si elle touche un
/// nombre : sans cela, chaque élision française passerait pour un litre.
fn units_in(tokens: &[String]) -> Vec<&'static str> {
    let mut found = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        if token.contains('%') {
            found.push("%");
        }
        let near_number = token.chars().any(|c| c.is_ascii_digit())
            || i.checked_sub(1)
                .map(|p| !tokens[p].is_empty() && tokens[p].chars().all(|c| c.is_ascii_digit()))
                .unwrap_or(false);
        // `mg/j`, `mg-j` : un jeton peut porter plusieurs unités.
        for part in token.split(['/', '-']) {
            let core: String = part.chars().filter(|c| c.is_alphabetic()).collect();
            if core.is_empty() {
                continue;
            }
            if let Some((_, canon)) = UNIT_WORDS.iter().find(|(w, _)| *w == core) {
                found.push(canon);
            } else if near_number && UNIT_ABBR.contains(&core.as_str()) {
                found.push(UNIT_ABBR.iter().find(|a| **a == core).copied().unwrap_or_default());
            }
        }
    }
    found.retain(|u| CRITICAL_UNITS.contains(u));
    found
}

const NEGATIONS: &[&str] = &[
    "ne", "pas", "jamais", "aucun", "aucune", "aucuns", "aucunes", "rien", "sans", "non", "ni", "nul", "nulle",
];

fn is_negation(tight: &str) -> bool {
    NEGATIONS.contains(&tight) || tight.starts_with("n'")
}

fn ends_sentence(raw: &str) -> bool {
    raw.ends_with(['.', '!', '?', '…', ':'])
}

/// Un mot qui commence par une majuscule, hors début de phrase : nom propre,
/// marque, sigle. On exige deux caractères pour écarter les initiales.
fn looks_like_name(raw: &str, tight: &str) -> bool {
    if tight.chars().count() < 2 || tight.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    raw.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(char::is_uppercase)
}

/// Compare deux multiensembles triés et consigne ce qui manque / ce qui est en trop.
fn diff_multiset(src: &[String], dst: &[String], missing: IssueKind, added: IssueKind, issues: &mut Vec<Issue>) {
    let mut rest: Vec<&String> = dst.iter().collect();
    for item in src {
        match rest.iter().position(|d| *d == item) {
            Some(pos) => {
                rest.swap_remove(pos);
            }
            None => issues.push(Issue { kind: missing, detail: item.clone() }),
        }
    }
    for item in rest {
        issues.push(Issue { kind: added, detail: item.clone() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(report: &Report) -> Vec<IssueKind> {
        report.issues.iter().map(|i| i.kind).collect()
    }

    #[test]
    fn identical_text_passes() {
        let t = "Le patient prend 12 mg de Doliprane trois fois par jour.";
        assert!(check(t, t).ok);
    }

    #[test]
    fn pure_rewording_passes() {
        let before = "alors euh le patient prend 500 mg de Doliprane par jour";
        let after = "Le patient prend 500 mg de Doliprane par jour.";
        let report = check(before, after);
        assert!(report.ok, "écarts inattendus : {:?}", report.issues);
    }

    #[test]
    fn written_numbers_and_units_match_their_abbreviations() {
        let before = "le patient prend douze milligrammes de Doliprane par jour sans interruption";
        let after = "Le patient prend 12 mg/j de Doliprane, sans interruption.";
        let report = check(before, after);
        assert!(report.ok, "écarts inattendus : {:?}", report.issues);
    }

    #[test]
    fn changed_dose_is_caught() {
        let report = check("500 mg de Doliprane", "1000 mg de Doliprane");
        assert!(!report.ok);
        assert!(kinds(&report).contains(&IssueKind::NumberMissing));
        assert!(kinds(&report).contains(&IssueKind::NumberAdded));
    }

    #[test]
    fn dropped_dose_is_caught() {
        let report = check("prendre 3 comprimés le soir", "prendre des comprimés le soir");
        assert!(!report.ok);
        assert_eq!(kinds(&report), vec![IssueKind::NumberMissing]);
    }

    #[test]
    fn lost_negation_is_caught() {
        let report = check("le patient n'a pas de fièvre", "le patient a de la fièvre");
        assert!(!report.ok);
        assert!(kinds(&report).contains(&IssueKind::NegationChanged));
    }

    #[test]
    fn invented_name_is_caught() {
        let report = check("prévenir le cabinet demain matin", "prévenir le cabinet Durand demain matin");
        assert!(!report.ok);
        assert_eq!(kinds(&report), vec![IssueKind::NameAdded]);
    }

    #[test]
    fn lost_name_is_caught() {
        let report = check("appeler monsieur Lefebvre ce soir", "appeler le patient ce soir");
        assert!(!report.ok);
        assert!(kinds(&report).contains(&IssueKind::NameMissing));
    }

    #[test]
    fn recapitalisation_is_not_an_invention() {
        let report = check("le docteur arrive lundi", "Le Docteur arrive lundi");
        assert!(report.ok, "écarts inattendus : {:?}", report.issues);
    }

    #[test]
    fn decimal_and_pressure_notations_are_stable() {
        assert!(check("tension 12/8 et température 37,5", "Tension 12/8, température 37.5.").ok);
        assert!(!check("tension 12/8", "tension 12/9").ok);
    }

    #[test]
    fn massive_expansion_is_caught() {
        let before = "rappeler le patient";
        let after = "Je me permets de vous écrire afin de vous rappeler qu'il conviendrait de \
                     reprendre contact avec le patient dans les meilleurs délais possibles";
        let report = check(before, after);
        assert!(!report.ok);
        assert!(kinds(&report).contains(&IssueKind::LengthDrift));
    }

    #[test]
    fn codes_never_leak_dictated_content() {
        let report = check("500 mg de Doliprane", "1000 mg");
        assert!(!report.codes().is_empty());
        assert!(!report.codes().contains("Doliprane"));
    }
}
