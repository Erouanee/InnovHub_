//! Banc d'essai de la transcription, sans micro ni interface.
//!
//! Isole whisper du reste de la chaîne pour répondre à deux questions :
//! combien de temps prend réellement une inférence, et le texte revient-il
//! vide à cause du modèle ou à cause de la capture audio ?
//!
//! Usage :
//!   say --data-format=LEF32@16000 -o /tmp/essai.wav "votre phrase"
//!   cargo run --example bench_stt -- /tmp/essai.wav [--no-adaptive]

use std::time::Instant;

use dictee_lib::audio::dsp::{self, WHISPER_SAMPLE_RATE};
use dictee_lib::stt::Transcriber;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: bench_stt <fichier.wav> [--no-adaptive]");
        std::process::exit(2);
    };
    let adaptive = !std::env::args().any(|a| a == "--no-adaptive");

    let samples = match read_wav(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("lecture de {path} : {e}");
            std::process::exit(1);
        }
    };
    println!(
        "audio     : {} échantillons, {:.2} s à {} Hz",
        samples.len(),
        samples.len() as f32 / WHISPER_SAMPLE_RATE as f32,
        WHISPER_SAMPLE_RATE
    );
    let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
    println!("crête     : {peak:.4}{}", if peak < 0.01 { "  ← quasi silencieux !" } else { "" });

    if dsp::is_digital_silence(&samples) {
        println!("VAD       : silence numérique, la dictée serait abandonnée ici");
        return;
    }
    let Some(span) = dsp::detect_speech(&samples, WHISPER_SAMPLE_RATE) else {
        println!("VAD       : aucune parole détectée, la dictée serait abandonnée ici");
        return;
    };
    println!("VAD       : {:.2} s de parole retenues", span.voiced_secs);

    // Sans cela whisper.cpp écrit ses jetons décodés sur stderr, texte dicté
    // compris. L'app le fait déjà au démarrage ; l'exemple doit le faire aussi.
    whisper_rs::install_logging_hooks();

    let model = model_path();
    println!("modèle    : {}", model.display());
    let load = Instant::now();
    let mut transcriber = match Transcriber::load(&model, "fr") {
        Ok(t) => t,
        Err(e) => {
            eprintln!("chargement : {e}");
            std::process::exit(1);
        }
    };
    println!("chargement: {} ms (préchauffage compris)", load.elapsed().as_millis());
    transcriber.set_adaptive_context(adaptive);
    println!("audio_ctx : {}", if adaptive { "adaptatif" } else { "désactivé (30 s pleines)" });

    let mut speech = samples[span.range.clone()].to_vec();
    dsp::normalize_quiet(&mut speech);

    let run = Instant::now();
    match transcriber.transcribe(&speech) {
        Ok(text) if text.is_empty() => {
            println!("\ninférence : {} ms", run.elapsed().as_millis());
            println!("RÉSULTAT  : VIDE — whisper n'a rien produit sur cet audio");
        }
        Ok(text) => {
            println!("\ninférence : {} ms", run.elapsed().as_millis());
            println!("RÉSULTAT  : {text}");
        }
        Err(e) => {
            println!("\ninférence : {} ms", run.elapsed().as_millis());
            println!("ERREUR    : {e}");
        }
    }
}

fn model_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    std::path::Path::new(&home)
        .join("Library/Application Support/com.erouanee.dictee/models")
        .join(std::env::var("DICTEE_MODEL").unwrap_or_else(|_| "ggml-large-v3-turbo-q5_0.bin".into()))
}

/// Lecteur WAV minimal : PCM 16 bits ou float 32 bits, mono, 16 kHz attendu.
/// Rééchantillonne et mixe en mono au besoin pour accepter ce que `say` produit.
fn read_wav(path: &str) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("ce n'est pas un fichier WAV".into());
    }
    let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);

    // Parcours des chunks : « fmt  » décrit le format, « data » porte les échantillons.
    let (mut fmt, mut data) = (None, None);
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32_at(pos + 4) as usize;
        let body = pos + 8;
        if body + size > bytes.len() {
            break;
        }
        match id {
            b"fmt " => fmt = Some(body),
            b"data" => data = Some((body, size)),
            _ => {}
        }
        pos = body + size + (size & 1);
    }
    let fmt = fmt.ok_or("chunk fmt absent")?;
    let (start, size) = data.ok_or("chunk data absent")?;

    let format = u16_at(fmt);
    let channels = u16_at(fmt + 2) as usize;
    let rate = u32_at(fmt + 4);
    let bits = u16_at(fmt + 14);

    let raw: Vec<f32> = match (format, bits) {
        // PCM entier signé 16 bits.
        (1, 16) => bytes[start..start + size]
            .as_chunks::<2>().0.iter()
            .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
            .collect(),
        // IEEE float 32 bits.
        (3, 32) => bytes[start..start + size]
            .as_chunks::<4>().0.iter()
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
        _ => return Err(format!("format non géré : tag {format}, {bits} bits")),
    };

    let mut mono = Vec::with_capacity(raw.len() / channels.max(1));
    dsp::push_downmixed(&raw, channels.max(1), &mut mono);
    Ok(if rate == WHISPER_SAMPLE_RATE {
        mono
    } else {
        println!("note      : rééchantillonnage {rate} Hz → {WHISPER_SAMPLE_RATE} Hz");
        dsp::resample(&mono, rate, WHISPER_SAMPLE_RATE)
    })
}
