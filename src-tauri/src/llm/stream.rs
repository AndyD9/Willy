//! Partie commune aux deux clients : lecture du flux ligne par ligne, et accumulateur qui
//! reçoit les morceaux déjà décodés (texte, réflexion, appels d'outil, mesures), applique
//! les garde-fous de boucle et produit la réponse finale.

use super::{new_call_id, Completion, Delta, Looped};
use crate::loopguard::LoopGuard;
use crate::types::{Stats, ToolCall};
use anyhow::{bail, Result};
use futures_util::StreamExt;
use tokio_util::sync::CancellationToken;

/// Un détecteur par flux : texte, réflexion, arguments de chaque appel d'outil.
struct Guards {
    text: LoopGuard,
    reasoning: LoopGuard,
    args: Vec<LoopGuard>,
}

impl Guards {
    fn new() -> Self {
        Guards { text: LoopGuard::for_text(), reasoning: LoopGuard::for_text(), args: Vec::new() }
    }

    fn args(&mut self, idx: usize, chunk: &str) -> bool {
        while self.args.len() <= idx {
            self.args.push(LoopGuard::for_code());
        }
        self.args[idx].push(chunk)
    }
}

/// Appel d'outil reçu par fragments (OpenAI), repéré par son index.
#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    args: String,
}

/// Accumule une réponse en streaming. Chaque client décode son format et appelle ces
/// méthodes ; il lit `looped()` pour savoir quand fermer le flux.
pub(super) struct Accumulator<F> {
    on_delta: F,
    guards: Guards,
    partial: Vec<PartialCall>,
    /// Appels reçus entiers (Ollama).
    calls: Vec<ToolCall>,
    looped: Option<Looped>,
    pub prompt_tokens: Option<u64>,
    pub stats: Stats,
    pub truncated: bool,
}

impl<F: FnMut(Delta)> Accumulator<F> {
    pub fn new(on_delta: F) -> Self {
        Accumulator {
            on_delta,
            guards: Guards::new(),
            partial: Vec::new(),
            calls: Vec::new(),
            looped: None,
            prompt_tokens: None,
            stats: Stats::default(),
            truncated: false,
        }
    }

    /// Une boucle a été repérée : le client doit arrêter la lecture.
    pub fn looped(&self) -> bool {
        self.looped.is_some()
    }

    pub fn text(&mut self, t: &str) {
        if t.is_empty() {
            return;
        }
        (self.on_delta)(Delta::Text(t.to_string()));
        if self.guards.text.push(t) {
            self.looped = Some(Looped::Text);
        }
    }

    pub fn reasoning(&mut self, t: &str) {
        if t.is_empty() {
            return;
        }
        (self.on_delta)(Delta::Reasoning(t.to_string()));
        if self.guards.reasoning.push(t) {
            self.looped = Some(Looped::Reasoning);
        }
    }

    pub fn progress(&mut self, processed: u64, total: u64, cache: u64) {
        (self.on_delta)(Delta::Progress { processed, total, cache });
    }

    /// Fragment de l'appel n° `idx` : identifiant, morceau de nom, morceau d'arguments.
    pub fn call_fragment(&mut self, idx: usize, id: Option<&str>, name: Option<&str>, args: Option<&str>) {
        while self.partial.len() <= idx {
            self.partial.push(PartialCall::default());
        }
        let p = &mut self.partial[idx];
        if let Some(id) = id {
            p.id = id.to_string();
        }
        if let Some(n) = name {
            p.name.push_str(n);
        }
        if let Some(a) = args {
            p.args.push_str(a);
            if self.guards.args(idx, a) {
                self.looped = Some(Looped::ToolArgs(p.name.clone()));
            }
        }
    }

    /// Arguments de l'appel n° `idx` envoyés d'un bloc : remplacent ceux déjà reçus.
    pub fn set_call_args(&mut self, idx: usize, args: String) {
        if let Some(p) = self.partial.get_mut(idx) {
            p.args = args;
        }
    }

    /// Appel d'outil reçu entier.
    pub fn call(&mut self, call: ToolCall) {
        self.calls.push(call);
    }

    /// Réponse finale. Après une boucle, le texte s'arrête avant la répétition et les appels
    /// d'outil sont abandonnés.
    pub fn finish(self) -> Completion {
        // Le détecteur du texte garde tout ce qu'il a reçu, coupé à la boucle s'il y en a une.
        let content = self.guards.text.kept().to_string();
        let tool_calls = if self.looped.is_some() {
            Vec::new()
        } else {
            self.partial
                .into_iter()
                .filter(|p| !p.name.is_empty())
                .map(|p| ToolCall {
                    id: if p.id.is_empty() { new_call_id() } else { p.id },
                    name: p.name,
                    arguments: if p.args.trim().is_empty() { "{}".into() } else { p.args },
                })
                .chain(self.calls)
                .collect()
        };
        Completion {
            content,
            tool_calls,
            prompt_tokens: self.prompt_tokens,
            stats: self.stats,
            looped: self.looped,
            truncated: self.truncated,
        }
    }
}

/// Lit le flux dans un accumulateur, ligne par ligne, jusqu'à ce que `parse` renvoie
/// `false`, que le flux se termine ou que la session soit interrompue.
pub(super) async fn collect<F: FnMut(Delta)>(
    resp: reqwest::Response,
    cancel: &CancellationToken,
    on_delta: F,
    mut parse: impl FnMut(&mut Accumulator<F>, &str) -> Result<bool>,
) -> Result<Completion> {
    let mut acc = Accumulator::new(on_delta);
    for_each_line(resp, cancel, |line| parse(&mut acc, line)).await?;
    Ok(acc.finish())
}

/// Lit une réponse ligne par ligne, en s'arrêtant si la session est interrompue.
/// `f` renvoie `false` pour arrêter la lecture.
async fn for_each_line<F>(resp: reqwest::Response, cancel: &CancellationToken, mut f: F) -> Result<()>
where
    F: FnMut(&str) -> Result<bool>,
{
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => bail!("interrompu"),
            c = stream.next() => c,
        };
        let Some(chunk) = chunk else { break };
        buf.extend_from_slice(&chunk?);
        while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            if !line.is_empty() && !f(line)? {
                return Ok(());
            }
        }
    }
    let rest = String::from_utf8_lossy(&buf);
    if !rest.trim().is_empty() {
        f(rest.trim())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOPING: &str = "Le réseau d'échange permet aux opérateurs de s'interconnecter localement, \
        ce qui réduit la latence et les coûts de transit pour tout le monde. ";

    #[test]
    fn fragments_make_whole_tool_calls() {
        let mut acc = Accumulator::new(|_| {});
        acc.call_fragment(0, Some("call_a"), Some("read_"), Some(r#"{"pa"#));
        acc.call_fragment(1, None, Some("list_dir"), None);
        acc.call_fragment(0, None, Some("file"), Some(r#"th":"a.txt"}"#));
        // Index sans nom : ignoré.
        acc.call_fragment(3, Some("call_x"), None, Some("{}"));
        let c = acc.finish();
        assert_eq!(c.tool_calls.len(), 2);
        assert_eq!((c.tool_calls[0].id.as_str(), c.tool_calls[0].name.as_str()), ("call_a", "read_file"));
        assert_eq!(c.tool_calls[0].arguments, r#"{"path":"a.txt"}"#);
        // Sans identifiant ni arguments : on en fournit.
        assert!(c.tool_calls[1].id.starts_with("call_"));
        assert_eq!(c.tool_calls[1].arguments, "{}");
    }

    #[test]
    fn arguments_sent_as_an_object_replace_the_fragments() {
        let mut acc = Accumulator::new(|_| {});
        acc.call_fragment(0, Some("call_a"), Some("read_file"), None);
        acc.set_call_args(0, r#"{"path":"a.txt"}"#.into());
        acc.call(ToolCall { id: "call_b".into(), name: "list_dir".into(), arguments: "{}".into() });
        let c = acc.finish();
        assert_eq!(c.tool_calls[0].arguments, r#"{"path":"a.txt"}"#);
        assert_eq!(c.tool_calls[1].id, "call_b");
    }

    #[test]
    fn looping_tool_arguments_drop_every_call() {
        let mut acc = Accumulator::new(|_| {});
        acc.text("J'écris le fichier.");
        acc.call(ToolCall { id: "call_b".into(), name: "list_dir".into(), arguments: "{}".into() });
        acc.call_fragment(0, Some("call_a"), Some("write_file"), Some(r#"{"content":""#));
        for _ in 0..30 {
            if acc.looped() {
                break;
            }
            acc.call_fragment(0, None, None, Some(LOOPING));
        }
        assert!(acc.looped());
        let c = acc.finish();
        assert_eq!(c.looped, Some(Looped::ToolArgs("write_file".into())));
        assert!(c.tool_calls.is_empty());
        assert_eq!(c.content, "J'écris le fichier.");
    }

    #[test]
    fn looping_text_keeps_one_copy_and_relays_every_chunk() {
        let mut relayed = String::new();
        let mut acc = Accumulator::new(|d| {
            if let Delta::Text(t) = d {
                relayed.push_str(&t)
            }
        });
        acc.text("");
        acc.reasoning("Je réfléchis.");
        acc.text("Voici l'article. ");
        while !acc.looped() {
            acc.text(LOOPING);
        }
        let c = acc.finish();
        assert_eq!(c.looped, Some(Looped::Text));
        assert_eq!(c.content.matches("réduit la latence").count(), 1, "{}", c.content);
        assert!(relayed.starts_with("Voici l'article. ") && relayed.len() > c.content.len());
    }
}
