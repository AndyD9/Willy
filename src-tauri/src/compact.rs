//! Résumé du contexte : quand l'historique approche la taille du contexte, les anciens
//! messages sont remplacés (pour le modèle seulement) par un résumé.

use crate::llm;
use crate::tools;
use crate::types::{Endpoint, Message, Stats};
use anyhow::{bail, Result};
use std::fmt::Write as _;
use tokio_util::sync::CancellationToken;

/// Caractères par token, tant que le serveur n'a pas donné ses vrais chiffres.
pub const CHARS_PER_TOKEN: f64 = 3.5;
/// Au-delà de cette part de la fenêtre, on gère le contexte.
pub const THRESHOLD: f64 = 0.75;
/// Objectif après réduction mécanique (sans appel au modèle).
pub const TARGET: f64 = 0.55;
/// Part de la fenêtre que peuvent occuper les messages gardés après un résumé.
pub const KEEP_BUDGET: f64 = 0.25;
/// Limite dure : au-delà, on coupe sans résumer pour que la requête passe.
pub const HARD_LIMIT: f64 = 0.92;
/// Au plus ce nombre de résumés par tour, espacés d'au moins MIN_GAP étapes.
pub const MAX_PER_TURN: usize = 2;
pub const MIN_GAP: usize = 3;

/// Au-delà de ce nombre de résultats d'outils dont le modèle voit les images, les plus anciens
/// ne lui sont plus envoyés.
pub const MAX_SEEN: usize = 8;
/// Les images sortent de ce que voit le modèle par blocs de cette taille : le début du prompt ne
/// change pas à chaque nouvelle capture, le cache du serveur tient.
const SEEN_BLOCK: usize = 4;

/// Tokens estimés des images que le modèle reçoit avec ces messages.
pub fn seen_image_tokens(msgs: &[Message]) -> usize {
    msgs.iter().filter(|m| m.look == Some(true)).map(|m| m.image_tokens as usize).sum()
}

/// Ce que pèse un token d'image, en caractères de texte équivalents (le ratio de départ du budget).
pub fn image_chars(tokens: usize) -> usize {
    tokens * 7 / 2
}

/// Taille d'un message en caractères, telle qu'envoyée au modèle ; ses images comptent pour
/// l'équivalent en texte de leurs tokens.
pub fn chars(msgs: &[Message]) -> usize {
    msgs.iter()
        .map(|m| {
            let calls: usize = m.tool_calls.iter().map(|t| t.arguments.len() + t.name.len() + 16).sum();
            m.wire_content().len() + calls + 16 + image_chars(seen_image_tokens(std::slice::from_ref(m)))
        })
        .sum()
}

/// Ne laisse au modèle que les images des derniers résultats d'outils (entre `MAX_SEEN` moins
/// `SEEN_BLOCK` et `MAX_SEEN`). Déterministe : le rang d'un message compte les images déjà retirées.
pub fn cap_seen_images(history: &mut [Message]) {
    let total = history.iter().filter(|m| m.look.is_some()).count();
    if total <= MAX_SEEN {
        return;
    }
    let first_seen = (total - 1) / SEEN_BLOCK * SEEN_BLOCK - SEEN_BLOCK;
    for m in history.iter_mut().filter(|m| m.look.is_some()).take(first_seen) {
        m.look = Some(false);
    }
}

/// Raccourcit les résultats d'outils anciens (tous sauf les `keep_last` derniers messages)
/// à `max_chars`, et n'envoie plus leurs images au modèle. Déterministe : refait à l'identique, le prompt reste stable pour le cache.
/// Renvoie le nombre de caractères économisés.
pub fn shrink_old_tool_results(history: &mut [Message], keep_last: usize, max_chars: usize) -> usize {
    let n = history.len();
    let mut saved = 0;
    for m in history.iter_mut().take(n.saturating_sub(keep_last)) {
        // Les images d'abord : ce sont les plus lourdes, et le texte du résultat reste.
        saved += image_chars(seen_image_tokens(std::slice::from_ref(m)));
        if m.look.is_some() {
            m.look = Some(false);
        }
        if m.role == "tool" && m.content.len() > max_chars {
            let before = m.content.len();
            m.content = tools::clip(&m.content, max_chars);
            saved += before.saturating_sub(m.content.len());
        }
    }
    saved
}

/// Point de coupe selon un budget : on garde la fin de l'historique tant qu'elle tient dans
/// `keep_chars`, au moins 2 messages, sans jamais séparer un résultat d'outil de son appel.
pub fn budget_cut(history: &[Message], keep_chars: usize) -> Option<usize> {
    let n = history.len();
    let mut cut = n;
    let mut used = 0;
    while cut > 0 {
        let c = chars(&history[cut - 1..cut]);
        if n - cut >= 2 && used + c > keep_chars {
            break;
        }
        used += c;
        cut -= 1;
    }
    while cut > 0 && cut < n && history[cut].role == "tool" {
        cut -= 1;
    }
    // Rien à résumer (ou seulement un résumé existant).
    let start = if history.first().is_some_and(|m| m.is_summary == Some(true)) { 1 } else { 0 };
    (cut > start).then_some(cut)
}

/// Où couper : on garde `history[cut..]`. Jamais juste avant un résultat d'outil,
/// pour ne pas le séparer de l'appel qui l'a produit.
pub fn cut_point(history: &[Message], keep: usize) -> Option<usize> {
    if history.len() <= keep + 1 {
        return None;
    }
    let mut cut = history.len() - keep;
    while cut > 0 && history[cut].role == "tool" {
        cut -= 1;
    }
    (cut >= 2).then_some(cut)
}

/// Transcription lisible des messages à résumer.
fn transcript(msgs: &[Message]) -> String {
    let mut out = String::new();
    for m in msgs {
        match m.role.as_str() {
            "user" if m.is_summary == Some(true) => {
                let _ = writeln!(out, "## Earlier summary\n{}\n", m.content);
            }
            "user" => {
                let _ = writeln!(out, "## User\n{}", m.content);
                if !m.attachments.is_empty() {
                    let _ = writeln!(out, "(attached: {})", m.attachments.join(", "));
                }
                out.push('\n');
            }
            "assistant" => {
                if !m.content.trim().is_empty() {
                    let _ = writeln!(out, "## Assistant\n{}\n", m.content.trim());
                }
                for t in &m.tool_calls {
                    let _ = writeln!(out, "## Assistant calls {}({})\n", t.name, tools::clip(&t.arguments, 600));
                }
            }
            "tool" => {
                let name = m.name.as_deref().unwrap_or("tool");
                let _ = writeln!(out, "## Result of {name}\n{}\n", tools::clip(&m.content, 800));
            }
            _ => {}
        }
    }
    out
}

/// Résume `msgs`. Si le premier message est un résumé précédent, il est mis à jour avec la
/// suite au lieu d'être résumé à son tour (l'information ne se dégrade pas d'un résumé à l'autre).
/// Renvoie aussi les mesures de l'appel.
pub async fn summarize(
    http: &reqwest::Client,
    ep: &Endpoint,
    msgs: &[Message],
    cancel: &CancellationToken,
) -> Result<(String, Stats)> {
    // La requête de résumé doit elle-même tenir dans le contexte.
    let max_chars = (ep.budget_window as usize) * 35 / 10 * 55 / 100;
    let (previous, rest) = match msgs.first() {
        Some(m) if m.is_summary == Some(true) => (Some(strip_summary_header(&m.content)), &msgs[1..]),
        _ => (None, msgs),
    };
    let text = tools::clip(&transcript(rest), max_chars.max(4000));
    if let Some(prev) = previous {
        let request = vec![
            Message::system(
                "You maintain the running summary of a working session between a user and Willy, a local coding agent. \
                 The summary replaces the history, so the agent must be able to continue the work from it alone."
                    .into(),
            ),
            Message::user(format!(
                "Current summary:\n{prev}\n\n---\nWhat happened since:\n{text}\n\n---\n\
                 Rewrite the summary so it includes what happened since, keeping the same sections \
                 (Requests, Facts and decisions, Changes made, Current state, Open questions). \
                 Keep every fact from the current summary that is still true. In the user's language. \
                 At most 700 words. Do not invent anything."
            )),
        ];
        return finish(http, ep, &request, cancel).await;
    }
    let request = vec![
        Message::system(
            "You compress the history of a working session between a user and Willy, a local coding agent. \
             The summary replaces the history, so the agent must be able to continue the work from it alone."
                .into(),
        ),
        Message::user(format!(
            "{text}\n\n---\nWrite the summary of the session above, in the user's language, with these sections:\n\
             1. Requests: what the user asked for, including constraints and preferences.\n\
             2. Facts and decisions: what was learned and decided, with exact file paths, names and values.\n\
             3. Changes made: files created or modified, and their current state.\n\
             4. Current state: what is done, what is in progress, the next step.\n\
             5. Open questions or problems.\n\
             Be factual and dense. At most 600 words. Do not invent anything."
        )),
    ];
    finish(http, ep, &request, cancel).await
}

async fn finish(http: &reqwest::Client, ep: &Endpoint, request: &[Message], cancel: &CancellationToken) -> Result<(String, Stats)> {
    let c = llm::complete(http, ep, request, &[], cancel, |_| {}).await?;
    let summary = c.content.trim().to_string();
    if summary.is_empty() {
        bail!("le modèle n'a pas produit de résumé");
    }
    Ok((summary, c.stats))
}

const HEADER_END: &str = "]\n\n";
const FACTS_MARK: &str = "\n\n---\nFaits suivis par Willy";
const PINS_MARK: &str = "\n\n---\nPassages épinglés par l'utilisateur";

/// Le contenu d'un résumé avec `text` à la place du texte écrit par le modèle : l'en-tête, les
/// faits suivis par Willy et les passages épinglés restent.
pub fn replace_summary(content: &str, text: &str) -> String {
    let (header, body) = content.split_once(HEADER_END).unwrap_or(("", content));
    let tail = [FACTS_MARK, PINS_MARK].iter().filter_map(|mark| body.find(mark)).min().map_or("", |at| &body[at..]);
    let header = if header.is_empty() { String::new() } else { format!("{header}{HEADER_END}") };
    format!("{header}{}{tail}", text.trim())
}

/// Retire l'en-tête et les faits ajoutés par Willy d'un message de résumé.
pub fn strip_summary_header(content: &str) -> String {
    let body = content.split_once(HEADER_END).map(|x| x.1).unwrap_or(content);
    let body = body.split(FACTS_MARK).next().unwrap_or(body);
    body.split(PINS_MARK).next().unwrap_or(body).trim().to_string()
}

/// Nombre maximal de passages épinglés par session, et taille de chacun : ils occupent le
/// contexte après chaque résumé.
const PINS_MAX: usize = 12;
const PIN_MAX_CHARS: usize = 600;

/// Ajoute un passage aux épingles. Renvoie false s'il n'y avait rien à ajouter (vide, ou déjà là).
pub fn push_pin(pins: &mut Vec<String>, text: &str) -> Result<bool> {
    let text = pin_text(text);
    if text.is_empty() || pins.contains(&text) {
        return Ok(false);
    }
    if pins.len() >= PINS_MAX {
        bail!("Déjà {PINS_MAX} passages épinglés : retires-en un d'abord.");
    }
    pins.push(text);
    Ok(true)
}

/// Un passage tel qu'il est épinglé : sans blancs autour, coupé s'il est trop long.
fn pin_text(text: &str) -> String {
    let t = text.trim();
    if t.chars().count() <= PIN_MAX_CHARS {
        return t.to_string();
    }
    format!("{} […]", t.chars().take(PIN_MAX_CHARS).collect::<String>().trim_end())
}

/// Faits que Willy suit lui-même (pas de dépendance à la mémoire du modèle).
#[derive(Default)]
pub struct Facts {
    /// Passages épinglés par l'utilisateur.
    pub pins: Vec<String>,
    pub plan: Vec<crate::types::TodoItem>,
    pub files_changed: Vec<String>,
    pub commands: Vec<String>,
}

pub fn facts_text(f: &Facts) -> String {
    let mut out = String::new();
    if !f.plan.is_empty() {
        out.push_str("\nPlan :\n");
        for it in &f.plan {
            let mark = match it.status.as_str() {
                "completed" => "[x]",
                "in_progress" => "[>]",
                "skipped" => "[-]",
                _ => "[ ]",
            };
            let _ = writeln!(out, "{mark} {}", it.content);
        }
        // Sans cela, un modèle qui a perdu le fil après le résumé réécrit le plan déjà exécuté.
        if f.plan.iter().all(|it| matches!(it.status.as_str(), "completed" | "skipped")) {
            out.push_str(
                "Toutes les étapes de ce plan ont déjà été exécutées : tu en es à vérifier le résultat. \
                 Corrige toi-même ce qui manque, n'écris pas de nouveau plan pour ce travail.\n",
            );
        }
    }
    if !f.files_changed.is_empty() {
        let _ = writeln!(out, "\nFichiers modifiés pendant la session : {}", f.files_changed.join(", "));
    }
    if !f.commands.is_empty() {
        out.push_str("\nDernières commandes lancées :\n");
        for c in &f.commands {
            let _ = writeln!(out, "$ {c}");
        }
    }
    let facts = if out.is_empty() { out } else { format!("{FACTS_MARK} (exacts) :\n{out}") };
    format!("{facts}{}", pins_text(&f.pins))
}

/// Les passages épinglés, toujours à la fin d'un résumé : c'est ce qui permet de les y remplacer
/// quand l'utilisateur en ajoute ou en retire un (`replace_pins`).
fn pins_text(pins: &[String]) -> String {
    if pins.is_empty() {
        return String::new();
    }
    let mut out = format!("{PINS_MARK} (à garder mot pour mot) :\n");
    for p in pins {
        let _ = writeln!(out, "- {}", p.replace('\n', "\n  "));
    }
    out
}

/// Le contenu d'un résumé avec `pins` à la place de ses passages épinglés.
pub fn replace_pins(content: &str, pins: &[String]) -> String {
    let body = content.split(PINS_MARK).next().unwrap_or(content);
    format!("{body}{}", pins_text(pins))
}

pub fn summary_message(summary: &str, facts: &str, covered: usize, until: Option<i64>) -> Message {
    let header = format!("Résumé des {covered} messages précédents de cette session, fait automatiquement pour libérer du contexte");
    with_header(&header, summary, facts, until)
}

/// Premier message d'une session qui en continue une autre : le résumé de celle-ci.
pub fn handoff_message(summary: &str, facts: &str, covered: usize) -> Message {
    let header = format!("Résumé de la session précédente ({covered} messages), dont celle-ci est la suite");
    with_header(&header, summary, facts, None)
}

fn with_header(header: &str, summary: &str, facts: &str, until: Option<i64>) -> Message {
    Message {
        role: "user".into(),
        content: format!("[{header}]\n\n{summary}{facts}"),
        is_summary: Some(true),
        summary_until: until,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ToolCall;

    fn m(role: &str) -> Message {
        Message { role: role.into(), content: "x".repeat(100), ..Default::default() }
    }

    #[test]
    fn cut_never_splits_a_tool_result_from_its_call() {
        let mut call = m("assistant");
        call.tool_calls.push(ToolCall { id: "a".into(), name: "read_file".into(), arguments: "{}".into() });
        let h = vec![m("user"), m("assistant"), m("user"), call, m("tool"), m("tool"), m("assistant"), m("user")];
        // keep=4 tomberait sur un résultat d'outil (index 4) : on recule jusqu'à l'appel.
        assert_eq!(cut_point(&h, 4), Some(3));
        assert_eq!(cut_point(&h, 7), None);
    }

    #[test]
    fn budget_cut_keeps_what_fits_and_respects_tool_pairs() {
        let mut call = m("assistant");
        call.tool_calls.push(ToolCall { id: "a".into(), name: "read_file".into(), arguments: "{}".into() });
        let big = Message { role: "tool".into(), content: "y".repeat(5000), ..Default::default() };
        let h = vec![m("user"), m("assistant"), call, big, m("assistant"), m("user")];
        // Budget pour ~2 petits messages : on coupe juste avant l'assistant final.
        assert_eq!(budget_cut(&h, 300), Some(4));
        // Budget qui inclut le gros résultat : on recule jusqu'à son appel.
        assert_eq!(budget_cut(&h, 5450), Some(2));
        // Tout tient : rien à résumer.
        assert_eq!(budget_cut(&h, 100_000), None);
    }

    #[test]
    fn shrink_touches_only_old_tool_results() {
        let tool = |n| Message { role: "tool".into(), content: "z".repeat(n), ..Default::default() };
        let mut h = vec![tool(3000), m("assistant"), tool(3000)];
        let saved = shrink_old_tool_results(&mut h, 1, 1000);
        assert!(saved > 1500);
        assert!(h[0].content.len() < 1200);
        assert_eq!(h[2].content.len(), 3000);
    }

    /// Une image vue par le modèle pèse dans le budget ; les plus anciennes sortent de ce qu'il
    /// voit, par blocs, et les vieux résultats raccourcis perdent les leurs.
    #[test]
    fn seen_images_count_in_the_budget_and_the_oldest_leave() {
        let shot = || Message { role: "tool".into(), images: vec!["a.png".into()], look: Some(true), image_tokens: 2000, ..Default::default() };
        let seen = |h: &[Message]| h.iter().filter(|m| m.look == Some(true)).count();
        let unseen = Message { look: None, ..shot() };
        assert_eq!(chars(&[shot()]), chars(&[unseen]) + 7000);

        let mut h: Vec<Message> = (0..MAX_SEEN).map(|_| shot()).collect();
        cap_seen_images(&mut h);
        assert_eq!(seen(&h), MAX_SEEN);
        // La neuvième en fait sortir quatre ; les trois suivantes n'en font sortir aucune.
        for expected in [5, 6, 7, 8, 5] {
            h.push(shot());
            cap_seen_images(&mut h);
            assert_eq!(seen(&h), expected);
        }
        assert!(h[0].look == Some(false) && h.last().unwrap().look == Some(true));

        let mut h = vec![shot(), m("assistant"), shot()];
        assert_eq!(shrink_old_tool_results(&mut h, 1, 1000), 7000);
        assert_eq!((h[0].look, h[2].look), (Some(false), Some(true)));
    }

    #[test]
    fn facts_say_when_the_plan_is_already_done() {
        let item = |status: &str| crate::types::TodoItem { content: "Étape".into(), status: status.into(), independent: false };
        let facts = |plan| facts_text(&Facts { plan, ..Default::default() });
        assert!(facts(vec![item("completed"), item("skipped")]).contains("déjà été exécutées"));
        assert!(!facts(vec![item("completed"), item("pending")]).contains("déjà été exécutées"));
    }

    #[test]
    fn summary_header_and_facts_are_stripped_for_incremental_updates() {
        let f = Facts { files_changed: vec!["a.rs".into()], pins: vec!["Ne touche pas à\nla base.".into()], ..Default::default() };
        let msg = summary_message("Le résumé.", &facts_text(&f), 4, None);
        assert_eq!(strip_summary_header(&msg.content), "Le résumé.");
        assert!(msg.content.contains("a.rs") && msg.content.contains("- Ne touche pas à\n  la base."));
        // Même chose pour le premier message d'une session qui en continue une autre.
        assert_eq!(strip_summary_header(&handoff_message("Le résumé.", &facts_text(&f), 4).content), "Le résumé.");
        // Des épingles sans autre fait suivi : le résumé se retrouve quand même.
        let only_pins = Facts { pins: vec!["À garder.".into()], ..Default::default() };
        assert_eq!(strip_summary_header(&summary_message("Le résumé.", &facts_text(&only_pins), 4, None).content), "Le résumé.");
    }

    #[test]
    fn the_text_of_a_summary_is_replaced_without_touching_the_rest() {
        let f = Facts { files_changed: vec!["a.rs".into()], pins: vec!["Épingle.".into()], ..Default::default() };
        let content = summary_message("Le résumé.", &facts_text(&f), 4, None).content;
        let edited = replace_summary(&content, "  Corrigé à la main.\n");
        assert_eq!(strip_summary_header(&edited), "Corrigé à la main.");
        assert_eq!(edited.replace("Corrigé à la main.", "Le résumé."), content);
        // Sans fait ni épingle.
        let bare = summary_message("Le résumé.", "", 4, None).content;
        assert_eq!(replace_summary(&bare, "Autre."), bare.replace("Le résumé.", "Autre."));
    }

    #[test]
    fn pins_are_replaced_in_a_summary_without_touching_the_rest() {
        let f = Facts { files_changed: vec!["a.rs".into()], pins: vec!["Ancienne.".into()], ..Default::default() };
        let content = summary_message("Le résumé.", &facts_text(&f), 4, None).content;
        let swapped = replace_pins(&content, &["Nouvelle.".into()]);
        assert!(swapped.contains("- Nouvelle.") && !swapped.contains("Ancienne.") && swapped.contains("a.rs"), "{swapped}");
        // Plus d'épingle : la section disparaît ; en remettre une la recrée.
        let none = replace_pins(&swapped, &[]);
        assert!(!none.contains("épinglés") && none.contains("a.rs"));
        assert!(replace_pins(&none, &["Encore.".into()]).ends_with("- Encore.\n"));
    }

    #[test]
    fn a_pin_is_trimmed_and_cut_when_too_long() {
        assert_eq!(pin_text("  garde ça \n"), "garde ça");
        let long = pin_text(&"é".repeat(2000));
        assert!(long.chars().count() < PIN_MAX_CHARS + 10 && long.ends_with("[…]"));
    }

    #[test]
    fn pins_refuse_duplicates_blanks_and_a_thirteenth() {
        let mut pins = vec![];
        assert!(push_pin(&mut pins, " a ").unwrap());
        assert!(!push_pin(&mut pins, "a").unwrap());
        assert!(!push_pin(&mut pins, "  ").unwrap());
        for i in 1..PINS_MAX {
            assert!(push_pin(&mut pins, &format!("passage {i}")).unwrap());
        }
        assert!(push_pin(&mut pins, "de trop").is_err());
        assert_eq!(pins.len(), PINS_MAX);
    }
}
