//! Fichiers indexables, extraction du texte (texte brut, PDF, DOCX) et découpage en extraits.

use super::*;
use std::io::Read;
use std::sync::LazyLock;

const MAX_TEXT_BYTES: u64 = 2_000_000;
const MAX_DOC_BYTES: u64 = 60_000_000;

const TEXT_EXT: &[&str] = &[
    "md", "markdown", "mdx", "txt", "text", "rst", "org", "adoc", "tex", "csv", "tsv", "json", "jsonl", "yaml",
    "yml", "toml", "ini", "cfg", "conf", "xml", "html", "htm", "rs", "py", "js", "mjs", "cjs", "ts", "tsx", "jsx",
    "go", "java", "kt", "kts", "swift", "c", "h", "cc", "cpp", "hpp", "cs", "rb", "php", "sh", "bash", "zsh",
    "fish", "sql", "css", "scss", "sass", "less", "vue", "svelte", "lua", "r", "dart", "scala", "ex", "exs",
    "erl", "hs", "ml", "clj", "pl", "proto", "graphql", "gql", "tf", "nix", "dockerfile", "make", "cmake",
    "gradle", "ipynb", "log",
];

fn ext(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn is_document(path: &Path) -> bool {
    matches!(ext(path).as_str(), "pdf" | "docx")
}

pub(super) fn is_indexable(path: &Path) -> bool {
    let e = ext(path);
    if e.is_empty() {
        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        return matches!(name.as_str(), "readme" | "license" | "makefile" | "dockerfile");
    }
    is_document(path) || TEXT_EXT.contains(&e.as_str())
}

static XML_TAG: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"<[^>]+>").unwrap());

fn docx_text(path: &Path) -> Result<String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")?.read_to_string(&mut xml)?;
    let xml = xml
        .replace("</w:p>", "\n")
        .replace("<w:tab/>", "\t")
        .replace("<w:br/>", "\n")
        .replace("<w:cr/>", "\n");
    let text = XML_TAG.replace_all(&xml, "");
    Ok(text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&"))
}

fn pdf_text(path: &Path) -> Result<String> {
    let path = path.to_path_buf();
    // pdf-extract peut paniquer sur des PDF exotiques : on isole.
    match std::panic::catch_unwind(move || pdf_extract::extract_text(&path)) {
        Ok(Ok(t)) => Ok(t),
        Ok(Err(e)) => Err(anyhow!("PDF illisible : {e}")),
        Err(_) => Err(anyhow!("PDF illisible (format non pris en charge)")),
    }
}

/// Texte d'un fichier : texte brut, PDF ou DOCX.
pub fn extract_text(path: &Path) -> Result<String> {
    let size = std::fs::metadata(path)?.len();
    let text = match ext(path).as_str() {
        "pdf" => {
            if size > MAX_DOC_BYTES {
                bail!("fichier trop gros ({} Mo)", size / 1_000_000);
            }
            pdf_text(path)?
        }
        "docx" => docx_text(path)?,
        _ => {
            if size > MAX_TEXT_BYTES {
                bail!("fichier texte trop gros ({} Ko)", size / 1000);
            }
            std::fs::read_to_string(path).map_err(|_| anyhow!("pas un fichier texte UTF-8"))?
        }
    };
    // Nettoyage léger : les PDF produisent souvent beaucoup de lignes vides.
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let l = line.trim_end();
        if l.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(l);
        out.push('\n');
    }
    Ok(out)
}

fn floor(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Découpe en extraits d'environ `size` caractères, en suivant les lignes, avec un chevauchement.
pub(super) fn chunk(text: &str, size: usize, overlap: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut cur = String::new();
    let push = |cur: &mut String, chunks: &mut Vec<String>| {
        if !cur.trim().is_empty() {
            chunks.push(cur.trim().to_string());
        }
        let start = floor(cur, cur.len().saturating_sub(overlap));
        // On repart au début d'une ligne si possible.
        let tail = &cur[start..];
        let tail = tail.find('\n').map(|i| &tail[i + 1..]).unwrap_or(tail);
        *cur = tail.to_string();
    };
    for line in text.lines() {
        let mut line = line;
        // Lignes très longues (certains PDF) : on les coupe.
        while line.len() > size {
            let cut = floor(line, size);
            let cut = line[..cut].rfind(' ').filter(|i| *i > size / 2).unwrap_or(cut);
            cur.push_str(&line[..cut]);
            cur.push('\n');
            push(&mut cur, &mut chunks);
            line = &line[cut..];
        }
        if cur.len() + line.len() > size && !cur.trim().is_empty() {
            push(&mut cur, &mut chunks);
        }
        cur.push_str(line);
        cur.push('\n');
    }
    if !cur.trim().is_empty() && chunks.last().map(|l| !l.ends_with(cur.trim())).unwrap_or(true) {
        chunks.push(cur.trim().to_string());
    }
    chunks
}
