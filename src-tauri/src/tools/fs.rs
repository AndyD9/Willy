//! Outils de fichiers : chemins dans le projet, lecture, recherche, écriture et modification.

use super::*;

// ---------------- utilitaires ----------------

pub(super) fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

pub fn resolve(root: &Path, p: &str) -> PathBuf {
    let p = p.trim();
    let pb = if let Some(rest) = p.strip_prefix("~/") {
        home_dir().map(|h| h.join(rest)).unwrap_or_else(|| PathBuf::from(p))
    } else {
        PathBuf::from(p)
    };
    let joined = if pb.is_absolute() { pb } else { root.join(pb) };
    normalize(&joined)
}

pub(super) fn ensure_inside(root: &Path, p: &Path) -> Result<()> {
    if !p.starts_with(normalize(root)) {
        bail!("refus d'écrire hors du dossier du projet : {}", p.display());
    }
    Ok(())
}

/// Refuse les secrets de Willy, même à un outil qui lit sans demander.
fn ensure_not_secret(p: &Path) -> Result<()> {
    if crate::secrets::holds(p) {
        bail!("ce fichier garde les secrets de Willy : il ne se lit pas.");
    }
    Ok(())
}

pub fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().to_string()
}

pub(super) fn walker(root: &Path) -> ignore::Walk {
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
}

/// Une image, d'après son extension : `read_file` le dit au modèle au lieu d'échouer sur l'encodage.
fn is_image(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    // Celles que Willy sait montrer à un modèle, et celles qu'il ne sait que reconnaître.
    crate::images::mime_of(path).is_some() || matches!(ext.as_str(), "bmp" | "ico" | "tiff" | "heic" | "avif")
}

pub(super) async fn read_file(args: &Value, root: &Path) -> Result<String> {
    let path = resolve(root, str_arg(args, "path")?);
    ensure_not_secret(&path)?;
    if path.is_dir() {
        bail!("{} est un dossier : utilise list_dir", rel(root, &path));
    }
    if is_image(&path) {
        bail!(
            "{} est une image que tu ne peux pas voir (modèle sans lecture d'images, ou format autre que PNG, JPEG, GIF et \
             WebP). Ne cherche pas un autre moyen de l'afficher : décris ce que tu sais du rendu par le code ou le texte \
             de la page, ou demande à l'utilisateur de regarder.",
            rel(root, &path)
        );
    }
    let text = if crate::index::is_document(&path) {
        let p = path.clone();
        tokio::task::spawn_blocking(move || crate::index::extract_text(&p))
            .await?
            .map_err(|e| anyhow!("impossible de lire {} : {e:#}", rel(root, &path)))?
    } else {
        tokio::fs::read_to_string(&path).await.map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidData => anyhow!("{} n'est pas un fichier texte : read_file ne lit que du texte, des PDF et des DOCX", rel(root, &path)),
            _ => anyhow!("impossible de lire {} : {e}", rel(root, &path)),
        })?
    };
    Ok(numbered(&text, args))
}

/// Lignes numérotées d'un texte, de `offset` (1 par défaut) sur `limit` lignes (500 par défaut),
/// comme les rend `read_file` : ici et dans la machine de l'Assistant.
pub fn numbered(text: &str, args: &Value) -> String {
    let offset = args["offset"].as_u64().unwrap_or(1).max(1) as usize;
    let limit = args["limit"].as_u64().unwrap_or(500).clamp(1, 2000) as usize;
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return "(fichier vide)".into();
    }
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate().skip(offset - 1).take(limit) {
        let l = if l.len() > 500 { &l[..floor_boundary(l, 500)] } else { l };
        let _ = writeln!(out, "{:>5}\t{}", i + 1, l);
    }
    let shown_end = offset - 1 + limit;
    if shown_end < lines.len() {
        let _ = writeln!(out, "… {} lignes de plus (utilise offset pour continuer)", lines.len() - shown_end);
    }
    out
}

pub(super) fn list_dir(args: &Value, root: &Path) -> Result<String> {
    let path = resolve(root, args["path"].as_str().unwrap_or("."));
    let mut entries: Vec<(bool, String)> = std::fs::read_dir(&path)
        .map_err(|e| anyhow!("impossible de lister {} : {e}", path.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name() != ".git" && e.file_name() != ".DS_Store")
        .map(|e| (e.path().is_dir(), e.file_name().to_string_lossy().to_string()))
        .collect();
    entries.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    let total = entries.len();
    let mut out = String::new();
    for (is_dir, name) in entries.into_iter().take(300) {
        let _ = writeln!(out, "{name}{}", if is_dir { "/" } else { "" });
    }
    if total > 300 {
        let _ = writeln!(out, "… {} entrées de plus", total - 300);
    }
    if out.is_empty() {
        out = "(dossier vide)".into();
    }
    Ok(out)
}

pub(super) fn find_files(pattern: &str, root: &Path) -> Result<String> {
    let pat = if pattern.contains('/') { pattern.to_string() } else { format!("**/{pattern}") };
    let glob = globset::Glob::new(&pat)?.compile_matcher();
    let mut out = Vec::new();
    for e in walker(root).filter_map(|e| e.ok()) {
        if !e.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let r = rel(root, e.path());
        if glob.is_match(&r) {
            out.push(r);
            if out.len() >= 200 {
                out.push("… (200 résultats max)".into());
                break;
            }
        }
    }
    Ok(if out.is_empty() { "Aucun fichier trouvé.".into() } else { out.join("\n") })
}

pub(super) fn grep(args: &Value, root: &Path) -> Result<String> {
    // « smart case » comme ripgrep : insensible à la casse si le motif est tout en minuscules.
    let pattern = str_arg(args, "pattern")?;
    let insensitive = !pattern.chars().any(|c| c.is_uppercase());
    let re = regex::RegexBuilder::new(pattern).case_insensitive(insensitive).build()?;
    let base = resolve(root, args["path"].as_str().unwrap_or("."));
    let filter = match args["glob"].as_str() {
        Some(g) if !g.is_empty() => {
            let g = if g.contains('/') { g.to_string() } else { format!("**/{g}") };
            Some(globset::Glob::new(&g)?.compile_matcher())
        }
        _ => None,
    };
    let mut out = Vec::new();
    'files: for e in walker(&base).filter_map(|e| e.ok()) {
        if !e.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let r = rel(root, e.path());
        if let Some(f) = &filter
            && !f.is_match(&r) {
                continue;
            }
        if e.metadata().map(|m| m.len() > 1_000_000).unwrap_or(true) || crate::secrets::holds(e.path()) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
        for (i, line) in text.lines().enumerate() {
            if re.is_match(line) {
                let line = line.trim();
                let line = &line[..floor_boundary(line, 200.min(line.len()))];
                out.push(format!("{r}:{}: {line}", i + 1));
                if out.len() >= 200 {
                    out.push("… (200 résultats max)".into());
                    break 'files;
                }
            }
        }
    }
    Ok(if out.is_empty() { "Aucun résultat.".into() } else { out.join("\n") })
}

pub(super) async fn write_file(args: &Value, root: &Path) -> Result<String> {
    let path = resolve(root, str_arg(args, "path")?);
    ensure_inside(root, &path)?;
    let content = str_arg(args, "content")?;
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let existed = path.exists();
    tokio::fs::write(&path, content).await?;
    Ok(format!(
        "{} {} ({} lignes)",
        if existed { "Écrasé" } else { "Créé" },
        rel(root, &path),
        content.lines().count()
    ))
}

pub(super) async fn edit_file(args: &Value, root: &Path) -> Result<String> {
    let path = resolve(root, str_arg(args, "path")?);
    ensure_inside(root, &path)?;
    let text = tokio::fs::read_to_string(&path)
        .await
        .map_err(|e| anyhow!("impossible de lire {} : {e}", rel(root, &path)))?;
    let (updated, how) = edited(&text, args, &rel(root, &path))?;
    tokio::fs::write(&path, updated).await?;
    Ok(format!("Modifié {} ({how})", rel(root, &path)))
}

/// Le texte modifié par `edit_file` (old_string, new_string, replace_all), et ce qui a été fait.
/// `shown` : le fichier, tel que le modèle le nomme dans les messages d'erreur.
pub fn edited(text: &str, args: &Value, shown: &str) -> Result<(String, String)> {
    let old = str_arg(args, "old_string")?;
    let new = str_arg(args, "new_string")?;
    if old.is_empty() {
        bail!("old_string est vide : utilise write_file pour créer un fichier");
    }
    let count = text.matches(old).count();
    let replace_all = args["replace_all"].as_bool().unwrap_or(false);
    if count == 0 {
        // Les petits modèles se trompent souvent d'indentation ou d'espaces en fin de ligne.
        return match loose_replace(text, old, new) {
            Loose::Done(updated) => Ok((updated, "texte trouvé en ignorant l'indentation".into())),
            Loose::Ambiguous(n) => bail!(
                "old_string introuvable tel quel, et {n} passages correspondent en ignorant l'indentation : ajoute du contexte pour le rendre unique"
            ),
            Loose::NotFound => bail!(
                "old_string introuvable dans {shown}. Lignes les plus proches :\n{}\nRelis ces lignes avec read_file et copie le texte exact.",
                closest_lines(text, old)
            ),
        };
    }
    if count > 1 && !replace_all {
        bail!("old_string apparaît {count} fois : ajoute du contexte pour le rendre unique, ou mets replace_all à true");
    }
    let updated = if replace_all { text.replace(old, new) } else { text.replacen(old, new, 1) };
    Ok((updated, format!("{count} remplacement{}", if count > 1 { "s" } else { "" })))
}

/// Contenu des fichiers et dossiers joints par l'utilisateur.
pub async fn attachment_context(root: &Path, paths: &[String]) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let mut out = String::new();
    for p in paths {
        let path = resolve(root, p);
        let label = rel(root, &path);
        if path.is_dir() {
            let root2 = root.to_path_buf();
            let listing = tokio::task::spawn_blocking(move || {
                let mut v = Vec::new();
                for e in walker(&path).filter_map(|e| e.ok()).skip(1).take(400) {
                    let mut r = rel(&root2, e.path());
                    if e.file_type().is_some_and(|t| t.is_dir()) {
                        r.push('/');
                    }
                    v.push(r);
                }
                v.join("\n")
            })
            .await
            .unwrap_or_default();
            let _ = writeln!(out, "<folder path=\"{label}\">\n{listing}\n</folder>");
        } else if is_image(&path) {
            // Pas de texte à en tirer : un modèle qui lit les images la reçoit avec le message.
            let _ = writeln!(out, "<image path=\"{label}\" />");
        } else {
            let p = path.clone();
            let read = tokio::task::spawn_blocking(move || crate::index::extract_text(&p))
                .await
                .unwrap_or_else(|e| Err(anyhow!("{e}")));
            match read {
                Ok(t) => {
                    let _ = writeln!(out, "<file path=\"{label}\">\n{}\n</file>", clip(&t, 24_000));
                }
                Err(e) => {
                    let _ = writeln!(out, "<file path=\"{label}\" error=\"{e}\" />");
                }
            }
        }
    }
    Some(format!("Fichiers joints par l'utilisateur :\n{out}"))
}

/// Recherche floue pour l'autocomplétion `@` du champ de saisie.
pub fn search_paths(root: &Path, query: &str) -> Vec<String> {
    let paths = walker(root).filter_map(|e| e.ok()).skip(1).take(40_000).map(|e| {
        let mut r = rel(root, e.path());
        if e.file_type().is_some_and(|t| t.is_dir()) {
            r.push('/');
        }
        r
    });
    rank(paths, query)
}

/// Fichiers à ouvrir dans l'éditeur : ceux de `search_paths`, plus les fichiers que git ignore
/// (`.env`…) quand leur dossier ne l'est pas. Un dossier ignoré (`node_modules`, `target`) n'est
/// pas parcouru.
pub fn search_editable(root: &Path, query: &str) -> Vec<String> {
    let dirs = walker(root).filter_map(|e| e.ok()).filter(|e| e.file_type().is_some_and(|t| t.is_dir()));
    let files = dirs
        .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().filter_map(|e| e.ok()))
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .take(40_000)
        .map(|e| rel(root, &e.path()));
    rank(files, query)
}

/// Les 40 chemins qui correspondent le mieux à `query` ; sans recherche, ceux du premier niveau.
fn rank(paths: impl Iterator<Item = String>, query: &str) -> Vec<String> {
    let q = query.to_lowercase();
    let mut scored: Vec<(i64, String)> = Vec::new();
    for r in paths {
        if q.is_empty() {
            if !r.trim_end_matches('/').contains('/') {
                scored.push((0, r));
            }
            continue;
        }
        let lower = r.to_lowercase();
        let score = if let Some(pos) = lower.rfind(&q) {
            // Bonus si la correspondance est dans le nom du fichier.
            let name_start = lower.trim_end_matches('/').rfind('/').map(|i| i + 1).unwrap_or(0);
            let bonus = if pos >= name_start { 500 } else { 0 };
            1000 + bonus - lower.len() as i64
        } else {
            let mut it = lower.chars();
            if q.chars().all(|c| it.any(|x| x == c)) {
                100 - lower.len() as i64
            } else {
                continue;
            }
        };
        scored.push((score, r));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(40).map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Une image ou un binaire donne au modèle une erreur qui dit quoi faire, pas une erreur d'encodage.
    /// Même par un lien ou une recherche : ce que l'agent lit part dans la conversation.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_secrets_of_willy_are_never_read() {
        let secrets = willy_dir().join("secrets.json");
        // Par le rangement commun : d'autres tests se servent du même fichier au même moment.
        crate::secrets::store().put("test:lecture", "introuvable").unwrap();
        let root = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(&secrets, root.join("notes.txt")).unwrap();
        for path in [secrets.to_str().unwrap(), "notes.txt"] {
            assert!(read_file(&json!({"path": path}), &root).await.unwrap_err().to_string().contains("secrets"), "{path}");
        }
        for path in [willy_dir().to_str().unwrap(), "."] {
            assert_eq!(grep(&json!({"pattern": "introuvable", "path": path}), &root).unwrap(), "Aucun résultat.");
        }
        crate::secrets::store().remove("test:lecture").unwrap();
        std::fs::remove_dir_all(&root).ok();
    }

    #[tokio::test]
    async fn read_file_says_why_it_cannot_read_an_image_or_a_binary() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("shot.PNG"), [0x89, b'P', b'N', b'G', 0xff]).unwrap();
        std::fs::write(dir.join("data.bin"), [0xff, 0xfe, 0x00]).unwrap();

        let err = read_file(&json!({"path": "shot.PNG"}), &dir).await.unwrap_err().to_string();
        assert!(err.contains("shot.PNG est une image que tu ne peux pas voir") && err.contains("Ne cherche pas un autre moyen"), "{err}");
        let err = read_file(&json!({"path": "data.bin"}), &dir).await.unwrap_err().to_string();
        assert!(err.contains("data.bin n'est pas un fichier texte"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
