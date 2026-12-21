//! Skills : des dossiers d'instructions (`SKILL.md`) que le modèle charge quand la tâche s'y prête.
//!
//! Même format que les skills de Claude : un dossier par skill, un `SKILL.md` qui commence par
//! un en-tête `name` / `description`, et à côté les fichiers dont il parle. Willy les lit dans
//! `~/.willy/skills` (tous les projets), puis dans `.willy/skills` et `.claude/skills` du projet.
//!
//! Le prompt système ne contient que le nom et la description de chaque skill ; le texte complet
//! n'entre dans le contexte que si le modèle appelle l'outil `skill`, ou si l'utilisateur écrit
//! `/nom-du-skill` en début de message.

use crate::tools::{clip, willy_dir};
use anyhow::{anyhow, bail, Context as _, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

const FILE: &str = "SKILL.md";

/// Skills annoncés au modèle, au plus : chacun coûte une ligne de prompt à chaque requête.
const MAX_LISTED: usize = 40;

/// Taille maximale des instructions rendues au modèle, en caractères.
const MAX_BODY: usize = 24_000;

/// Fichiers du dossier énumérés avec les instructions, au plus.
const MAX_FILES: usize = 40;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Skill {
    /// Nom donné au modèle et tapé après « / » : minuscules, chiffres et tirets.
    pub name: String,
    pub description: String,
    /// "global" ou "projet"
    pub scope: &'static str,
    pub dir: PathBuf,
}

/// Dossier des skills communs à tous les projets.
pub fn global_dir() -> PathBuf {
    willy_dir().join("skills")
}

/// Dossier où Willy range les skills d'un projet.
pub fn project_dir(root: &Path) -> PathBuf {
    root.join(".willy").join("skills")
}

/// Les dossiers lus pour un projet, du moins au plus prioritaire.
fn folders(root: &Path) -> Vec<(&'static str, PathBuf)> {
    vec![("global", global_dir()), ("projet", root.join(".claude").join("skills")), ("projet", project_dir(root))]
}

/// Les skills disponibles dans un projet, par nom.
pub fn list(root: &Path) -> Vec<Skill> {
    list_in(&folders(root))
}

/// Les skills communs à tous les projets, seuls (réglages ouverts sans projet).
pub fn list_global() -> Vec<Skill> {
    list_in(&[("global", global_dir())])
}

/// À nom égal, le dernier dossier l'emporte (le projet sur le global).
pub(crate) fn list_in(folders: &[(&'static str, PathBuf)]) -> Vec<Skill> {
    let mut skills: Vec<Skill> = Vec::new();
    for (scope, folder) in folders {
        let Ok(entries) = std::fs::read_dir(folder) else { continue };
        for dir in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
            let Ok(text) = std::fs::read_to_string(dir.join(FILE)) else { continue };
            let (front, body) = split_front(&text);
            let folder_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            let name = slug(front.get("name").map_or(folder_name, String::as_str));
            if name.is_empty() {
                continue;
            }
            // Sans description, la première ligne de texte en tient lieu.
            let description = front.get("description").cloned().unwrap_or_else(|| first_line(body));
            skills.retain(|s| s.name != name);
            skills.push(Skill { name, description, scope, dir });
        }
    }
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

fn first_line(body: &str) -> String {
    body.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or_default().to_string()
}

/// Nom de skill : minuscules, chiffres et tirets.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(48).collect()
}

/// Sépare l'en-tête (`---` … `---`) du texte. L'en-tête est lu comme une suite de `clé: valeur`,
/// la valeur pouvant continuer sur les lignes indentées qui suivent : c'est tout ce dont les
/// skills se servent, et cela évite un lecteur YAML complet.
fn split_front(text: &str) -> (HashMap<String, String>, &str) {
    let mut front = HashMap::new();
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text.strip_prefix("---") else { return (front, text) };
    let Some(end) = rest.find("\n---") else { return (front, text) };
    let body = rest[end + 4..].split_once('\n').map_or("", |(_, b)| b);
    let mut key: Option<String> = None;
    for line in rest[..end].lines() {
        let indented = line.starts_with([' ', '\t']);
        match (line.split_once(':'), &key) {
            (_, Some(k)) if indented => {
                let v: &mut String = front.entry(k.clone()).or_default();
                if !v.is_empty() {
                    v.push(' ');
                }
                v.push_str(line.trim());
            }
            (Some((k, v)), _) if !indented => {
                let k = k.trim().to_string();
                let v = v.trim();
                // « > » et « | » annoncent un texte sur les lignes suivantes.
                let v = if v.starts_with(['>', '|']) && v.len() <= 2 { "" } else { v };
                front.insert(k.clone(), unquote(v));
                key = Some(k);
            }
            _ => {}
        }
    }
    front.retain(|_, v| !v.is_empty());
    (front, body)
}

/// Retire les guillemets d'une valeur ; entre guillemets doubles, les échappements sont lus.
fn unquote(v: &str) -> String {
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        return serde_json::from_str::<String>(v).unwrap_or_else(|_| v[1..v.len() - 1].to_string());
    }
    v.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')).unwrap_or(v).to_string()
}

/// Ajouté au prompt système : la liste des skills, une ligne chacun.
pub fn prompt_section(skills: &[Skill]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut p = String::from(
        "\nSkills are ready-made instructions for specific kinds of tasks. When a task matches one of them, call the \
         skill tool with its name before you start, then follow the instructions it returns.\n",
    );
    for s in skills.iter().take(MAX_LISTED) {
        p.push_str(&format!("- {}: {}\n", s.name, clip(&s.description, 300)));
    }
    p
}

/// L'outil `skill`, s'il y a des skills.
pub fn spec(skills: &[Skill]) -> Option<Value> {
    if skills.is_empty() {
        return None;
    }
    let names: Vec<&str> = skills.iter().take(MAX_LISTED).map(|s| s.name.as_str()).collect();
    Some(json!({ "type": "function", "function": {
        "name": "skill",
        "description": "Load a skill: the detailed instructions for a specific kind of task. The skills and what \
                        each one is for are listed in the system prompt.",
        "parameters": {"type": "object", "properties": {
            "name": {"type": "string", "enum": names, "description": "Name of the skill"}
        }, "required": ["name"]},
    }}))
}

pub fn find<'a>(skills: &'a [Skill], name: &str) -> Result<&'a Skill> {
    let wanted = slug(name.trim_start_matches('/'));
    skills.iter().find(|s| s.name == wanted).ok_or_else(|| {
        let names: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
        anyhow!("skill inconnu : {name}. Skills disponibles : {}", names.join(", "))
    })
}

/// Les instructions d'un skill, telles qu'elles sont rendues au modèle.
pub fn load(skill: &Skill) -> Result<String> {
    let text = std::fs::read_to_string(skill.dir.join(FILE)).with_context(|| format!("impossible de lire le skill {}", skill.name))?;
    let (_, body) = split_front(&text);
    let mut out = format!("Skill: {}\nSkill folder: {}\n", skill.name, skill.dir.display());
    let files = other_files(&skill.dir);
    if !files.is_empty() {
        out.push_str(&format!(
            "Files in the skill folder (read them with read_file and their full path when the instructions refer to \
             them): {}\n",
            files.join(", ")
        ));
    }
    out.push_str(&format!("\n{}", clip(body.trim(), MAX_BODY)));
    Ok(out)
}

/// Les fichiers qui accompagnent `SKILL.md`, relatifs au dossier du skill.
fn other_files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.filter_map(|e| e.ok()) {
            let path = e.path();
            let hidden = e.file_name().to_string_lossy().starts_with('.');
            match e.file_type() {
                Ok(t) if t.is_dir() && !hidden => stack.push(path),
                Ok(t) if t.is_file() && !hidden && path != dir.join(FILE) => {
                    out.push(path.strip_prefix(dir).unwrap_or(&path).to_string_lossy().replace('\\', "/"));
                }
                _ => {}
            }
        }
    }
    out.sort();
    out.truncate(MAX_FILES);
    out
}

/// Les skills que l'utilisateur cite avec `/nom-du-skill`, en tête du message ou au milieu d'une phrase.
pub fn invoked<'a>(skills: &'a [Skill], text: &str) -> Vec<&'a Skill> {
    crate::mentions::cited(text, '/').into_iter().filter_map(|w| skills.iter().find(|s| s.name == w)).collect()
}

/// Contexte joint au message qui cite des skills avec « / » (envoyé au modèle, pas affiché).
pub fn invocation_context(skills: &[&Skill]) -> Result<String> {
    let mut out = Vec::with_capacity(skills.len());
    for skill in skills {
        out.push(format!(
            "[Willy] The user's message below cites /{name}: they ask you to apply this skill where they cite it. \
             The rest of their message is the request. Follow these instructions.\n\n{}",
            load(skill)?,
            name = skill.name
        ));
    }
    Ok(out.join("\n\n"))
}

/// Crée un skill vide à compléter, et renvoie le chemin de son `SKILL.md`.
pub fn create(folder: &Path, name: &str, description: &str) -> Result<PathBuf> {
    let name = slug(name);
    if name.is_empty() {
        bail!("donne un nom au skill (lettres, chiffres, tirets)");
    }
    let description = description.trim().replace('\n', " ");
    if description.is_empty() {
        bail!("décris quand utiliser ce skill : c'est ce que le modèle lit pour décider de le charger");
    }
    let dir = folder.join(&name);
    if dir.exists() {
        bail!("un skill « {name} » existe déjà dans {}", folder.display());
    }
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(FILE);
    std::fs::write(
        &file,
        format!(
            "---\nname: {name}\ndescription: {}\n---\n\n# {name}\n\n\
             Écris ici les instructions que le modèle doit suivre : les étapes, les règles, les commandes à lancer,\n\
             un exemple de résultat attendu.\n\n\
             Les fichiers posés dans ce dossier (modèles, scripts, exemples) sont annoncés au modèle avec ces\n\
             instructions : cite-les par leur nom.\n",
            json!(description)
        ),
    )?;
    Ok(file)
}

/// Copie un skill existant (un dossier qui contient `SKILL.md`, ou ce fichier) dans `folder`,
/// et renvoie le dossier créé.
pub fn import(folder: &Path, source: &Path) -> Result<PathBuf> {
    let source = if source.is_file() { source.parent().unwrap_or(source) } else { source };
    let text = std::fs::read_to_string(source.join(FILE))
        .map_err(|_| anyhow!("{} ne contient pas de {FILE} : ce n'est pas un skill", source.display()))?;
    let (front, _) = split_front(&text);
    let folder_name = source.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let name = slug(front.get("name").map_or(folder_name, String::as_str));
    if name.is_empty() {
        bail!("ce skill n'a pas de nom");
    }
    let dir = folder.join(&name);
    if dir.exists() {
        bail!("un skill « {name} » existe déjà dans {}", folder.display());
    }
    if let Err(e) = copy_dir(source, &dir) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e.context("copie du skill impossible"));
    }
    Ok(dir)
}

/// Copie récursive, sans les liens symboliques ni les fichiers cachés (`.git`…).
fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let kind = e.file_type()?;
        if kind.is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()))?;
        } else if kind.is_file() {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

/// Supprime le dossier d'un skill. Seul un skill listé pour ce projet peut l'être : le chemin
/// vient de l'interface, il ne doit pas permettre d'effacer un autre dossier.
pub fn remove(root: Option<&Path>, dir: &Path) -> Result<()> {
    let skills = root.map_or_else(list_global, list);
    let skill = skills.iter().find(|s| s.dir == dir).ok_or_else(|| anyhow!("{} n'est pas un skill de ce projet", dir.display()))?;
    std::fs::remove_dir_all(&skill.dir).with_context(|| format!("impossible de supprimer {}", skill.dir.display()))
}
