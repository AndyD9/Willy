//! Fichiers indexables, extraction du texte (texte brut, PDF, DOCX) et découpage en extraits.

use super::*;
use std::io::{Read, Write};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

const MAX_TEXT_BYTES: u64 = 2_000_000;
const MAX_DOC_BYTES: u64 = 60_000_000;
/// Texte d'un DOCX une fois décompressé. Il est lu dans l'app : un petit fichier piégé, qui gonfle sans
/// fin, l'emporterait avec lui.
const MAX_XML_BYTES: u64 = 100_000_000;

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
    zip.by_name("word/document.xml")?.take(MAX_XML_BYTES + 1).read_to_string(&mut xml)?;
    if xml.len() as u64 > MAX_XML_BYTES {
        bail!("document trop gros une fois décompressé");
    }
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
/// Mémoire laissée à un PDF : 1 Mo piégé peut en occuper 2 Go. Un long contrat n'en prend que 30 Mo.
const PDF_MEMORY: u64 = 1_000_000_000;
/// Code de sortie du lecteur qui a dépassé `PDF_MEMORY`.
const PDF_TOO_BIG: i32 = 3;

/// Plus haut niveau de mémoire atteint par ce processus, en octets. 0 si le système ne le dit pas.
#[cfg(unix)]
fn peak_memory() -> u64 {
    // SAFETY : `usage` est une structure C sans pointeur, que `getrusage` remplit.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    };
    // En octets sur macOS, en Ko ailleurs.
    usage.ru_maxrss as u64 * if cfg!(target_os = "macos") { 1 } else { 1024 }
}

#[cfg(windows)]
fn peak_memory() -> u64 {
    /// PROCESS_MEMORY_COUNTERS (psapi.h).
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        page_faults: u32,
        peak_working_set: usize,
        others: [usize; 7],
    }
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(process: *mut std::ffi::c_void, counters: *mut Counters, size: u32) -> i32;
    }
    let size = std::mem::size_of::<Counters>() as u32;
    let mut counters = Counters { size, ..Default::default() };
    // SAFETY : `counters` a la taille annoncée, et le système n'écrit que dedans.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    counters.peak_working_set as u64
}

/// Arrête ce processus dès qu'il dépasse `PDF_MEMORY` : la bibliothèque décompresse sans limite.
fn stop_when_too_big() {
    std::thread::spawn(|| {
        while peak_memory() < PDF_MEMORY {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::process::exit(PDF_TOO_BIG);
    });
}

/// `willy pdf-text <fichier>` : écrit le texte du PDF. Renvoie le code de sortie.
pub fn print_pdf(path: &Path) -> i32 {
    stop_when_too_big();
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
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("PDF illisible : trop long à lire");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if status.code() == Some(PDF_TOO_BIG) {
        bail!("PDF illisible : il demande trop de mémoire");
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
        assert!(run_reader(sh(&format!("exit {PDF_TOO_BIG}")), wait).unwrap_err().to_string().contains("trop de mémoire"));
    }

    /// L'unité change d'un système à l'autre : ce test occupe au moins 20 Mo, et bien moins que la limite.
    #[test]
    fn peak_memory_is_in_bytes() {
        let block = std::hint::black_box(vec![1u8; 20_000_000]);
        assert!((block.len() as u64..PDF_MEMORY).contains(&peak_memory()), "{}", peak_memory());
    }

    #[test]
    fn a_docx_that_inflates_without_end_is_refused() {
        let dir = crate::testing::temp_dir();
        let path = dir.join("gonfle.docx");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        zip.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
        let block = vec![b' '; 1_000_000];
        for _ in 0..=MAX_XML_BYTES / 1_000_000 {
            zip.write_all(&block).unwrap();
        }
        zip.finish().unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() < 1_000_000);
        assert!(extract_text(&path).unwrap_err().to_string().contains("trop gros"));
        std::fs::remove_dir_all(&dir).ok();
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
