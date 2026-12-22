use std::process::Command;

fn main() {
    link_clang_runtime();
    tauri_build::build()
}

/// Lie `libclang_rt.osx.a`, la bibliothèque d'exécution de clang.
///
/// Le backend Metal de whisper.cpp teste la version de macOS avec
/// `@available(...)`. Quand la cible minimale est plus ancienne que la version
/// testée (`tauri build` impose 13.0, voir `minimumSystemVersion`), clang
/// compile ces tests en appels à `__isPlatformVersionAtLeast`. rustc lie avec
/// `-nodefaultlibs`, donc sans la bibliothèque de clang qui fournit ce symbole.
///
/// La bibliothèque standard de Rust en fournit une copie, mais en release le
/// LTO (`lto = "thin"`) l'élimine : aucun code Rust ne l'appelle, et l'appel
/// vient d'un objet natif que le LTO ne voit pas. Résultat :
///
///     Undefined symbols for architecture arm64: "___isPlatformVersionAtLeast"
///
/// Lier l'archive de clang règle le problème quel que soit le profil. C'est une
/// archive statique : l'éditeur de liens n'en extrait que ce qui manque.
fn link_clang_runtime() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let Ok(out) = Command::new("cc").arg("-print-runtime-dir").output() else {
        println!("cargo:warning=clang introuvable : libclang_rt.osx.a non liée");
        return;
    };
    let dir = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let lib = std::path::Path::new(&dir).join("libclang_rt.osx.a");
    if lib.exists() {
        println!("cargo:rustc-link-arg={}", lib.display());
    } else {
        println!("cargo:warning=libclang_rt.osx.a absente de {dir}");
    }
}
