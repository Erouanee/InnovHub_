//! Historique des dictées, conservé d'une session à l'autre.
//!
//! C'est la seule donnée dictée que Plume écrit sur disque, et elle est traitée
//! comme telle :
//!
//! - désactivable (`keep_history`) ; la désactivation **efface** le fichier ;
//! - effaçable d'un bouton ;
//! - limitée aux [`HISTORY_MAX`] dernières dictées ;
//! - lisible par le seul compte de l'utilisateur (`chmod 600`) ;
//! - jamais synchronisée, jamais envoyée : il n'y a pas de code réseau.
//!
//! Chaque dictée est gardée telle que l'interface la reçoit (texte final,
//! nettoyé et brut, mesures), pour que les trois vues marchent encore au
//! lancement suivant. Elle est stockée en JSON générique : un historique écrit
//! par une version précédente reste lisible même si `DictationResult` évolue.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const HISTORY_FILE: &str = "history.json";

/// Assez pour retrouver la dictée d'hier, pas assez pour devenir une archive.
pub const HISTORY_MAX: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Croissant, jamais réutilisé dans un même fichier.
    pub id: u64,
    /// Horodatage en millisecondes depuis 1970 (UTC).
    pub at_ms: u64,
    /// La dictée, au format de l'évènement `dictation-result`.
    pub result: serde_json::Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryBook {
    /// Du plus récent au plus ancien.
    pub entries: Vec<Entry>,
}

impl HistoryBook {
    /// Ajoute une dictée en tête et retire les plus anciennes au-delà de la limite.
    pub fn push(&mut self, result: serde_json::Value, at_ms: u64) -> &Entry {
        let id = self.entries.iter().map(|e| e.id).max().map_or(1, |m| m + 1);
        self.entries.insert(0, Entry { id, at_ms, result });
        self.entries.truncate(HISTORY_MAX);
        &self.entries[0]
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Charge `history.json`. Un fichier illisible est mis de côté en
    /// `history.json.bad`, comme les statistiques : on repart vide sans rien
    /// détruire.
    pub fn load(dir: &Path) -> (Self, Option<String>) {
        let path = dir.join(HISTORY_FILE);
        let raw = match fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => return (Self::default(), Some(format!("historique illisible : {e}"))),
        };
        match serde_json::from_str::<Self>(&raw) {
            Ok(mut book) => {
                book.entries.truncate(HISTORY_MAX);
                (book, None)
            }
            Err(e) => {
                let _ = fs::rename(&path, path.with_extension("json.bad"));
                (Self::default(), Some(format!("historique invalide, mis de côté : {e}")))
            }
        }
    }

    /// Écriture atomique, fichier créé en `600` **avant** d'y écrire quoi que
    /// ce soit : le texte n'est jamais lisible par un autre compte, même un
    /// instant.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let path = dir.join(HISTORY_FILE);
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        let _ = fs::remove_file(&tmp);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp).map_err(|e| e.to_string())?;
        file.write_all(&json).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    /// Supprime le fichier. Absent, il n'y a rien à faire.
    pub fn delete_file(dir: &Path) -> Result<(), String> {
        match fs::remove_file(dir.join(HISTORY_FILE)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Maintenant, en millisecondes depuis 1970.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("dictee-history-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn newest_first_with_increasing_ids() {
        let mut book = HistoryBook::default();
        book.push(json!({"text": "un"}), 1);
        book.push(json!({"text": "deux"}), 2);
        assert_eq!(book.entries[0].result["text"], "deux");
        assert_eq!((book.entries[0].id, book.entries[1].id), (2, 1));
    }

    #[test]
    fn keeps_only_the_latest_entries() {
        let mut book = HistoryBook::default();
        for i in 0..HISTORY_MAX + 5 {
            book.push(json!({ "n": i }), i as u64);
        }
        assert_eq!(book.entries.len(), HISTORY_MAX);
        assert_eq!(book.entries[0].result["n"], HISTORY_MAX + 4);
    }

    #[test]
    fn ids_stay_unique_after_truncation() {
        let mut book = HistoryBook::default();
        for i in 0..HISTORY_MAX + 1 {
            book.push(json!({ "n": i }), 0);
        }
        let mut ids: Vec<u64> = book.entries.iter().map(|e| e.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), HISTORY_MAX);
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = temp_dir("roundtrip");
        let mut book = HistoryBook::default();
        book.push(json!({"text": "Bonjour", "word_count": 1}), 1_766_400_000_000);
        book.save(&dir).expect("écriture");
        assert_eq!(HistoryBook::load(&dir), (book, None));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn file_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("perms");
        let mut book = HistoryBook::default();
        book.push(json!({"text": "secret"}), 0);
        book.save(&dir).expect("écriture");
        let mode = fs::metadata(dir.join(HISTORY_FILE)).expect("métadonnées").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_file_is_set_aside() {
        let dir = temp_dir("corrupt");
        fs::create_dir_all(&dir).expect("dossier");
        fs::write(dir.join(HISTORY_FILE), "[[[").expect("écriture");
        let (book, warning) = HistoryBook::load(&dir);
        assert!(book.entries.is_empty() && warning.is_some());
        assert!(dir.join("history.json.bad").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_removes_the_file_and_tolerates_absence() {
        let dir = temp_dir("delete");
        HistoryBook::default().save(&dir).expect("écriture");
        HistoryBook::delete_file(&dir).expect("suppression");
        assert!(!dir.join(HISTORY_FILE).exists());
        HistoryBook::delete_file(&dir).expect("seconde suppression sans erreur");
        let _ = fs::remove_dir_all(&dir);
    }
}
