//! Éprouve la chaîne de nettoyage sur du texte, sans micro ni modèle Whisper.
//!
//! Sert à régler la table de ponctuation dictée et les lexiques sans avoir à
//! parler : on donne la transcription qu'aurait produite Whisper, on lit ce qui
//! serait injecté.
//!
//! ```bash
//! cargo run --example clean_text -- "bonjour virgule ça va point d'interrogation"
//! cargo run --example clean_text -- medical "500 milligrammes de doliprane point"
//! ```
//!
//! La reformulation LLM n'est pas exercée ici : elle demande un sidecar, et
//! `settings.json` suffit à la configurer dans l'app.

use dictee_lib::postprocess::{Options, Postprocessor};
use dictee_lib::profiles::ProfileSet;
use dictee_lib::settings::{Formatting, Settings};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let profiles = ProfileSet::default();
    let (profile, text) = match args.as_slice() {
        [profile, text] if profiles.contains(profile) => (profile.clone(), text.clone()),
        [text] => ("general".to_owned(), text.clone()),
        _ => {
            let ids: Vec<&str> = profiles.profiles.iter().map(|p| p.id.as_str()).collect();
            eprintln!("usage : clean_text [{}] \"texte dicté\"", ids.join("|"));
            std::process::exit(2);
        }
    };

    let settings = Settings::default();
    let mut post = Postprocessor::new(&settings, profiles);
    let outcome = post.run(
        &text,
        &Options {
            profile,
            formatting: Formatting::default(),
            use_llm: false,
        },
    );

    println!("brut     : {}", outcome.raw);
    println!("nettoyé  : {}", outcome.text);
    println!("({} ms)", outcome.format_ms);
}
