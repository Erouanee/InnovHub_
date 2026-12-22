//! Orchestration : raccourci → capture → transcription → nettoyage → curseur.
//!
//! - `Controller` (état partagé Tauri) réagit aux touches ; il ne fait que des
//!   opérations courtes (ouvrir/fermer le micro).
//! - Un thread « worker » possède le modèle Whisper et le post-traitement, et
//!   traite les dictées une par une. Les modèles sont chargés une seule fois,
//!   au démarrage.
//! - L'injection a lieu dans ce même thread, avant tout affichage : montrer une
//!   fenêtre volerait le focus à l'application où l'utilisateur écrit.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use zeroize::Zeroizing;

use crate::audio::dsp::{self, WHISPER_SAMPLE_RATE};
use crate::audio::{self, ActiveRecording, CapturedAudio};
use crate::dictation::{self, Action, KeyEvent, Phase};
use crate::fidelity;
use crate::history::{self, HistoryBook};
use crate::inject;
use crate::postprocess::{self, Postprocessor};
use crate::profiles::ProfileSet;
use crate::settings::{Formatting, Settings};
use crate::stats::{self, Day, StatsBook, Summary};
use crate::stt::{self, Transcriber};
use crate::ui;

pub const EVT_STATE: &str = "dictation-state";
pub const EVT_RESULT: &str = "dictation-result";

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ModelStatus {
    Loading,
    Ready { load_ms: u64 },
    Missing { path: String },
    Failed { message: String },
}

/// Latences mesurées pour chaque étape, en millisecondes.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Timings {
    /// Fermeture du micro après le relâchement de la touche.
    pub capture_stop_ms: u64,
    /// Rééchantillonnage + détection de parole.
    pub preprocess_ms: u64,
    pub transcription_ms: u64,
    /// Ponctuation dictée, lexique et mise en forme.
    pub format_ms: u64,
    /// Reformulation LLM et vérification de fidélité. 0 si désactivée.
    pub llm_ms: u64,
    /// Du relâchement de la touche au texte prêt.
    pub total_ms: u64,
    /// Collage dans l'application active, mesuré à part : la restauration du
    /// presse-papiers a lieu après que le texte est visible et ne doit pas
    /// peser sur le budget de latence.
    pub inject_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DictationResult {
    /// Texte retenu, celui qui a été injecté.
    pub text: String,
    /// Transcription Whisper avant tout nettoyage, pour comparaison.
    pub raw_text: String,
    /// Texte après nettoyage déterministe, avant reformulation.
    pub cleaned_text: String,
    pub word_count: usize,
    pub audio_secs: f32,
    pub voiced_secs: f32,
    pub timings: Timings,
    pub profile: String,
    /// Vrai si la reformulation LLM a été retenue.
    pub reformatted: bool,
    /// Présent dès qu'une reformulation a été vérifiée, acceptée ou non.
    pub fidelity: Option<fidelity::Report>,
    pub injection: inject::Outcome,
    /// Message court, sans contenu dicté.
    pub notice: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StateEvent {
    pub phase: Phase,
    /// Message court pour l'indicateur (jamais de contenu dicté).
    pub message: Option<String>,
}

/// Réglages modifiables en cours de session, depuis la barre des menus ou la
/// fenêtre de résultat. Le reste (micro, langue, modèle) demande un
/// redémarrage et vit dans `Settings`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LiveOptions {
    /// Raccourci de dictée, au format accepté par `Shortcut::from_str`
    /// (« Alt+Space », « CmdOrCtrl+Shift+KeyD », « F13 »).
    pub shortcut: String,
    pub profile: String,
    pub injection_enabled: bool,
    pub use_llm: bool,
    pub keep_history: bool,
    pub formatting: Formatting,
}

impl LiveOptions {
    fn from_settings(settings: &Settings) -> Self {
        Self {
            shortcut: settings.shortcut.clone(),
            profile: settings.profile.clone(),
            injection_enabled: settings.injection.enabled,
            use_llm: settings.llm.enabled,
            keep_history: settings.keep_history,
            formatting: settings.formatting.clone(),
        }
    }
}

/// Modification partielle envoyée par l'interface : seuls les champs présents
/// changent.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OptionsPatch {
    pub profile: Option<String>,
    pub injection_enabled: Option<bool>,
    pub use_llm: Option<bool>,
    pub keep_history: Option<bool>,
    pub spoken_punctuation: Option<bool>,
    pub fillers: Option<bool>,
    pub auto_format: Option<bool>,
    pub french_spacing: Option<bool>,
    pub capitalize: Option<bool>,
    pub lexicon: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileInfo {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusSnapshot {
    pub phase: Phase,
    pub model: ModelStatus,
    pub settings: Settings,
    pub options: LiveOptions,
    pub profiles: Vec<ProfileInfo>,
    /// Faux tant que l'app n'est pas autorisée dans Réglages Système ›
    /// Accessibilité : sans cela, le collage automatique est impossible.
    pub accessibility: bool,
    pub last_result: Option<DictationResult>,
    pub last_error: Option<String>,
}

/// Ce que l'app retrouve sur disque au démarrage, à côté des modèles.
pub struct Stored {
    pub data_dir: PathBuf,
    pub stats: StatsBook,
    pub history: HistoryBook,
}

struct Job {
    audio: CapturedAudio,
    released_at: Instant,
    capture_stop: Duration,
}

/// Résultat de la seule étape audio, avant tout traitement du texte.
struct Transcribed {
    raw: String,
    audio_secs: f32,
    voiced_secs: f32,
    capture_stop: Duration,
    preprocess: Duration,
    transcription: Duration,
    released_at: Instant,
}

struct Inner {
    phase: Phase,
    recording: Option<ActiveRecording>,
    /// Incrémenté à chaque enregistrement, pour que le minuteur de durée
    /// maximale n'arrête jamais une session plus récente.
    session: u64,
    model: ModelStatus,
    options: LiveOptions,
    last_result: Option<DictationResult>,
    last_error: Option<String>,
    /// Vrai dès qu'un collage a échoué une fois : la fenêtre explique le repli
    /// la première fois seulement, ensuite la pastille suffit.
    fallback_notified: bool,
}

pub struct Controller {
    app: AppHandle,
    settings: Settings,
    config_dir: PathBuf,
    profiles: ProfileSet,
    inner: Mutex<Inner>,
    jobs: mpsc::Sender<Job>,
    /// Dossier de `stats.json`, à côté des modèles.
    data_dir: PathBuf,
    /// Verrou à part : écrire les statistiques ne doit pas bloquer le raccourci.
    stats: Mutex<StatsBook>,
    /// Même raison, même dossier que les statistiques.
    history: Mutex<HistoryBook>,
}

impl Controller {
    /// Crée le contrôleur et lance le chargement des modèles en arrière-plan.
    pub fn start(
        app: AppHandle,
        settings: Settings,
        config_dir: PathBuf,
        profiles: ProfileSet,
        model_path: PathBuf,
        stored: Stored,
    ) -> Arc<Self> {
        let Stored { data_dir, stats, history } = stored;
        let (jobs, rx) = mpsc::channel();
        let controller = Arc::new(Self {
            app,
            inner: Mutex::new(Inner {
                phase: Phase::Idle,
                recording: None,
                session: 0,
                model: ModelStatus::Loading,
                options: LiveOptions::from_settings(&settings),
                last_result: None,
                last_error: None,
                fallback_notified: false,
            }),
            settings,
            config_dir,
            profiles,
            jobs,
            data_dir,
            stats: Mutex::new(stats),
            history: Mutex::new(history),
        });
        let worker = Arc::clone(&controller);
        let spawned = std::thread::Builder::new()
            .name("stt-worker".into())
            .spawn(move || worker.run_worker(model_path, rx));
        if let Err(e) = spawned {
            controller.lock().model = ModelStatus::Failed {
                message: format!("thread de transcription non démarré : {e}"),
            };
        }
        controller
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn snapshot(&self) -> StatusSnapshot {
        let inner = self.lock();
        StatusSnapshot {
            phase: inner.phase,
            model: inner.model.clone(),
            settings: self.settings.clone(),
            options: inner.options.clone(),
            profiles: self
                .profiles
                .profiles
                .iter()
                .map(|p| ProfileInfo { id: p.id.clone(), label: p.label.clone() })
                .collect(),
            accessibility: inject::accessibility_granted(),
            last_result: inner.last_result.clone(),
            last_error: inner.last_error.clone(),
        }
    }

    fn stats_book(&self) -> MutexGuard<'_, StatsBook> {
        self.stats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn stats_summary(&self) -> Summary {
        self.stats_book().summary(Day::today())
    }

    pub fn reset_stats(&self) -> Result<Summary, String> {
        let mut book = self.stats_book();
        *book = StatsBook::default();
        book.save(&self.data_dir).map_err(|e| format!("statistiques non effacées : {e}"))?;
        Ok(book.summary(Day::today()))
    }

    /// Ajoute une dictée aux compteurs du jour et réécrit `stats.json`. Un
    /// échec d'écriture est noté, jamais remonté : la dictée a réussi.
    fn record_stats(&self, result: &DictationResult) {
        let mut book = self.stats_book();
        book.record(Day::today(), &stats_sample(result));
        if let Err(e) = book.save(&self.data_dir) {
            tracing::warn!("statistiques non enregistrées : {e}");
        }
    }

    fn history_book(&self) -> MutexGuard<'_, HistoryBook> {
        self.history.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Dictées conservées, de la plus récente à la plus ancienne.
    pub fn history(&self) -> Vec<history::Entry> {
        self.history_book().entries.clone()
    }

    /// Vide l'historique en mémoire et supprime le fichier.
    pub fn clear_history(&self) -> Result<(), String> {
        let mut book = self.history_book();
        book.clear();
        HistoryBook::delete_file(&self.data_dir).map_err(|e| format!("historique non effacé : {e}"))
    }

    /// Ajoute la dictée à l'historique conservé, si l'utilisateur le veut.
    /// Comme pour les statistiques, un échec d'écriture est noté, pas remonté.
    fn record_history(&self, result: &DictationResult, keep: bool) {
        if !keep {
            return;
        }
        let Ok(value) = serde_json::to_value(result) else { return };
        let mut book = self.history_book();
        book.push(value, history::now_ms());
        if let Err(e) = book.save(&self.data_dir) {
            tracing::warn!("historique non enregistré : {e}");
        }
    }

    pub fn options(&self) -> LiveOptions {
        self.lock().options.clone()
    }

    /// Applique une modification et l'enregistre dans `settings.json`.
    ///
    /// Un échec d'écriture ne doit pas annuler le changement : l'utilisateur a
    /// demandé l'effet maintenant, la persistance est un bonus.
    pub fn apply_patch(&self, patch: OptionsPatch) -> LiveOptions {
        let options = {
            let mut inner = self.lock();
            let o = &mut inner.options;
            if let Some(id) = patch.profile {
                if self.profiles.contains(&id) {
                    o.profile = id;
                } else {
                    tracing::warn!("profil inconnu ignoré");
                }
            }
            if let Some(v) = patch.injection_enabled {
                o.injection_enabled = v;
            }
            if let Some(v) = patch.use_llm {
                o.use_llm = v;
            }
            if let Some(v) = patch.keep_history {
                o.keep_history = v;
            }
            if let Some(v) = patch.spoken_punctuation {
                o.formatting.spoken_punctuation = v;
            }
            if let Some(v) = patch.fillers {
                o.formatting.fillers = v;
            }
            if let Some(v) = patch.auto_format {
                o.formatting.auto_format = v;
            }
            if let Some(v) = patch.french_spacing {
                o.formatting.french_spacing = v;
            }
            if let Some(v) = patch.capitalize {
                o.formatting.capitalize = v;
            }
            if let Some(v) = patch.lexicon {
                o.formatting.lexicon = v;
            }
            o.clone()
        };
        // Ne plus conserver, c'est aussi effacer ce qui l'a été.
        if patch.keep_history == Some(false) {
            if let Err(e) = self.clear_history() {
                tracing::warn!("{e}");
            }
        }
        self.persist(&options);
        self.emit_state(self.lock().phase, None);
        options
    }

    fn persist(&self, options: &LiveOptions) {
        let mut settings = self.settings.clone();
        settings.shortcut = options.shortcut.clone();
        settings.profile = options.profile.clone();
        settings.injection.enabled = options.injection_enabled;
        settings.llm.enabled = options.use_llm;
        settings.keep_history = options.keep_history;
        settings.formatting = options.formatting.clone();
        if let Err(e) = settings.save(&self.config_dir) {
            tracing::warn!("réglages non enregistrés : {e}");
        }
    }

    /// Retient le nouveau raccourci et l'enregistre dans `settings.json`.
    ///
    /// L'enregistrement auprès du système reste à l'appelant (`lib.rs`) : lui
    /// seul tient le plugin de raccourcis, et il doit avoir réussi *avant*
    /// qu'on écrive quoi que ce soit — sinon on retiendrait un raccourci qui
    /// ne déclenche rien.
    pub fn set_shortcut(&self, accelerator: String) -> LiveOptions {
        let options = {
            let mut inner = self.lock();
            inner.options.shortcut = accelerator;
            inner.options.clone()
        };
        self.persist(&options);
        self.emit_state(self.lock().phase, None);
        options
    }

    /// Erreur de démarrage (réglages, raccourci) à afficher dans la fenêtre.
    pub fn report_error(&self, message: String) {
        let mut inner = self.lock();
        self.fail(&mut inner, message);
    }

    pub fn on_key(self: &Arc<Self>, key: KeyEvent) {
        let mut inner = self.lock();
        let held = inner.recording.as_ref().map(ActiveRecording::elapsed);
        match dictation::on_key(self.settings.mode, inner.phase, key, held) {
            Action::StartRecording => self.start_recording(&mut inner),
            Action::StopAndTranscribe => self.stop_and_submit(&mut inner),
            Action::Cancel => {
                if let Some(rec) = inner.recording.take() {
                    // L'audio est effacé à la libération (Zeroizing).
                    drop(rec.stop());
                }
                self.set_phase(&mut inner, Phase::Idle, None);
            }
            Action::Nothing => {
                if inner.phase == Phase::Processing && key == KeyEvent::Pressed {
                    self.emit_state(Phase::Processing, Some("Traitement en cours…".into()));
                }
            }
        }
    }

    fn start_recording(self: &Arc<Self>, inner: &mut Inner) {
        match &inner.model {
            ModelStatus::Missing { .. } | ModelStatus::Failed { .. } => {
                self.fail(inner, "Modèle de transcription indisponible (voir la fenêtre).".into());
                return;
            }
            ModelStatus::Loading | ModelStatus::Ready { .. } => {}
        }
        let max_secs = self.settings.max_recording_secs;
        match audio::start_recording(self.settings.input_device.as_deref(), max_secs) {
            Ok(rec) => {
                tracing::info!(device = %rec.device_name, "enregistrement démarré");
                inner.recording = Some(rec);
                inner.session += 1;
                self.set_phase(inner, Phase::Recording, None);
                self.spawn_max_duration_guard(inner.session, max_secs);
            }
            Err(e) => self.fail(inner, format!("Micro : {e}")),
        }
    }

    /// Arrête automatiquement une dictée trop longue (ex. mode toggle oublié).
    fn spawn_max_duration_guard(self: &Arc<Self>, session: u64, max_secs: u32) {
        let this = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("max-duration".into())
            .spawn(move || {
                std::thread::sleep(Duration::from_secs(max_secs as u64));
                let mut inner = this.lock();
                if inner.session == session && inner.phase == Phase::Recording {
                    tracing::info!("durée maximale atteinte, arrêt automatique");
                    this.stop_and_submit(&mut inner);
                }
            });
    }

    fn stop_and_submit(&self, inner: &mut Inner) {
        let released_at = Instant::now();
        let Some(rec) = inner.recording.take() else {
            self.set_phase(inner, Phase::Idle, None);
            return;
        };
        match rec.stop() {
            Ok(audio) => {
                let job = Job {
                    audio,
                    released_at,
                    capture_stop: released_at.elapsed(),
                };
                if self.jobs.send(job).is_err() {
                    self.fail(inner, "Le moteur de transcription ne répond plus.".into());
                    return;
                }
                self.set_phase(inner, Phase::Processing, None);
            }
            Err(e) => self.fail(inner, format!("Micro : {e}")),
        }
    }

    fn run_worker(self: Arc<Self>, model_path: PathBuf, rx: mpsc::Receiver<Job>) {
        let loaded_at = Instant::now();
        let mut transcriber = match Transcriber::load(&model_path, &self.settings.language) {
            Ok(t) => {
                let load_ms = loaded_at.elapsed().as_millis() as u64;
                tracing::info!(load_ms, "modèle whisper chargé");
                self.lock().model = ModelStatus::Ready { load_ms };
                Some(t)
            }
            Err(stt::SttError::ModelMissing(path)) => {
                tracing::warn!("modèle whisper absent");
                self.lock().model = ModelStatus::Missing { path };
                None
            }
            Err(e) => {
                tracing::error!("chargement whisper : {e}");
                self.lock().model = ModelStatus::Failed { message: e.to_string() };
                None
            }
        };
        let mut post = Postprocessor::new(&self.settings, self.profiles.clone());
        post.warm_up();
        self.emit_state(self.lock().phase, None);

        // Tant que l'app vit, on traite les dictées une par une.
        while let Ok(job) = rx.recv() {
            let options = self.options();
            let outcome = match transcriber.as_mut() {
                Some(t) => self.handle(t, &mut post, job, &options),
                None => Err("Modèle de transcription indisponible.".into()),
            };
            let mut inner = self.lock();
            match outcome {
                Ok(Some(result)) => {
                    log_result(&result);
                    self.record_stats(&result);
                    self.record_history(&result, options.keep_history);
                    // La fenêtre vole le focus : elle ne s'ouvre que si
                    // l'utilisateur l'a demandée, ou la première fois qu'un
                    // collage échoue — ça, il doit l'apprendre. Le presse-papiers
                    // choisi volontairement n'est pas un incident : rien ne
                    // s'ouvre, la pastille le dit.
                    let fallback = matches!(result.injection, inject::Outcome::Clipboard { .. });
                    let show =
                        self.settings.show_result_window || (fallback && !inner.fallback_notified);
                    inner.fallback_notified |= fallback;
                    // La pastille est étroite : elle reçoit un message court, le
                    // détail (permission manquante, écarts de fidélité) est dans
                    // la fenêtre de résultat.
                    let message = match &result.injection {
                        inject::Outcome::Clipboard { .. } | inject::Outcome::ClipboardOnly => {
                            Some("Texte dans le presse-papiers (Cmd+V)".to_owned())
                        }
                        _ => result.notice.clone(),
                    };
                    inner.last_result = Some(result.clone());
                    inner.last_error = None;
                    self.set_phase(&mut inner, Phase::Idle, message);
                    let _ = self.app.emit(EVT_RESULT, &result);
                    if show {
                        // Après l'injection seulement : la fenêtre prend le focus.
                        ui::show_main_window(&self.app);
                    }
                }
                Ok(None) => self.set_phase(&mut inner, Phase::Idle, Some("Aucune parole détectée".into())),
                Err(message) => self.fail(&mut inner, message),
            }
        }
    }

    /// Transcrit, nettoie, puis injecte. `Ok(None)` = rien à dire (silence).
    fn handle(
        &self,
        transcriber: &mut Transcriber,
        post: &mut Postprocessor,
        job: Job,
        options: &LiveOptions,
    ) -> Result<Option<DictationResult>, String> {
        let Some(audio) = transcribe(transcriber, job)? else {
            return Ok(None);
        };

        let cleaned = post.run(
            &audio.raw,
            &postprocess::Options {
                profile: options.profile.clone(),
                formatting: options.formatting.clone(),
                use_llm: options.use_llm,
            },
        );
        if cleaned.text.is_empty() {
            return Ok(None);
        }
        // Le texte est prêt : c'est la latence que l'utilisateur ressent.
        let total = audio.released_at.elapsed();

        // Jalon entre l'inférence et l'injection : sépare un blocage whisper
        // d'un blocage presse-papiers/collage. Compteurs seulement, pas de texte.
        tracing::info!(
            words = stt::word_count(&cleaned.text),
            total_ms = total.as_millis() as u64,
            accessibility = inject::accessibility_granted(),
            enabled = options.injection_enabled,
            "texte prêt, injection"
        );

        let inject_start = Instant::now();
        // Injection désactivée : le texte part quand même au presse-papiers,
        // sinon la dictée n'irait nulle part.
        let injection = if options.injection_enabled {
            inject::insert(&cleaned.text, &self.settings.injection)?
        } else {
            inject::clipboard_only(&cleaned.text)?
        };
        let inject_ms = inject_start.elapsed().as_millis() as u64;

        Ok(Some(DictationResult {
            word_count: stt::word_count(&cleaned.text),
            text: cleaned.text,
            raw_text: cleaned.raw,
            cleaned_text: cleaned.cleaned,
            audio_secs: audio.audio_secs,
            voiced_secs: audio.voiced_secs,
            timings: Timings {
                capture_stop_ms: audio.capture_stop.as_millis() as u64,
                preprocess_ms: audio.preprocess.as_millis() as u64,
                transcription_ms: audio.transcription.as_millis() as u64,
                format_ms: cleaned.format_ms,
                llm_ms: cleaned.llm_ms,
                total_ms: total.as_millis() as u64,
                inject_ms,
            },
            profile: options.profile.clone(),
            reformatted: cleaned.reformatted,
            fidelity: cleaned.fidelity,
            injection,
            notice: cleaned.notice,
        }))
    }

    fn set_phase(&self, inner: &mut Inner, phase: Phase, message: Option<String>) {
        inner.phase = phase;
        self.emit_state(phase, message);
    }

    fn fail(&self, inner: &mut Inner, message: String) {
        tracing::warn!("{message}");
        inner.last_error = Some(message.clone());
        inner.phase = Phase::Idle;
        let _ = self.app.emit(
            EVT_STATE,
            StateEvent {
                phase: Phase::Idle,
                message: Some(message),
            },
        );
    }

    fn emit_state(&self, phase: Phase, message: Option<String>) {
        let _ = self.app.emit(EVT_STATE, StateEvent { phase, message });
    }
}

/// Réduit une dictée à ses compteurs : rien du texte ne passe.
fn stats_sample(result: &DictationResult) -> stats::Sample {
    stats::Sample {
        words: result.word_count as u64,
        speech_secs: f64::from(result.audio_secs),
        latency_ms: result.timings.total_ms,
        pasted: matches!(result.injection, inject::Outcome::Pasted),
        // Même lecture que l'interface : un rapport présent sans reformulation
        // retenue, c'est une reformulation écartée.
        reformulation_kept: result.fidelity.as_ref().map(|_| result.reformatted),
    }
}

/// Journal technique d'une dictée : durées, compteurs et étiquettes
/// seulement. Jamais le texte, jamais un extrait.
fn log_result(result: &DictationResult) {
    let t = &result.timings;
    tracing::info!(
        audio_s = result.audio_secs,
        words = result.word_count,
        profile = %result.profile,
        reformatted = result.reformatted,
        fidelity = %result.fidelity.as_ref().map(fidelity::Report::codes).unwrap_or_default(),
        injected = matches!(result.injection, inject::Outcome::Pasted),
        // La raison du repli est un message fixe du code, jamais du texte dicté.
        fallback = match &result.injection {
            inject::Outcome::Clipboard { reason } => reason.as_str(),
            _ => "",
        },
        capture_stop_ms = t.capture_stop_ms,
        preprocess_ms = t.preprocess_ms,
        transcription_ms = t.transcription_ms,
        format_ms = t.format_ms,
        llm_ms = t.llm_ms,
        total_ms = t.total_ms,
        inject_ms = t.inject_ms,
        "dictée traitée"
    );
}

/// Audio → texte brut. `Ok(None)` = silence.
fn transcribe(transcriber: &mut Transcriber, job: Job) -> Result<Option<Transcribed>, String> {
    let Job {
        audio,
        released_at,
        capture_stop,
    } = job;
    let audio_secs = audio.duration_secs();

    if dsp::is_digital_silence(&audio.samples) {
        return Err("Aucun signal micro. Vérifiez l'autorisation Micro dans Réglages Système › \
                    Confidentialité et sécurité."
            .into());
    }

    let pre_start = Instant::now();
    let mut mono16k = Zeroizing::new(dsp::resample(&audio.samples, audio.sample_rate, WHISPER_SAMPLE_RATE));
    drop(audio);
    let Some(span) = dsp::detect_speech(&mono16k, WHISPER_SAMPLE_RATE) else {
        return Ok(None);
    };
    let speech = &mut mono16k[span.range.clone()];
    dsp::normalize_quiet(speech);
    let preprocess = pre_start.elapsed();

    // Dernière trace avant l'inférence : si la transcription se bloque, elle
    // dit si l'audio est arrivé jusqu'ici et dans quel état. Durées seulement.
    tracing::info!(audio_s = audio_secs, voiced_s = span.voiced_secs, "transcription lancée");

    let stt_start = Instant::now();
    let raw = transcriber.transcribe(speech).map_err(|e| e.to_string())?;
    let transcription = stt_start.elapsed();
    drop(mono16k);

    if raw.is_empty() {
        return Ok(None);
    }
    Ok(Some(Transcribed {
        raw,
        audio_secs,
        voiced_secs: span.voiced_secs,
        capture_stop,
        preprocess,
        transcription,
        released_at,
    }))
}
