//! Canevas de design : des cadres en HTML/CSS (un écran, un composant, une variante) que l'agent
//! pose sur un plan, comme des maquettes. Tout est dans le projet, versionné avec lui :
//!
//! ```text
//! design/<canevas>/canvas.json   position, taille et titre de chaque cadre
//! design/<canevas>/<cadre>.html  le cadre, une page HTML
//! design/<canevas>/styles.css    style commun aux cadres (couleurs, typo, composants)
//! ```
//!
//! L'interface affiche le canevas à côté du fil ; les cadres y sont servis par un petit serveur
//! local (`server.rs`), que le navigateur intégré photographie aussi (`canvas_look`).

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

mod server;
#[cfg(test)]
mod tests;

pub use server::Designs;

/// Dossier des canevas dans le projet.
pub const DIR: &str = "design";
const LAYOUT: &str = "canvas.json";
const DEFAULT_CANVAS: &str = "main";
/// Écart entre deux cadres posés côte à côte.
const GAP: i64 = 80;
/// Taille d'un nouveau cadre sans taille donnée : un écran de bureau.
const DEFAULT_SIZE: (u32, u32) = (1280, 800);
const WIDTH: std::ops::RangeInclusive<u32> = 120..=4000;
const HEIGHT: std::ops::RangeInclusive<u32> = 120..=8000;
/// Bornes de position : de quoi poser des centaines de cadres, pas plus.
const POSITION: std::ops::RangeInclusive<i64> = -100_000..=100_000;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Frame {
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub x: i64,
    pub y: i64,
    pub width: u32,
    pub height: u32,
}

#[derive(Serialize, Deserialize, Default, Debug)]
struct Layout {
    #[serde(default)]
    frames: Vec<Frame>,
}

/// Un cadre pour l'interface, avec la version de son fichier (pour le recharger quand il change).
#[derive(Serialize, Debug)]
pub struct FrameView {
    #[serde(flatten)]
    pub frame: Frame,
    pub version: u64,
}

#[derive(Serialize, Debug)]
pub struct CanvasView {
    pub name: String,
    pub frames: Vec<FrameView>,
    /// Pourquoi ses cadres ne se montrent pas : son `canvas.json` est illisible.
    pub error: Option<String>,
}

fn canvas_dir(root: &Path, canvas: &str) -> PathBuf {
    root.join(DIR).join(canvas)
}

/// Le fichier d'un cadre.
pub fn frame_path(root: &Path, canvas: &str, id: &str) -> PathBuf {
    canvas_dir(root, canvas).join(format!("{id}.html"))
}

/// Le canevas et le cadre nommés dans les arguments d'un outil.
fn names(args: &Value) -> Result<(String, String)> {
    let canvas = crate::tools::slug(args["canvas"].as_str(), DEFAULT_CANVAS);
    let id = args["id"].as_str().filter(|s| !s.trim().is_empty()).ok_or_else(|| anyhow!("argument manquant : id"))?;
    Ok((canvas, crate::tools::slug(Some(id), "frame")))
}

fn read_layout(root: &Path, canvas: &str) -> Result<Layout> {
    let path = canvas_dir(root, canvas).join(LAYOUT);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).with_context(|| format!("{DIR}/{canvas}/{LAYOUT} n'est pas valide")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Layout::default()),
        Err(e) => Err(e).with_context(|| format!("impossible de lire {DIR}/{canvas}/{LAYOUT}")),
    }
}

fn write_layout(root: &Path, canvas: &str, layout: &Layout) -> Result<()> {
    crate::json_file::write(&canvas_dir(root, canvas).join(LAYOUT), layout)
}

/// Le cadre nommé dans les arguments d'un outil, avec son canevas.
pub fn frame_of(root: &Path, args: &Value) -> Result<(String, Frame)> {
    let (canvas, id) = names(args)?;
    let frame = read_layout(root, &canvas)?.frames.into_iter().find(|f| f.id == id);
    Ok((canvas.clone(), frame.ok_or_else(|| anyhow!("aucun cadre « {id} » dans le canevas « {canvas} »"))?))
}

/// Les fichiers qu'un appel à `canvas_frame` ou `canvas_remove` va écrire : l'état d'avant en est
/// gardé pour un retour en arrière.
pub fn touched(root: &Path, args: &Value) -> Result<Vec<PathBuf>> {
    let (canvas, id) = names(args)?;
    Ok(vec![canvas_dir(root, &canvas).join(LAYOUT), frame_path(root, &canvas, &id)])
}

/// Une page complète : telle quelle si c'en est une, sinon le fragment dans une page qui charge
/// le style commun du canevas.
fn page(html: &str, title: &str) -> String {
    let start = html.trim_start().get(..20).unwrap_or(html.trim_start()).to_ascii_lowercase();
    if start.starts_with("<!doctype") || start.starts_with("<html") {
        return html.to_string();
    }
    let title = title.replace('&', "&amp;").replace('<', "&lt;");
    format!(
        "<!DOCTYPE html>\n<html lang=\"fr\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{title}</title>\n\
         <link rel=\"stylesheet\" href=\"styles.css\">\n</head>\n<body>\n{}\n</body>\n</html>\n",
        html.trim()
    )
}

fn within<T: Ord + Copy>(v: T, range: &std::ops::RangeInclusive<T>) -> T {
    v.clamp(*range.start(), *range.end())
}

fn position(args: &Value, key: &str) -> Option<i64> {
    let v = &args[key];
    v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).map(|p| within(p, &POSITION))
}

/// `canvas_frame` : crée ou met à jour un cadre. Un nouveau cadre sans position se pose à
/// droite des autres.
pub fn put_frame(root: &Path, args: &Value) -> Result<(String, Frame)> {
    let (canvas, id) = names(args)?;
    let mut layout = read_layout(root, &canvas)?;
    let html = args["html"].as_str().filter(|h| !h.trim().is_empty());
    let at = layout.frames.iter().position(|f| f.id == id);
    let frame = match at {
        Some(i) => &mut layout.frames[i],
        None => {
            if html.is_none() && !frame_path(root, &canvas, &id).is_file() {
                bail!("le cadre « {id} » n'existe pas encore : donne son html pour le créer");
            }
            let x = layout.frames.iter().map(|f| f.x + i64::from(f.width) + GAP).max().unwrap_or(0);
            layout.frames.push(Frame { id: id.clone(), title: id.clone(), x, y: 0, width: DEFAULT_SIZE.0, height: DEFAULT_SIZE.1 });
            layout.frames.last_mut().unwrap()
        }
    };
    if let Some(title) = args["title"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
        frame.title = title.chars().take(80).collect();
    }
    frame.width = crate::tools::number_in(&args["width"], &WIDTH).unwrap_or(frame.width);
    frame.height = crate::tools::number_in(&args["height"], &HEIGHT).unwrap_or(frame.height);
    frame.x = position(args, "x").unwrap_or(frame.x);
    frame.y = position(args, "y").unwrap_or(frame.y);
    let frame = frame.clone();
    if let Some(html) = html {
        std::fs::create_dir_all(canvas_dir(root, &canvas))?;
        std::fs::write(frame_path(root, &canvas, &id), page(html, &frame.title))
            .with_context(|| format!("impossible d'écrire {DIR}/{canvas}/{id}.html"))?;
    }
    write_layout(root, &canvas, &layout)?;
    Ok((canvas, frame))
}

/// `canvas_remove` : retire un cadre du canevas et supprime son fichier.
pub fn remove_frame(root: &Path, args: &Value) -> Result<String> {
    let (canvas, id) = names(args)?;
    let mut layout = read_layout(root, &canvas)?;
    let before = layout.frames.len();
    layout.frames.retain(|f| f.id != id);
    if layout.frames.len() == before {
        bail!("aucun cadre « {id} » dans le canevas « {canvas} »");
    }
    write_layout(root, &canvas, &layout)?;
    std::fs::remove_file(frame_path(root, &canvas, &id)).ok();
    Ok(format!("Frame \"{id}\" removed from canvas \"{canvas}\"."))
}

/// Place d'un cadre que l'utilisateur a déplacé ou redimensionné dans l'interface.
#[derive(Deserialize, Debug)]
pub struct Placement {
    pub x: i64,
    pub y: i64,
    pub width: u32,
    pub height: u32,
}

pub fn place_frame(root: &Path, canvas: &str, id: &str, at: &Placement) -> Result<()> {
    let canvas = crate::tools::slug(Some(canvas), DEFAULT_CANVAS);
    let mut layout = read_layout(root, &canvas)?;
    let frame = layout.frames.iter_mut().find(|f| f.id == id).ok_or_else(|| anyhow!("aucun cadre « {id} »"))?;
    frame.x = within(at.x, &POSITION);
    frame.y = within(at.y, &POSITION);
    frame.width = within(at.width, &WIDTH);
    frame.height = within(at.height, &HEIGHT);
    write_layout(root, &canvas, &layout)
}

/// Taille maximale d'une page retouchée à la main.
const SAVED_MAX: usize = 2 * 1024 * 1024;

/// L'utilisateur a retouché un cadre sur le canevas : la page modifiée remplace le fichier, s'il
/// est encore à la version `base` sur laquelle la retouche a commencé (sinon l'agent l'a changé
/// entre-temps, et l'enregistrer effacerait son travail). Renvoie la nouvelle version du fichier.
pub fn save_retouched(root: &Path, canvas: &str, id: &str, html: &str, base: u64) -> Result<u64> {
    let canvas = crate::tools::slug(Some(canvas), DEFAULT_CANVAS);
    if !read_layout(root, &canvas)?.frames.iter().any(|f| f.id == id) {
        bail!("aucun cadre « {id} » dans le canevas « {canvas} »");
    }
    if html.len() > SAVED_MAX {
        bail!("page retouchée trop grande ({} Ko)", html.len() / 1024);
    }
    if html.contains(server::INSPECT_ID) {
        bail!("la page retouchée contient encore le script de retouche");
    }
    let path = frame_path(root, &canvas, id);
    if version(&path) != base {
        bail!("le cadre « {id} » a changé entre-temps : la retouche repart de la nouvelle version");
    }
    std::fs::write(&path, html).with_context(|| format!("impossible d'écrire {DIR}/{canvas}/{id}.html"))?;
    Ok(version(&path))
}

/// Les canevas du projet, pour l'interface : ceux dont le dossier a un `canvas.json`.
pub fn list(root: &Path) -> Vec<CanvasView> {
    let Ok(entries) = std::fs::read_dir(root.join(DIR)) else { return vec![] };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().join(LAYOUT).is_file())
        .filter_map(|e| e.file_name().to_str().map(String::from))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let (layout, error) = match read_layout(root, &name) {
                Ok(layout) => (layout, None),
                Err(e) => (Layout::default(), Some(format!("{e:#}"))),
            };
            let frames = layout.frames.into_iter().map(|frame| FrameView { version: version(&frame_path(root, &name, &frame.id)), frame }).collect();
            CanvasView { name, frames, error }
        })
        .collect()
}

/// Date de modification du fichier (ms), 0 s'il manque.
fn version(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

/// Le chemin touche-t-il un canevas du projet (l'interface est alors prévenue) ?
pub fn is_design_path(root: &Path, path: &Path) -> bool {
    path.starts_with(root.join(DIR))
}

/// Ce que `canvas_frame` rend au modèle.
pub fn saved_text(canvas: &str, frame: &Frame, url: &str) -> String {
    format!(
        "Frame \"{}\" saved: {DIR}/{canvas}/{}.html, {}×{} at ({}, {}) on canvas \"{canvas}\". The user sees it in the canvas \
         panel next to the conversation, and can open it at {url}. Shared styles: {DIR}/{canvas}/styles.css. Check the \
         result with canvas_look.",
        frame.id, frame.id, frame.width, frame.height, frame.x, frame.y
    )
}

pub fn is_tool(name: &str) -> bool {
    matches!(name, "canvas_frame" | "canvas_look" | "canvas_remove")
}

/// Définition des outils du canevas ; `canvas_look` seulement s'il y a un navigateur à piloter.
pub fn specs(can_look: bool) -> Vec<Value> {
    use crate::tools::spec;
    // Le canevas et le cadre visés, communs aux trois outils, puis les paramètres propres à chacun.
    let props = |own: Value| {
        let mut all = json!({
            "canvas": {"type": "string", "description": "Canvas name, default 'main' (one canvas per project or topic)"},
            "id": {"type": "string", "description": "Frame id, short, e.g. 'login' or 'home-mobile'"}
        });
        if let (Some(all), Value::Object(own)) = (all.as_object_mut(), own) {
            all.extend(own);
        }
        json!({"type": "object", "properties": all, "required": ["id"]})
    };
    let mut v = vec![
        spec(
            "canvas_frame",
            "Create or update a design frame (a screen, a component, a variant) on a canvas shown to the user next to the \
             conversation, like a mockup. Frames are HTML/CSS files in design/<canvas>/ of the project. Put the shared look \
             (colors, fonts, spacing, components) in design/<canvas>/styles.css with write_file, and keep each frame's HTML \
             to its content. Use this for any design, mockup or UI exploration the user asks for; show variants side by side \
             as separate frames. To change part of a frame, edit_file its .html file.",
            props(json!({
                "title": {"type": "string", "description": "Label shown above the frame"},
                "html": {"type": "string", "description": "The frame's HTML: a body fragment (wrapped in a page that loads styles.css) or a full page. Omit to only move or resize."},
                "width": {"type": "integer", "description": "Frame width in px: 390 for a phone, 1440 for a desktop screen, smaller for a component. Default 1280."},
                "height": {"type": "integer", "description": "Frame height in px, e.g. 844 for a phone, 900 for a desktop. Default 800."},
                "x": {"type": "integer", "description": "Position on the canvas; a new frame without it goes to the right of the others"},
                "y": {"type": "integer"}
            })),
        ),
        spec(
            "canvas_remove",
            "Remove a frame from a canvas and delete its file.",
            props(json!({})),
        ),
    ];
    if can_look {
        v.push(spec(
            "canvas_look",
            "Look at a design frame as it renders, at its size: returns its screenshot and its content as text.",
            props(json!({})),
        ));
    }
    v
}
