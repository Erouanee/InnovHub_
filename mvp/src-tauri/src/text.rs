//! Outils de normalisation partagés par la ponctuation, la mise en forme et le
//! vérificateur de fidélité.
//!
//! Tout est pur et sans I/O : aucun contenu dicté ne sort d'ici.

/// Mots qui portent une valeur numérique en français.
/// `quatre-vingt` est listé tel quel car Whisper le produit souvent d'un bloc.
const NUMBER_WORDS: &[(&str, u64)] = &[
    ("zero", 0),
    ("un", 1),
    ("une", 1),
    ("deux", 2),
    ("trois", 3),
    ("quatre", 4),
    ("cinq", 5),
    ("six", 6),
    ("sept", 7),
    ("huit", 8),
    ("neuf", 9),
    ("dix", 10),
    ("onze", 11),
    ("douze", 12),
    ("treize", 13),
    ("quatorze", 14),
    ("quinze", 15),
    ("seize", 16),
    ("vingt", 20),
    ("vingts", 20),
    ("trente", 30),
    ("quarante", 40),
    ("cinquante", 50),
    ("soixante", 60),
    ("septante", 70),
    ("huitante", 80),
    ("octante", 80),
    ("nonante", 90),
];

/// Multiplicateurs, traités à part de l'addition.
const SCALES: &[(&str, u64)] = &[
    ("cent", 100),
    ("cents", 100),
    ("mille", 1_000),
    ("milles", 1_000),
    ("million", 1_000_000),
    ("millions", 1_000_000),
    ("milliard", 1_000_000_000),
    ("milliards", 1_000_000_000),
];

/// Replie un mot sur une forme comparable : minuscules, accents retirés,
/// apostrophe typographique unifiée, ponctuation de bordure enlevée.
///
/// Whisper alterne entre « à la ligne » et « a la ligne », entre « d'union » et
/// « d’union » : la comparaison doit ignorer ces écarts.
pub fn fold(word: &str) -> String {
    // La ponctuation de bordure vient de Whisper (« Bonjour, ») et ne fait pas
    // partie du mot ; l'apostrophe interne, elle, compte (« d'union »).
    let loose = fold_keep(word);
    loose.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_owned()
}

/// Comme [`fold`], mais sans retirer la ponctuation de bordure : indispensable
/// quand les symboles portent du sens (`%`, `°C`, `12,5`).
pub fn fold_keep(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for raw in word.chars() {
        let raw = match raw {
            '\u{2019}' | '\u{02BC}' => '\'',
            c => c,
        };
        // La minuscule d'abord : « À » doit passer par « à » pour devenir « a ».
        for c in raw.to_lowercase() {
            match c {
                'à' | 'â' | 'ä' | 'á' | 'å' | 'ã' => out.push('a'),
                'é' | 'è' | 'ê' | 'ë' => out.push('e'),
                'î' | 'ï' | 'í' | 'ì' => out.push('i'),
                'ô' | 'ö' | 'ó' | 'ò' | 'õ' => out.push('o'),
                'ù' | 'û' | 'ü' | 'ú' => out.push('u'),
                'ÿ' | 'ý' => out.push('y'),
                'ç' => out.push('c'),
                'œ' => out.push_str("oe"),
                'æ' => out.push_str("ae"),
                _ => out.push(c),
            }
        }
    }
    out
}

/// Découpe un mot composé pour la lecture des nombres :
/// « quatre-vingt-dix-sept » → quatre, vingt, dix, sept.
pub fn split_compound(word: &str) -> Vec<String> {
    fold(word)
        .split(['-', '\''])
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn is_number_word(folded: &str) -> bool {
    NUMBER_WORDS.iter().any(|(w, _)| *w == folded) || SCALES.iter().any(|(w, _)| *w == folded)
}

/// Vrai si le mot désigne un nombre, en chiffres ou en lettres.
pub fn is_numberish(folded: &str) -> bool {
    if folded.is_empty() {
        return false;
    }
    if folded.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let parts = split_compound(folded);
    !parts.is_empty() && parts.iter().all(|p| is_number_word(p))
}

fn additive(folded: &str) -> Option<u64> {
    NUMBER_WORDS.iter().find(|(w, _)| *w == folded).map(|(_, v)| *v)
}

fn scale(folded: &str) -> Option<u64> {
    SCALES.iter().find(|(w, _)| *w == folded).map(|(_, v)| *v)
}

/// Lit une suite de mots-nombres et rend sa valeur avec le nombre de mots
/// consommés. `None` si le premier mot n'est pas un nombre.
///
/// Sert au vérificateur de fidélité : « douze milligrammes » et « 12 mg »
/// doivent compter pour la même quantité, sinon chaque reformulation qui écrit
/// les nombres en chiffres serait rejetée à tort.
pub fn parse_number_sequence(words: &[String]) -> Option<(u64, usize)> {
    let mut total: u64 = 0;
    let mut current: u64 = 0;
    let mut seen = false;
    let mut used = 0usize;

    let mut i = 0usize;
    while i < words.len() {
        let parts = split_compound(&words[i]);
        if parts.is_empty() {
            break;
        }
        // « et » ne relie des nombres que s'il est entouré de nombres (vingt et un).
        if parts.len() == 1 && parts[0] == "et" {
            let next_is_number = words
                .get(i + 1)
                .map(|w| split_compound(w).iter().all(|p| is_number_word(p)))
                .unwrap_or(false);
            if seen && next_is_number {
                i += 1;
                continue;
            }
            break;
        }
        if !parts.iter().all(|p| is_number_word(p)) {
            break;
        }
        for part in &parts {
            if let Some(v) = additive(part) {
                // « quatre vingt » en deux mots vaut 80, pas 4 + 20.
                if v == 20 && current == 4 {
                    current = 80;
                } else {
                    current += v;
                }
            } else if let Some(s) = scale(part) {
                if s >= 1_000 {
                    total += current.max(1) * s;
                    current = 0;
                } else {
                    current = current.max(1) * s;
                }
            }
        }
        seen = true;
        i += 1;
        used = i;
    }

    if seen {
        Some((total + current, used))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<String> {
        s.split_whitespace().map(fold).collect()
    }

    #[test]
    fn fold_removes_accents_and_edge_punctuation() {
        assert_eq!(fold("À"), "a");
        assert_eq!(fold("Bonjour,"), "bonjour");
        assert_eq!(fold("d\u{2019}union"), "d'union");
        assert_eq!(fold("«Çà»"), "ca");
        assert_eq!(fold("ŒUVRE"), "oeuvre");
        assert_eq!(fold("12,5"), "12,5");
    }

    #[test]
    fn fold_keep_preserves_meaningful_symbols() {
        assert_eq!(fold_keep("12\u{a0}%"), "12\u{a0}%");
        assert_eq!(fold_keep("°C"), "°c");
        assert_eq!(fold("°C"), "c");
    }

    #[test]
    fn detects_numbers_in_both_notations() {
        assert!(is_numberish("12"));
        assert!(is_numberish("douze"));
        assert!(is_numberish("quatre-vingt-dix"));
        assert!(!is_numberish("milligramme"));
        assert!(!is_numberish(""));
    }

    #[test]
    fn reads_french_numbers() {
        assert_eq!(parse_number_sequence(&w("douze")), Some((12, 1)));
        assert_eq!(parse_number_sequence(&w("vingt et un")), Some((21, 3)));
        assert_eq!(parse_number_sequence(&w("soixante quinze")), Some((75, 2)));
        assert_eq!(parse_number_sequence(&w("quatre vingt dix sept")), Some((97, 4)));
        assert_eq!(parse_number_sequence(&w("quatre-vingt-dix-sept")), Some((97, 1)));
        assert_eq!(parse_number_sequence(&w("mille deux cents")), Some((1200, 3)));
        assert_eq!(parse_number_sequence(&w("deux millions")), Some((2_000_000, 2)));
        assert_eq!(parse_number_sequence(&w("bonjour")), None);
    }

    #[test]
    fn stops_before_non_numbers() {
        assert_eq!(parse_number_sequence(&w("trois comprimes")), Some((3, 1)));
        // « et » isolé ne doit pas être avalé.
        assert_eq!(parse_number_sequence(&w("deux et voila")), Some((2, 1)));
    }
}
