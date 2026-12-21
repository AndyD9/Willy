//! Budget de contexte : estimation, réduction des vieux résultats, résumés et `/compact`.

use super::*;

/// Répartit `total` tokens entre les catégories du prompt, au prorata des caractères.
pub(super) fn context_usage(system: &str, specs: &[Value], history: &[Message], total: Option<u64>, window: u32) -> ContextUsage {
    let tools_chars = specs.iter().map(|s| s.to_string().len()).sum::<usize>();
    let summary_chars = history.iter().filter(|m| m.is_summary == Some(true)).map(|m| compact::chars(std::slice::from_ref(m))).sum::<usize>();
    let msg_chars = compact::chars(history).saturating_sub(summary_chars);
    let parts = [system.len(), tools_chars, msg_chars, summary_chars];
    let all: usize = parts.iter().sum::<usize>().max(1);
    let (total, estimated) = match total {
        Some(t) => (t, false),
        None => ((all as f64 / compact::CHARS_PER_TOKEN) as u64, true),
    };
    let share = |c: usize| (total as f64 * c as f64 / all as f64).round() as u64;
    ContextUsage {
        prompt_tokens: total,
        context_window: window,
        system: share(parts[0]),
        tools: share(parts[1]),
        messages: share(parts[2]),
        summary: share(parts[3]),
        threshold: compact::THRESHOLD,
        estimated,
    }
}

/// Estimation de l'occupation du contexte d'une session, avant tout appel au modèle.
pub fn estimate_usage(state: &AppState, session_id: &str, root: &std::path::Path, settings: &Settings) -> Result<ContextUsage> {
    // Celui qui répond par défaut : c'est son modèle que la jauge mesure.
    let session = state.store.session(session_id)?;
    let lead = session.lead.clone().unwrap_or_else(|| settings.default_bot().id.clone());
    let settings = &settings.clone().for_bot(&lead);
    let history = crate::agents::relay::view(settings, &lead, state.store.history(session_id)?);
    let ep = settings.endpoint(RoleName::Main);
    if state.store.is_assistant(session_id) {
        let (prompt, specs) = (super::prompt::assistant_prompt(state, session_id, settings), super::prompt::assistant_specs(state, session_id));
        return Ok(context_usage(&prompt, &specs, &history, None, ep.budget_window));
    }
    // Les mêmes outils et skills que le tour (voir `with_extensions`) ; les outils des serveurs MCP
    // s'ajoutent une fois ces serveurs lancés.
    let skills = crate::skills::list(&project_root(state, session_id).unwrap_or_else(|| root.to_path_buf()));
    let specs = match (ep.chat_only, session.room) {
        (true, _) => vec![],
        (_, true) => extended(tools::read_only_specs(), &skills, harmless(mcp_tools(state, session_id), true), true)
            .into_iter()
            .chain(crate::room::specs(&session, &lead))
            .collect(),
        _ => extended(tools::specs(true), &skills, mcp_tools(state, session_id), false),
    };
    let mut system = system_text(root, &skills, settings, Who::Bot { id: &lead, writes: !session.room });
    system.push_str(&super::prompt::others_section(settings, &session, &lead, !session.room));
    Ok(context_usage(&system, &specs, &history, None, ep.budget_window))
}

/// La session telle que la lit le bot du tour (voir `relay::view`).
pub(super) fn own_history(ctx: &Ctx) -> Result<Vec<Message>> {
    let mut history = crate::agents::relay::view(&ctx.settings, &ctx.bot, ctx.state.store.history(&ctx.session_id)?);
    // Le superviseur d'un salon parle parfois deux fois de suite, rappelé par ses sessions. Certains modèles
    // refusent deux réponses sans un message entre elles.
    if ctx.in_room() {
        let closed = |m: &Message| m.role == "assistant" && m.tool_calls.is_empty();
        for i in (1..history.len()).rev() {
            if closed(&history[i - 1]) && history[i].role == "assistant" {
                history.insert(i, Message::user(CALLED_BACK.into()));
            }
        }
    }
    Ok(history)
}

/// Tient lieu du message qui avait rappelé le superviseur à ce moment-là.
const CALLED_BACK: &str = "[Willy] You were called back here.";

/// Prépare l'historique pour le modèle et complète les appels d'outils restés sans réponse.
pub(super) fn prepare_history(history: &[Message]) -> Vec<Message> {
    let answered: HashSet<&str> = history.iter().filter_map(|m| m.tool_call_id.as_deref()).collect();
    let mut out = Vec::with_capacity(history.len());
    for m in history {
        out.push(m.clone());
        for tc in &m.tool_calls {
            if !answered.contains(tc.id.as_str()) {
                out.push(Message::tool_result(&tc.id, &tc.name, "Interrompu par l'utilisateur.".into(), true));
            }
        }
    }
    out
}

/// Budget de contexte d'une boucle d'agent. Les estimations partent du nombre de caractères,
/// avec un ratio caractères/token recalé sur les vrais chiffres renvoyés par le serveur.
pub(super) struct Budget {
    window: f64,
    /// Caractères par token, calibré.
    ratio: f64,
    /// Ce que le serveur compte vraiment pour un token d'image estimé, calibré.
    image_factor: f64,
    /// Prompt système et définitions d'outils, envoyés à chaque appel.
    fixed_chars: usize,
    summaries: usize,
    last_summary_step: Option<usize>,
    summary_failed: bool,
    gave_up: bool,
}

impl Budget {
    pub(super) fn new(window: u32, system: &str, specs: &[Value]) -> Self {
        let fixed_chars = system.len() + specs.iter().map(|s| s.to_string().len()).sum::<usize>();
        Budget {
            window: window as f64,
            ratio: compact::CHARS_PER_TOKEN,
            image_factor: 1.0,
            fixed_chars,
            summaries: 0,
            last_summary_step: None,
            summary_failed: false,
            gave_up: false,
        }
    }

    pub(super) fn tokens(&self, history: &[Message]) -> f64 {
        let images = compact::seen_image_tokens(history);
        self.text_chars(history, images) / self.ratio + images as f64 * self.image_factor
    }

    /// Les caractères de texte de la requête, hors l'équivalent en texte des images.
    fn text_chars(&self, history: &[Message], images: usize) -> f64 {
        (self.fixed_chars + compact::chars(history) - compact::image_chars(images)) as f64
    }

    pub(super) fn over(&self, history: &[Message], share: f64) -> bool {
        self.tokens(history) > self.window * share
    }

    /// Nombre de caractères correspondant à une part de la fenêtre.
    pub(super) fn chars_for(&self, share: f64) -> usize {
        (self.window * share * self.ratio) as usize
    }

    /// Recale le ratio, ou le coût des images, sur le nombre de tokens réellement envoyés. Les valeurs aberrantes
    /// (Ollama ne compte parfois que la partie hors cache) sont ignorées.
    pub(super) fn calibrate(&mut self, sent: &[Message], prompt_tokens: u64) {
        if prompt_tokens < 200 {
            return;
        }
        let images = compact::seen_image_tokens(sent);
        let text = self.text_chars(sent, images);
        // Avec des images dans la requête, c'est leur coût qu'on recale : ce qui reste une fois
        // le texte compté au ratio déjà connu.
        if images > 0 {
            let counted = prompt_tokens as f64 - text / self.ratio;
            if counted > 0.0 {
                self.image_factor = (counted / images as f64).clamp(0.05, 3.0);
            }
            return;
        }
        let r = text / prompt_tokens as f64;
        if (1.5..=8.0).contains(&r) {
            self.ratio = r.clamp(2.5, 5.0);
        }
    }

    /// Taille maximale d'un résultat d'outil : ~8 % du contexte, ~5 % pour un rapport de sous-agent.
    pub(super) fn tool_cap(&self, tool: &str) -> usize {
        if tool == "task" { self.chars_for(0.05).clamp(1500, 24_000) } else { self.chars_for(0.08).clamp(2000, 48_000) }
    }

    pub(super) fn may_summarize(&self, step: usize) -> bool {
        !self.summary_failed
            && !self.gave_up
            && self.summaries < compact::MAX_PER_TURN
            && self.last_summary_step.is_none_or(|s| step >= s + compact::MIN_GAP)
    }
}

/// Garde l'historique dans la fenêtre, du moins coûteux au plus coûteux :
/// 1. raccourcir les vieux résultats d'outils (gratuit) ;
/// 2. résumer le début de l'historique (un appel au modèle, au plus 2 par tour, espacés) ;
/// 3. en dernier recours, retirer les plus vieux messages pour que la requête passe.
///
/// Rien ne se passe sous le seuil de 75 % : le début du prompt reste stable pour le cache.
pub(super) async fn manage_context(
    ctx: &Ctx,
    parent: Option<&str>,
    history: &mut Vec<Message>,
    slot: Option<u32>,
    b: &mut Budget,
    step: usize,
) -> Result<()> {
    if !b.over(history, compact::THRESHOLD) {
        return Ok(());
    }
    for share in [0.03, 0.01] {
        compact::shrink_old_tool_results(history, 6, b.chars_for(share).max(600));
        if !b.over(history, compact::TARGET) {
            return Ok(());
        }
    }
    if b.may_summarize(step) {
        let before = b.tokens(history);
        let cut = compact::budget_cut(history, b.chars_for(compact::KEEP_BUDGET));
        if let Some(cut) = cut {
            match summarize_into(ctx, parent, history, slot, cut).await {
                Ok(()) => {
                    b.summaries += 1;
                    b.last_summary_step = Some(step);
                    let after = b.tokens(history);
                    if after > before * 0.7 {
                        b.gave_up = true;
                        ctx.emit(
                            parent,
                            AgentEvent::Notice {
                                message: format!(
                                    "Le résumé n'a libéré que {:.0} % du contexte : Willy n'en refera pas d'autre dans ce tour.",
                                    (1.0 - after / before) * 100.0
                                ),
                            },
                        );
                    }
                }
                Err(e) if ctx.cancel.is_cancelled() => return Err(e),
                Err(e) => {
                    b.summary_failed = true;
                    ctx.emit(
                        parent,
                        AgentEvent::Notice {
                            message: format!(
                                "Résumé du contexte impossible ({e:#}). Willy raccourcit l'historique à la place."
                            ),
                        },
                    );
                }
            }
        }
    }
    if b.over(history, compact::HARD_LIMIT) {
        let dropped = drop_oldest(history, b.chars_for(compact::KEEP_BUDGET));
        if dropped > 0 {
            ctx.emit(
                parent,
                AgentEvent::Notice {
                    message: format!("Contexte plein : {dropped} anciens messages ont été retirés de ce que voit le modèle."),
                },
            );
        }
    }
    Ok(())
}

/// Retire les plus vieux messages (hors résumé) de l'historique envoyé au modèle.
/// Le journal de la session n'est pas touché.
pub(super) fn drop_oldest(history: &mut Vec<Message>, keep_chars: usize) -> usize {
    let Some(cut) = compact::budget_cut(history, keep_chars) else { return 0 };
    let start = usize::from(history.first().is_some_and(|m| m.is_summary == Some(true)));
    let n = cut - start;
    history.drain(start..cut);
    let note = format!("[Willy] {n} anciens messages ont été retirés du contexte faute de place.");
    if start == 1 {
        history[0].content.push_str(&format!("\n\n{note}"));
    } else {
        history.insert(0, Message::user(note));
    }
    n
}

/// Faits suivis par Willy dans le journal de la session : passages épinglés, plan, fichiers modifiés, commandes.
pub(super) fn tracked_facts(ctx: &Ctx) -> compact::Facts {
    let plan = ctx.state.store.plan(&ctx.session_id).unwrap_or_default();
    // Une suite de session part des fichiers déjà modifiés dans celle qu'elle continue.
    let mut files: Vec<String> = ctx.state.store.carried_files(&ctx.session_id).unwrap_or_default();
    let mut commands: Vec<String> = Vec::new();
    let messages = ctx.state.store.all_messages(&ctx.session_id).unwrap_or_default();
    // Une écriture refusée ou ratée n'a changé aucun fichier.
    let failed: HashSet<&str> = messages
        .iter()
        .filter(|m| m.message.is_error == Some(true))
        .filter_map(|m| m.message.tool_call_id.as_deref())
        .collect();
    for m in &messages {
        for t in &m.message.tool_calls {
            let Ok(args) = tools::parse_args(&t.arguments) else { continue };
            if !failed.contains(t.id.as_str()) {
                for path in tools::written_paths(&t.name, &args) {
                    if !files.contains(&path) {
                        files.push(path);
                    }
                }
            }
            if let ("bash", Some(c)) = (t.name.as_str(), args["command"].as_str()) {
                commands.push(tools::clip(c, 200));
            }
        }
    }
    let skip = commands.len().saturating_sub(8);
    let skip_files = files.len().saturating_sub(40);
    let pins = ctx.state.store.pins(&ctx.session_id).unwrap_or_default();
    compact::Facts { pins, plan, files_changed: files.split_off(skip_files), commands: commands.split_off(skip) }
}

/// Remplace `history[..cut]` par un résumé (mis à jour si `history[0]` en est déjà un).
/// Le résumé passe par le slot de l'agent résumé : son cache est de toute façon perdu.
pub(super) async fn summarize_into(
    ctx: &Ctx,
    parent: Option<&str>,
    history: &mut Vec<Message>,
    slot: Option<u32>,
    cut: usize,
) -> Result<()> {
    ctx.emit(parent, AgentEvent::Compacting);
    let mut ep = ctx.settings.endpoint(RoleName::Summary);
    ep.slot = slot;
    let (summary, stats) = compact::summarize(&ctx.state.http, &ep, &history[..cut], &ctx.cancel).await?;
    ctx.spend(&ep, &stats);
    let facts = if parent.is_none() { compact::facts_text(&tracked_facts(ctx)) } else { String::new() };
    let until = if parent.is_none() { history[..cut].iter().rev().find_map(|m| m.db_id) } else { None };
    let mut msg = compact::summary_message(&summary, &facts, cut, until);
    let event = AgentEvent::Compacted { summary: format!("{summary}{facts}"), covered: cut };
    msg.db_id = Some(ctx.record(parent, &msg, event)?);
    history.splice(..cut, [msg]);
    Ok(())
}

/// `/compact` : résumé demandé par l'utilisateur.
pub async fn run_compact(ctx: Ctx) {
    let work = async {
        let mut history = own_history(&ctx)?;
        let Some(cut) = compact::cut_point(&history, 2) else { bail!("pas encore assez de messages à résumer") };
        summarize_into(&ctx, None, &mut history, main_endpoint(&ctx).slot, cut).await
    };
    in_turn(&ctx, work).await
}

/// Résume toute la session et ouvre sa suite dans une session neuve du même projet, qui démarre
/// avec ce résumé, le plan et les passages épinglés. La session d'origine n'est pas modifiée.
pub async fn run_continue(ctx: Ctx) -> Option<Session> {
    let mut next = None;
    let work = async {
        next = Some(continue_in_new_session(&ctx).await?);
        Ok(())
    };
    in_turn(&ctx, work).await;
    next
}

async fn continue_in_new_session(ctx: &Ctx) -> Result<Session> {
    let store = &ctx.state.store;
    let old = store.session(&ctx.session_id)?;
    // La suite travaillerait dans le dossier du projet, sans les fichiers de la branche isolée.
    if old.worktree.is_some() {
        bail!("Une session isolée garde sa branche : elle ne se continue pas ailleurs. Résume-la avec /compact.");
    }
    let history = own_history(ctx)?;
    if history.iter().all(|m| m.is_summary == Some(true)) {
        bail!("rien à reprendre : cette session n'a pas encore de messages");
    }
    ctx.emit(None, AgentEvent::Compacting);
    let mut ep = ctx.settings.endpoint(RoleName::Summary);
    ep.slot = main_endpoint(ctx).slot;
    let (summary, stats) = compact::summarize(&ctx.state.http, &ep, &history, &ctx.cancel).await?;
    ctx.spend(&ep, &stats);
    let facts = tracked_facts(ctx);

    let next = store.create_session(&old.project_id)?;
    let seed = || -> Result<()> {
        store.add_message(&next.id, None, &compact::handoff_message(&summary, &compact::facts_text(&facts), history.len()))?;
        store.copy_bots(&old.id, &next.id)?;
        store.set_plan(&next.id, &facts.plan)?;
        store.set_pins(&next.id, &facts.pins)?;
        store.set_carried_files(&next.id, &facts.files_changed)?;
        store.set_continued_from(&next.id, &old.id)?;
        let title: String = format!("Suite · {}", old.title).chars().take(60).collect();
        store.rename_session(&next.id, &title)
    };
    // Pas de session à moitié préparée dans la liste.
    if let Err(e) = seed() {
        let _ = store.delete_session(&next.id);
        return Err(e);
    }
    store.session(&next.id)
}
