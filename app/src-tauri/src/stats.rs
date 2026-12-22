//! Statistiques locales : ce que Plume a fait pour l'utilisateur, jour par jour.
//!
//! Seulement des **compteurs** : nombre de dictées, de mots, secondes parlées,
//! latence cumulée, collages réussis, reformulations vérifiées et écartées.
//! Jamais un mot du texte, jamais un extrait, jamais le nom d'une application.
//! Le fichier `stats.json` reste sur la machine et se remet à zéro depuis
//! l'interface.
//!
//! Le chiffre mis en avant est le **temps gagné** : le temps qu'aurait pris la
//! frappe des mêmes mots au clavier, moins le temps passé à parler et à
//! attendre la transcription. C'est une estimation, et l'interface le dit.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const STATS_FILE: &str = "stats.json";

/// Vitesse de frappe de référence, en mots par minute. 40 mots/min est l'ordre
/// de grandeur courant d'une frappe au clavier pour un adulte : un chiffre
/// prudent, qui ne gonfle pas le temps gagné.
pub const TYPING_WPM: f64 = 40.0;

/// Nombre de jours du graphique, aujourd'hui compris.
pub const RECENT_DAYS: usize = 7;

/// Date civile locale. Le calcul de dates est fait ici, sans dépendance :
/// il ne sert qu'à nommer les jours et à reculer d'un jour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    year: i32,
    month: u32,
    day: u32,
}

impl Day {
    pub fn new(year: i32, month: u32, day: u32) -> Self {
        Self { year, month, day }
    }

    /// Aujourd'hui, dans le fuseau de la machine : une dictée faite à 23 h 50
    /// compte pour ce soir, pas pour le lendemain en temps universel.
    #[cfg(unix)]
    pub fn today() -> Self {
        // SAFETY : `localtime_r` est la variante réentrante, elle écrit dans
        // notre propre `tm` ; un `tm` à zéro est une valeur valide.
        unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut tm: libc::tm = std::mem::zeroed();
            if libc::localtime_r(&now, &mut tm).is_null() {
                return Self::from_days(now.div_euclid(86_400));
            }
            Self::new(tm.tm_year + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32)
        }
    }

    #[cfg(not(unix))]
    pub fn today() -> Self {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        Self::from_days(secs.div_euclid(86_400))
    }

    /// Clé du fichier : `AAAA-MM-JJ`, triée dans l'ordre chronologique.
    pub fn key(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn parse(key: &str) -> Option<Self> {
        let mut parts = key.splitn(3, '-');
        let year = parts.next()?.parse().ok()?;
        let month = parts.next()?.parse().ok()?;
        let day = parts.next()?.parse().ok()?;
        let d = Self::new(year, month, day);
        (Self::from_days(d.to_days()) == d).then_some(d)
    }

    /// Jours depuis le 1er janvier 1970 (algorithme de H. Hinnant).
    fn to_days(self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Self { year, month, day }
    }

    pub fn minus_days(self, n: i64) -> Self {
        Self::from_days(self.to_days() - n)
    }
}

/// Une dictée, réduite à ce qui se compte.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub words: u64,
    /// Durée enregistrée : le temps que l'utilisateur a passé à parler.
    pub speech_secs: f64,
    /// Du relâchement de la touche au texte prêt.
    pub latency_ms: u64,
    pub pasted: bool,
    /// `Some(true)` reformulation vérifiée et retenue, `Some(false)` écartée
    /// par la vérification de fidélité, `None` pas de reformulation.
    pub reformulation_kept: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DayStats {
    pub dictations: u32,
    pub words: u64,
    pub speech_secs: f64,
    pub latency_ms: u64,
    pub pasted: u32,
    pub fidelity_checked: u32,
    pub fidelity_rejected: u32,
}

impl DayStats {
    fn record(&mut self, s: &Sample) {
        self.dictations += 1;
        self.words += s.words;
        self.speech_secs += s.speech_secs.max(0.0);
        self.latency_ms += s.latency_ms;
        self.pasted += u32::from(s.pasted);
        if let Some(kept) = s.reformulation_kept {
            self.fidelity_checked += 1;
            self.fidelity_rejected += u32::from(!kept);
        }
    }

    fn add(&mut self, o: &DayStats) {
        self.dictations += o.dictations;
        self.words += o.words;
        self.speech_secs += o.speech_secs;
        self.latency_ms += o.latency_ms;
        self.pasted += o.pasted;
        self.fidelity_checked += o.fidelity_checked;
        self.fidelity_rejected += o.fidelity_rejected;
    }
}

/// Cumul sur une période, prêt à afficher.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Totals {
    pub dictations: u32,
    pub words: u64,
    pub speech_secs: f64,
    /// Temps de frappe évité, moins le temps passé à parler et à attendre.
    /// Jamais négatif : quelques dictées très courtes ne « coûtent » rien.
    pub saved_secs: f64,
    /// 0 s'il n'y a eu aucune dictée.
    pub avg_latency_ms: u64,
    pub pasted: u32,
    pub fidelity_checked: u32,
    pub fidelity_rejected: u32,
}

impl From<&DayStats> for Totals {
    fn from(d: &DayStats) -> Self {
        let typing_secs = d.words as f64 / TYPING_WPM * 60.0;
        let spent_secs = d.speech_secs + d.latency_ms as f64 / 1000.0;
        Self {
            dictations: d.dictations,
            words: d.words,
            speech_secs: d.speech_secs,
            saved_secs: (typing_secs - spent_secs).max(0.0),
            avg_latency_ms: d.latency_ms.checked_div(u64::from(d.dictations)).unwrap_or(0),
            pasted: d.pasted,
            fidelity_checked: d.fidelity_checked,
            fidelity_rejected: d.fidelity_rejected,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayPoint {
    /// `AAAA-MM-JJ`.
    pub date: String,
    pub words: u64,
    pub dictations: u32,
}

/// Ce que l'interface affiche.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    pub today: Totals,
    /// Les sept derniers jours, aujourd'hui compris.
    pub week: Totals,
    pub all_time: Totals,
    /// Du plus ancien au plus récent ; les jours sans dictée valent 0.
    pub recent: Vec<DayPoint>,
    /// Jours consécutifs avec au moins une dictée, jusqu'à aujourd'hui. Un
    /// jour sans dictée *aujourd'hui* ne casse pas la série avant le soir.
    pub streak_days: u32,
    /// Premier jour enregistré, `None` si rien n'a encore été dicté.
    pub since: Option<String>,
    pub typing_wpm: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatsBook {
    /// Clé `AAAA-MM-JJ`, triée par date.
    pub days: BTreeMap<String, DayStats>,
}

impl StatsBook {
    pub fn record(&mut self, day: Day, sample: &Sample) {
        self.days.entry(day.key()).or_default().record(sample);
    }

    fn day(&self, day: Day) -> DayStats {
        self.days.get(&day.key()).cloned().unwrap_or_default()
    }

    pub fn summary(&self, today: Day) -> Summary {
        let recent_days: Vec<Day> = (0..RECENT_DAYS as i64).rev().map(|n| today.minus_days(n)).collect();

        let mut week = DayStats::default();
        let recent = recent_days
            .iter()
            .map(|&d| {
                let s = self.day(d);
                week.add(&s);
                DayPoint { date: d.key(), words: s.words, dictations: s.dictations }
            })
            .collect();

        let mut all_time = DayStats::default();
        for s in self.days.values() {
            all_time.add(s);
        }

        let active = |d: Day| self.days.get(&d.key()).is_some_and(|s| s.dictations > 0);
        let mut cursor = if active(today) { today } else { today.minus_days(1) };
        let mut streak_days = 0;
        while active(cursor) {
            streak_days += 1;
            cursor = cursor.minus_days(1);
        }

        Summary {
            today: Totals::from(&self.day(today)),
            week: Totals::from(&week),
            all_time: Totals::from(&all_time),
            recent,
            streak_days,
            since: self
                .days
                .iter()
                .find(|(_, s)| s.dictations > 0)
                .map(|(k, _)| k.clone()),
            typing_wpm: TYPING_WPM,
        }
    }

    /// Charge `stats.json`. Un fichier illisible est mis de côté en
    /// `stats.json.bad` plutôt qu'écrasé : on repart de zéro sans rien
    /// détruire, et le second élément dit ce qui s'est passé.
    pub fn load(dir: &Path) -> (Self, Option<String>) {
        let path = dir.join(STATS_FILE);
        let raw = match fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => return (Self::default(), Some(format!("statistiques illisibles : {e}"))),
        };
        match serde_json::from_str::<Self>(&raw) {
            Ok(mut book) => {
                // Une clé qui n'est pas une date ne compterait nulle part.
                book.days.retain(|k, _| Day::parse(k).is_some());
                (book, None)
            }
            Err(e) => {
                let _ = fs::rename(&path, path.with_extension("json.bad"));
                (Self::default(), Some(format!("statistiques invalides, mises de côté : {e}")))
            }
        }
    }

    /// Écriture atomique : un arrêt brutal laisse l'ancien fichier, jamais un
    /// fichier à moitié écrit.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let path = dir.join(STATS_FILE);
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(words: u64, speech_secs: f64, latency_ms: u64) -> Sample {
        Sample { words, speech_secs, latency_ms, pasted: true, reformulation_kept: None }
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("dictee-stats-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn day_arithmetic_crosses_months_years_and_leap_days() {
        assert_eq!(Day::new(2026, 3, 1).minus_days(1), Day::new(2026, 2, 28));
        assert_eq!(Day::new(2024, 3, 1).minus_days(1), Day::new(2024, 2, 29));
        assert_eq!(Day::new(2027, 1, 1).minus_days(1), Day::new(2026, 12, 31));
        assert_eq!(Day::new(1970, 1, 1).to_days(), 0);
        assert_eq!(Day::new(2026, 12, 22).key(), "2026-12-22");
    }

    #[test]
    fn parse_rejects_impossible_dates() {
        assert_eq!(Day::parse("2026-12-22"), Some(Day::new(2026, 12, 22)));
        assert_eq!(Day::parse("2026-02-30"), None);
        assert_eq!(Day::parse("hier"), None);
    }

    #[test]
    fn today_is_a_plausible_date() {
        let today = Day::today();
        assert!(today.year >= 2024 && (1..=12).contains(&today.month) && (1..=31).contains(&today.day));
    }

    #[test]
    fn saved_time_counts_typing_minus_speaking_and_waiting() {
        let mut book = StatsBook::default();
        let today = Day::new(2026, 12, 22);
        // 120 mots = 3 min de frappe à 40 mots/min ; 50 s de parole + 10 s d'attente.
        book.record(today, &sample(120, 50.0, 10_000));
        let s = book.summary(today);
        assert_eq!(s.today.words, 120);
        assert!((s.today.saved_secs - 120.0).abs() < 1e-9, "{}", s.today.saved_secs);
        assert_eq!(s.today.avg_latency_ms, 10_000);
    }

    #[test]
    fn saved_time_is_never_negative() {
        let mut book = StatsBook::default();
        let today = Day::new(2026, 12, 22);
        book.record(today, &sample(1, 30.0, 500));
        assert_eq!(book.summary(today).today.saved_secs, 0.0);
    }

    #[test]
    fn empty_book_reports_zeros_and_seven_empty_days() {
        let s = StatsBook::default().summary(Day::new(2026, 12, 22));
        assert_eq!(s.today, Totals::default());
        assert_eq!(s.recent.len(), RECENT_DAYS);
        assert_eq!(s.recent.first().map(|p| p.date.as_str()), Some("2026-12-16"));
        assert_eq!(s.recent.last().map(|p| p.date.as_str()), Some("2026-12-22"));
        assert_eq!(s.streak_days, 0);
        assert_eq!(s.since, None);
    }

    #[test]
    fn week_excludes_older_days_but_all_time_keeps_them() {
        let mut book = StatsBook::default();
        let today = Day::new(2026, 12, 22);
        book.record(today, &sample(10, 1.0, 100));
        book.record(today.minus_days(6), &sample(20, 1.0, 100));
        book.record(today.minus_days(7), &sample(40, 1.0, 100));
        let s = book.summary(today);
        assert_eq!(s.week.words, 30);
        assert_eq!(s.all_time.words, 70);
        assert_eq!(s.since.as_deref(), Some("2026-12-15"));
    }

    #[test]
    fn streak_survives_a_quiet_morning_and_breaks_on_a_gap() {
        let mut book = StatsBook::default();
        let today = Day::new(2026, 12, 22);
        for n in 1..=3 {
            book.record(today.minus_days(n), &sample(5, 1.0, 100));
        }
        book.record(today.minus_days(5), &sample(5, 1.0, 100));
        assert_eq!(book.summary(today).streak_days, 3, "rien encore aujourd'hui");
        book.record(today, &sample(5, 1.0, 100));
        assert_eq!(book.summary(today).streak_days, 4);
    }

    #[test]
    fn fidelity_rejections_are_counted_apart() {
        let mut book = StatsBook::default();
        let today = Day::new(2026, 12, 22);
        for kept in [Some(true), Some(false), None] {
            book.record(today, &Sample { reformulation_kept: kept, ..sample(5, 1.0, 100) });
        }
        let t = book.summary(today).today;
        assert_eq!((t.dictations, t.fidelity_checked, t.fidelity_rejected), (3, 2, 1));
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = temp_dir("roundtrip");
        let mut book = StatsBook::default();
        book.record(Day::new(2026, 12, 22), &sample(12, 4.5, 600));
        book.save(&dir).expect("écriture");
        let (loaded, warning) = StatsBook::load(&dir);
        assert_eq!(warning, None);
        assert_eq!(loaded, book);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_file_is_set_aside_not_overwritten() {
        let dir = temp_dir("corrupt");
        fs::create_dir_all(&dir).expect("dossier");
        fs::write(dir.join(STATS_FILE), "{ pas du json").expect("écriture");
        let (book, warning) = StatsBook::load(&dir);
        assert_eq!(book, StatsBook::default());
        assert!(warning.is_some());
        assert!(dir.join("stats.json.bad").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_is_a_fresh_start_without_warning() {
        let (book, warning) = StatsBook::load(&temp_dir("missing"));
        assert_eq!((book, warning), (StatsBook::default(), None));
    }

    #[test]
    fn the_file_holds_counters_only() {
        let mut book = StatsBook::default();
        book.record(Day::new(2026, 12, 22), &sample(3, 1.0, 100));
        let json = serde_json::to_string(&book).expect("sérialisation");
        for field in ["text", "raw", "profile", "app"] {
            assert!(!json.contains(field), "champ inattendu : {field}");
        }
    }
}
