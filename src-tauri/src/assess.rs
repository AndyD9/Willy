//! Vérification sur preuves, à la fin d'un plan exécuté par l'orchestrateur. Que le modèle conclue
//! son tour ne suffit pas à dire que la tâche est faite : avant le plan, un appel au modèle liste
//! les exigences de la demande ; à la fin, un examinateur au contexte neuf et sans outils dit pour
//! chacune si elle est tenue, en citant les sorties d'outils qui le montrent. Le code contrôle que
//! chaque exigence a son verdict et que chaque preuve citée existe, et redemande sinon.
//!
//! Une preuve est une sortie d'outil (commande, lecture, écriture…), de l'agent principal ou d'un
//! sous-agent. Le rapport d'un sous-agent n'en est pas une : il dit ce qu'il a fait, aucun outil
//! ne l'a montré. Idée reprise de l'évaluateur de NOCA (NVIDIA).

use crate::agent::Ctx;
use crate::store::Store;
use crate::types::*;
use crate::{llm, tools};
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::collections::HashMap;

/// Exigences gardées au plus.
const MAX_REQUIREMENTS: usize = 8;
/// Taille d'une preuve montrée à l'examinateur.
const EVIDENCE_CHARS: usize = 1200;
/// Taille de l'ensemble des preuves : les plus récentes d'abord.
const EVIDENCE_TOTAL: usize = 40_000;
/// Corrections demandées à l'examinateur quand son verdict ne tient pas.
const MAX_FIXES: usize = 2;

const REQUIREMENTS_PROMPT: &str = "You read a task request and list what must be true once it is done. \
Write each requirement as one short, checkable statement (a file exists and contains X, the tests pass, \
the function returns Y…). Only what the request asks for, explicitly or obviously; at most 8, fewer is \
better. Use the language of the request. Reply with JSON only, in this form: \
{\"requirements\": [\"...\", \"...\"]}";

const ASSESS_PROMPT: &str = "You check whether a task was really done. You get the requirements of the \
request and observations: outputs of the tools that were run, each with an id (E1, E2…). For each \
requirement, give a verdict: \"satisfied\" only if observations show it (cite their ids), \"unmet\" if \
they show it is not true, \"unknown\" if nothing shows it either way. What an agent says it did is not \
proof; only tool outputs are. Reply with JSON only, in this form: \
{\"verdicts\": [{\"requirement\": 1, \"status\": \"satisfied\", \"evidence\": [\"E3\"], \"note\": \"short reason\"}]}";

/// Une sortie d'outil, citable par son id.
pub struct Evidence {
    pub id: String,
    /// L'outil et sa cible (commande, chemin…).
    pub source: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    Satisfied,
    Unmet,
    Unknown,
}

/// Le verdict sur une exigence.
#[derive(Debug, Clone)]
pub struct Finding {
    pub requirement: String,
    pub status: Status,
    pub note: String,
}

/// Les exigences de la demande, dans sa langue. Erreur si le modèle n'en donne pas de lisibles.
pub async fn requirements(ctx: &Ctx, goal: &str) -> Result<Vec<String>> {
    let request = [Message::system(REQUIREMENTS_PROMPT.into()), Message::user(tools::clip(goal, 6000))];
    let reply = ask(ctx, &request).await?;
    let list: Vec<String> = json_in(&reply)?["requirements"]
        .as_array()
        .ok_or_else(|| anyhow!("pas de liste « requirements »"))?
        .iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .take(MAX_REQUIREMENTS)
        .map(String::from)
        .collect();
    if list.is_empty() {
        bail!("aucune exigence");
    }
    Ok(list)
}

/// Les sorties d'outils enregistrées après le message `since` (id), dans l'ordre où elles sont
/// venues, celles d'un sous-agent à la place de son étape ; seules les plus récentes tiennent dans
/// `EVIDENCE_TOTAL`. Lues dans le journal de la session : un résumé du contexte en cours de route
/// n'en fait rien perdre.
pub fn evidence(store: &Store, session_id: &str, since: i64) -> Result<Vec<Evidence>> {
    let mut outputs: Vec<(String, String)> = Vec::new();
    let sub_agent = |call_id: &str| store.messages_under(session_id, call_id);
    collect(&store.messages_after(session_id, since)?, &sub_agent, &mut outputs)?;
    let mut kept = Vec::new();
    let mut total = 0;
    for (source, text) in outputs.into_iter().rev() {
        let text = tools::clip(&text, EVIDENCE_CHARS);
        total += source.len() + text.len();
        if total > EVIDENCE_TOTAL {
            break;
        }
        kept.push((source, text));
    }
    kept.reverse();
    Ok(kept.into_iter().enumerate().map(|(n, (source, text))| Evidence { id: format!("E{}", n + 1), source, text }).collect())
}

/// Ajoute à `out` les sorties d'outils d'une conversation. Le rapport d'un sous-agent est remplacé
/// par les sorties d'outils de sa conversation (`sub_agent` la donne, d'après l'id de l'appel).
fn collect(
    messages: &[Message],
    sub_agent: &dyn Fn(&str) -> Result<Vec<Message>>,
    out: &mut Vec<(String, String)>,
) -> Result<()> {
    let calls: HashMap<&str, &ToolCall> =
        messages.iter().flat_map(|m| &m.tool_calls).map(|c| (c.id.as_str(), c)).collect();
    for m in messages.iter().filter(|m| m.role == "tool") {
        let Some(call) = m.tool_call_id.as_deref().and_then(|id| calls.get(id)) else { continue };
        if call.name == "task" {
            collect(&sub_agent(&call.id)?, sub_agent, out)?;
            continue;
        }
        let failed = if m.is_error == Some(true) { " (erreur)" } else { "" };
        out.push((format!("{}{failed}", label(call)), m.content.clone()));
    }
    Ok(())
}

/// L'outil et sa cible, en une ligne courte.
fn label(call: &ToolCall) -> String {
    let args: Value = serde_json::from_str(&call.arguments).unwrap_or_default();
    let target = ["command", "path", "url", "pattern", "query"].iter().find_map(|k| args[*k].as_str());
    match target {
        Some(t) => format!("{} {}", call.name, tools::clip(&t.replace('\n', " "), 160)),
        None => call.name.clone(),
    }
}

/// Le verdict de l'examinateur, contrôlé : une entrée par exigence, des preuves qui existent.
/// S'il ne tient pas, l'examinateur est repris `MAX_FIXES` fois au plus.
pub async fn assess(ctx: &Ctx, goal: &str, requirements: &[String], evidence: &[Evidence]) -> Result<Vec<Finding>> {
    let mut prompt = format!("Request:\n{}\n\nRequirements:\n", tools::clip(goal, 3000));
    for (k, r) in requirements.iter().enumerate() {
        prompt.push_str(&format!("{}. {r}\n", k + 1));
    }
    prompt.push_str("\nObservations:\n");
    if evidence.is_empty() {
        prompt.push_str("(none)\n");
    }
    for e in evidence {
        prompt.push_str(&format!("[{}] {}\n{}\n\n", e.id, e.source, e.text));
    }
    let mut request = vec![Message::system(ASSESS_PROMPT.into()), Message::user(prompt)];
    let mut problem = String::new();
    for _ in 0..=MAX_FIXES {
        let reply = ask(ctx, &request).await?;
        match check(&reply, requirements, evidence) {
            Ok(findings) => return Ok(findings),
            Err(e) => problem = format!("{e:#}"),
        }
        request.push(Message { role: "assistant".into(), content: reply, ..Default::default() });
        request.push(Message::user(format!(
            "This verdict cannot be used: {problem}. Reply again with the JSON only, one verdict per \
             requirement, citing only observation ids that exist."
        )));
    }
    bail!("verdict illisible : {problem}")
}

/// Lit et contrôle la réponse de l'examinateur.
fn check(reply: &str, requirements: &[String], evidence: &[Evidence]) -> Result<Vec<Finding>> {
    let v = json_in(reply)?;
    let verdicts = v["verdicts"].as_array().ok_or_else(|| anyhow!("no \"verdicts\" list"))?;
    let mut found: Vec<Option<Finding>> = vec![None; requirements.len()];
    for item in verdicts {
        let n = item["requirement"].as_u64().unwrap_or(0) as usize;
        let slot = n.checked_sub(1).and_then(|k| found.get_mut(k)).ok_or_else(|| anyhow!("requirement {n} does not exist"))?;
        if slot.is_some() {
            bail!("requirement {n} has two verdicts");
        }
        let status = match item["status"].as_str().unwrap_or("") {
            "satisfied" => Status::Satisfied,
            "unmet" => Status::Unmet,
            "unknown" => Status::Unknown,
            other => bail!("requirement {n}: unknown status \"{other}\""),
        };
        let cited: Vec<&str> = item["evidence"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        if let Some(bad) = cited.iter().find(|id| !evidence.iter().any(|e| e.id == **id)) {
            bail!("requirement {n} cites {bad}, which is not an observation id");
        }
        if status == Status::Satisfied && cited.is_empty() {
            bail!("requirement {n} is satisfied without any observation cited");
        }
        let note = item["note"].as_str().unwrap_or("").trim().to_string();
        *slot = Some(Finding { requirement: requirements[n - 1].clone(), status, note });
    }
    if let Some(k) = found.iter().position(Option::is_none) {
        bail!("requirement {} has no verdict", k + 1);
    }
    Ok(found.into_iter().flatten().collect())
}

/// Le premier objet JSON de la réponse (le modèle l'entoure parfois de texte ou d'un bloc de code).
fn json_in(reply: &str) -> Result<Value> {
    let start = reply.find('{').ok_or_else(|| anyhow!("no JSON object in the reply"))?;
    let end = reply.rfind('}').filter(|&e| e > start).ok_or_else(|| anyhow!("no JSON object in the reply"))?;
    serde_json::from_str(&reply[start..=end]).map_err(|e| anyhow!("invalid JSON: {e}"))
}

/// Le modèle principal, sans outils, sur un autre slot que celui de l'agent principal quand les
/// slots sont épinglés : son cache de prompt n'est pas écrasé par cet appel au contexte neuf.
async fn ask(ctx: &Ctx, request: &[Message]) -> Result<String> {
    let mut ep = ctx.settings.endpoint(RoleName::Main);
    if ctx.settings.pin_slots && ep.slots > 1 {
        ep.slot = Some(ep.slots - 1);
    }
    Ok(llm::complete(&ctx.state.http, &ep, request, &[], &ctx.cancel, |_| {}).await?.content)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(n: usize) -> Vec<Evidence> {
        (1..=n).map(|k| Evidence { id: format!("E{k}"), source: "bash".into(), text: "ok".into() }).collect()
    }
    fn reqs() -> Vec<String> {
        vec!["a.txt existe".into(), "les tests passent".into()]
    }

    #[test]
    fn a_verdict_covers_every_requirement_with_real_evidence() {
        let reply = "Voici :\n```json\n{\"verdicts\": [{\"requirement\": 2, \"status\": \"unknown\"}, \
                     {\"requirement\": 1, \"status\": \"satisfied\", \"evidence\": [\"E2\"], \"note\": \"vu\"}]}\n```";
        let f = check(reply, &reqs(), &ev(2)).unwrap();
        assert_eq!((f[0].status, f[0].requirement.as_str(), f[0].note.as_str()), (Status::Satisfied, "a.txt existe", "vu"));
        assert_eq!(f[1].status, Status::Unknown);
    }

    #[test]
    fn a_verdict_that_does_not_hold_is_refused() {
        let bad = [
            ("{\"verdicts\": [{\"requirement\": 1, \"status\": \"satisfied\", \"evidence\": [\"E1\"]}]}", "no verdict"),
            ("{\"verdicts\": [{\"requirement\": 1, \"status\": \"satisfied\", \"evidence\": [\"E9\"]}, {\"requirement\": 2, \"status\": \"unmet\"}]}", "E9"),
            ("{\"verdicts\": [{\"requirement\": 1, \"status\": \"satisfied\"}, {\"requirement\": 2, \"status\": \"unmet\"}]}", "without any observation"),
            ("{\"verdicts\": [{\"requirement\": 3, \"status\": \"unmet\"}]}", "does not exist"),
            ("{\"verdicts\": [{\"requirement\": 1, \"status\": \"unmet\"}, {\"requirement\": 1, \"status\": \"unmet\"}]}", "two verdicts"),
            ("{\"verdicts\": [{\"requirement\": 1, \"status\": \"done\"}]}", "unknown status"),
            ("tout est bon", "no JSON"),
        ];
        for (reply, why) in bad {
            let e = format!("{:#}", check(reply, &reqs(), &ev(2)).unwrap_err());
            assert!(e.contains(why), "{reply} → {e}");
        }
    }

    /// Les preuves viennent du journal : ce qui précède `since` n'en est pas, un sous-agent en
    /// apporte, et un résumé du contexte entre-temps n'y change rien.
    #[test]
    fn evidence_is_read_from_the_session_log() {
        let dir = std::env::temp_dir().join(format!("willy-assess-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let project = store.add_project(dir.to_str().unwrap()).unwrap();
        let s = store.create_session(&project.id).unwrap().id;
        let call = |id: &str, name: &str, args: Value| ToolCall { id: id.into(), name: name.into(), arguments: args.to_string() };
        let calling = |c: ToolCall| Message { role: "assistant".into(), tool_calls: vec![c], ..Default::default() };
        store.add_message(&s, None, &calling(call("old", "list_dir", serde_json::json!({"path": "avant"})))).unwrap();
        let since = store.add_message(&s, None, &Message::tool_result("old", "list_dir", "avant le plan".into(), false)).unwrap();
        store.add_message(&s, None, &calling(call("t1", "task", serde_json::json!({"prompt": "p"})))).unwrap();
        store.add_message(&s, Some("t1"), &calling(call("w1", "write_file", serde_json::json!({"path": "a.txt"})))).unwrap();
        store.add_message(&s, Some("t1"), &Message::tool_result("w1", "write_file", "Créé a.txt".into(), false)).unwrap();
        store.add_message(&s, None, &Message::tool_result("t1", "task", "fait".into(), false)).unwrap();
        store.add_message(&s, None, &Message::user("[Résumé] tout ce qui précède".into())).unwrap();
        store.add_message(&s, None, &calling(call("b1", "bash", serde_json::json!({"command": "cat a.txt"})))).unwrap();
        store.add_message(&s, None, &Message::tool_result("b1", "bash", "un".into(), false)).unwrap();
        let e = evidence(&store, &s, since).unwrap();
        let seen: Vec<(&str, &str, &str)> = e.iter().map(|e| (e.id.as_str(), e.source.as_str(), e.text.as_str())).collect();
        assert_eq!(seen, vec![("E1", "write_file a.txt", "Créé a.txt"), ("E2", "bash cat a.txt", "un")]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn evidence_is_tool_output_not_what_a_sub_agent_reports() {
        let call = |id: &str, name: &str, args: Value| ToolCall { id: id.into(), name: name.into(), arguments: args.to_string() };
        let turn = vec![
            Message {
                role: "assistant".into(),
                tool_calls: vec![call("t1", "task", serde_json::json!({"prompt": "p"})), call("b1", "bash", serde_json::json!({"command": "cargo test"}))],
                ..Default::default()
            },
            Message::tool_result("t1", "task", "J'ai tout fait.".into(), false),
            Message::tool_result("b1", "bash", "test result: FAILED".into(), true),
        ];
        let mut out = Vec::new();
        collect(&turn, &|_| Ok(vec![]), &mut out).unwrap();
        assert_eq!(out, vec![("bash cargo test (erreur)".to_string(), "test result: FAILED".to_string())]);
    }
}
