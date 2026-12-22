//! Ce que les tests partagent.

/// Un dossier vide, propre à ce test.
pub fn temp_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Un dossier de configuration de zsh sans réglage, le même pour tous les tests. Son `.zshrc` vide évite
/// l'assistant que zsh ouvre à qui n'en a pas.
pub fn zsh_dir() -> &'static std::path::Path {
    static DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join("willy-test-zsh");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".zshrc"), "").unwrap();
        dir
    })
}
