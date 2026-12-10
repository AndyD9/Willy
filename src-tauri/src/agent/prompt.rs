//! Prompt système de l'agent principal et des sous-agents.

use super::*;

pub(super) fn system_prompt(ctx: &Ctx, sub_agent: bool) -> String {
    let mut p = system_text(&ctx.root, &crate::skills::list(&project_root(ctx)), &ctx.settings, sub_agent);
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

/// Fichier d'instructions du projet lu par Willy, s'il y en a un.
pub fn instructions_file(root: &std::path::Path) -> Option<&'static str> {
    ["WILLY.md", "AGENTS.md", "CLAUDE.md"].into_iter().find(|n| root.join(n).is_file())
}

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
            p.push_str(&format!("\nProject instructions ({name}):\n{}\n", tools::clip(&t, 6000)));
        }
    p.push_str(&crate::skills::prompt_section(skills));
    p
}
