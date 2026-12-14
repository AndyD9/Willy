//! Serveur local des cadres : sert, en lecture seule, le dossier `design/` du dossier de travail
//! de chaque session, sur 127.0.0.1 et derrière un jeton tiré au lancement (une page web ouverte
//! sur le poste ne peut pas deviner l'adresse). Les cadres y gardent leurs liens relatifs
//! (`styles.css`, images) ; l'interface les affiche, le navigateur intégré les photographie, et
//! l'utilisateur peut en ouvrir un dans son navigateur. Lancé au premier besoin, il vit avec l'app.

use super::DIR;
use crate::state::AppState;
use anyhow::Result;
use axum::extract::{Path as UrlPath, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Weak};
use tokio::sync::OnceCell;

#[derive(Default)]
pub struct Designs {
    /// `http://127.0.0.1:<port>/<jeton>`, une fois le serveur lancé.
    base: OnceCell<String>,
}

struct Served {
    token: String,
    state: Weak<AppState>,
}

impl Designs {
    /// Adresse de base des canevas ; le serveur est lancé au premier appel.
    pub async fn base(&self, state: &Arc<AppState>) -> Result<String> {
        self.base.get_or_try_init(|| start(Arc::downgrade(state))).await.cloned()
    }

    /// Adresse d'un cadre d'une session.
    pub async fn frame_url(&self, state: &Arc<AppState>, session_id: &str, canvas: &str, id: &str) -> Result<String> {
        Ok(format!("{}/{session_id}/{canvas}/{id}.html", self.base(state).await?))
    }
}

async fn start(state: Weak<AppState>) -> Result<String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let token = uuid::Uuid::new_v4().simple().to_string();
    let served = Arc::new(Served { token: token.clone(), state });
    let app = Router::new().route("/{token}/{session}/{*path}", get(serve_file)).with_state(served);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(format!("http://127.0.0.1:{port}/{token}"))
}

async fn serve_file(State(served): State<Arc<Served>>, UrlPath((token, session, path)): UrlPath<(String, String, String)>) -> Response {
    let not_found = || StatusCode::NOT_FOUND.into_response();
    if token != served.token {
        return not_found();
    }
    let Some(state) = served.state.upgrade() else { return not_found() };
    let Ok(root) = state.store.session_root(&session) else { return not_found() };
    let Some(file) = resolve(&root.join(DIR), &path) else { return not_found() };
    match tokio::fs::read(&file).await {
        // Pas de cache : un cadre se recharge à chaque modification.
        Ok(bytes) => ([(header::CONTENT_TYPE, mime(&file)), (header::CACHE_CONTROL, "no-store")], bytes).into_response(),
        Err(_) => not_found(),
    }
}

/// Le fichier demandé, s'il est bien dans le dossier des canevas (ni `..`, ni lien qui en sort).
pub(super) fn resolve(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel = Path::new(rel);
    if rel.as_os_str().is_empty() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let real = dir.join(rel).canonicalize().ok()?;
    (real.starts_with(dir.canonicalize().ok()?) && real.is_file()).then_some(real)
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        _ => "application/octet-stream",
    }
}
