//! Mise en forme déterministe : hésitations, espacement, typographie
//! française, majuscules.
//!
//! C'est le nettoyage « sûr » : il ne change aucun mot, aucun chiffre, aucune
//! négation. Seuls les espaces, les signes et la casse initiale bougent, donc
//! il ne peut pas inventer d'information — contrairement à la reformulation
//! LLM, qui passe elle par `fidelity`.
//!
//! Règle invariante : on ne crée jamais un espace là où il n'y en avait pas.
//! `format!("12.5")` doit rester `12.5`, pas devenir `12. 5`.

use crate::text::fold;

/// Espace insécable : la typographie française l'exige avant `; : ! ?` et à
/// l'intérieur des guillemets. Mail, Word et les navigateurs le rendent
/// correctement.
const NBSP: char = '\u{00A0}';

/// Signes qu'un nouveau signe de ponctuation remplace.
const PUNCT: &[char] = &['.', ',', ';', ':', '!', '?', '…'];
/// Signes qui demandent un espace insécable devant, en français.
const NEEDS_NBSP: &[char] = &[';', ':', '!', '?'];

/// Abréviations dont le point ne termine pas une phrase : « cf. page 3 » ne
/// devient pas « cf. Page 3 ».
const ABBREVIATIONS: &[&str] = &[
    "m", "mm", "mme", "mmes", "mlle", "mlles", "dr", "drs", "pr", "me", "mgr", "etc", "ex", "cf", "p", "pp", "vs",
    "env", "art", "no", "fig", "tel", "min", "max", "av", "bd", "st", "ste", "al", "ibid", "nb", "ps", "cad", "resp",
];

/// Hésitations pures du français parlé. La liste est volontairement courte :
/// « ben », « bon » ou « hein » portent du sens ou sont des prénoms, les retirer
/// changerait la phrase. Ici, rien de ce qui part ne voulait dire quelque chose.
const FILLERS: &[&str] = &["euh", "euhh", "euhm", "euhe", "heu", "heuu", "hum", "humm", "hmm", "mmh", "mmm"];

/// Retire les hésitations isolées, sans toucher au reste.
///
/// Séparé de [`tidy`] exprès : `tidy` ne supprime jamais un mot, cette fonction
/// ne fait que ça. Les deux restent indépendamment désactivables.
pub fn strip_fillers(text: &str) -> String {
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            line.split_whitespace()
                .filter(|w| !FILLERS.contains(&fold(w).as_str()))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    lines.join("\n")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatOptions {
    /// Espace insécable avant `; : ! ?` et dans les guillemets. Désactivé, ces
    /// signes collent au mot précédent (usage anglo-saxon).
    pub french_spacing: bool,
    /// Majuscule en début de texte, après un point et après un saut de ligne.
    pub capitalize: bool,
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self { french_spacing: true, capitalize: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sep {
    Space,
    Line,
    Paragraph,
}

/// Normalise l'espacement, la typographie et la casse de `text`.
pub fn tidy(text: &str, opts: FormatOptions) -> String {
    let normalized = collapse_dots(text);
    let mut s = State::new(opts);
    for c in normalized.chars() {
        s.push(c);
    }
    s.finish()
}

/// `...` → `…`, `..` → `.` : Whisper produit les deux formes.
fn collapse_dots(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = 0usize;
    for c in text.chars() {
        if c == '.' {
            run += 1;
            continue;
        }
        flush_dots(&mut out, run);
        run = 0;
        out.push(c);
    }
    flush_dots(&mut out, run);
    out
}

fn flush_dots(out: &mut String, run: usize) {
    match run {
        0 => {}
        1 | 2 => out.push('.'),
        _ => out.push('…'),
    }
}

struct State {
    opts: FormatOptions,
    out: String,
    pending: Option<Sep>,
    /// Vrai juste après `(`, `«` ou une apostrophe : le mot suivant colle.
    glue: bool,
    cap_next: bool,
    /// Dernier mot émis, pour la détection d'abréviation.
    last_word: String,
}

impl State {
    fn new(opts: FormatOptions) -> Self {
        Self {
            opts,
            out: String::new(),
            pending: None,
            glue: false,
            cap_next: opts.capitalize,
            last_word: String::new(),
        }
    }

    fn push(&mut self, c: char) {
        match c {
            '\n' | '\r' => self.separator(Sep::Line),
            _ if c.is_whitespace() => self.separator(Sep::Space),
            '.' | ',' | ';' | ':' | '!' | '?' | '…' => self.punctuation(c),
            ')' | ']' | '}' | '»' => self.closing(c),
            '(' | '[' | '{' | '«' => self.opening(c),
            '\'' | '\u{2019}' => self.apostrophe(c),
            _ => self.word_char(c),
        }
    }

    fn separator(&mut self, sep: Sep) {
        self.pending = match (self.pending, sep) {
            (_, Sep::Space) if self.pending.is_some() => self.pending,
            (Some(Sep::Line), Sep::Line) | (Some(Sep::Paragraph), Sep::Line) => Some(Sep::Paragraph),
            (_, s) => Some(s),
        };
    }

    /// Écrit l'espace ou le saut de ligne en attente.
    fn flush_pending(&mut self) {
        let Some(sep) = self.pending.take() else { return };
        if self.out.is_empty() || self.glue {
            return;
        }
        // Un nouveau mot commence : la détection d'abréviation ne doit voir que lui.
        self.last_word.clear();
        match sep {
            Sep::Space => self.out.push(' '),
            Sep::Line => {
                self.out.push('\n');
                self.cap_next = self.opts.capitalize;
            }
            Sep::Paragraph => {
                self.out.push_str("\n\n");
                self.cap_next = self.opts.capitalize;
            }
        }
    }

    fn trim_trailing_spaces(&mut self) {
        while self.out.ends_with(' ') || self.out.ends_with(NBSP) {
            self.out.pop();
        }
    }

    fn punctuation(&mut self, c: char) {
        // Le signe appartient au mot qui précède : l'espace ou le saut de ligne
        // en attente est abandonné, jamais inséré devant la ponctuation.
        self.pending = None;
        self.trim_trailing_spaces();
        // Le dernier signe dicté gagne : « Bonjour, » + « point » → « Bonjour. »
        if self.out.ends_with(PUNCT) {
            self.out.pop();
            self.trim_trailing_spaces();
        }
        if self.out.is_empty() {
            return;
        }
        if self.opts.french_spacing && NEEDS_NBSP.contains(&c) {
            self.out.push(NBSP);
        }
        self.out.push(c);
        self.cap_next = self.opts.capitalize && matches!(c, '.' | '!' | '?') && !self.last_is_abbreviation();
        self.last_word.clear();
        self.glue = false;
    }

    fn last_is_abbreviation(&self) -> bool {
        let w = fold(&self.last_word);
        let initial = w.chars().count() == 1 && w.chars().all(char::is_alphabetic);
        initial || ABBREVIATIONS.contains(&w.as_str())
    }

    fn closing(&mut self, c: char) {
        self.pending = None;
        self.trim_trailing_spaces();
        if self.out.is_empty() {
            return;
        }
        if c == '»' && self.opts.french_spacing {
            self.out.push(NBSP);
        }
        self.out.push(c);
        self.last_word.clear();
        self.glue = false;
    }

    fn opening(&mut self, c: char) {
        self.flush_pending();
        self.out.push(c);
        if c == '«' && self.opts.french_spacing {
            self.out.push(NBSP);
        }
        self.last_word.clear();
        self.glue = true;
    }

    fn apostrophe(&mut self, c: char) {
        self.pending = None;
        self.trim_trailing_spaces();
        self.out.push(c);
        self.last_word.push(c);
        self.glue = true;
    }

    fn word_char(&mut self, c: char) {
        // `12 %` : le pourcent garde un espace insécable, pas un espace simple.
        if self.opts.french_spacing && c == '%' && self.pending == Some(Sep::Space) && !self.out.is_empty() {
            self.pending = None;
            self.out.push(NBSP);
        }
        self.flush_pending();
        if self.cap_next {
            self.cap_next = false;
            let upper: String = c.to_uppercase().collect();
            self.out.push_str(&upper);
            self.last_word.push_str(&upper);
        } else {
            self.out.push(c);
            self.last_word.push(c);
        }
        self.glue = false;
    }

    fn finish(mut self) -> String {
        while self.out.ends_with(char::is_whitespace) {
            self.out.pop();
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FR: FormatOptions = FormatOptions { french_spacing: true, capitalize: true };
    const PLAIN: FormatOptions = FormatOptions { french_spacing: false, capitalize: false };

    #[test]
    fn removes_hesitations_only() {
        assert_eq!(strip_fillers("alors euh le patient"), "alors le patient");
        assert_eq!(strip_fillers("Euh, bonjour"), "bonjour");
        assert_eq!(strip_fillers("hum hmm je vois"), "je vois");
        // Mots qui ressemblent à des hésitations mais disent quelque chose.
        assert_eq!(strip_fillers("ben hein bon alors"), "ben hein bon alors");
        assert_eq!(strip_fillers("humeur et humour"), "humeur et humour");
    }

    #[test]
    fn filler_removal_keeps_line_breaks() {
        assert_eq!(strip_fillers("euh bonjour\neuh merci"), "bonjour\nmerci");
    }

    #[test]
    fn collapses_whitespace_and_trims() {
        assert_eq!(tidy("  bonjour   le    monde  ", PLAIN), "bonjour le monde");
    }

    #[test]
    fn glues_punctuation_to_the_previous_word() {
        assert_eq!(tidy("bonjour , le monde .", PLAIN), "bonjour, le monde.");
        assert_eq!(tidy("oui ) non", PLAIN), "oui) non");
    }

    #[test]
    fn french_spacing_uses_a_no_break_space() {
        assert_eq!(tidy("ça va ?", FR), "Ça va\u{a0}?");
        assert_eq!(tidy("liste : lait", FR), "Liste\u{a0}: lait");
        assert_eq!(tidy("ça va?", PLAIN), "ça va?");
    }

    #[test]
    fn quotes_get_inner_no_break_spaces() {
        assert_eq!(tidy("il a dit «oui»", FR), "Il a dit «\u{a0}oui\u{a0}»");
    }

    #[test]
    fn percent_keeps_a_no_break_space() {
        assert_eq!(tidy("hausse de 12 % en mars", FR), "Hausse de 12\u{a0}% en mars");
    }

    #[test]
    fn capitalizes_sentences_and_lines() {
        assert_eq!(tidy("bonjour. comment ça va", FR), "Bonjour. Comment ça va");
        assert_eq!(tidy("fin\nsuite", FR), "Fin\nSuite");
        assert_eq!(tidy("et donc… voilà", FR), "Et donc… voilà");
    }

    #[test]
    fn does_not_capitalize_after_an_abbreviation() {
        assert_eq!(tidy("voir cf. page 3", FR), "Voir cf. page 3");
        assert_eq!(tidy("prévenir M. dupont", FR), "Prévenir M. dupont");
        assert_eq!(tidy("etc. puis on verra", FR), "Etc. puis on verra");
    }

    #[test]
    fn never_splits_a_decimal_number() {
        assert_eq!(tidy("tension 12.5 sur 8", PLAIN), "tension 12.5 sur 8");
        assert_eq!(tidy("dose 0,25 mg", PLAIN), "dose 0,25 mg");
    }

    #[test]
    fn collapses_duplicate_punctuation_and_dots() {
        assert_eq!(tidy("bonjour,, le monde..", PLAIN), "bonjour, le monde.");
        assert_eq!(tidy("attendez... j'arrive", PLAIN), "attendez… j'arrive");
        assert_eq!(tidy("quoi ?.", PLAIN), "quoi.");
    }

    #[test]
    fn joins_elisions() {
        assert_eq!(tidy("l' homme d' affaires", PLAIN), "l'homme d'affaires");
    }

    #[test]
    fn keeps_paragraphs_but_caps_them_at_one_blank_line() {
        assert_eq!(tidy("a\n\n\n\nb", PLAIN), "a\n\nb");
        assert_eq!(tidy("a\nb", PLAIN), "a\nb");
    }

    #[test]
    fn empty_stays_empty() {
        assert_eq!(tidy("", FR), "");
        assert_eq!(tidy("   \n ", FR), "");
    }
}
