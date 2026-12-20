//! Ce que Willy propose au modèle : le navigateur trouvé sur le poste, la définition des outils
//! `browser_*`, et les adresses (complétées, et reconnues comme locales ou non).

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Le navigateur à lancer : `WILLY_BROWSER` s'il est donné, sinon le premier trouvé.
pub fn executable() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("WILLY_BROWSER").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(path);
    }
    candidates().into_iter().find(|p| p.is_file())
}

/// Un navigateur est installé : les outils `browser_*` sont proposés au modèle. Cherché une fois.
pub fn available() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| executable().is_some())
}

#[cfg(target_os = "macos")]
fn candidates() -> Vec<PathBuf> {
    let apps = ["Google Chrome", "Microsoft Edge", "Brave Browser", "Chromium"];
    let roots = [Some(PathBuf::from("/Applications")), crate::tools::home_dir().map(|h| h.join("Applications"))];
    roots.into_iter().flatten().flat_map(|root| apps.map(|app| root.join(format!("{app}.app/Contents/MacOS/{app}")))).collect()
}

#[cfg(windows)]
fn candidates() -> Vec<PathBuf> {
    let apps = [r"Google\Chrome\Application\chrome.exe", r"Microsoft\Edge\Application\msedge.exe", r"BraveSoftware\Brave-Browser\Application\brave.exe"];
    ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"]
        .iter()
        .filter_map(std::env::var_os)
        .flat_map(|root| apps.map(|app| PathBuf::from(&root).join(app)))
        .collect()
}

#[cfg(not(any(target_os = "macos", windows)))]
fn candidates() -> Vec<PathBuf> {
    let names = ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "brave-browser"];
    // Le PATH du shell de l'utilisateur : celui d'une app lancée du bureau est minimal.
    let dirs: Vec<PathBuf> = std::env::split_paths(&crate::agents::user_path()).collect();
    names.iter().flat_map(|name| dirs.iter().map(move |dir| dir.join(name))).collect()
}

/// Définition des outils du navigateur.
pub fn specs() -> Vec<Value> {
    let spec = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({ "type": "function", "function": { "name": name, "description": description,
            "parameters": { "type": "object", "properties": properties, "required": required } } })
    };
    let size = |what: &str| json!({ "type": "integer", "description": what });
    vec![
        spec(
            "browser_open",
            "Open a web page in Willy's built-in browser (no window, its own empty profile). Returns the page title, its \
             interactive elements with a number each, its visible text, and a screenshot. Use it to look at a site, a \
             local dev server (http://localhost:3000) or an HTML file of the project.",
            json!({
                "url": { "type": "string", "description": "Address to open, or the path of an HTML file in the project" },
                "width": size("Viewport width in pixels (default 1280; 390 for a phone)"),
                "height": size("Viewport height in pixels (default 800; 844 for a phone)"),
            }),
            &["url"],
        ),
        spec(
            "browser_click",
            "Click an element of the page open in the built-in browser. Returns the page after the click, like browser_open.",
            json!({ "target": { "type": "string", "description": "Number of the element in the last list, or its visible text, or a CSS selector" } }),
            &["target"],
        ),
        spec(
            "browser_type",
            "Type text into a field of the page open in the built-in browser (it replaces what the field holds; for a \
             select, it picks the option with that text). Returns the page afterwards, like browser_open.",
            json!({
                "target": { "type": "string", "description": "Number of the field in the last list, or its label, or a CSS selector" },
                "text": { "type": "string", "description": "Text to type" },
                "submit": { "type": "boolean", "description": "Press Enter after typing (submits a form)" },
            }),
            &["target", "text"],
        ),
        spec(
            "browser_look",
            "Look again at the page open in the built-in browser: its elements, its text and a new screenshot. Can resize \
             the viewport first (to check a phone layout), scroll, or capture the whole page.",
            json!({
                "full_page": { "type": "boolean", "description": "Capture the whole page height, not only the viewport" },
                "scroll": { "type": "string", "enum": ["down", "up", "top", "bottom"], "description": "Scroll before looking" },
                "width": size("New viewport width in pixels"),
                "height": size("New viewport height in pixels"),
            }),
            &[],
        ),
    ]
}

/// Un des outils du navigateur.
pub fn is_tool(name: &str) -> bool {
    matches!(name, "browser_open" | "browser_click" | "browser_type" | "browser_look")
}

/// L'adresse à ouvrir : telle quelle si elle a un schéma, un fichier du projet s'il existe, sinon
/// en http (« localhost:3000 »).
pub fn target_url(root: &Path, url: &str) -> String {
    let url = url.trim();
    if ["http://", "https://", "file://", "about:", "data:"].iter().any(|scheme| url.starts_with(scheme)) {
        return url.to_string();
    }
    let path = crate::tools::resolve(root, url);
    if path.is_file() {
        // Sous Windows le chemin commence par une lettre de lecteur : il lui faut sa barre.
        let path = path.to_string_lossy().replace('\\', "/").replace(' ', "%20");
        return format!("file://{}{path}", if path.starts_with('/') { "" } else { "/" });
    }
    format!("http://{url}")
}

/// Une page de ce poste (serveur de développement, fichier) : rien n'en sort, pas d'autorisation
/// à demander pour l'ouvrir ni pour y cliquer.
pub fn is_local(url: &str) -> bool {
    if url.starts_with("file://") || url.starts_with("about:") || url.starts_with("data:") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://")) else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    host == "localhost" || host == "127.0.0.1" || host == "::1" || host.ends_with(".localhost")
}
