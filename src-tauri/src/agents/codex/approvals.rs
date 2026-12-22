//! Les demandes d'accord de Codex : la question posée, et qui y répond.

use super::translate::{Translator, unwrapped};
use crate::agent::{Ctx, acts_alone, always_allowed, ask_permission_for, permission_mode};
use crate::agents::DETAIL_CHARS;
use crate::tools::{clip, describe, guarded};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Une question à poser avant de laisser Codex agir.
struct Question {
    tool: String,
    title: String,
    detail: String,
    /// Les fichiers modifiés, si ce n'est que cela.
    files: Vec<PathBuf>,
    /// L'un d'eux disparaît : Willy ne saurait pas le rendre, cela se demande même en mode Auto.
    deletes: bool,
    call: Option<String>,
}

/// La réponse à une demande de Codex ; None si Willy ne la connaît pas.
pub(super) async fn decide(ctx: &Ctx, translator: &Translator, message: &Value) -> Option<Value> {
    let params = &message["params"];
    let verdict = |allowed: bool| match allowed {
        _ if ctx.cancel.is_cancelled() => "cancel",
        true => "accept",
        false => "decline",
    };
    match message["method"].as_str()? {
        "item/commandExecution/requestApproval" => {
            let allowed = allows(ctx, command_question(translator, params)).await;
            Some(json!({ "decision": verdict(allowed) }))
        }
        "item/fileChange/requestApproval" => {
            let allowed = match change_question(translator, params) {
                Some(question) => allows(ctx, question).await,
                // On ne donne pas son accord à une modification qu'on ne peut pas montrer.
                None => false,
            };
            Some(json!({ "decision": verdict(allowed) }))
        }
        // L'accord pour un outil de serveur MCP passe par une question du serveur ; ses autres
        // questions n'ont pas d'écran ici.
        "mcpServer/elicitation/request" => {
            let is_call = params["_meta"]["codex_approval_kind"] == "mcp_tool_call";
            let allowed = is_call && allows(ctx, connector_question(params)).await;
            Some(json!({ "action": verdict(allowed), "content": if allowed { json!({}) } else { Value::Null } }))
        }
        // Des droits plus larges pour la suite : Willy s'en tient aux demandes une à une.
        "item/permissions/requestApproval" => Some(json!({ "permissions": {}, "scope": "turn" })),
        _ => None,
    }
}

fn command_question(translator: &Translator, params: &Value) -> Question {
    let id = params["itemId"].as_str().unwrap_or_default();
    let call = translator.reply.knows(id).then(|| id.to_string());
    let host = params["networkApprovalContext"]["host"].as_str();
    let (tool, (title, mut detail)) = match (params["command"].as_str(), host) {
        (_, Some(host)) => ("network", (format!("Accéder à {host}"), params["command"].as_str().map(unwrapped).unwrap_or_default())),
        (command, None) => ("bash", describe("bash", &json!({ "command": unwrapped(command.unwrap_or_default()) }))),
    };
    let mut add = |label: &str, text: &str| detail.push_str(&format!("\n\n{label} : {text}"));
    if let Some(cwd) = params["cwd"].as_str().filter(|cwd| !translator.roots.iter().any(|root| root == Path::new(cwd))) {
        add("Dossier", cwd);
    }
    if let Some(reason) = params["reason"].as_str().filter(|r| !r.trim().is_empty()) {
        add("Raison donnée", reason);
    }
    Question { tool: tool.into(), title, detail: clip(&detail, DETAIL_CHARS), files: vec![], deletes: false, call }
}

fn change_question(translator: &Translator, params: &Value) -> Option<Question> {
    let id = params["itemId"].as_str()?;
    let changes = translator.changes.get(id).filter(|all| !all.is_empty())?;
    let described: Vec<(String, String)> = changes
        .iter()
        .map(|c| {
            let (title, detail) = describe(c.name, &c.args);
            // Le diff de Codex dit mieux ce qui change que l'avant et l'après, qui répètent ce qui reste.
            (title, if c.name == "write_file" { detail } else { c.diff.clone() })
        })
        .collect();
    let (tool, title, detail) = match described.as_slice() {
        [(title, detail)] => (changes[0].name, title.clone(), detail.clone()),
        all => {
            let each: Vec<String> = all.iter().map(|(title, detail)| format!("{title}\n{detail}")).collect();
            let tool = if changes.iter().any(|c| c.name == "delete_file") { "delete_file" } else { "edit_file" };
            (tool, format!("Modifier {} fichiers", all.len()), each.join("\n\n"))
        }
    };
    Some(Question {
        tool: tool.into(),
        title,
        detail: clip(&detail, DETAIL_CHARS),
        files: changes.iter().flat_map(|c| c.files.clone()).collect(),
        deletes: changes.iter().any(|c| c.name == "delete_file"),
        call: Some(id.to_string()),
    })
}

fn connector_question(params: &Value) -> Question {
    let server = params["serverName"].as_str().unwrap_or("?");
    let args = &params["_meta"]["tool_params"];
    let detail = if args.is_null() { String::new() } else { serde_json::to_string_pretty(args).unwrap_or_default() };
    Question {
        tool: format!("mcp__{server}"),
        title: format!("{server} : {}", params["message"].as_str().unwrap_or("utiliser un outil")),
        detail: clip(&detail, DETAIL_CHARS),
        files: vec![],
        deletes: false,
        call: None,
    }
}

/// Willy accepte-t-il ? De lui-même quand le mode de la session ou un « toujours » le permet, sinon
/// c'est l'utilisateur qui répond. Sans clavier, jamais.
async fn allows(ctx: &Ctx, question: Question) -> bool {
    if !ctx.writes {
        return false;
    }
    let Question { tool, title, detail, files, deletes, call } = question;
    let risky = files.iter().find(|file| guarded(&ctx.root, file).is_some());
    let ordinary = !files.is_empty() && risky.is_none() && !deletes;
    let passes = acts_alone(ctx) || (ordinary && permission_mode(ctx) == "auto");
    if passes || always_allowed(ctx, &tool, risky.map(PathBuf::as_path)) {
        return true;
    }
    // Une suppression ne s'annule pas, et plusieurs fichiers ne se relisent pas d'un coup d'œil : la
    // question n'est alors pas celle d'une modification ordinaire.
    let single = files.first().filter(|_| files.len() == 1 && !deletes);
    let written = risky.or(single);
    ask_permission_for(ctx, None, call, &tool, title, detail, written.map(PathBuf::as_path)).await.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(list: Value) -> Value {
        json!({ "type": "fileChange", "id": "f1", "status": "inProgress", "changes": list })
    }

    /// Une demande d'accord montre chaque fichier touché, et rien n'est demandé sur ce qu'on ne peut montrer.
    #[test]
    fn an_approval_shows_every_file() {
        let mut t = Translator::new(Path::new("/projet"), "t1", "Codex");
        let two = changes(json!([
            { "path": "/projet/a.txt", "kind": { "type": "add" }, "diff": "un\n" },
            { "path": "/projet/b.txt", "kind": { "type": "update", "move_path": "/ailleurs/c.txt" }, "diff": "@@ -1 +1 @@\n-x\n+y\n" },
        ]));
        t.read("item/started", &json!({ "threadId": "t1", "item": two }));
        let asked = change_question(&t, &json!({ "itemId": "f1" })).unwrap();
        assert_eq!(asked.title, "Modifier 2 fichiers");
        assert!(
            asked.detail.contains("Écrire a.txt\nun") && asked.detail.contains("Déplacer b.txt vers /ailleurs/c.txt\n@@"),
            "{}",
            asked.detail
        );
        assert_eq!(asked.files, ["/projet/a.txt", "/projet/b.txt", "/ailleurs/c.txt"].map(PathBuf::from));
        assert!(change_question(&t, &json!({ "itemId": "inconnu" })).is_none());

        let params = json!({ "itemId": "c9", "command": "/bin/zsh -lc 'npm i'", "cwd": "/ailleurs", "reason": "réseau" });
        let asked = command_question(&t, &params);
        assert_eq!(
            (asked.tool.as_str(), asked.detail.as_str(), asked.call),
            ("bash", "npm i\n\nDossier : /ailleurs\n\nRaison donnée : réseau", None)
        );
    }
}
