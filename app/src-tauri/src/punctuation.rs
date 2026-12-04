//! Ponctuation dictée à voix haute : « point », « à la ligne », « deux points »…
//!
//! Whisper rend ces commandes comme des mots ordinaires. Ce module les repère
//! et les remplace par le signe correspondant. L'espacement final est laissé à
//! `format::tidy` ; ici on décide seulement de quel côté chaque signe colle.
//!
//! Logique pure, sans I/O ni dépendance au reste de l'app.

use crate::text::{fold, is_numberish, parse_number_sequence};

/// Comment un signe se place par rapport aux mots voisins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// Colle à gauche, espace à droite, et remplace la ponctuation déjà
    /// présente : `. , ; : ! ? …`
    Terminal(char),
    /// Espace à gauche, colle à droite : `( «`
    Open(char),
    /// Colle à gauche, espace à droite, sans rien remplacer : `) » %`
    Close(char),
    /// Colle des deux côtés : `- @`
    Glue(char),
    /// 1 = saut de ligne, 2 = paragraphe.
    Break(u8),
}

use Mark::{Break, Close, Glue, Open, Terminal};

struct Command {
    words: &'static [&'static str],
    mark: Mark,
    /// Ne déclencher que si le mot n'est ni précédé d'un déterminant ni suivi
    /// d'un complément. Sans ce garde-fou, « revenons sur ce point » perdrait
    /// son dernier mot.
    guard: bool,
}

const fn cmd(words: &'static [&'static str], mark: Mark) -> Command {
    Command { words, mark, guard: false }
}

const fn guarded(words: &'static [&'static str], mark: Mark) -> Command {
    Command { words, mark, guard: true }
}

/// Commandes reconnues, en formes repliées (minuscules, sans accent).
/// La correspondance la plus longue gagne : « point d'interrogation » est testé
/// avant « point ».
const COMMANDS: &[Command] = &[
    // Sauts de ligne
    cmd(&["nouveau", "paragraphe"], Break(2)),
    cmd(&["retour", "a", "la", "ligne"], Break(1)),
    cmd(&["retour", "chariot"], Break(1)),
    cmd(&["a", "la", "ligne"], Break(1)),
    cmd(&["nouvelle", "ligne"], Break(1)),
    cmd(&["saut", "de", "ligne"], Break(1)),
    // Points composés
    cmd(&["point", "d'interrogation"], Terminal('?')),
    cmd(&["point", "d'exclamation"], Terminal('!')),
    cmd(&["points", "de", "suspension"], Terminal('…')),
    cmd(&["trois", "petits", "points"], Terminal('…')),
    cmd(&["point", "virgule"], Terminal(';')),
    cmd(&["point-virgule"], Terminal(';')),
    guarded(&["deux", "points"], Terminal(':')),
    cmd(&["deux-points"], Terminal(':')),
    guarded(&["point", "final"], Terminal('.')),
    // Parenthèses et guillemets
    cmd(&["ouvrez", "la", "parenthese"], Open('(')),
    cmd(&["ouvre", "la", "parenthese"], Open('(')),
    cmd(&["ouvrez", "parenthese"], Open('(')),
    cmd(&["fermez", "la", "parenthese"], Close(')')),
    cmd(&["ferme", "la", "parenthese"], Close(')')),
    cmd(&["fermez", "parenthese"], Close(')')),
    cmd(&["ouvrez", "les", "guillemets"], Open('«')),
    cmd(&["ouvre", "les", "guillemets"], Open('«')),
    cmd(&["ouvrez", "guillemets"], Open('«')),
    cmd(&["fermez", "les", "guillemets"], Close('»')),
    cmd(&["ferme", "les", "guillemets"], Close('»')),
    cmd(&["fermez", "guillemets"], Close('»')),
    // Symboles dictés
    cmd(&["trait", "d'union"], Glue('-')),
    cmd(&["arobase"], Glue('@')),
    cmd(&["pourcent"], Close('%')),
    cmd(&["pour", "cent"], Close('%')),
    // Simples, sous garde
    guarded(&["point"], Terminal('.')),
    guarded(&["virgule"], Terminal(',')),
    guarded(&["tiret"], Glue('-')),
];

/// Longueur de la plus longue commande, pour la recherche par fenêtre.
const MAX_PHRASE: usize = 4;

/// Mots qui, juste avant la commande, en font un nom commun :
/// « le point », « ce point », « au point ».
const DETERMINERS: &[&str] = &[
    "le", "la", "les", "l'", "un", "une", "des", "du", "de", "d'", "ce", "cet", "cette", "ces", "au", "aux", "mon",
    "ma", "mes", "ton", "ta", "tes", "son", "sa", "ses", "notre", "nos", "votre", "vos", "leur", "leurs", "quel",
    "quelle", "quels", "quelles", "chaque", "tout", "tous", "toute", "toutes", "meme", "memes", "autre", "autres",
    "seul", "seule", "premier", "premiere", "dernier", "derniere", "plusieurs", "certains", "certaines", "aucun",
    "aucune", "grand", "petit", "bon", "mauvais", "double", "simple",
];

/// Mots qui, juste après la commande, en font un nom commun :
/// « point de vue », « point sur le dossier ».
const COMPLEMENTS: &[&str] = &[
    "de", "d'", "du", "des", "sur", "dans", "par", "pour", "avec", "entre", "vers", "chez", "selon", "vue", "fort",
    "faible", "mort", "chaud", "cle", "commun", "culminant", "gagnant", "nomme", "precis", "nominal", "suivant",
    "suivants", "important", "importants",
];

/// Remplace les commandes de ponctuation par les signes correspondants.
///
/// `text` est la transcription brute, déjà normalisée en espaces par
/// `stt::clean_transcript`.
pub fn apply(text: &str) -> String {
    let mut words: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
    if words.is_empty() {
        return String::new();
    }
    merge_decimals(&mut words);
    let folded: Vec<String> = words.iter().map(|w| fold(w)).collect();

    let mut w = Writer::default();
    let mut i = 0usize;
    while i < words.len() {
        match longest_match(&folded, i) {
            Some((mark, len)) => {
                w.mark(mark);
                i += len;
            }
            None => {
                w.word(&words[i]);
                i += 1;
            }
        }
    }
    w.finish()
}

/// Cherche la commande la plus longue qui commence en `i`, gardes comprises.
fn longest_match(folded: &[String], i: usize) -> Option<(Mark, usize)> {
    for len in (1..=MAX_PHRASE.min(folded.len() - i)).rev() {
        let window = &folded[i..i + len];
        let Some(found) = COMMANDS
            .iter()
            .find(|c| c.words.len() == len && c.words.iter().zip(window).all(|(a, b)| *a == b.as_str()))
        else {
            continue;
        };
        let before = i.checked_sub(1).map(|p| folded[p].as_str()).unwrap_or("");
        let after = folded.get(i + len).map(String::as_str).unwrap_or("");
        if c_blocked(found, before, after) {
            continue;
        }
        return Some((found.mark, len));
    }
    None
}

fn c_blocked(command: &Command, before: &str, after: &str) -> bool {
    command.guard && (DETERMINERS.contains(&before) || COMPLEMENTS.contains(&after))
}

/// Fusionne « trois virgule cinq » et « 12 virgule 5 » en un seul nombre
/// décimal. Sans cela, la virgule serait traitée comme une pause et le nombre
/// perdrait son sens — ce qui compte pour une posologie.
fn merge_decimals(words: &mut Vec<String>) {
    let mut i = 0usize;
    while i + 2 < words.len() {
        let left = fold(&words[i]);
        let mid = fold(&words[i + 1]);
        let right = fold(&words[i + 2]);
        if mid == "virgule" && is_numberish(&left) && is_numberish(&right) {
            let merged = format!("{},{}", to_digits(&left), to_digits(&right));
            words.splice(i..i + 3, [merged]);
        }
        i += 1;
    }
}

/// « douze » → « 12 » ; un nombre déjà en chiffres est rendu tel quel.
fn to_digits(folded: &str) -> String {
    if folded.chars().all(|c| c.is_ascii_digit()) {
        return folded.to_owned();
    }
    let single = [folded.to_owned()];
    match parse_number_sequence(&single) {
        Some((v, _)) => v.to_string(),
        None => folded.to_owned(),
    }
}

/// Assemble la sortie en décidant, pour chaque signe, de quel côté il colle.
#[derive(Default)]
struct Writer {
    out: String,
    glue: bool,
}

/// Signes qu'un nouveau signe terminal remplace : si Whisper a déjà ponctué
/// « Bonjour, » et que l'utilisateur dicte « point », on veut « Bonjour. ».
const SUPERSEDED: &[char] = &['.', ',', ';', ':', '!', '?', '…'];

impl Writer {
    fn space(&mut self) {
        if self.glue || self.out.is_empty() || self.out.ends_with('\n') {
            return;
        }
        self.out.push(' ');
    }

    fn trim_spaces(&mut self) {
        while self.out.ends_with(' ') {
            self.out.pop();
        }
    }

    fn word(&mut self, word: &str) {
        self.space();
        self.out.push_str(word);
        self.glue = false;
    }

    fn mark(&mut self, mark: Mark) {
        match mark {
            Terminal(c) => {
                self.trim_spaces();
                while self.out.ends_with(SUPERSEDED) {
                    self.out.pop();
                    self.trim_spaces();
                }
                self.out.push(c);
                self.glue = false;
            }
            Close(c) => {
                self.trim_spaces();
                self.out.push(c);
                self.glue = false;
            }
            Open(c) => {
                self.space();
                self.out.push(c);
                self.glue = true;
            }
            Glue(c) => {
                self.trim_spaces();
                self.out.push(c);
                self.glue = true;
            }
            Break(n) => {
                self.trim_spaces();
                // « à la ligne » deux fois de suite fait un paragraphe, jamais plus.
                let have = self.out.chars().rev().take_while(|c| *c == '\n').count();
                let want = (have + n as usize).min(2);
                for _ in have..want {
                    self.out.push('\n');
                }
                self.glue = true;
            }
        }
    }

    fn finish(mut self) -> String {
        self.trim_spaces();
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_simple_marks() {
        assert_eq!(apply("bonjour point"), "bonjour.");
        assert_eq!(apply("lait virgule pain virgule beurre point"), "lait, pain, beurre.");
    }

    #[test]
    fn replaces_compound_marks() {
        assert_eq!(apply("ça va point d'interrogation"), "ça va?");
        assert_eq!(apply("attention point d'exclamation"), "attention!");
        assert_eq!(apply("liste deux points lait et pain"), "liste: lait et pain");
        assert_eq!(apply("rendez-vous jeudi point virgule sans faute"), "rendez-vous jeudi; sans faute");
        assert_eq!(apply("et donc points de suspension"), "et donc…");
    }

    #[test]
    fn handles_line_breaks() {
        assert_eq!(apply("bonjour à la ligne merci"), "bonjour\nmerci");
        assert_eq!(apply("fin point nouveau paragraphe suite"), "fin.\n\nsuite");
        assert_eq!(apply("a à la ligne à la ligne b"), "a\n\nb");
        assert_eq!(apply("a nouveau paragraphe à la ligne b"), "a\n\nb");
    }

    #[test]
    fn supersedes_punctuation_already_produced_by_whisper() {
        assert_eq!(apply("Bonjour, point"), "Bonjour.");
        assert_eq!(apply("Bonjour. point d'interrogation"), "Bonjour?");
    }

    #[test]
    fn keeps_nouns_that_look_like_commands() {
        assert_eq!(apply("revenons sur ce point demain"), "revenons sur ce point demain");
        assert_eq!(apply("c'est un point de vue"), "c'est un point de vue");
        assert_eq!(apply("la virgule est mal placée"), "la virgule est mal placée");
        assert_eq!(apply("les deux points suivants"), "les deux points suivants");
    }

    #[test]
    fn decimal_comma_sticks_to_the_number() {
        assert_eq!(apply("tension trois virgule cinq"), "tension 3,5");
        assert_eq!(apply("dose 12 virgule 5 milligrammes"), "dose 12,5 milligrammes");
        // Une virgule entre deux mots reste une pause.
        assert_eq!(apply("rapide virgule efficace"), "rapide, efficace");
    }

    #[test]
    fn quotes_and_parentheses_keep_their_side() {
        assert_eq!(
            apply("il a dit ouvrez les guillemets oui fermez les guillemets"),
            "il a dit «oui»"
        );
        assert_eq!(apply("note ouvrez la parenthèse à vérifier fermez la parenthèse"), "note (à vérifier)");
    }

    #[test]
    fn glued_symbols() {
        assert_eq!(apply("sous trait d'union titre"), "sous-titre");
        assert_eq!(apply("erwan arobase exemple"), "erwan@exemple");
        assert_eq!(apply("hausse de 12 pour cent en mars"), "hausse de 12% en mars");
    }

    #[test]
    fn max_phrase_covers_the_whole_table() {
        let longest = COMMANDS.iter().map(|c| c.words.len()).max().expect("table non vide");
        assert_eq!(longest, MAX_PHRASE, "ajuster MAX_PHRASE après avoir ajouté une commande");
    }

    #[test]
    fn empty_input_stays_empty() {
        assert_eq!(apply("   "), "");
    }
}
