//! Plusieurs bots dans une même session : qui répond à un message, et dans quel ordre.
//!
//! Répondent ceux que l'utilisateur cite avec `@`, sinon le bot principal. Ils parlent l'un après
//! l'autre, un tour chacun : le suivant a lu les réponses d'avant. Dans sa réponse finale, un bot
//! peut en citer un autre, qui passe alors devant la file ; ces appels sont comptés, et plafonnés
//! (`Settings::bot_replies`) jusqu'au prochain message de l'utilisateur. Dans une session lancée du
//! salon, chaque relecteur ne parle qu'une fois par message : celui qui écrit corrige, puis conclut, et
//! c'est au superviseur ou à l'utilisateur de demander une autre relecture (`reviewed`).
//!
//! Ici : les citations, la file (`Round`, gardée dans `SessionState`) et ce qu'on dit à un bot de sa
//! place dans la conversation. Les tours sont lancés par `runner.rs`.

use crate::agent::Ctx;
use crate::bots::Bot;
use crate::text::fold;
use crate::types::{AgentEvent, Draft, Session, Settings};
use std::collections::VecDeque;

/// Réponses que des bots peuvent déclencher entre eux après un message de l'utilisateur.
pub const DEFAULT_REPLIES: u32 = 6;
/// Après `@`, cite tous les bots présents.
const EVERYONE: [&str; 2] = ["tous", "all"];

/// Ce qui ouvre le tour d'un bot.
pub enum Cue {
    /// Un message de l'utilisateur, ou d'`origin` (superviseur, réveil).
    Message { draft: Draft, origin: Option<String> },
    /// C'est à lui.
    Turn { by: By },
}

/// Ce qui donne la parole à un bot sans que l'utilisateur vienne d'écrire.
#[derive(Clone, Debug, PartialEq)]
pub enum By {
    /// L'utilisateur l'a cité avec d'autres, qui ont répondu d'abord.
    User,
    /// Ce bot l'a cité dans sa réponse.
    Bot(String),
    /// Superviseur du salon, il est rappelé par ce qui arrive dans ses sessions (`room/overseer.rs`).
    News,
}

impl From<Draft> for Cue {
    fn from(draft: Draft) -> Cue {
        Cue::Message { draft, origin: None }
    }
}

#[cfg(test)]
impl From<&str> for Cue {
    fn from(text: &str) -> Cue {
        Draft::from(text).into()
    }
}

// ---------- citations ----------

/// Le texte sans ce qui ne s'adresse à personne : blocs et passages de code, passages cités (`>`).
fn addressed(text: &str) -> String {
    let mut out = String::new();
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let start = line.trim_start();
        match fence {
            Some(mark) => {
                if start.starts_with(mark) {
                    fence = None;
                }
                continue;
            }
            None => fence = ["```", "~~~"].into_iter().find(|mark| start.starts_with(mark)),
        }
        if fence.is_none() && !start.starts_with('>') {
            // Un accent grave sans son pareil n'ouvre rien.
            let parts: Vec<&str> = line.split('`').collect();
            let paired = parts.len() - usize::from(parts.len().is_multiple_of(2));
            for (i, part) in parts.iter().enumerate() {
                out.push_str(if i % 2 == 0 || i >= paired { part } else { " " });
            }
        }
        out.push('\n');
    }
    out
}

/// Les bots cités avec `@` parmi `bots` (ceux qui sont là), dans l'ordre du texte ; `@tous` les cite
/// tous.
pub fn cited(text: &str, bots: &[&Bot]) -> Vec<String> {
    let all: Vec<&str> = bots.iter().map(|b| b.id.as_str()).collect();
    let everyone = EVERYONE.map(|word| (word.to_string(), all.clone()));
    find(text, by_name(bots).chain(everyone))
}

fn by_name<'a>(bots: &'a [&Bot]) -> impl Iterator<Item = (String, Vec<&'a str>)> {
    bots.iter().map(|b| (fold(b.name.trim()), vec![b.id.as_str()]))
}

/// Les ids derrière les noms qui suivent un `@`, sans tenir compte de la casse ni des accents. Une
/// adresse (`moi@leza.fr`) ou un chemin (`@leza/notes.md`) ne citent personne.
fn find<'a>(text: &str, names: impl Iterator<Item = (String, Vec<&'a str>)>) -> Vec<String> {
    let text: Vec<char> = fold(&addressed(text)).chars().collect();
    let mut names: Vec<(Vec<char>, Vec<&str>)> = names.map(|(name, ids)| (name.chars().collect(), ids)).collect();
    // « @Léza Deux » cite Léza Deux, pas Léza.
    names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    let in_word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/' | '@'));
    let mut found: Vec<String> = Vec::new();
    for at in (0..text.len()).filter(|&i| text[i] == '@') {
        if at > 0 && (in_word(text.get(at - 1)) || text[at - 1] == '.') {
            continue;
        }
        let rest = &text[at + 1..];
        let hit = names.iter().find(|(name, _)| {
            let next = rest.get(name.len());
            let file = next == Some(&'.') && in_word(rest.get(name.len() + 1));
            !name.is_empty() && rest.starts_with(name) && !in_word(next) && !file
        });
        for id in hit.into_iter().flat_map(|(_, ids)| ids) {
            if !found.iter().any(|f| f == id) {
                found.push(id.to_string());
            }
        }
    }
    found
}

/// Les bots présents dans la session, dans l'ordre de leur arrivée.
pub fn present<'a>(settings: &'a Settings, session: &Session) -> Vec<&'a Bot> {
    session.bots.iter().filter_map(|id| settings.bot(id)).filter(|b| !b.retired).collect()
}

// ---------- file ----------

/// Un bot qui attend son tour.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub bot: String,
    pub by: By,
}

/// Ce qui reste à dire depuis le dernier message de l'utilisateur.
#[derive(Default)]
pub struct Round {
    pub queue: VecDeque<Call>,
    /// Réponses déclenchées par des bots, faites ou en attente.
    pub used: u32,
    /// Sessions que le superviseur du salon a lancées ou relancées.
    pub launched: u32,
    /// Le superviseur a des questions pour l'utilisateur : rien ne part avant sa réponse.
    pub asking: bool,
    /// Les bots qui ont fini un tour.
    pub spoke: Vec<String>,
}

impl Round {
    /// L'utilisateur a écrit : `first` répond, puis `next`, puis ceux qui attendaient encore. Le
    /// compte des appels entre bots repart de zéro.
    pub fn open(&mut self, first: &str, next: Vec<String>) {
        (self.used, self.launched, self.asking) = (0, 0, false);
        self.spoke.clear();
        self.queue.retain(|c| c.bot != first && !next.contains(&c.bot));
        for bot in next.into_iter().rev() {
            self.queue.push_front(Call { bot, by: By::User });
        }
    }

    /// `by` a cité `bots` : ils passent devant la file, dans cet ordre. Un bot qui attendait déjà
    /// avance sans compter. Renvoie ceux que le plafond écarte.
    pub fn call(&mut self, by: &str, bots: Vec<String>, max: u32) -> Vec<String> {
        let mut refused = Vec::new();
        let mut admitted = Vec::new();
        for bot in bots {
            if self.queue.iter().any(|c| c.bot == bot) {
                self.queue.retain(|c| c.bot != bot);
            } else if self.used < max {
                self.used += 1;
            } else {
                refused.push(bot);
                continue;
            }
            admitted.push(bot);
        }
        for bot in admitted.into_iter().rev() {
            self.queue.push_front(Call { bot, by: By::Bot(by.to_string()) });
        }
        refused
    }

    /// `bot` a fini son tour.
    pub fn spoken(&mut self, bot: &str) {
        if !self.spoke.iter().any(|b| b == bot) {
            self.spoke.push(bot.into());
        }
    }

    /// Ceux de `bots` qui peuvent encore parler, si un relecteur ne parle qu'une fois et que `lead`
    /// écrit (voir `reviewed`).
    pub fn not_heard(&self, bots: Vec<String>, lead: &str) -> Vec<String> {
        bots.into_iter().filter(|b| b == lead || !self.spoke.contains(b)).collect()
    }
}

/// Une session lancée du salon : son plan dit qui écrit et qui relit, une fois. Celui qui écrit.
fn reviewed(session: &Session) -> Option<&str> {
    session.asked_in.as_ref().and(session.lead.as_deref())
}

pub fn names(settings: &Settings, ids: &[String]) -> String {
    ids.iter().map(|id| settings.bot_name(id)).collect::<Vec<_>>().join(", ")
}

/// Au début d'un tour : dit aux clients qui suit et combien de réponses les bots se sont demandées.
/// Rien quand le bot est seul à répondre.
pub fn show(ctx: &Ctx) {
    let (queue, used) =
        ctx.state.session(&ctx.session_id, |s| (s.round.queue.iter().map(|c| c.bot.clone()).collect::<Vec<_>>(), s.round.used));
    if !queue.is_empty() || used > 0 {
        ctx.emit(None, AgentEvent::Round { queue, used, max: ctx.settings.bot_replies });
    }
}

/// L'utilisateur a cité un bot qui n'est pas là : il ne répondra pas, autant le dire.
pub fn tell_absent(ctx: &Ctx, text: &str) {
    let Ok(session) = ctx.state.store.session(&ctx.session_id) else { return };
    let absent: Vec<&Bot> = ctx.settings.active_bots().filter(|b| !session.bots.contains(&b.id)).collect();
    let missing = find(text, by_name(&absent));
    if missing.is_empty() || ctx.state.store.is_assistant(&ctx.session_id) {
        return;
    }
    let verb = if missing.len() > 1 {
        "ne sont pas là : invite-les pour qu'ils répondent"
    } else {
        "n'est pas là : invite-le pour qu'il réponde"
    };
    ctx.emit(None, AgentEvent::Notice { message: format!("{} {verb}.", names(&ctx.settings, &missing)) });
}

/// Le bot a fini de répondre : ceux qu'il cite passent devant la file, dans la limite du plafond.
pub fn pass_on(ctx: &Ctx) {
    ctx.state.session(&ctx.session_id, |s| s.round.spoken(&ctx.bot));
    let store = &ctx.state.store;
    let Ok(session) = store.session(&ctx.session_id) else { return };
    let others: Vec<&Bot> = present(&ctx.settings, &session).into_iter().filter(|b| b.id != ctx.bot).collect();
    if others.is_empty() {
        return;
    }
    // Seule sa réponse finale compte : pas ce qu'il dit en travaillant.
    let last = store.history(&ctx.session_id).ok().and_then(|h| h.into_iter().next_back());
    let Some(reply) = last.filter(|m| m.role == "assistant" && m.tool_calls.is_empty() && m.bot.as_deref() == Some(&ctx.bot)) else {
        return;
    };
    let called = cited(&reply.content, &others);
    let max = ctx.settings.bot_replies;
    // Sous le même verrou que l'arrêt : un tour arrêté n'appelle plus personne.
    let refused = ctx.state.session(&ctx.session_id, |s| {
        if ctx.cancel.is_cancelled() {
            return vec![];
        }
        // Un relecteur rappelé pour approuver la correction : il ne relit pas deux fois.
        let called = match reviewed(&session) {
            Some(lead) => s.round.not_heard(called, lead),
            None => called,
        };
        s.round.call(&ctx.bot, called, max)
    });
    if !refused.is_empty() {
        let message = format!(
            "{} a cité {}, mais les bots se sont déjà répondu {max} fois depuis ton message : écris pour continuer.",
            ctx.settings.bot_name(&ctx.bot),
            names(&ctx.settings, &refused)
        );
        ctx.emit(None, AgentEvent::Notice { message });
    }
}

// ---------- ce qu'on dit au bot ----------

/// Qui est là, qui peut modifier les fichiers, et comment passer la parole. None quand le bot est seul
/// avec l'utilisateur, hors d'un salon. Rien ici ne change d'un tour à l'autre : un bot à modèle l'a dans
/// ses consignes, et le serveur garde son cache.
pub fn situation(settings: &Settings, session: &Session, bot: &str, writes: bool) -> Option<String> {
    let others: Vec<&str> = present(settings, session).into_iter().filter(|b| b.id != bot).map(|b| b.name.as_str()).collect();
    let me = settings.bot_name(bot);
    if others.is_empty() {
        return session.room.then(|| format!("[Willy] You are {me}. {}", crate::room::manners(settings, session, bot)));
    }
    let keyboard = if session.room {
        crate::room::manners(settings, session, bot)
    } else if writes {
        let once = match reviewed(session) {
            Some(_) => " The others review your work once: fix what they report, then conclude, without calling them back.",
            None => "",
        };
        format!("You hold the keyboard: you are the only one who can change files and run commands here.{once}")
    } else {
        let lead = session.lead.as_deref().map_or("another bot", |id| settings.bot_name(id));
        let review = match reviewed(session) {
            Some(_) => format!(
                " You review once. Report only what blocks: a bug, or something the request asked for and did not get, each \
                 with its fix. Leave out style, old browsers and anything nobody asked for. If something blocks, call @{lead} \
                 to fix it; if nothing does, say so in a sentence and call no one."
            ),
            None => String::new(),
        };
        format!(
            "{lead} holds the keyboard: only {lead} can change files or run commands. Your tools only read: look, check \
             and advise, and say precisely what should change.{review}"
        )
    };
    let call = match settings.bot_replies {
        0 => "You cannot call another bot: conclude for the user.".to_string(),
        max => format!(
            "To have another bot answer right after you, write @ and its name in your final answer. Do it only when you \
             need its answer, not to thank or to agree: bots may call each other {max} times in all before the user writes \
             again. Without @, naming a bot calls no one."
        ),
    };
    Some(format!(
        "[Willy] You are {me}. Also in this conversation, besides the user: {}. {keyboard} {call} Speak only in your own \
         name: never write what another bot would answer.",
        others.join(", ")
    ))
}

/// Les bots se sont assez répondu : celui qui parle conclut. Joint au message de ce tour seulement.
pub fn exhausted(ctx: &Ctx) -> Option<&'static str> {
    let max = ctx.settings.bot_replies;
    let used = ctx.state.session(&ctx.session_id, |s| s.round.used);
    (max > 0 && used >= max).then_some("[Willy] You cannot call another bot before the user writes again: conclude for the user.")
}

/// Ce qui tient lieu de message quand un bot prend la parole sans que l'utilisateur vienne d'écrire.
pub fn opens(ctx: &Ctx, by: &By) -> String {
    match by {
        By::User => your_turn(&ctx.settings, None),
        By::Bot(by) => your_turn(&ctx.settings, Some(by)),
        By::News => crate::room::overseer::brief(ctx),
    }
}

/// `by` : le bot qui l'a appelé ; sinon, l'utilisateur.
pub fn your_turn(settings: &Settings, by: Option<&str>) -> String {
    match by {
        Some(by) => format!("[Willy] It is your turn: {} called you in its last answer. Reply to it.", settings.bot_name(by)),
        None => "[Willy] It is your turn: the user asked you too. You have read the answers given before yours: add what is \
                 missing or wrong, without repeating them."
            .into(),
    }
}

#[cfg(test)]
mod tests;
