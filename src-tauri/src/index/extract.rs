//! Fichiers indexables, extraction du texte (texte brut, PDF, DOCX) et découpage en extraits.

use super::*;
use std::io::{Read, Write};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const MAX_TEXT_BYTES: u64 = 2_000_000;
const MAX_DOC_BYTES: u64 = 60_000_000;

const TEXT_EXT: &[&str] = &[
    "md",
    "markdown",
    "mdx",
    "txt",
    "text",
    "rst",
    "org",
    "adoc",
    "tex",
    "csv",
    "tsv",
    "json",
    "jsonl",
    "yaml",
    "yml",
    "toml",
    "ini",
    "cfg",
    "conf",
    "xml",
    "html",
    "htm",
    "rs",
    "py",
    "js",
    "mjs",
    "cjs",
    "ts",
    "tsx",
    "jsx",
    "go",
    "java",
    "kt",
    "kts",
    "swift",
    "c",
    "h",
    "cc",
    "cpp",
    "hpp",
    "cs",
    "rb",
    "php",
    "sh",
    "bash",
    "zsh",
    "fish",
    "sql",
    "css",
    "scss",
    "sass",
    "less",
    "vue",
    "svelte",
    "lua",
    "r",
    "dart",
    "scala",
    "ex",
    "exs",
    "erl",
    "hs",
    "ml",
    "clj",
    "pl",
    "proto",
    "graphql",
    "gql",
    "tf",
    "nix",
    "dockerfile",
    "make",
    "cmake",
    "gradle",
    "ipynb",
    "log",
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
    let xml = xml.replace("</w:p>", "\n").replace("<w:tab/>", "\t").replace("<w:br/>", "\n").replace("<w:cr/>", "\n");
    let text = XML_TAG.replace_all(&xml, "");
    Ok(text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
}

/// Sous-commande cachée de Willy qui lit un PDF (voir `pdf_text`).
pub const PDF_COMMAND: &str = "pdf-text";
/// Sépare le texte de ce que la bibliothèque écrit elle-même sur la sortie.
const PDF_MARK: &str = "\u{1}willy-pdf\u{1}";
/// Temps laissé à un PDF : certains, mal formés, n'en finissent pas.
const PDF_WAIT: Duration = Duration::from_secs(120);

/// `willy pdf-text <fichier>` : écrit le texte du PDF. Renvoie le code de sortie.
pub fn print_pdf(path: &Path) -> i32 {
    match pdf_extract::extract_text(path) {
        Ok(text) => {
            let _ = std::io::stdout().write_all(format!("{PDF_MARK}{text}").as_bytes());
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// pdf-extract panique sur certains PDF, et une panique ferme l'app (`panic = "abort"`) : il travaille
/// dans un processus à part, qui peut tomber ou traîner sans elle.
fn pdf_text(path: &Path) -> Result<String> {
    // Les tests ne sont pas dans le programme de Willy.
    if cfg!(test) {
        return pdf_extract::extract_text(path).map_err(|e| anyhow!("PDF illisible : {e}"));
    }
    let mut reader = std::process::Command::new(std::env::current_exe()?);
    reader.arg(PDF_COMMAND).arg(path);
    run_reader(reader, PDF_WAIT)
}

fn run_reader(mut reader: std::process::Command, wait: Duration) -> Result<String> {
    use std::process::Stdio;
    let mut child = reader.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut stdout = child.stdout.take().ok_or_else(|| anyhow!("sortie indisponible"))?;
    let said = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + wait;
    while child.try_wait()?.is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("PDF illisible : trop long à lire");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let said = said.join().map_err(|_| anyhow!("lecture interrompue"))??;
    let said = String::from_utf8_lossy(&said);
    let (_, text) = said.split_once(PDF_MARK).ok_or_else(|| anyhow!("PDF illisible (format non pris en charge)"))?;
    Ok(text.to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str) -> std::process::Command {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", script]);
        c
    }

    #[test]
    fn a_pdf_that_kills_or_stalls_its_reader_is_only_unreadable() {
        let wait = Duration::from_secs(10);
        assert_eq!(run_reader(sh(&format!("echo bruit; printf '{PDF_MARK}Le texte'")), wait).unwrap(), "Le texte");
        assert!(run_reader(sh("echo bruit; kill -ABRT $$"), wait).unwrap_err().to_string().contains("non pris en charge"));
        assert!(run_reader(sh("exec sleep 30"), Duration::from_millis(100)).unwrap_err().to_string().contains("trop long"));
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
