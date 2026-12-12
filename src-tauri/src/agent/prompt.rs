//! Prompt système de l'agent principal et des sous-agents.

use super::*;

pub(super) fn system_prompt(ctx: &Ctx, sub_agent: bool) -> String {
    let mut p = system_text(&ctx.root, &skills(ctx), &ctx.settings, sub_agent);
    let supervised = || ctx.state.store.session(&ctx.session_id).is_ok_and(|s| s.supervisor.is_some() && !s.supervision_off);
    if !sub_agent && supervised() {
        p.push_str(SUPERVISED_NOTE);
    }
    p
}

/// Ajouté au prompt système quand un agent CLI pilote la session.
const SUPERVISED_NOTE: &str = "\n\nA supervisor agent oversees this session. Messages starting with [Supervisor] come from it, \
    and may arrive while you work. Follow its corrections: they take precedence over your current plan, but not over \
    the user's own instructions. A tool call it refuses comes back with its reason: take it into account.\n";

/// Noms reconnus pour le fichier d'instructions du projet, par ordre de préférence.
pub(super) const INSTRUCTIONS_NAMES: [&str; 3] = ["WILLY.md", "AGENTS.md", "CLAUDE.md"];
/// Au-delà, le fichier d'instructions est coupé dans le prompt (octets).
pub(super) const INSTRUCTIONS_MAX: usize = 6000;

/// Fichier d'instructions du projet lu par Willy, s'il y en a un.
pub fn instructions_file(root: &std::path::Path) -> Option<&'static str> {
    INSTRUCTIONS_NAMES.into_iter().find(|n| root.join(n).is_file())
}

/// Le fichier d'instructions dépasse ce que Willy en envoie au modèle.
pub fn instructions_clipped(root: &std::path::Path) -> bool {
    instructions_file(root)
        .and_then(|n| std::fs::metadata(root.join(n)).ok())
        .is_some_and(|m| m.len() > INSTRUCTIONS_MAX as u64)
}

/// Le fichier d'instructions du projet, créé (`WILLY.md`) s'il n'y en a pas encore.
pub fn ensure_instructions_file(root: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    if let Some(name) = instructions_file(root) {
        return Ok(root.join(name));
    }
    let path = root.join(INSTRUCTIONS_NAMES[0]);
    std::fs::write(&path, INSTRUCTIONS_TEMPLATE)?;
    Ok(path)
}

const INSTRUCTIONS_TEMPLATE: &str = "# Instructions du projet\n\n\
    <!-- Willy lit ce fichier au début de chaque tour. Écris ici ce qu'il doit savoir sans avoir à le \
    redécouvrir : à quoi sert le projet, les commandes pour le lancer et le tester, les conventions, les pièges. -->\n";

pub(super) fn system_text(
    root_path: &std::path::Path,
    skills: &[crate::skills::Skill],
    settings: &Settings,
    sub_agent: bool,
) -> String {
    let date = crate::clock::today();
    let root = root_path.display();
    let mut p = if sub_agent {
        format!(
            "You are a sub-agent of Willy, a local coding and research assistant. \
             Project folder: {root}. Today: {date}. OS: {os}, shell for the bash tool: {shell}.\n\n\
             Complete the task you are given using the tools, then reply with a concise final report \
             containing everything the main agent needs (file paths, findings, what you changed). \
             You cannot ask questions: make reasonable choices and state them.\n",
            os = std::env::consts::OS,
            shell = tools::shell_name()
        )
    } else {
        format!(
            "You are Willy, a coding and research assistant running locally on the user's machine. \
             Project folder: {root}. Today: {date}. OS: {os}, shell for the bash tool: {shell}.\n\n\
             Guidelines:\n\
             - Use the tools to look at files instead of guessing. Read a file before editing it.\n\
             - Paths are relative to the project folder.\n\
             - For tasks with 3 or more steps, keep a short plan with todo_write and update it as you go.\n\
             - Use task to hand a self-contained search or sub-task to a sub-agent; it only returns its final report.{par}\n\
             - Be concise. Answer in the user's language.\n\
             - When you are done, give a short summary of what you did.\n",
            os = std::env::consts::OS,
            shell = tools::shell_name(),
            par = if settings.parallel_agents > 1 {
                format!(
                    " Up to {} sub-agents run at the same time: call task several times in one reply for independent sub-tasks.",
                    settings.parallel_agents
                )
            } else {
                String::new()
            }
        )
    };
    if let Some(name) = instructions_file(root_path)
        && let Ok(t) = std::fs::read_to_string(root_path.join(name)) {
            p.push_str(&format!("\nProject instructions ({name}):\n{}\n", tools::clip(&t, INSTRUCTIONS_MAX)));
        }
    p.push_str(&crate::skills::prompt_section(skills));
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_instructions_file_is_created_once_and_flagged_when_too_long() {
        let dir = std::env::temp_dir().join(format!("willy-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(instructions_file(&dir), None);
        assert!(!instructions_clipped(&dir));

        let path = ensure_instructions_file(&dir).unwrap();
        assert_eq!(instructions_file(&dir), Some("WILLY.md"));
        // Un fichier déjà là n'est pas réécrit.
        std::fs::write(&path, "x".repeat(INSTRUCTIONS_MAX)).unwrap();
        assert_eq!(ensure_instructions_file(&dir).unwrap(), path);
        assert!(!instructions_clipped(&dir));

        std::fs::write(&path, "x".repeat(INSTRUCTIONS_MAX + 1)).unwrap();
        assert!(instructions_clipped(&dir));
        std::fs::remove_dir_all(&dir).ok();
    }
}
