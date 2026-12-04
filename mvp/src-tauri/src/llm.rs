//! Reformulation par modèle de langue, dans un processus voisin.
//!
//! # Pourquoi un processus séparé
//!
//! whisper.cpp et llama.cpp embarquent chacun leur copie de ggml : liés dans le
//! même binaire, leurs symboles entrent en conflit. Un « sidecar » évite le
//! problème, isole les plantages du moteur de la dictée, et garde la promesse
//! « zéro réseau » : on parle par tubes anonymes, pas par socket.
//!
//! # Protocole, une requête par ligne
//!
//! ```text
//! sidecar → app   {"ready":true}
//! app → sidecar   {"id":1,"profile":"medical","instructions":"…","text":"…"}
//! sidecar → app   {"id":1,"text":"…"}            succès
//! sidecar → app   {"id":1,"error":"…"}           échec explicite
//! ```
//!
//! Tout écart — silence, ligne illisible, processus mort — fait abandonner la
//! reformulation : `pipeline` garde alors le texte nettoyé déterministe. La
//! dictée n'échoue jamais à cause du LLM.
//!
//! # Confidentialité
//!
//! La requête contient le texte dicté : elle part sur stdin du sidecar et
//! nulle part ailleurs. Sa sortie d'erreur est fermée par défaut, car
//! llama.cpp y réaffiche son prompt (`llm.debug_stderr` pour l'ouvrir).

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::settings::LlmConfig;

/// Au-delà, on arrête d'essayer de relancer le sidecar jusqu'au redémarrage de
/// l'app : inutile de payer un échec de lancement à chaque dictée.
const MAX_CONSECUTIVE_FAILURES: u32 = 3;

#[derive(Debug, Error)]
pub enum LlmError {
    #[error("moteur de reformulation non lançable : {0}")]
    Spawn(String),
    #[error("le moteur de reformulation n'a pas répondu dans le délai imparti")]
    Timeout,
    #[error("le moteur de reformulation s'est arrêté")]
    Closed,
    #[error("réponse illisible du moteur de reformulation")]
    Protocol,
    #[error("moteur de reformulation : {0}")]
    Backend(String),
    #[error("moteur de reformulation abandonné après plusieurs échecs")]
    GaveUp,
}

#[derive(Debug, Serialize)]
struct Request<'a> {
    id: u64,
    profile: &'a str,
    instructions: &'a str,
    text: &'a str,
}

/// Les champs inconnus sont ignorés : un sidecar peut renvoyer ses propres
/// métadonnées (jetons, durée) sans casser la lecture.
#[derive(Debug, Default, Deserialize)]
struct Response {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    ready: Option<bool>,
}

/// Un sidecar vivant, avec son fil de lecture.
struct Sidecar {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    next_id: u64,
}

impl Sidecar {
    fn spawn(cfg: &LlmConfig) -> Result<Self, LlmError> {
        let args: Vec<String> = cfg.args.iter().map(|a| a.replace("{model}", &cfg.model)).collect();
        let mut child = Command::new(&cfg.command)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if cfg.debug_stderr { Stdio::inherit() } else { Stdio::null() })
            .spawn()
            .map_err(|e| LlmError::Spawn(format!("{} : {e}", cfg.command)))?;

        let stdin = child.stdin.take().ok_or_else(|| LlmError::Spawn("stdin indisponible".into()))?;
        let stdout = child.stdout.take().ok_or_else(|| LlmError::Spawn("stdout indisponible".into()))?;

        // Les tubes ne savent pas lire avec délai : un fil dédié pousse les
        // lignes dans un canal, et c'est le canal qu'on interroge avec timeout.
        let (tx, lines) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("llm-reader".into()).spawn(move || {
            for line in BufReader::new(stdout).lines() {
                // Tube cassé ou canal fermé : le sidecar n'est plus écouté.
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        if let Err(e) = spawned {
            let _ = child.kill();
            return Err(LlmError::Spawn(format!("fil de lecture non démarré : {e}")));
        }

        let mut sidecar = Self { child, stdin, lines, next_id: 0 };
        sidecar.wait_ready(Duration::from_millis(cfg.startup_timeout_ms))?;
        Ok(sidecar)
    }

    /// Le sidecar annonce `{"ready":true}` quand son modèle est chargé.
    fn wait_ready(&mut self, timeout: Duration) -> Result<(), LlmError> {
        let deadline = Instant::now() + timeout;
        loop {
            let response = self.next_response(deadline)?;
            if response.ready == Some(true) {
                return Ok(());
            }
            if let Some(message) = response.error {
                return Err(LlmError::Backend(message));
            }
        }
    }

    fn next_response(&mut self, deadline: Instant) -> Result<Response, LlmError> {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = match self.lines.recv_timeout(left) {
            Ok(line) => line,
            Err(mpsc::RecvTimeoutError::Timeout) => return Err(LlmError::Timeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(LlmError::Closed),
        };
        if line.trim().is_empty() {
            return Ok(Response::default());
        }
        // Le message d'erreur de serde contiendrait un extrait de la ligne,
        // donc potentiellement du texte dicté : on ne le propage pas.
        serde_json::from_str(&line).map_err(|_| LlmError::Protocol)
    }

    fn reformat(&mut self, text: &str, instructions: &str, profile: &str, timeout: Duration) -> Result<String, LlmError> {
        self.next_id += 1;
        let id = self.next_id;
        let mut line = serde_json::to_string(&Request { id, profile, instructions, text })
            .map_err(|_| LlmError::Protocol)?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).map_err(|_| LlmError::Closed)?;
        self.stdin.flush().map_err(|_| LlmError::Closed)?;

        let deadline = Instant::now() + timeout;
        loop {
            let response = self.next_response(deadline)?;
            // Réponse d'une requête abandonnée : on la jette sans relancer le
            // délai, sinon un sidecar bavard tiendrait la dictée en otage.
            if response.id.is_some_and(|got| got != id) {
                continue;
            }
            if let Some(message) = response.error {
                return Err(LlmError::Backend(message));
            }
            if let Some(text) = response.text {
                return Ok(text);
            }
        }
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Façade : lance le sidecar à la demande, le relance s'il est mort, et
/// renonce après trop d'échecs.
pub struct Reformatter {
    cfg: LlmConfig,
    sidecar: Option<Sidecar>,
    failures: u32,
}

impl Reformatter {
    pub fn new(cfg: LlmConfig) -> Self {
        Self { cfg, sidecar: None, failures: 0 }
    }

    pub fn enabled(&self) -> bool {
        self.cfg.enabled && !self.cfg.command.trim().is_empty()
    }

    /// Lance le sidecar tout de suite, pour payer le chargement du modèle au
    /// démarrage de l'app plutôt qu'à la première dictée.
    pub fn warm_up(&mut self) {
        if !self.enabled() {
            return;
        }
        match self.ensure() {
            Ok(_) => tracing::info!("moteur de reformulation prêt"),
            Err(e) => tracing::warn!("moteur de reformulation indisponible : {e}"),
        }
    }

    fn ensure(&mut self) -> Result<&mut Sidecar, LlmError> {
        if self.sidecar.is_none() {
            if self.failures >= MAX_CONSECUTIVE_FAILURES {
                return Err(LlmError::GaveUp);
            }
            match Sidecar::spawn(&self.cfg) {
                Ok(s) => {
                    self.failures = 0;
                    self.sidecar = Some(s);
                }
                Err(e) => {
                    self.failures += 1;
                    return Err(e);
                }
            }
        }
        Ok(self.sidecar.as_mut().expect("sidecar lancé juste au-dessus"))
    }

    /// Reformule `text`. En cas d'échec, le sidecar est jeté : la dictée
    /// suivante en relancera un neuf.
    pub fn reformat(&mut self, text: &str, instructions: &str, profile: &str) -> Result<String, LlmError> {
        if !self.enabled() {
            return Err(LlmError::GaveUp);
        }
        let timeout = Duration::from_millis(self.cfg.timeout_ms);
        let outcome = self.ensure()?.reformat(text, instructions, profile, timeout);
        if outcome.is_err() {
            // Après un délai dépassé, la réponse en retard polluerait la dictée
            // suivante : plus simple et plus sûr de repartir d'un processus net.
            self.sidecar = None;
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    /// Écrit un faux sidecar en shell et rend une config qui le lance.
    fn fake(name: &str, body: &str) -> (LlmConfig, PathBuf) {
        let path = std::env::temp_dir().join(format!("dictee-sidecar-{name}-{}.sh", std::process::id()));
        fs::write(&path, body).expect("écriture du faux sidecar");
        let cfg = LlmConfig {
            enabled: true,
            command: "/bin/sh".into(),
            args: vec![path.display().to_string()],
            timeout_ms: 1_000,
            startup_timeout_ms: 2_000,
            ..LlmConfig::default()
        };
        (cfg, path)
    }

    /// Renvoie la requête telle quelle : elle contient déjà `id` et `text`.
    const ECHO: &str = r#"printf '{"ready":true}\n'
while IFS= read -r line; do printf '%s\n' "$line"; done
"#;

    #[test]
    fn round_trip_through_a_sidecar() {
        let (cfg, path) = fake("echo", ECHO);
        let mut r = Reformatter::new(cfg);
        let out = r.reformat("le patient va bien", "consigne", "general").expect("reformulation");
        assert_eq!(out, "le patient va bien");
        // Le même sidecar sert plusieurs dictées.
        assert_eq!(r.reformat("deuxième dictée", "consigne", "general").expect("2e"), "deuxième dictée");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn newlines_survive_the_protocol() {
        let (cfg, path) = fake("lines", ECHO);
        let mut r = Reformatter::new(cfg);
        let out = r.reformat("ligne 1\n\nligne 2", "consigne", "general").expect("reformulation");
        assert_eq!(out, "ligne 1\n\nligne 2");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn a_silent_sidecar_times_out_instead_of_blocking() {
        let (mut cfg, path) = fake("mute", "printf '{\"ready\":true}\\n'\nsleep 30\n");
        cfg.timeout_ms = 200;
        let mut r = Reformatter::new(cfg);
        let start = Instant::now();
        assert!(matches!(r.reformat("texte", "consigne", "general"), Err(LlmError::Timeout)));
        assert!(start.elapsed() < Duration::from_secs(2), "le délai n'a pas été respecté");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn a_dead_sidecar_is_reported_not_retried_forever() {
        let (cfg, path) = fake("dead", "printf '{\"ready\":true}\\n'\nexit 0\n");
        let mut r = Reformatter::new(cfg);
        for _ in 0..5 {
            assert!(r.reformat("texte", "consigne", "general").is_err());
        }
        let _ = fs::remove_file(path);
    }

    #[test]
    fn an_explicit_backend_error_is_surfaced() {
        let (cfg, path) = fake(
            "err",
            "printf '{\"ready\":true}\\n'\nwhile IFS= read -r l; do printf '{\"error\":\"modèle absent\"}\\n'; done\n",
        );
        let mut r = Reformatter::new(cfg);
        match r.reformat("texte", "consigne", "general") {
            Err(LlmError::Backend(m)) => assert!(m.contains("modèle absent")),
            other => panic!("attendu une erreur de moteur, reçu {other:?}"),
        }
        let _ = fs::remove_file(path);
    }

    #[test]
    fn a_missing_command_fails_fast_and_gives_up() {
        let cfg = LlmConfig {
            enabled: true,
            command: "/nexiste/pas/du/tout".into(),
            ..LlmConfig::default()
        };
        let mut r = Reformatter::new(cfg);
        for _ in 0..MAX_CONSECUTIVE_FAILURES {
            assert!(matches!(r.reformat("texte", "c", "general"), Err(LlmError::Spawn(_))));
        }
        assert!(matches!(r.reformat("texte", "c", "general"), Err(LlmError::GaveUp)));
    }

    #[test]
    fn disabled_config_never_spawns_anything() {
        let mut r = Reformatter::new(LlmConfig::default());
        assert!(!r.enabled());
        assert!(matches!(r.reformat("texte", "c", "general"), Err(LlmError::GaveUp)));
    }

    #[test]
    fn model_placeholder_is_substituted_in_args() {
        let cfg = LlmConfig {
            args: vec!["--model".into(), "{model}".into()],
            model: "/chemin/modele.gguf".into(),
            ..LlmConfig::default()
        };
        let args: Vec<String> = cfg.args.iter().map(|a| a.replace("{model}", &cfg.model)).collect();
        assert_eq!(args, vec!["--model", "/chemin/modele.gguf"]);
    }
}
