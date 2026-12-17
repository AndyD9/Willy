//! La réponse d'un agent CLI dans le fil : son texte au fil de l'eau, ses outils et leurs résultats,
//! affichés et enregistrés avec les mêmes cartes que pour le modèle local. Partagé par les routes qui
//! tiennent une connexion (`acp.rs`, `codex.rs`), chacune traduisant son protocole.

use crate::agent::Ctx;
use crate::images::Picture;
use crate::types::*;
use anyhow::Result;
use serde_json::Value;
use std::collections::HashMap;

/// Ce que Willy fait d'une notification de l'agent.
#[derive(Debug)]
pub enum Step {
    Emit(AgentEvent),
    /// Images d'un résultat d'outil, à garder avant d'afficher ce résultat.
    Keep(Vec<Picture>),
    /// Enregistre le message, et l'annonce par cet événement.
    Store(Box<Message>, AgentEvent),
    Plan(Vec<TodoItem>),
}

/// Les images (contenus `image` en base64) d'un résultat d'outil, au plus `MAX_PER_RESULT`.
pub fn pictures<'a>(contents: impl Iterator<Item = &'a Value>) -> Vec<Picture> {
    contents
        .filter(|c| c["type"] == "image")
        .filter_map(|c| Picture::new(c["mimeType"].as_str().unwrap_or(""), c["data"].as_str().unwrap_or("")))
        .take(crate::images::MAX_PER_RESULT)
        .collect()
}

pub fn apply(ctx: &Ctx, steps: Vec<Step>) -> Result<()> {
    for step in steps {
        match step {
            Step::Emit(event) => ctx.emit(None, event),
            Step::Keep(pictures) => {
                crate::images::keep(&ctx.state.data_dir, &ctx.session_id, &pictures);
            }
            Step::Store(message, event) => super::record_own(ctx, None, &message, event)?,
            Step::Plan(items) => {
                ctx.state.store.set_plan(&ctx.session_id, &items)?;
                ctx.emit(None, AgentEvent::Plan { items });
            }
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct Reply {
    /// Texte en cours, pas encore enregistré.
    text: String,
    /// Un texte ou une réflexion est ouvert dans le fil.
    open: bool,
    /// Outils annoncés : nom chez Willy, et s'ils ont rendu leur résultat.
    tools: HashMap<String, (String, bool)>,
}

impl Reply {
    pub fn text(&mut self, text: &str) -> Vec<Step> {
        self.text.push_str(text);
        self.open = true;
        vec![Step::Emit(AgentEvent::TextDelta { text: text.to_string() })]
    }

    pub fn thought(&mut self, text: &str) -> Vec<Step> {
        self.open = true;
        vec![Step::Emit(AgentEvent::ReasoningDelta { text: text.to_string() })]
    }

    /// Ferme le texte en cours : il est enregistré.
    pub fn close(&mut self) -> Vec<Step> {
        if !std::mem::take(&mut self.open) {
            return vec![];
        }
        let text = std::mem::take(&mut self.text);
        if text.trim().is_empty() {
            return vec![Step::Emit(AgentEvent::AssistantEnd)];
        }
        let message = Message { role: "assistant".into(), content: text, ..Default::default() };
        vec![Step::Store(Box::new(message), AgentEvent::AssistantEnd)]
    }

    /// Affiche et enregistre un appel d'outil, s'il ne l'est pas déjà.
    pub fn call(&mut self, id: &str, name: &str, args: &Value) -> Vec<Step> {
        if id.is_empty() || self.knows(id) {
            return vec![];
        }
        self.tools.insert(id.to_string(), (name.to_string(), false));
        let (id, name, arguments) = (id.to_string(), name.to_string(), args.to_string());
        let mut steps = self.close();
        let call = ToolCall { id: id.clone(), name: name.clone(), arguments: arguments.clone() };
        let message = Message { role: "assistant".into(), tool_calls: vec![call], ..Default::default() };
        steps.push(Step::Store(Box::new(message), AgentEvent::ToolCall { id, name, arguments }));
        steps
    }

    /// L'outil est-il déjà dans le fil ?
    pub fn knows(&self, id: &str) -> bool {
        self.tools.contains_key(id)
    }

    /// Le résultat d'un outil annoncé, une seule fois.
    pub fn result(&mut self, id: &str, text: &str, is_error: bool, pictures: Vec<Picture>) -> Vec<Step> {
        let Some((name, done)) = self.tools.get_mut(id) else { return vec![] };
        if std::mem::replace(done, true) {
            return vec![];
        }
        let text = crate::tools::clip(text, super::RESULT_CHARS);
        let images: Vec<String> = pictures.iter().map(|p| p.name.clone()).collect();
        let message = Message { images: images.clone(), ..Message::tool_result(id, name, text.clone(), is_error) };
        let event = AgentEvent::ToolResult { id: id.to_string(), content: text, is_error, images };
        let keep = (!pictures.is_empty()).then_some(Step::Keep(pictures));
        keep.into_iter().chain([Step::Store(Box::new(message), event)]).collect()
    }

    /// Fin du tour : le texte en cours est fermé, et un outil resté sans résultat (tour arrêté,
    /// agent tué) en reçoit un, pour que la conversation reste lisible par un autre bot.
    pub fn finish(&mut self) -> Vec<Step> {
        let mut steps = self.close();
        let mut open: Vec<String> = self.tools.iter().filter(|(_, (_, done))| !done).map(|(id, _)| id.clone()).collect();
        open.sort();
        steps.extend(open.iter().flat_map(|id| self.result(id, "interrompu", true, vec![])));
        steps
    }
}
