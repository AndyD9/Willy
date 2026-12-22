//! La boucle d'agent : appels au modèle, garde-fous contre les boucles, exécution des outils.

use super::*;

pub(super) fn hash_of(s: &(impl std::hash::Hash + ?Sized)) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Boucle repérée dans le flux : (message pour l'utilisateur, consigne pour le modèle).
pub(super) fn loop_messages(kind: &llm::Looped) -> (String, String) {
    match kind {
        llm::Looped::Text => (
            "Boucle détectée : le modèle répétait le même passage. Réponse coupée avant la répétition, il reprend la suite.".into(),
            "[Willy] Ta réponse s'est mise à répéter le même passage en boucle : elle a été coupée juste avant \
             la répétition. Continue à partir de là sans répéter ce qui est déjà écrit, ou conclus."
                .into(),
        ),
        llm::Looped::Reasoning => (
            "Boucle détectée dans la réflexion du modèle : coupée, il répond sans réfléchir.".into(),
            "[Willy] Ta réflexion tournait en boucle et a été coupée. Réponds maintenant directement, \
             avec ce que tu sais déjà."
                .into(),
        ),
        llm::Looped::ToolArgs(name) => (
            format!("Boucle détectée dans l'appel à {name} : le modèle répétait le même contenu, appel annulé."),
            format!(
                "[Willy] Les arguments de ton appel à `{name}` répétaient le même passage en boucle : l'appel a \
                 été annulé. Refais-le sans répétition ; pour un long contenu, découpe-le en plusieurs morceaux."
            ),
        ),
    }
}

/// Ce qui est arrivé pendant le tour, ajouté à l'historique (et enregistré) avant l'appel suivant
/// au modèle, qu'il soit en train de lire, d'écrire ou de tester : le message que l'utilisateur a
/// envoyé entre-temps, puis ceux du superviseur. Le modèle en tient compte sans attendre la fin du
/// tour. Un message qui cite un autre bot, ou écrit dans un salon, attend la fin du tour : il ne
/// s'adresse pas qu'au bot en train de parler. Renvoie ce que l'utilisateur a écrit.
async fn take_waiting(ctx: &Ctx, history: &mut Vec<Message>) -> Result<Option<String>> {
    let session = ctx.state.store.session(&ctx.session_id)?;
    let bots = rounds::present(&ctx.settings, &session);
    let queued = ctx.state.session(&ctx.session_id, |s| {
        let for_me = |d: &Draft| rounds::cited(&d.text, &bots).iter().all(|b| *b == ctx.bot);
        if session.room || !s.queued.as_ref().is_some_and(for_me) {
            return None;
        }
        s.queued.take()
    });
    if let Some(Draft { text, attachments, .. }) = &queued {
        ctx.emit(None, AgentEvent::Queued { message: None });
        let mut msg = user_message(ctx, text.clone(), attachments.clone(), None).await?;
        msg.db_id = Some(say(ctx, &msg, None)?);
        rounds::tell_absent(ctx, text);
        msg.content.push_str(SENT_DURING_TURN);
        history.push(msg);
    }
    let texts = ctx.state.session(&ctx.session_id, |s| std::mem::take(&mut s.steer));
    if !texts.is_empty() {
        let origin = crate::runner::supervisor_name(&ctx.state, &ctx.session_id);
        for text in texts {
            let mut msg = Message::supervisor(text, &origin);
            msg.db_id = Some(say(ctx, &msg, None)?);
            history.push(msg);
        }
    }
    Ok(queued.map(|d| d.text))
}

/// La demande du tour, avec ce que l'utilisateur a ajouté en route (`LoopEnd::added`) : c'est ce que
/// le plan doit accomplir et ce que la vérification sur preuves contrôle.
pub(crate) fn request_of_turn(text: &str, added: &[String]) -> String {
    let added = added.iter().map(String::as_str).filter(|t| !t.trim().is_empty());
    std::iter::once(text).chain(added).collect::<Vec<_>>().join("\n\n")
}

/// Ajouté (sans être enregistré) au message que l'utilisateur a envoyé pendant le tour.
const SENT_DURING_TURN: &str = "\n\n[Willy] The user sent this while you were working. Take it into account \
    in what you are doing now: it may correct, narrow or add to the task.";

/// Clé d'un appel d'outil, pour repérer les répétitions à l'identique.
pub(super) fn call_key(call: &ToolCall) -> String {
    let args = tools::parse_args(&call.arguments).map(|v| v.to_string()).unwrap_or_default();
    format!("{}:{args}", call.name)
}

/// Retient ce qu'un appel vient de donner. Un fichier changé remet les autres appels à zéro : relancer les
/// mêmes tests après une correction n'est pas tourner en rond.
pub(super) fn note_result(seen: &mut HashMap<String, (u64, usize)>, call: &ToolCall, result: u64, is_error: bool) {
    let key = call_key(call);
    let args = tools::parse_args(&call.arguments).unwrap_or_default();
    if !is_error && !tools::written_paths(&call.name, &args).is_empty() {
        seen.retain(|k, _| *k == key);
    }
    let last = seen.entry(key).or_insert((result, 0));
    *last = if last.0 == result { (result, last.1 + 1) } else { (result, 1) };
}

/// Le texte et les images d'un résultat : deux captures de la même page donnent le même texte sous des
/// noms d'image différents.
fn result_hash(ctx: &Ctx, text: &str, images: &[String]) -> u64 {
    let pictures = images.iter().filter_map(|n| crate::images::read(&ctx.state.data_dir, &ctx.session_id, n).ok());
    pictures.fold(hash_of(text), |h, bytes| h.rotate_left(7) ^ hash_of(&bytes))
}

/// Fin d'une boucle d'agent : la dernière réponse du modèle, et le plan qu'il vient de confier
/// à l'orchestrateur s'il y en a un (agent principal seulement).
pub(crate) struct LoopEnd {
    pub text: String,
    pub handoff: Option<Vec<TodoItem>>,
    /// Ce que l'utilisateur a écrit pendant la boucle et que le modèle a lu en route.
    pub added: Vec<String>,
}

impl LoopEnd {
    fn answer(text: String, added: Vec<String>) -> Self {
        LoopEnd { text, handoff: None, added }
    }
}

/// Charge les images que le modèle doit voir, juste avant l'envoi : l'historique n'en garde que les noms.
/// Réduites à la finesse des réglages : décodage et écriture se font hors du fil asynchrone.
async fn attach_pictures(ctx: &Ctx, msgs: &mut [Message]) {
    let wanted: Vec<(usize, Vec<String>)> =
        msgs.iter().enumerate().filter(|(_, m)| m.look == Some(true)).map(|(i, m)| (i, m.images.clone())).collect();
    if wanted.is_empty() {
        return;
    }
    let (data_dir, session, max) = (ctx.state.data_dir.clone(), ctx.session_id.clone(), crate::images::max_side(&ctx.settings.image_detail));
    let loaded = tokio::task::spawn_blocking(move || {
        let encode = |names: Vec<String>| names.iter().filter_map(|n| crate::images::encoded(&data_dir, &session, n, max)).collect();
        wanted.into_iter().map(|(i, names)| (i, encode(names))).collect::<Vec<(usize, Vec<crate::images::Encoded>)>>()
    })
    .await
    .unwrap_or_default();
    for (i, pictures) in loaded {
        msgs[i].pictures = pictures;
    }
}

/// Ce que les outils ont donné depuis le début de la boucle : de quoi voir que le modèle tourne en rond.
#[derive(Default)]
struct Watch {
    /// Par appel : son dernier résultat, et combien de fois de suite il l'a donné.
    seen: HashMap<String, (u64, usize)>,
    /// Appels refusés parce que répétés à l'identique.
    blocked: usize,
    /// Étapes d'affilée dont les résultats n'apportent rien de neuf.
    stale: usize,
    outputs: HashSet<u64>,
    /// Lectures par fichier.
    reads: HashMap<String, usize>,
}

/// Les appels d'outils d'une boucle d'agent.
struct ToolsRun<'a> {
    ctx: &'a Ctx,
    parent: Option<&'a str>,
    policy: PlanPolicy,
    /// Le modèle lit les images.
    vision: bool,
    /// Voir `sub_slots`.
    slots: (bool, u32, usize),
}

impl ToolsRun<'_> {
    /// Fait les appels d'une étape et range leurs résultats dans l'historique ; les appels `task`
    /// consécutifs tournent en parallèle, dans la limite des slots du serveur. Renvoie le plan confié à
    /// l'orchestrateur, s'il y en a un, et si l'étape a appris quelque chose.
    async fn run(
        &self,
        calls: &[ToolCall],
        history: &mut Vec<Message>,
        budget: &Budget,
        watch: &mut Watch,
    ) -> Result<(Option<Vec<TodoItem>>, bool)> {
        let ToolsRun { ctx, parent, policy, slots: (pinned, free_slots, parallel), .. } = *self;
        let mut anything_new = false;
        let mut handoff = None;
        let mut i = 0;
        while i < calls.len() {
            let mut j = i + 1;
            if calls[i].name == "task" {
                while j < calls.len() && calls[j].name == "task" && j - i < parallel {
                    j += 1;
                }
            }
            let group = &calls[i..j];
            for call in group {
                ctx.emit(
                    parent,
                    AgentEvent::ToolCall { id: call.id.clone(), name: call.name.clone(), arguments: call.arguments.clone() },
                );
            }
            let counts: Vec<usize> = group
                .iter()
                .map(|call| watch.seen.get(&call_key(call)).map_or(0, |(_, times)| *times))
                .collect();
            watch.blocked += counts.iter().filter(|n| **n >= 2).count();
            let results = futures_util::future::join_all(group.iter().zip(counts.iter().copied()).enumerate().map(|(k, (call, n))| {
                // Un slot par sous-agent, en évitant le slot 0 s'il est réservé.
                let sub_slot = pinned.then(|| 1 + (k as u32) % free_slots);
                async move {
                    if n >= 2 {
                        // Les petits modèles tournent parfois en rond : on les arrête.
                        return Err(anyhow!(
                            "tu as déjà fait exactement cet appel {n} fois avec le même résultat. \
                             Change d'approche (autre outil, autres arguments) ou donne ta réponse avec ce que tu sais."
                        ));
                    }
                    run_tool(ctx, parent, call, sub_slot, policy).await
                }
            }))
            .await;
            for ((call, result), n) in group.iter().zip(results).zip(counts) {
                let (out, images, is_error) = match result {
                    Ok(o) => {
                        handoff = o.handoff.or(handoff);
                        (o.text, o.images, false)
                    }
                    Err(e) if ctx.cancel.is_cancelled() => return Err(e),
                    Err(e) => (format!("Erreur : {e:#}"), vec![], true),
                };
                let mut out = tools::clip(&out, budget.tool_cap(&call.name));
                if n < 2 {
                    note_result(&mut watch.seen, call, result_hash(ctx, &out, &images), is_error);
                }
                // Deux captures rendent le même texte (« [image image/png] ») : une image compte comme du neuf.
                anything_new |= watch.outputs.insert(hash_of(&out)) || !images.is_empty();
                if call.name == "read_file" && !is_error {
                    let path = tools::parse_args(&call.arguments).ok().and_then(|a| a["path"].as_str().map(String::from));
                    let n = watch.reads.entry(path.unwrap_or_default()).or_insert(0);
                    *n += 1;
                    if *n == 4 {
                        out.push_str(
                            "\n\n[Willy] Tu as déjà lu ce fichier 4 fois dans ce tour. Ce que tu cherches y est \
                             peut-être déjà : relis tes résultats précédents ou utilise grep.",
                        );
                    }
                }
                let mut msg = Message::tool_result(&call.id, &call.name, out.clone(), is_error);
                // Un modèle qui lit les images les reçoit avec le résultat.
                msg.look = (self.vision && !images.is_empty()).then_some(true);
                if msg.look.is_some() {
                    let max = crate::images::max_side(&ctx.settings.image_detail);
                    msg.image_tokens = crate::images::cost(&ctx.state.data_dir, &ctx.session_id, &images, max);
                }
                msg.images = images.clone();
                let event = AgentEvent::ToolResult { id: call.id.clone(), content: out, is_error, images };
                msg.db_id = Some(ctx.record(parent, &msg, event)?);
                history.push(msg);
            }
            i = j;
        }
        Ok((handoff, anything_new))
    }
}

pub(crate) async fn agent_loop(
    ctx: &Ctx,
    parent: Option<&str>,
    history: &mut Vec<Message>,
    specs: &[Value],
    ep: &Endpoint,
    max_steps: usize,
    policy: PlanPolicy,
) -> Result<LoopEnd> {
    // Un fournisseur refuse toute la requête si elle donne des outils à un modèle qui n'en veut pas.
    let specs = if ep.chat_only { &[] } else { specs };
    let mut names: Vec<String> =
        specs.iter().filter_map(|t| t["function"]["name"].as_str().map(String::from)).collect();
    // Avec tool_search, les outils MCP ne sont pas dans la liste mais restent appelables.
    if !ep.chat_only {
        names.extend(mcp_tools(&ctx.state, &ctx.session_id).into_iter().map(|t| t.full_name));
    }
    let system = system_prompt(ctx, parent.is_some());
    let mut last_text = String::new();
    let mut added = Vec::new();
    let mut watch = Watch::default();
    let tools_run = ToolsRun { ctx, parent, policy, vision: ep.vision, slots: sub_slots(ctx) };
    let mut budget = Budget::new(ep.budget_window, &system, specs);
    // Boucles repérées dans le flux du modèle, consigne à lui donner à l'étape suivante, et
    // réflexion coupée après une boucle dans la réflexion.
    let mut loops = 0;
    let mut nudge: Option<String> = None;
    let quiet = Endpoint { thinking: Some(false), ..ep.clone() };
    let mut ep: &Endpoint = ep;

    for step in 0..max_steps {
        manage_context(ctx, parent, history, ep.slot, &mut budget, step).await?;
        // Au dernier passage, plus d'outils : un message en attente partira plutôt avec le tour suivant.
        if parent.is_none()
            && step + 1 < max_steps
            && let Some(text) = take_waiting(ctx, history).await?
        {
            // Une demande neuve : le modèle n'est plus réputé tourner en rond.
            (watch.blocked, watch.stale) = (0, 0);
            added.push(text);
        }
        // Dernier tour, ou le modèle tourne en rond : plus d'outils, il doit conclure.
        let final_round = step + 1 == max_steps || watch.blocked >= 3 || watch.stale >= 4 || loops >= 2;
        compact::cap_seen_images(history);
        let mut msgs = vec![Message::system(system.clone())];
        msgs.extend(prepare_history(history));
        if ep.vision {
            attach_pictures(ctx, &mut msgs).await;
        }
        if let Some(n) = nudge.take() {
            msgs.push(Message::user(n));
        }
        if final_round {
            msgs.push(Message::user(
                "[Willy] Stop using tools now. Give your final answer with what you have found so far, \
                 and say clearly what is missing or uncertain."
                    .into(),
            ));
        }
        let tools_now: &[Value] = if final_round { &[] } else { specs };

        let mut retried = false;
        let completion = loop {
            let result = llm::complete(&ctx.state.http, ep, &msgs, tools_now, &ctx.cancel, |d| match d {
                llm::Delta::Text(text) => ctx.emit(parent, AgentEvent::TextDelta { text }),
                llm::Delta::Reasoning(text) => ctx.emit(parent, AgentEvent::ReasoningDelta { text }),
                llm::Delta::Progress { processed, total, cache } => {
                    ctx.emit(parent, AgentEvent::PromptProgress { processed, total, cache })
                }
            })
            .await;
            match result {
                Err(e) if !retried && !ctx.cancel.is_cancelled() && llm::is_parse_failure(&e) => {
                    retried = true;
                    ctx.emit(parent, AgentEvent::ClearText);
                    if parent.is_none() {
                        let message = "Le serveur n'a pas su lire la réponse du modèle (appel d'outil mal formé) : nouvel essai.".into();
                        ctx.emit(None, AgentEvent::Notice { message });
                    }
                }
                result => break result?,
            }
        };

        ctx.spend(ep, &completion.stats);
        let mut content = completion.content;
        let mut calls = if final_round { Vec::new() } else { completion.tool_calls };
        let looped = completion.looped;
        if completion.truncated && parent.is_none() {
            let message = "Réponse coupée : le modèle a atteint sa limite de tokens par réponse (réglages du modèle).".into();
            ctx.emit(None, AgentEvent::Notice { message });
        }
        if let Some(kind) = &looped {
            loops += 1;
            if *kind == llm::Looped::Text {
                // Le texte affiché contenait la répétition : on remet la partie gardée.
                ctx.emit(parent, AgentEvent::ClearText);
                if !content.is_empty() {
                    ctx.emit(parent, AgentEvent::TextDelta { text: content.clone() });
                }
            }
            if *kind == llm::Looped::Reasoning {
                ep = &quiet;
            }
            let (notice, hint) = loop_messages(kind);
            if parent.is_none() {
                let message = if loops >= 3 { "Le modèle reste en boucle : tour arrêté.".to_string() } else { notice };
                ctx.emit(None, AgentEvent::Notice { message });
            }
            nudge = Some(hint);
        }
        if calls.is_empty() && !final_round && looped.is_none() {
            let inline = llm::extract_inline_tool_calls(&content, &names);
            if !inline.is_empty() {
                calls = inline;
                content.clear();
                ctx.emit(parent, AgentEvent::ClearText);
            }
        }
        if let (Some(p), false) = (completion.prompt_tokens, final_round) {
            budget.calibrate(&msgs[1..], p);
        }
        // Un flux coupé n'a pas de mesures : on garde celles de l'appel précédent.
        if parent.is_none() && looped.is_none() {
            if let Some(p) = completion.prompt_tokens {
                let usage = context_usage(&system, specs, &msgs[1..], Some(p), ep.budget_window);
                ctx.emit(None, AgentEvent::Usage { usage });
            }
            ctx.emit(None, AgentEvent::Stats { stats: completion.stats.clone() });
        }
        if looped.is_some() && content.trim().is_empty() {
            ctx.emit(parent, AgentEvent::AssistantEnd);
            if loops >= 3 {
                return Ok(LoopEnd::answer(last_text, added));
            }
            continue;
        }

        let mut assistant = Message {
            role: "assistant".into(),
            content: content.clone(),
            tool_calls: calls.clone(),
            ..Default::default()
        };
        assistant.db_id = Some(ctx.record(parent, &assistant, AgentEvent::AssistantEnd)?);
        history.push(assistant);
        if !content.trim().is_empty() {
            last_text = content;
        }
        if looped.is_some() {
            if loops >= 3 {
                return Ok(LoopEnd::answer(last_text, added));
            }
            continue;
        }
        if calls.is_empty() {
            return Ok(LoopEnd::answer(last_text, added));
        }

        let (handoff, anything_new) = tools_run.run(&calls, history, &budget, &mut watch).await?;
        // Un plan assez long a été écrit : l'orchestrateur prend la suite.
        if handoff.is_some() {
            return Ok(LoopEnd { text: last_text, handoff, added });
        }
        watch.stale = if anything_new { 0 } else { watch.stale + 1 };
        if watch.stale == 2
            && let Some(last) = history.last_mut() {
                last.content.push_str(
                    "\n\n[Willy] Tes dernières étapes n'ont rien appris de nouveau. Change d'approche, \
                     ou réponds avec ce que tu sais déjà.",
                );
            }
    }
    bail!("limite de {max_steps} étapes atteinte, relance-moi pour continuer")
}
