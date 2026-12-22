//! Le superviseur d'un salon : le bot que l'utilisateur a nommé pour faire avancer le travail sans lui.
//! Ses sessions partent seules (`start_session`), il en suit l'avancée, les renvoie au travail ou les
//! arrête, et prend la parole dans le salon quand l'une d'elles a fini.
//!
//! Ce qui le borne, ici et non dans ses consignes :
//! - il ne voit que les sessions de ce salon, et n'agit que sur les siennes, tant que l'utilisateur n'y a
//!   pas repris la main (`supervise::set_active`) ;
//! - chacune travaille sur sa propre branche, jamais en mode Complet ni Yolo (`launch`), et aucun outil ne
//!   fusionne ;
//! - quelques sessions à la fois, et quelques lancements ou relances par message de l'utilisateur
//!   (`Settings::overseer_sessions`, `overseer_launches`). Au-delà, il propose comme les autres ;
//! - ce que l'utilisateur n'a pas décidé lui est demandé : tant qu'il reste une question, rien ne part (`ask_first`) ;
//! - il ne répond aux demandes d'accord que si l'utilisateur l'a voulu (`Overseer::answers`), et pas à
//!   toutes (`left_to_user`).

use super::*;
use crate::agent::Ctx;
use crate::rounds::{By, Call};
use crate::state::{Decision, Verdict};
use crate::supervise::{self, tools as watch};

pub const DEFAULT_SESSIONS: u32 = 2;
pub const DEFAULT_LAUNCHES: u32 = 5;

pub const START: &str = "start_session";
const QUESTIONS: &str = "questions";
const LIST: &str = "list_sessions";
const READ: &str = "read_session";
const CHANGES: &str = "session_changes";
const MESSAGE: &str = "message_session";
const STOP: &str = "stop_session";
const ANSWER: &str = "answer_permission";

// ---------- le nommer ----------

/// Nomme le superviseur du salon, change ce qu'il peut, ou n'en veut plus. Celui d'avant n'agit plus sur
/// ses sessions.
pub fn appoint(state: &Arc<AppState>, room: &str, overseer: Option<Overseer>) -> Result<()> {
    let session = state.store.session(room)?;
    if !session.room {
        bail!("Un superviseur se nomme dans le salon.");
    }
    if let Some(o) = &overseer {
        let settings = state.store.session_settings(room)?;
        if !session.bots.contains(&o.bot) {
            bail!("{} n'est pas dans le salon : invite-le d'abord.", settings.bot_name(&o.bot));
        }
        runner::check_bot(&settings, &o.bot)?;
        if !uses_tools(&settings, &o.bot)? {
            bail!("Le modèle de {} ne sait pas appeler d'outils : il ne peut pas superviser.", settings.bot_name(&o.bot));
        }
    }
    state.store.set_overseer(room, overseer.as_ref())?;
    let former = session.overseer.filter(|f| overseer.as_ref().is_none_or(|o| o.bot != f.bot)).map(|f| f.bot);
    if let Some(former) = &former {
        for id in state.store.proposals(room)?.into_iter().filter(|p| p.bot == *former).filter_map(|p| p.session) {
            if is_overseen(&state.store.session(&id)?) {
                supervise::set_active(state, &id, false)?;
            }
        }
    }
    // Un CLI ne demande ses outils qu'en ouvrant sa conversation.
    for bot in former.iter().chain(overseer.as_ref().map(|o| &o.bot)) {
        state.connections.close(room, Some(bot));
    }
    state.signal("sessions", &session.project_id);
    Ok(())
}

/// Le superviseur de ce salon, s'il est toujours là.
pub fn current(state: &AppState, room: &str) -> Option<Overseer> {
    let session = state.store.session(room).ok()?;
    let settings = state.store.settings().ok()?;
    session.overseer.filter(|o| session.bots.contains(&o.bot) && settings.bot(&o.bot).is_some_and(|b| !b.retired))
}

/// Un superviseur suit cette session, et l'utilisateur ne l'a pas reprise.
fn is_overseen(session: &Session) -> bool {
    session.supervisor.is_some() && !session.supervision_off
}

/// Le superviseur qui suit cette session, et la proposition dont elle vient.
fn of_session(state: &AppState, session: &str) -> Option<(Overseer, Proposal)> {
    let proposal = state.store.proposal_of(session).ok()??;
    let overseer = current(state, &proposal.room).filter(|o| o.bot == proposal.bot)?;
    is_overseen(&state.store.session(session).ok()?).then_some((overseer, proposal))
}

// ---------- ce qu'on lui dit ----------

/// Ce qu'il doit savoir de son rôle (voir `rounds::situation`).
pub fn manners(settings: &Settings, overseer: &Overseer) -> String {
    let answers = match overseer.answers {
        true => format!(
            "You also answer the permission requests of these sessions with {ANSWER}, in the user's place: allow only what the task \
             needs, deny with a reason."
        ),
        false => "The permission requests of these sessions are for the user, not for you.".into(),
    };
    format!(
        "This is the project's room: the user talks here with their bots about the project, and nobody changes files or runs \
         commands here. The user made you the overseer: you get their work done in sessions, with {START}. \
         When the result they want is clear, as for a bug to fix, start at once, without asking: do only that, and offer no \
         extra. When it is still an idea, or leaves open something they would notice in the result (which data, which look, which \
         features), do not choose for them: ask one to three short questions in their language, each with the answer you suggest, \
         and end your answer. Start once they have answered, or told you to choose. Never say that a session starts before the \
         result of {START} says so. It opens a separate session, on its own branch, where one bot writes and others review. It \
         works while you are silent: say in a sentence what you started and end your answer, never wait or poll. You are called back when a session \
         ends: check what was really done ({CHANGES}, {READ}), then send it back to work with {MESSAGE} if something is missing, \
         or give the user the outcome. Only {} sessions work at a time, and you have {} starts or messages after each message of \
         the user. You never merge a branch: the user does it when they are happy with it. The result stays on the branch: never have a file \
         copied into the project's own folder, and when something is refused, do not look for a way around it, tell the user. {answers} For a mere question, just answer.",
        settings.overseer_sessions, settings.overseer_launches
    )
}

/// Ce qui tient lieu de message quand il est rappelé : où en sont ses sessions, et ce qui l'attend.
pub fn brief(ctx: &Ctx) -> String {
    let (state, room) = (&ctx.state, &ctx.session_id);
    let used = state.session(room, |s| s.round.launched);
    let mut out = String::from("[Willy] It is your turn, as the overseer: something happened in your sessions.\n");
    let mut asks = String::new();
    let answers = current(state, room).is_some_and(|o| o.bot == ctx.bot && o.answers);
    for p in state.store.proposals(room).unwrap_or_default().iter().filter(|p| p.bot == ctx.bot) {
        let Some(id) = p.session.as_deref().filter(|id| state.store.session(id).is_ok_and(|s| is_overseen(&s))) else { continue };
        out.push_str(&line(state, &ctx.settings, p, id));
        if answers {
            asks.extend(requests(state, id).iter().map(|r| {
                let whose = if r.left_to_user { " — for the user to answer, not you" } else { "" };
                format!("- request {} in \"{}\": {}{whose}\n{}\n", r.id, p.plan.title, r.title, clip(&r.detail, 1_500))
            }));
        }
    }
    if !asks.is_empty() {
        out.push_str(&format!("Waiting for permission:\n{asks}"));
    }
    let left = ctx.settings.overseer_launches.saturating_sub(used);
    out.push_str(&match left {
        0 => "You have no start or message left until the user writes again: conclude for them.".to_string(),
        n => format!("You have {n} starts or messages left until the user writes again."),
    });
    out
}

/// Une session en une ligne.
fn line(state: &AppState, settings: &Settings, p: &Proposal, id: &str) -> String {
    let doing = match (watch::status(state, id), p.outcome) {
        ("idle", Some(Outcome::Done)) => "finished",
        ("idle", Some(Outcome::Failed)) => "stopped by an error",
        ("idle", Some(Outcome::Stopped)) => "interrupted",
        (status, _) => status,
    };
    format!("- {id} — \"{}\" — {} writes — {doing}\n", p.plan.title, settings.bot_name(&p.plan.lead))
}

// ---------- ses outils ----------

/// `answers` : il répond aussi aux demandes d'accord.
pub fn specs(answers: bool) -> Vec<Value> {
    let tool = |name: &str, about: &str, own: Value, required: &[&str]| {
        let mut properties = json!({"session": {"type": "string", "description": "Id of the session, or its exact title."}});
        properties.as_object_mut().unwrap().extend(own.as_object().cloned().unwrap_or_default());
        let required: Vec<&str> = ["session"].iter().chain(required).copied().collect();
        crate::tools::spec(name, about, json!({"type": "object", "properties": properties, "required": required}))
    };
    let mut all = vec![
        crate::tools::spec(
            START,
            "Start a separate session at once, on its own branch, to get a piece of work done in this project. Use it once per piece of \
             work, when the user has settled what should be done. You are called back when it ends.",
            start_parameters(),
        ),
        crate::tools::spec(LIST, "List the sessions of this room and what they are doing.", json!({"type": "object", "properties": {}})),
        tool(
            READ,
            "Read what was said and done in a session, in pages.",
            json!({
                "from": {"type": "integer", "description": "First message (default 0)."},
                "limit": {"type": "integer", "description": "Messages per page (default 40)."}
            }),
            &[],
        ),
        tool(
            CHANGES,
            "The files a session changed since it started, with the diff.",
            json!({
                "diff": {"type": "boolean", "description": "Include the diff (default true)."},
                "max_lines": {"type": "integer", "description": "Diff lines at most (default 300)."}
            }),
            &[],
        ),
        tool(
            MESSAGE,
            "Send a message to one of your sessions: what is missing or wrong. It goes back to work; write @ and a name to address \
             another bot of the session than the one who writes.",
            json!({"message": {"type": "string"}}),
            &["message"],
        ),
        tool(STOP, "Stop one of your sessions while it works.", json!({}), &[]),
    ];
    if answers {
        all.push(tool(
            ANSWER,
            "Answer a permission request of one of your sessions, in the user's place.",
            json!({
                "request_id": {"type": "string"},
                "decision": {"type": "string", "enum": ["allow", "deny"]},
                "reason": {"type": "string", "description": "Why you deny, or what to do instead."}
            }),
            &["request_id", "decision"],
        ));
    }
    all
}

/// Ceux d'une proposition, et ce qui n'est pas décidé. Obligatoire, même vide : un petit modèle à qui on ne le
/// demande pas choisit à la place de l'utilisateur.
fn start_parameters() -> Value {
    let mut all = parameters();
    all["properties"][QUESTIONS] = json!({
        "type": "array",
        "items": {"type": "string"},
        "description": "What the user has not said and would notice in the result, as questions to them (which data, which look, which \
            features). Compare the task you wrote with their own words: a choice you made for them is a question. Not a question: an extra \
            they did not ask for (leave it out of the task), a technical detail, or a go-ahead. Empty when something is to be fixed and \
            the right result is clear, when they answered, or when they told you to choose."
    });
    all["required"].as_array_mut().unwrap().push(json!(QUESTIONS));
    all
}

/// Les questions qu'il faut d'abord poser à l'utilisateur. Une fois renvoyé vers lui, le superviseur ne lance
/// plus rien avant sa réponse : sinon il retirerait ses questions, et recommencerait aussitôt.
fn ask_first(state: &AppState, room: &str, args: &Value) -> Option<String> {
    let given = args[QUESTIONS].as_array().into_iter().flatten().filter_map(Value::as_str);
    let open: Vec<&str> = given.map(str::trim).filter(|q| !q.is_empty()).collect();
    let asking = state.session(room, |s| {
        s.round.asking |= !open.is_empty();
        s.round.asking
    });
    asking.then(|| {
        let list: String = open.iter().map(|q| format!("\n- {q}")).collect();
        format!(
            "Nothing has started: the user has to answer first. Ask them your questions now (three at most, each with the answer you \
             suggest), and end your answer. You can start once they have written.{list}"
        )
    })
}

/// Un de ses outils, appelé par `bot`, dont c'est le rôle (voir `room::call`).
pub async fn call(state: &Arc<AppState>, room: &str, bot: &str, tool: &str, args: &Value) -> Result<String> {
    match tool {
        START => start(state, room, bot, args).await,
        LIST => list(state, room, bot),
        READ => watch::read(state, &find(state, room, args)?.1.id, args),
        CHANGES => watch::changes(state, &find(state, room, args)?.1.id, args).await,
        MESSAGE => message(state, room, bot, args).await,
        STOP => {
            runner::cancel(state, &own(state, room, bot, args)?);
            Ok("Stop requested.".into())
        }
        ANSWER => answer(state, &own(state, room, bot, args)?, bot, args),
        other => bail!("unknown tool: {other}"),
    }
}

/// La session du salon que désigne `session` : son id, ou son titre. Les autres sessions du projet ne sont
/// pas pour lui : l'utilisateur peut y avoir dit ce qu'il ne voulait pas confier à un bot en ligne.
fn find(state: &AppState, room: &str, args: &Value) -> Result<(Proposal, Session)> {
    let key = args["session"].as_str().unwrap_or_default().trim();
    let known = state.store.proposals(room)?.into_iter().filter_map(|p| p.session.clone().map(|id| (p, id)));
    // La dernière d'abord : deux sessions peuvent avoir le même titre.
    let (proposal, id) = known
        .rev()
        .find(|(p, id)| id == key || fold(p.plan.title.trim()) == fold(key))
        .ok_or_else(|| anyhow!("no session \"{key}\" was started from this room: see {LIST}"))?;
    Ok((proposal, state.store.session(&id)?))
}

/// La même, s'il peut agir dessus.
fn own(state: &AppState, room: &str, bot: &str, args: &Value) -> Result<String> {
    let (proposal, session) = find(state, room, args)?;
    if proposal.bot != bot || session.supervisor.is_none() {
        bail!("this session is not yours: you can only read it");
    }
    if session.supervision_off {
        bail!("the user took this session back: you can only read it");
    }
    Ok(session.id)
}

/// Les sessions qu'il suit et qui travaillent.
fn working(state: &AppState, room: &str, bot: &str) -> Result<usize> {
    let ids = state.store.proposals(room)?.into_iter().filter(|p| p.bot == bot).filter_map(|p| p.session);
    Ok(ids.filter(|id| state.session(id, |s| s.is_busy()) && state.store.session(id).is_ok_and(|s| is_overseen(&s))).count())
}

/// Y a-t-il de la place pour une session de plus au travail ?
fn check_room_left(state: &AppState, room: &str, bot: &str, settings: &Settings) -> Result<()> {
    let working = working(state, room, bot)?;
    if working >= settings.overseer_sessions as usize {
        bail!("{working} of your sessions already work, the most allowed at a time. End your answer: you are called back when one ends.");
    }
    Ok(())
}

/// Compte un lancement ou une relance depuis le dernier message de l'utilisateur. Faux s'il n'en reste plus.
fn take_launch(state: &AppState, room: &str, settings: &Settings) -> bool {
    state.session(room, |s| {
        let left = s.round.launched < settings.overseer_launches;
        s.round.launched += u32::from(left);
        left
    })
}

/// `start_session`. Ce qui ne peut pas partir seul devient une proposition : l'utilisateur décide.
async fn start(state: &Arc<AppState>, room: &str, bot: &str, args: &Value) -> Result<String> {
    // Un CLI appelle parfois deux outils à la fois : les places se comptent l'une après l'autre.
    let _turn = state.launching.lock().await;
    let settings = state.store.settings()?;
    let plan = plan(&settings, args)?;
    if let Some(wait) = ask_first(state, room, args) {
        return Ok(wait);
    }
    if !state.store.project(&state.store.session(room)?.project_id)?.is_git {
        let why = "This project has no git repository of its own: a session could not work on a branch of its own, so it does not \
                   start without the user.";
        return Ok(offer(state, room, bot, plan)?.told(&settings, why));
    }
    check_room_left(state, room, bot, &settings)?;
    if !take_launch(state, room, &settings) {
        let why = format!(
            "You already started {} since the user wrote, the most allowed, so this one waits for them.",
            settings.overseer_launches
        );
        return Ok(offer(state, room, bot, plan)?.told(&settings, &why));
    }
    // Elle part seule : les propositions qui attendent l'utilisateur ne la retiennent pas.
    let proposal = add(state, room, bot, plan)?;
    let session = match launch(state, &proposal.id, None).await {
        Ok(session) => session,
        Err(e) => {
            ignore(state, &proposal.id)?;
            return Err(e);
        }
    };
    Ok(format!(
        "[proposal {}] Session {} started: \"{}\", on branch {}. The user sees it. End your answer now: you are called back when it ends.",
        proposal.id,
        session.id,
        session.title,
        session.branch.unwrap_or_default()
    ))
}

fn list(state: &AppState, room: &str, bot: &str) -> Result<String> {
    let settings = state.store.settings()?;
    let mut out = String::new();
    for p in state.store.proposals(room)? {
        let Some(id) = &p.session else { continue };
        out.push_str(&line(state, &settings, &p, id));
        if p.bot != bot {
            out.insert_str(out.len() - 1, " — not yours, read only");
        }
    }
    Ok(if out.is_empty() { "No session was started from this room yet.".into() } else { out })
}

async fn message(state: &Arc<AppState>, room: &str, bot: &str, args: &Value) -> Result<String> {
    let _turn = state.launching.lock().await;
    let id = own(state, room, bot, args)?;
    let text = args["message"].as_str().unwrap_or_default().trim();
    if text.is_empty() {
        bail!("the message is empty");
    }
    let settings = state.store.settings()?;
    if !state.session(&id, |s| s.is_busy()) {
        check_room_left(state, room, bot, &settings)?;
    }
    if !take_launch(state, room, &settings) {
        bail!("you have no start or message left until the user writes again: tell them what remains to be done");
    }
    Ok(match runner::supervisor_message(state, &id, text.into())? {
        true => "Sent: the session is back at work. End your answer now: you are called back when it ends.".into(),
        false => "Sent: the session will read it as soon as it can.".into(),
    })
}

// ---------- les demandes d'accord ----------

struct Request {
    id: String,
    title: String,
    detail: String,
    left_to_user: bool,
}

/// Les demandes d'accord sans réponse de cette session.
fn requests(state: &AppState, session: &str) -> Vec<Request> {
    let project = state.store.session(session).and_then(|s| state.store.project(&s.project_id)).map(|p| p.path).unwrap_or_default();
    let asks = state.feed.all_asks().into_iter().filter(|ask| ask.session_id == session);
    asks.filter_map(|ask| match ask.event {
        AgentEvent::PermissionRequest { request_id, tool, title, detail, ordinary, .. } => {
            let left_to_user = !ordinary && left_to_user(&tool, &detail, &project);
            Some(Request { id: request_id, title, detail, left_to_user })
        }
        _ => None,
    })
    .collect()
}

/// Un chemin sous une seule écriture : `\` de Windows, espaces échappées du shell et majuscules, que ni macOS
/// ni Windows ne distinguent dans un nom de dossier.
fn same_path(text: &str) -> String {
    text.replace("\\ ", " ").replace('\\', "/").to_lowercase()
}

/// Ce à quoi seul l'utilisateur répond, quoi qu'il ait permis : tout ce qui n'est pas une commande (un
/// fichier hors du projet, une page du web, un connecteur), une commande qui fusionne ou publie une branche, et
/// une commande qui nomme le vrai dossier du projet : la session a sa copie, elle n'a rien à y faire. Une
/// commande trop longue pour être montrée en entier aussi : ce qui en manque peut être l'un des trois.
fn left_to_user(tool: &str, command: &str, project: &str) -> bool {
    let words: Vec<&str> = command.split(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_')).collect();
    let moves = |w: &&str| matches!(*w, "merge" | "push" | "pull" | "fetch" | "rebase" | "cherry-pick" | "update-ref" | "symbolic-ref");
    let sets_branch = words.contains(&"branch")
        && words.iter().any(|w| matches!(*w, "-f" | "--force" | "-d" | "-D" | "--delete" | "-m" | "-M" | "--move"));
    let moves_branch = words.contains(&"git") && (words.iter().any(moves) || sets_branch);
    let in_home = crate::tools::home_dir().and_then(|home| Some(PathBuf::from(project).strip_prefix(home).ok()?.display().to_string()));
    let written = same_path(command);
    let in_project =
        [Some(project.to_string()), in_home].into_iter().flatten().any(|path| !path.is_empty() && written.contains(&same_path(&path)));
    // `gh` publie et fusionne sans passer par git.
    !matches!(tool, "bash" | "server_start") || moves_branch || in_project || words.contains(&"gh") || crate::tools::is_clipped(command)
}

fn answer(state: &AppState, session: &str, bot: &str, args: &Value) -> Result<String> {
    let request = args["request_id"].as_str().unwrap_or_default();
    let Some(asked) = requests(state, session).into_iter().find(|r| r.id == request) else {
        bail!("no pending request {request} in this session: it was answered, or the turn ended");
    };
    if asked.left_to_user {
        bail!("only the user can answer this request: leave it to them");
    }
    let said = args["decision"].as_str().unwrap_or_default();
    let verdict = match said {
        "allow" => Verdict::Allow,
        "deny" => Verdict::Deny,
        other => bail!("unknown decision: {other} (allow or deny)"),
    };
    let by = Some(state.store.settings()?.bot_name(bot).to_string());
    if !state.answer(request, Decision { verdict, reason: args["reason"].as_str().map(String::from), by }) {
        bail!("request {request} was already answered");
    }
    Ok(format!("Answered: {said}."))
}

// ---------- le rappeler ----------

/// Une session attend un accord : s'il répond à la place de l'utilisateur, c'est à lui.
pub fn asked(state: &Arc<AppState>, session: &str) {
    if let Some((overseer, proposal)) = of_session(state, session)
        && overseer.answers
    {
        wake(state, &proposal.room);
    }
}

/// Le salon vient d'apprendre comment ces sessions ont fini : leur superviseur prend la suite. Pas de celles
/// que l'on a arrêtées : il ne relance pas ce que l'utilisateur vient d'interrompre.
pub fn heard(state: &Arc<AppState>, room: &str, told: &[String]) {
    let ended = |id: &String| state.store.proposal(id).ok().filter(|p| p.outcome != Some(Outcome::Stopped)).and_then(|p| p.session);
    if told.iter().filter_map(ended).any(|session| of_session(state, &session).is_some()) {
        wake(state, room);
    }
}

fn wake(state: &Arc<AppState>, room: &str) {
    state.session(room, |s| s.overseer_called = true);
    take_turn(state, room);
}

/// S'il a été rappelé et que personne ne parle dans le salon, il prend la parole. Sinon, la fin du tour y
/// reviendra.
pub fn take_turn(state: &Arc<AppState>, room: &str) {
    let called = state.session(room, |s| s.overseer_called && !s.is_busy());
    let Some(overseer) = called.then(|| current(state, room)).flatten() else { return };
    let call = Call { bot: overseer.bot, by: By::News };
    let free = state.session(room, |s| {
        let free = s.overseer_called && !s.is_busy();
        if free {
            s.overseer_called = false;
            s.round.queue.push_back(call.clone());
        }
        free
    });
    if free {
        runner::next_bot(state, room, Some(call));
    }
}

#[cfg(test)]
mod tests {
    use super::left_to_user;

    #[test]
    fn branches_and_anything_but_commands_stay_with_the_user() {
        let long = crate::tools::clip(&format!("{}\ngit push\n{}", "echo a\n".repeat(900), "echo b\n".repeat(900)), 4_000);
        assert!(!long.contains("push"));
        for command in [
            "git merge x",
            "cd .. && git -C repo push",
            "/usr/bin/git pull",
            "gh pr merge 3",
            "git branch -f main HEAD",
            "git update-ref refs/heads/main HEAD",
            "git fetch . HEAD:main",
            &long,
        ] {
            assert!(left_to_user("bash", command, "/p/meteo"), "{command}");
        }
        for command in ["pytest", "git status && git commit -m ok", "python3 merge.py", "git branch"] {
            assert!(!left_to_user("bash", command, "/p/meteo"), "{command}");
        }
        assert!(left_to_user("web_fetch", "https://example.org", "/p/meteo"));
    }

    #[test]
    fn the_real_folder_of_the_project_stays_with_the_user() {
        assert!(left_to_user("bash", "cp NOTES.md \"/p/meteo/NOTES.md\"", "/p/meteo"));
        assert!(!left_to_user("bash", "cp NOTES.md docs/", "/p/meteo"));
        let home = crate::tools::home_dir().unwrap();
        let project = home.join("Documents/meteo").display().to_string();
        for command in ["cp a ~/Documents/meteo/", "cp a $HOME/Documents/meteo/", "cp a ~/documents/Meteo/"] {
            assert!(left_to_user("bash", command, &project), "{command}");
        }
        for (command, project) in [
            ("cp a /P/Meteo/", "/p/meteo"),
            (r"cp a /p/Mon\ projet/", "/p/Mon projet"),
            ("cp a C:/dev/meteo/", r"C:\dev\meteo"),
            (r"copy a C:\dev\meteo\", r"C:\dev\meteo"),
        ] {
            assert!(left_to_user("bash", command, project), "{command}");
        }
    }
}
