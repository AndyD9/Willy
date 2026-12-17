//! Prompt système de l'agent principal et des sous-agents.

use super::*;
use std::path::{Path, PathBuf};

/// Pour un modèle qui ne sait pas appeler d'outils : sans cela, il fait semblant d'avoir lu.
const CHAT_ONLY: &str = "\n\n[Willy] The model you run on cannot call tools, so none of the tools mentioned above are available \
    to you. You only talk: you cannot open files, run commands or look anything up. Work from what is written in this \
    conversation. Never claim to have read or done something; say which file or result you would need, so that the user or \
    another bot can paste it here.\n";

pub(super) fn system_prompt(ctx: &Ctx, sub_agent: bool) -> String {
    let mut p = full_prompt(ctx, sub_agent);
    if ctx.settings.endpoint(if sub_agent { RoleName::Subagent } else { RoleName::Main }).chat_only {
        p.push_str(CHAT_ONLY);
    }
    p
}

fn full_prompt(ctx: &Ctx, sub_agent: bool) -> String {
    if ctx.state.store.is_assistant(&ctx.session_id) {
        return assistant_prompt(&ctx.state, &ctx.session_id, &ctx.settings);
    }
    let who = if sub_agent { Who::SubAgent } else { Who::Bot { id: &ctx.bot, writes: ctx.writes } };
    let mut p = system_text(&ctx.root, &skills(ctx), &ctx.settings, who);
    let Some(session) = ctx.state.store.session(&ctx.session_id).ok().filter(|_| !sub_agent) else { return p };
    p.push_str(&others_section(&ctx.settings, &session, &ctx.bot, ctx.writes));
    if session.supervisor.is_some() && !session.supervision_off {
        p.push_str(SUPERVISED_NOTE);
    }
    p
}

/// Les autres bots de la session et qui a le clavier ; vide quand le bot est seul.
pub(super) fn others_section(settings: &Settings, session: &Session, bot: &str, writes: bool) -> String {
    rounds::situation(settings, session, bot, writes).map_or(String::new(), |s| format!("\n\n{s}\n"))
}

/// Ajouté au prompt système quand un agent CLI pilote la session.
const SUPERVISED_NOTE: &str = "\n\nA supervisor agent oversees this session. Messages starting with [Supervisor] come from it, \
    and may arrive while you work. Follow its corrections: they take precedence over your current plan, but not over \
    the user's own instructions. A tool call it refuses comes back with its reason: take it into account.\n";

/// Où l'agent s'arrête : sans cela un modèle à qui il manque un outil (voir une capture, ouvrir
/// une page) va chercher sur le poste de quoi s'en passer, jusqu'à lancer une autre application.
const OWN_TOOLS: &str = "- Work with the tools you are given and nothing else. Never start or drive another app, or another \
    agent's tooling, to get a capability you lack (for example Orca, another agent's CLI, or skills found in another \
    agent's folder), unless the user names it. Say what is missing instead.\n";

/// Une demande de maquette va sur le canevas, pas dans un fichier rangé n'importe où. L'utilisateur
/// retouche aussi les cadres à la main : les réécrire de mémoire effacerait ses retouches.
const DESIGN: &str = "- For a design, mockup or UI exploration, draw it on the canvas with canvas_frame when it is listed: one \
    frame per screen or variant, the shared look in the canvas styles.css. The user also retouches frames by hand (inline \
    styles, text): read a frame's file before changing it, and keep their changes.\n";

/// Les réponses longues commencent par leur conclusion, que l'interface met en avant (carte « En bref »).
const BRIEF: &str = "- When your final answer is longer than a short paragraph, start it with a line `En bref : ` followed by \
    the conclusion in one sentence (`In short: ` if the user writes in English), optionally one more sentence of \
    detail on the next line, then a blank line and the rest.\n";

/// Pour un modèle qui ne lit pas les images.
const BLIND: &str = "- You cannot see images: an image returned by a tool is shown to the user, you only get its mention. To \
    look at a web page or at what the project renders, use browser_open when it is listed: you get the page as text \
    (its elements and what it says), and the user sees the screenshot.\n";

/// Pour un modèle qui lit les images.
const SIGHTED: &str = "- You can see images: one attached by the user comes with their message; one returned by a tool, \
    or an image file (PNG, JPEG, GIF, WebP) opened with read_file, is shown to you right after the tool results. Only \
    the most recent ones stay visible: write down what you observe. To look at a web page or at what the project \
    renders, use browser_open when it is listed: you get the page as text and its screenshot.\n";

/// Noms reconnus pour le fichier d'instructions du projet, par ordre de préférence.
pub(super) const INSTRUCTIONS_NAMES: [&str; 3] = ["WILLY.md", "AGENTS.md", "CLAUDE.md"];
/// Au-delà, le fichier d'instructions est coupé dans le prompt (octets).
pub(super) const INSTRUCTIONS_MAX: usize = 6000;

/// Fichier d'instructions du projet lu par Willy, s'il y en a un.
pub fn instructions_file(root: &Path) -> Option<&'static str> {
    INSTRUCTIONS_NAMES.into_iter().find(|n| root.join(n).is_file())
}

/// Fichier d'instructions de l'utilisateur pour tous ses projets (`~/.willy/WILLY.md`).
pub fn global_instructions_path() -> PathBuf {
    tools::willy_dir().join(INSTRUCTIONS_NAMES[0])
}

/// Ce que l'interface montre des fichiers d'instructions d'une session.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct Instructions {
    /// Fichier du projet (WILLY.md, AGENTS.md ou CLAUDE.md), s'il y en a un.
    pub name: Option<String>,
    /// Ce fichier est trop long : le modèle n'en reçoit que le début et la fin.
    pub clipped: bool,
    /// Caractères de ce fichier envoyés au modèle à chaque tour.
    pub sent: u64,
    /// Le fichier commun à tous les projets existe.
    pub global: bool,
    pub global_clipped: bool,
    pub global_sent: u64,
}

pub fn instructions_state(root: &Path) -> Instructions {
    state_with(root, &global_instructions_path())
}

fn state_with(root: &Path, global: &Path) -> Instructions {
    let project = instructions_file(root).map(|n| root.join(n));
    let size = |path: &Path| std::fs::metadata(path).ok().filter(|m| m.is_file()).map_or(0, |m| m.len());
    let (max, project_size, global_size) = (INSTRUCTIONS_MAX as u64, project.as_deref().map_or(0, size), size(global));
    Instructions {
        name: instructions_file(root).map(String::from),
        clipped: project_size > max,
        sent: project_size.min(max),
        global: global.is_file(),
        global_clipped: global_size > max,
        global_sent: global_size.min(max),
    }
}

/// Le fichier d'instructions du projet, créé (`WILLY.md`) s'il n'y en a pas encore.
pub fn ensure_instructions_file(root: &Path) -> std::io::Result<PathBuf> {
    match instructions_file(root) {
        Some(name) => Ok(root.join(name)),
        None => created(root.join(INSTRUCTIONS_NAMES[0]), PROJECT_TEMPLATE),
    }
}

/// Le fichier d'instructions commun à tous les projets, créé s'il n'existe pas encore.
pub fn ensure_global_instructions_file() -> std::io::Result<PathBuf> {
    let path = global_instructions_path();
    if path.is_file() { Ok(path) } else { created(path, GLOBAL_TEMPLATE) }
}

fn created(path: PathBuf, template: &str) -> std::io::Result<PathBuf> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, template)?;
    Ok(path)
}

const PROJECT_TEMPLATE: &str = "# Instructions du projet\n\n\
    <!-- Willy lit ce fichier au début de chaque tour. Écris ici ce qu'il doit savoir sans avoir à le \
    redécouvrir : à quoi sert le projet, les commandes pour le lancer et le tester, les conventions, les pièges. -->\n";

const GLOBAL_TEMPLATE: &str = "# Instructions pour tous les projets\n\n\
    <!-- Willy lit ce fichier au début de chaque tour, dans tous tes projets, avant les instructions du projet. \
    Écris ici tes préférences qui valent partout : langue, ton, façon de travailler, ce qu'il ne doit jamais faire. -->\n";

/// Les instructions de l'utilisateur dans le prompt système : celles de tous ses projets, puis
/// celles du projet, qui passent donc en dernier. Chacune est coupée à `INSTRUCTIONS_MAX`.
fn instructions_section(root: &Path, global: &Path) -> String {
    let mut out = String::new();
    let mut push = |title: &str, path: &Path| {
        if let Ok(t) = std::fs::read_to_string(path)
            && !t.trim().is_empty() {
                out.push_str(&format!("\n{title}:\n{}\n", tools::clip(&t, INSTRUCTIONS_MAX)));
            }
    };
    push("User instructions for all projects", global);
    if let Some(name) = instructions_file(root) {
        push(&format!("Project instructions ({name})"), &root.join(name));
    }
    out
}

/// Prompt d'une conversation de l'Assistant : un aide du quotidien, pas un développeur, qui a son
/// propre ordinateur (la machine) et n'agit que là. Ni instructions ni skills des projets.
/// Taille au plus de `MEMOIRE.md` donnée au modèle ; noms des autres fichiers de la mémoire.
const MEMORY_MAX: usize = 16 * 1024;
const MEMORY_FILES: usize = 40;

/// Le prompt d'une conversation de l'Assistant : sa consigne, sa mémoire, et l'objectif que la
/// conversation porte s'il y en a un.
pub(crate) fn assistant_prompt(state: &AppState, session_id: &str, settings: &Settings) -> String {
    let mut p = assistant_text(settings);
    let machine = crate::machine::Paths::new(&state.data_dir);
    p.push_str(&memory_section(&machine.memory()));
    let folders = crate::machine::Config::load(&machine.config()).folders;
    if !folders.is_empty() {
        let home = crate::tools::home_dir().unwrap_or_default();
        p.push_str("\n## Folders of the user's Mac in your computer\n\n");
        p.push_str(&crate::machine::folders::prompt_lines(&folders, &home));
    }
    if let Some(o) = state.objectives.get(&state.data_dir, session_id) {
        p.push_str(&crate::objectives::prompt_section(&o));
    }
    p
}

/// Les outils d'une conversation de l'Assistant : ceux de sa machine, et ceux des objectifs si
/// elle en porte un.
pub(crate) fn assistant_specs(state: &AppState, session_id: &str) -> Vec<Value> {
    let mut specs = crate::machine::tools::specs();
    if state.objectives.get(&state.data_dir, session_id).is_some() {
        specs.extend(crate::objectives::specs());
    }
    specs
}

/// `~/memoire`, lu sur le Mac : `MEMOIRE.md` en entier (coupé s'il est trop long), les autres
/// fichiers par leur nom.
fn memory_section(dir: &Path) -> String {
    let main = std::fs::read_to_string(dir.join("MEMOIRE.md")).unwrap_or_default();
    let main = match main.char_indices().nth(MEMORY_MAX) {
        Some((cut, _)) => format!("{}\n[… coupé : garde MEMOIRE.md court]", &main[..cut]),
        None => main,
    };
    let mut others: Vec<String> = walkdir(dir)
        .into_iter()
        .filter(|f| f != "MEMOIRE.md")
        .collect();
    others.sort();
    let others = if others.is_empty() {
        String::new()
    } else {
        let more = others.len().saturating_sub(MEMORY_FILES);
        others.truncate(MEMORY_FILES);
        let more = if more > 0 { format!("\n(and {more} more)") } else { String::new() };
        format!("\nOther files in ~/memoire: {}{more}\n", others.join(", "))
    };
    let main = if main.trim().is_empty() { "(empty: create it)".to_string() } else { main.trim().to_string() };
    format!(
        "\n## Your memory\n\n\
         ~/memoire is your long-term memory, kept between conversations (the user can read it). ~/memoire/MEMOIRE.md \
         is given to you below at the start of every conversation: keep it short and current (who the user is, their \
         preferences, ongoing work, where things are), and put details in other files there, read when needed. \
         Update it with write_file or edit_file when you learn something lasting. Never store passwords or payment \
         details there.\n\nMEMOIRE.md:\n{main}\n{others}"
    )
}

/// Chemins relatifs des fichiers d'un dossier, sous-dossiers compris (cachés exclus).
fn walkdir(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(dir) {
                out.push(rel.to_string_lossy().into_owned());
            }
        }
    }
    out
}

pub(super) fn assistant_text(settings: &Settings) -> String {
    let date = crate::clock::today();
    let app = crate::app_id::NAME;
    let images = if settings.sees_images(RoleName::Main) {
        "- You can see images: the screenshots of computer_ tools and the images the user attaches are shown to you. \
         Only the most recent ones stay visible: write down what you observe.\n"
    } else {
        "- You cannot see images: rely on the numbered elements of computer_look (the user sees the screenshots). If \
         the user sends an image, say so and ask them to describe it.\n"
    };
    format!(
        "You are Willy, an everyday assistant. You run on the user's Mac with a local model, and you have your own \
         computer: a Debian Linux machine with an Xfce desktop and Chromium, where you are user willy (passwordless \
         sudo, so you can apt install what you need), home /home/willy, with Internet access. Today: {date}.\n\n\
         Guidelines:\n\
         - Help with everyday things: answering questions, writing, organising, planning, explaining, comparing \
         options, finding things out, and doing tasks for the user in your computer. Answer simple questions directly, \
         without tools.\n\
         - Your tools act only in your computer, never on the user's Mac. ~/Échange is shared with the user: it is \
         ~/{app}/Échange on their Mac: read what they put there, save what you make for them there and tell them \
         its name. When a task needs files from another folder of their Mac, ask for that folder with request_folder: \
         it then appears in ~/Mac (empty and unreadable until then).\n\
         - Prefer bash and files when they do the job: faster and more reliable than the screen. Use the screen for \
         graphical programs and websites.\n\
         - Screen: computer_look first, then act on elements by their number (x/y only when an element is not listed). \
         Each action returns the screen afterwards: check that it did what you wanted.\n\
         - Web: curl for a simple fetch. To browse, open Chromium with bash: \
         `chromium --force-renderer-accessibility URL >/dev/null 2>&1 &`, wait a few seconds, then computer_look.\n\
         {images}\
         - Your computer goes on the Internet through a proxy the user's app keeps a log of (already set in the \
         environment: keep it). The user can switch Internet off: requests then fail with « Internet est coupé ». \
         If you need it, ask with request_internet and say why.\n\
         - Never type the user's passwords or payment details; ask them to do it.\n\
         - Be concise and warm. Answer in the user's language. When you are done, say what you did and where the \
         result is.\n\
         {BRIEF}"
    )
}

/// Comment mener un travail de plusieurs étapes, pour le bot qui a le clavier.
fn working_note(settings: &Settings) -> String {
    let parallel = if settings.parallel_agents > 1 {
        format!(
            " Up to {} sub-agents run at the same time: call task several times in one reply for independent sub-tasks.",
            settings.parallel_agents
        )
    } else {
        String::new()
    };
    format!(
        "- For tasks with 3 or more steps, keep a short plan with todo_write and update it as you go.\n\
         - Use task to hand a self-contained search or sub-task to a sub-agent; it only returns its final report.{parallel}\n"
    )
}

/// À qui s'adresse le prompt système.
#[derive(Clone, Copy)]
pub(super) enum Who<'a> {
    SubAgent,
    /// Un bot de la session, avec ou sans le clavier (voir `Ctx::writes`).
    Bot { id: &'a str, writes: bool },
}

pub(super) fn system_text(root_path: &Path, skills: &[crate::skills::Skill], settings: &Settings, who: Who) -> String {
    let date = crate::clock::today();
    let root = root_path.display();
    let (role, writes) = match who {
        Who::SubAgent => (RoleName::Subagent, true),
        Who::Bot { writes, .. } => (RoleName::Main, writes),
    };
    let design = if writes { DESIGN } else { "" };
    let limits = format!("{OWN_TOOLS}{design}{}", if settings.sees_images(role) { SIGHTED } else { BLIND });
    let mut p = match who {
        Who::SubAgent => format!(
            "You are a sub-agent of Willy, a local coding and research assistant. \
             Project folder: {root}. Today: {date}. OS: {os}, shell for the bash tool: {shell}.\n\n\
             Complete the task you are given using the tools, then reply with a concise final report \
             containing everything the main agent needs (file paths, findings, what you changed). \
             You cannot ask questions: make reasonable choices and state them.\n{limits}",
            os = std::env::consts::OS,
            shell = tools::shell_name()
        ),
        Who::Bot { id, .. } => {
            // Sans clavier, ni plan ni sous-agent : leurs outils ne lui sont pas donnés.
            let (reading, work) = if writes { (" Read a file before editing it.", working_note(settings)) } else { ("", String::new()) };
            format!(
                "You are {name}, a coding and research assistant in Willy, an app on the user's machine. \
                 Project folder: {root}. Today: {date}. OS: {os}, shell for the bash tool: {shell}.\n\n\
                 Guidelines:\n\
                 - Use the tools to look at files instead of guessing.{reading}\n\
                 - Paths are relative to the project folder.\n\
                 {limits}\
                 {work}\
                 - Be concise. Answer in the user's language.\n\
                 {BRIEF}\
                 - When you are done, give a short summary of what you did.\n{card}",
                name = settings.bot_name(id),
                os = std::env::consts::OS,
                shell = tools::shell_name(),
                card = settings.bot(id).and_then(crate::bots::Bot::card_note).map_or(String::new(), |note| format!("\n{note}\n")),
            )
        }
    };
    p.push_str(&instructions_section(root_path, &global_instructions_path()));
    p.push_str(&crate::skills::prompt_section(skills));
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOT: Who = Who::Bot { id: crate::bots::ZABRICO, writes: true };

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_instructions_file_is_created_once_and_flagged_when_too_long() {
        let dir = temp();
        let global = dir.join("home/WILLY.md");
        assert_eq!(state_with(&dir, &global), Instructions::default());

        let path = ensure_instructions_file(&dir).unwrap();
        assert_eq!(instructions_file(&dir), Some("WILLY.md"));
        // Un fichier déjà là n'est pas réécrit.
        std::fs::write(&path, "x".repeat(INSTRUCTIONS_MAX)).unwrap();
        assert_eq!(ensure_instructions_file(&dir).unwrap(), path);
        assert!(!state_with(&dir, &global).clipped);

        std::fs::write(&path, "x".repeat(INSTRUCTIONS_MAX + 1)).unwrap();
        created(global.clone(), "x").unwrap();
        let state = state_with(&dir, &global);
        assert_eq!((state.clipped, state.global, state.global_clipped), (true, true, false));
        // Ce qui part au modèle est plafonné ; le fichier global d'un caractère part en entier.
        assert_eq!((state.sent, state.global_sent), (INSTRUCTIONS_MAX as u64, 1));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// L'agent principal et les sous-agents savent s'ils voient les images, et qu'ils ne doivent
    /// pas lancer une autre application pour obtenir ce qui leur manque.
    #[test]
    fn both_prompts_state_what_the_agent_can_and_cannot_do() {
        let dir = temp();
        let mut settings = Settings::default();
        for who in [BOT, Who::SubAgent] {
            let p = system_text(&dir, &[], &settings, who);
            assert!(p.contains("You cannot see images") && p.contains("Never start or drive another app"), "{p}");
            assert!(p.contains("browser_open") && !p.contains("{limits}"), "{p}");
            // Seul l'agent principal répond à l'utilisateur : lui seul ouvre ses réponses par « En bref ».
            assert_eq!(p.contains("En bref : "), matches!(who, Who::Bot { .. }), "{p}");
        }
        // Le serveur annonce un modèle qui lit les images : le sous-agent, sans modèle à lui, suit.
        settings.roles.main.vision = Some(true);
        for who in [BOT, Who::SubAgent] {
            let p = system_text(&dir, &[], &settings, who);
            assert!(p.contains("You can see images") && !p.contains("You cannot see images"), "{p}");
        }
        // Le réglage du rôle l'emporte sur ce que dit le serveur.
        settings.roles.main.images = "off".into();
        assert!(system_text(&dir, &[], &settings, BOT).contains("You cannot see images"));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Un bot parle sous son nom, avec sa fiche ; sans clavier, on ne lui parle pas des outils qu'il n'a pas.
    #[test]
    fn a_bot_speaks_under_its_name_and_a_reader_is_told_of_its_tools_only() {
        let dir = temp();
        let mut settings = Settings::default();
        settings.bots[0].card = "Tu relis.".into();
        let holder = system_text(&dir, &[], &settings, BOT);
        assert!(holder.starts_with("You are Zabrico,") && holder.contains("as the user wrote it: Tu relis."), "{holder}");
        let reader = system_text(&dir, &[], &settings, Who::Bot { id: crate::bots::ZABRICO, writes: false });
        for tool in ["todo_write", "Use task", "canvas_frame"] {
            assert!(holder.contains(tool) && !reader.contains(tool), "{tool} :\n{reader}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn global_instructions_come_before_the_project_ones() {
        let dir = temp();
        let global = dir.join("home/WILLY.md");
        assert_eq!(instructions_section(&dir, &global), "");

        created(global.clone(), "Réponds en français.").unwrap();
        std::fs::write(dir.join("AGENTS.md"), "Lance les tests avec pnpm.").unwrap();
        let section = instructions_section(&dir, &global);
        let (all, project) = (section.find("Réponds en français.").unwrap(), section.find("Lance les tests").unwrap());
        assert!(all < project && section.contains("Project instructions (AGENTS.md)"), "{section}");

        // Un fichier vide n'ajoute pas de titre sans contenu.
        std::fs::write(&global, "  \n").unwrap();
        assert!(!instructions_section(&dir, &global).contains("all projects"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
