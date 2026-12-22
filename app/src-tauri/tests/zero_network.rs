//! « Zéro réseau » : la promesse vérifiée à chaque `cargo test`, donc en CI.
//!
//! Plume affirme ne contenir aucun code réseau. Ces tests en font une propriété
//! du dépôt plutôt qu'une phrase du README : une dépendance, une permission ou
//! une ligne de code qui ouvrirait la porte au réseau fait échouer la CI.
//!
//! Ils sont statiques (sources, configuration, arbre de dépendances compilé).
//! La preuve à l'exécution, sur le binaire et l'app lancée, est dans
//! `scripts/check-no-network.sh`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Crates dont la seule raison d'être est de parler au réseau. `http` et `url`
/// n'en font pas partie : ce sont des types, que Tauri utilise pour son
/// protocole interne `ipc://`, sans aucune socket.
const NETWORK_CRATES: &[&str] = &[
    "reqwest",
    "hyper",
    "hyper-util",
    "h2",
    "h3",
    "quinn",
    "ureq",
    "curl",
    "isahc",
    "attohttpc",
    "surf",
    "socket2",
    "mio",
    "tungstenite",
    "tokio-tungstenite",
    "rustls",
    "native-tls",
    "openssl",
    "trust-dns-resolver",
    "hickory-resolver",
    "tauri-plugin-http",
    "tauri-plugin-websocket",
    "tauri-plugin-updater",
    "tauri-plugin-upload",
];

/// Sources Rust de l'app (`src/`), récursivement.
fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("lecture de src/") {
        let path = entry.expect("entrée de dossier").path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_network_api_in_the_sources() {
    // Écrits en morceaux pour que ce fichier ne se dénonce pas lui-même s'il
    // venait à être déplacé dans `src/`.
    let forbidden = [
        ["std::", "net"].concat(),
        ["Tcp", "Stream"].concat(),
        ["Tcp", "Listener"].concat(),
        ["Udp", "Socket"].concat(),
        ["NSURL", "Session"].concat(),
        ["NSURL", "Connection"].concat(),
        ["CFSocket", ""].concat(),
        ["reqwest", "::"].concat(),
        ["hyper", "::"].concat(),
        ["ureq", "::"].concat(),
    ];
    let mut files = Vec::new();
    rust_sources(&crate_dir().join("src"), &mut files);
    assert!(files.len() > 10, "sources introuvables : {files:?}");
    for file in files {
        let code = fs::read_to_string(&file).expect("lecture d'une source");
        for needle in &forbidden {
            assert!(!code.contains(needle.as_str()), "{} utilise {needle}", file.display());
        }
    }
}

#[test]
fn no_network_crate_among_direct_dependencies() {
    let manifest = fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    for line in manifest.lines().map(str::trim) {
        let name = line.split(['=', ' ']).next().unwrap_or("");
        assert!(!NETWORK_CRATES.contains(&name), "dépendance réseau dans Cargo.toml : {line}");
    }
}

/// Le test le plus fort : l'arbre de ce qui est **réellement compilé** pour la
/// machine. `Cargo.lock` liste aussi des crates réservées à d'autres systèmes
/// (Tauri tire `reqwest` sur certaines cibles) : seule la vue compilée compte.
#[test]
fn no_network_crate_is_compiled() {
    let output = Command::new(env!("CARGO"))
        .args(["tree", "-e", "normal", "--prefix", "none", "--offline"])
        .current_dir(crate_dir())
        .output()
        .expect("cargo tree");
    assert!(
        output.status.success(),
        "cargo tree a échoué : {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let tree = String::from_utf8_lossy(&output.stdout);
    assert!(tree.lines().count() > 50, "arbre de dépendances suspect");
    for line in tree.lines() {
        let name = line.split_whitespace().next().unwrap_or("");
        assert!(!NETWORK_CRATES.contains(&name), "crate réseau compilée : {line}");
    }
    // tokio est là pour Tauri ; sa fonctionnalité `net` (sockets) ne doit pas l'être.
    let features = Command::new(env!("CARGO"))
        .args(["tree", "-e", "features", "-i", "tokio", "--offline"])
        .current_dir(crate_dir())
        .output()
        .expect("cargo tree tokio");
    let features = String::from_utf8_lossy(&features.stdout);
    assert!(!features.contains("tokio feature \"net\""), "tokio compilé avec `net`");
}

fn tauri_conf() -> serde_json::Value {
    let raw = fs::read_to_string(crate_dir().join("tauri.conf.json")).expect("tauri.conf.json");
    serde_json::from_str(&raw).expect("tauri.conf.json valide")
}

/// L'interface ne peut charger ni appeler aucune origine externe : la CSP ne
/// laisse que l'app elle-même et le canal IPC de Tauri.
#[test]
fn content_security_policy_allows_no_external_origin() {
    let conf = tauri_conf();
    let csp = conf["app"]["security"]["csp"].as_str().expect("CSP définie, sous forme de chaîne");

    for directive in csp.split(';').map(str::trim).filter(|d| !d.is_empty()) {
        let mut parts = directive.split_whitespace();
        let name = parts.next().unwrap_or("");
        for source in parts {
            let allowed = matches!(source, "'self'" | "'none'" | "'unsafe-inline'" | "data:" | "ipc:")
                || source == "http://ipc.localhost";
            assert!(allowed, "source externe autorisée dans « {name} » : {source}");
        }
    }
    assert!(csp.contains("default-src 'self'"), "default-src doit se limiter à 'self'");
    assert!(csp.contains("connect-src ipc: http://ipc.localhost"), "connect-src doit se limiter à l'IPC");
}

/// Les fenêtres n'ont que les permissions des évènements internes : pas de
/// plugin HTTP, WebSocket, shell ou ouverture d'URL.
#[test]
fn capabilities_grant_no_network_permission() {
    let dir = crate_dir().join("capabilities");
    for entry in fs::read_dir(&dir).expect("capabilities/") {
        let path = entry.expect("entrée").path();
        let raw = fs::read_to_string(&path).expect("capability");
        let cap: serde_json::Value = serde_json::from_str(&raw).expect("capability valide");
        for permission in cap["permissions"].as_array().expect("liste de permissions") {
            let id = permission.as_str().or_else(|| permission["identifier"].as_str()).unwrap_or("");
            assert!(id.starts_with("core:"), "{} : permission non interne : {id}", path.display());
        }
    }
}

/// Le site de développement (`devUrl`) est le seul `http://` toléré, et il
/// doit rester local : en production, l'interface est embarquée dans le binaire.
#[test]
fn frontend_is_embedded_and_dev_server_is_local() {
    let conf = tauri_conf();
    let dist = conf["build"]["frontendDist"].as_str().expect("frontendDist");
    assert!(!dist.contains("://"), "l'interface doit être embarquée, pas servie : {dist}");
    if let Some(dev) = conf["build"]["devUrl"].as_str() {
        assert!(dev.starts_with("http://localhost:"), "devUrl non local : {dev}");
    }
}
