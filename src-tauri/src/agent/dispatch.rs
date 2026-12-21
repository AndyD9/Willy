//! Exécution d'un appel d'outil : sous-agents, outils de fichiers et MCP, autorisations.

use super::*;

/// Sous-agents en parallèle : dans la limite des slots, moins celui réservé à l'agent principal.
/// Renvoie (slot 0 réservé, slots libres, sous-agents en même temps).
pub(crate) fn sub_slots(ctx: &Ctx) -> (bool, u32, usize) {
    let sub_ep = ctx.settings.endpoint(RoleName::Subagent);
    let pinned = ctx.settings.pin_slots && sub_ep.slots > 1;
    let free_slots = if pinned { sub_ep.slots - 1 } else { sub_ep.slots };
    (pinned, free_slots.max(1), ctx.settings.parallel_agents.max(1).min(free_slots.max(1)) as usize)
}

/// Indirection nécessaire pour qu'une fonction async puisse s'appeler elle-même (sous-agents).
pub(super) fn sub_agent_loop<'a>(
    ctx: &'a Ctx,
    parent: &'a str,
    history: &'a mut Vec<Message>,
    specs: &'a [Value],
    ep: &'a Endpoint,
) -> Pin<Box<dyn Future<Output = Result<String>> + Send + 'a>> {
    Box::pin(async move { Ok(agent_loop(ctx, Some(parent), history, specs, ep, SUB_MAX_STEPS, PlanPolicy::Keep).await?.text) })
}

/// Résultat d'un outil : le texte rendu au modèle, le plan à confier à l'orchestrateur quand
/// `todo_write` vient d'en écrire un assez long, et les images à montrer dans le fil.
pub(crate) struct ToolOutput {
    pub text: String,
    pub handoff: Option<Vec<TodoItem>>,
    pub images: Vec<String>,
}

impl From<String> for ToolOutput {
    fn from(text: String) -> Self {
        ToolOutput { text, handoff: None, images: vec![] }
    }
}

pub(crate) async fn run_tool(
    ctx: &Ctx,
    parent: Option<&str>,
    call: &ToolCall,
    sub_slot: Option<u32>,
    policy: PlanPolicy,
) -> Result<ToolOutput> {
    let mut args = tools::parse_args(&call.arguments)?;
    tools::validate_args(&call.name, &mut args)?;
    if ctx.state.store.is_assistant(&ctx.session_id) {
        if let Some(out) = crate::objectives::execute(&ctx.state, &ctx.session_id, &call.name, &args) {
            return out.map(ToolOutput::from);
        }
        return run_in_machine(ctx, parent, &call.name, &args).await;
    }
    if !ctx.writes && !reads(ctx, &call.name) {
        let session = ctx.state.store.session(&ctx.session_id)?;
        if session.room {
            let way = crate::room::specs(&session, &ctx.bot)[0]["function"]["name"].as_str().unwrap_or_default().to_string();
            bail!("Dans le salon, personne ne modifie de fichier ni ne lance de commande : passe par une session, avec {way}.");
        }
        let lead = session.lead.unwrap_or_default();
        bail!(
            "{} a le clavier dans cette session : tes outils ne font que lire. Dis précisément ce qu'il faudrait changer ou lancer.",
            ctx.settings.bot_name(&lead)
        );
    }
    if ctx.in_room() && crate::room::every_spec().iter().any(|s| s["function"]["name"] == call.name.as_str()) {
        return crate::room::call(&ctx.state, &ctx.session_id, &ctx.bot, &call.name, &args).await.map(ToolOutput::from);
    }
    if call.name == "todo_write" {
        return write_plan(ctx, policy, &args);
    }
    if call.name.starts_with("mcp__") {
        return run_mcp(ctx, parent, &call.name, args).await;
    }
    if crate::browser::is_tool(&call.name) {
        return run_browser(ctx, parent, &call.name, &args).await;
    }
    if crate::canvas::is_tool(&call.name) {
        return run_canvas(ctx, parent, &call.name, &args).await;
    }
    if crate::servers::is_tool(&call.name) {
        return Ok(run_server(ctx, parent, &call.name, &args).await?.into());
    }
    if call.name == "read_file"
        && let Some(path) = args["path"].as_str().map(|p| tools::resolve(&ctx.root, p))
        && let Some(mime) = crate::images::mime_of(&path)
        && ctx.settings.sees_images(if parent.is_some() { RoleName::Subagent } else { RoleName::Main })
    {
        return read_image(ctx, &path, mime);
    }
    Ok(run_parsed(ctx, parent, call, args, sub_slot).await?.into())
}

/// Cet outil est-il de ceux qu'un bot sans clavier reçoit ? Ceux des serveurs MCP ne sont pas tous
/// dans la liste quand ils se cherchent par `tool_search`.
fn reads(ctx: &Ctx, name: &str) -> bool {
    mcp_tools(&ctx.state, &ctx.session_id).iter().any(|t| t.full_name == name && t.read_only)
        || reader_specs(ctx).iter().any(|s| s["function"]["name"] == name)
}

/// Outil de l'Assistant : il agit dans sa machine, allumée s'il le faut, sans demander
/// d'autorisation (elle est séparée du Mac). Si l'utilisateur a la main sur la machine, l'outil
/// attend qu'il la rende, et le résultat commence par ce qu'il a dit en la rendant. L'image rendue
/// (capture, image lue) est gardée pour le fil, et pour un modèle qui lit les images.
async fn run_in_machine(ctx: &Ctx, parent: Option<&str>, name: &str, args: &Value) -> Result<ToolOutput> {
    #[cfg(target_os = "macos")]
    {
        use base64::Engine;
        let role = if parent.is_some() { RoleName::Subagent } else { RoleName::Main };
        let sees = ctx.settings.sees_images(role);
        ctx.state.machine.note_session(&ctx.session_id);
        if name == "request_internet" {
            return request_internet(ctx, parent, args).await;
        }
        if name == "request_folder" {
            return request_folder(ctx, parent, args).await;
        }
        let notice = |message: &str| ctx.emit(parent, AgentEvent::Notice { message: message.to_string() });
        let run = async {
            let handback = ctx.state.machine.await_control(notice).await;
            let guest = crate::machine::Machine::ready_guest(&ctx.state, notice).await?;
            let out = crate::machine::tools::execute(&guest, name, args, sees).await;
            Ok::<_, anyhow::Error>((handback, out))
        };
        let (handback, out) = tokio::select! {
            r = run => r?,
            _ = ctx.cancel.cancelled() => bail!("interrompu"),
        };
        let before = handback.map(|note| crate::machine::tools::handback_text(&note)).unwrap_or_default();
        let out = out.map_err(|e| anyhow!("{before}{e:#}"))?;
        let mut text = format!("{before}{}", out.text);
        let pictures: Vec<_> = out
            .image
            .and_then(|(mime, bytes)| crate::images::Picture::new(mime, &base64::engine::general_purpose::STANDARD.encode(bytes)))
            .into_iter()
            .collect();
        let images = crate::images::keep(&ctx.state.data_dir, &ctx.session_id, &pictures);
        if !images.is_empty() && !text.contains("[image ") {
            text.push_str("\n\n[image image/png]");
        }
        Ok(ToolOutput { text, handoff: None, images })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (ctx, parent, name, args);
        bail!("la machine de l'Assistant ne tourne que sur macOS")
    }
}

/// `request_internet` : l'agent demande à l'utilisateur de rebrancher Internet dans sa machine.
#[cfg(target_os = "macos")]
async fn request_internet(ctx: &Ctx, parent: Option<&str>, args: &Value) -> Result<ToolOutput> {
    let dir = crate::machine::Paths::new(&ctx.state.data_dir);
    let text = if crate::machine::Config::load(&dir.config()).internet {
        "Internet est déjà branché dans ta machine. Si une requête échoue, la cause est ailleurs.".to_string()
    } else {
        let reason = args["reason"].as_str().unwrap_or_default().trim().to_string();
        ask_permission(ctx, parent, "request_internet", "Rebrancher Internet dans la machine".into(), reason).await?;
        ctx.state.machine.set_internet(&ctx.state.data_dir, true)?;
        ctx.state.signal("machine", "");
        "L'utilisateur a rebranché Internet dans ta machine.".to_string()
    };
    Ok(ToolOutput { text, handoff: None, images: vec![] })
}

/// `request_folder` : l'agent demande un dossier du Mac. Refusé d'emblée s'il ne peut pas être
/// donné (`folders::check`) ; sinon l'utilisateur répond sur la carte d'autorisation.
#[cfg(target_os = "macos")]
async fn request_folder(ctx: &Ctx, parent: Option<&str>, args: &Value) -> Result<ToolOutput> {
    use crate::machine::{Config, Paths, folders};
    let data = &ctx.state.data_dir;
    let home = crate::tools::home_dir().unwrap_or_default();
    let asked = args["path"].as_str().unwrap_or_default();
    let real = folders::resolve(asked, &home)?;
    folders::check(&real, &home, data)?;
    let write = args["write"].as_bool().unwrap_or(false);
    let current = Config::load(&Paths::new(data).config()).folders.into_iter().find(|f| f.path == real.to_string_lossy());
    if let Some(f) = current.as_ref().filter(|f| f.write || !write) {
        return Ok(format!("{} est déjà dans ta machine : ~/Mac/{}.", folders::shown(&real, &home), f.name).into());
    }
    let mode = if write { "lecture et écriture" } else { "lecture seule" };
    let reason = args["reason"].as_str().unwrap_or_default().trim().to_string();
    let title = format!("Donner {} à la machine ({mode})", folders::shown(&real, &home));
    ask_permission(ctx, parent, "request_folder", title, reason).await?;
    let (folder, when) = ctx.state.machine.share_folder(data, &real.to_string_lossy(), write)?;
    ctx.state.machine.folder_settled(&folder.name).await;
    ctx.state.signal("machine", "");
    Ok(format!("L'utilisateur t'a donné {} : ~/Mac/{} ({mode}, {when}).", folders::shown(&real, &home), folder.name).into())
}

/// `read_file` sur une image, pour un modèle qui les lit : elle est gardée avec celles de la
/// session, montrée dans le fil et envoyée au modèle avec le résultat.
fn read_image(ctx: &Ctx, path: &std::path::Path, mime: &str) -> Result<ToolOutput> {
    let shown = tools::rel(&ctx.root, path);
    let picture = crate::images::Picture::from_file(path).map_err(|e| anyhow!("impossible de lire {shown} : {e:#}"))?;
    let images = crate::images::keep(&ctx.state.data_dir, &ctx.session_id, &[picture]);
    if images.is_empty() {
        bail!("impossible de garder {shown} : la place réservée aux images de cette session est pleine");
    }
    Ok(ToolOutput { text: format!("{shown}\n[image {mime}]"), handoff: None, images })
}

/// Outil du navigateur intégré. Une page de ce poste s'ouvre et se manipule sans demander ; une
/// autre adresse demande l'autorisation, comme une commande. La capture est gardée pour le fil,
/// et pour un modèle qui lit les images.
async fn run_browser(ctx: &Ctx, parent: Option<&str>, name: &str, args: &Value) -> Result<ToolOutput> {
    let browsers = &ctx.state.browsers;
    let url = match (name, args["url"].as_str()) {
        ("browser_open", Some(url)) => crate::browser::target_url(&ctx.root, url),
        _ => browsers.current_url(&ctx.session_id).await.unwrap_or_default(),
    };
    let access = if name == "browser_look" || crate::browser::is_local(&url) { Access::Read } else { Access::Exec };
    if needs_permission_for(ctx, name, access) {
        let title = match name {
            "browser_open" => format!("Ouvrir {url} dans le navigateur"),
            "browser_type" => format!("Saisir du texte dans la page {url}"),
            _ => format!("Cliquer dans la page {url}"),
        };
        ask_permission(ctx, parent, name, title, serde_json::to_string_pretty(args).unwrap_or_default()).await?;
    }
    let shot = tokio::select! {
        shot = browsers.run(&ctx.state.data_dir, &ctx.root, &ctx.session_id, name, args) => shot?,
        _ = ctx.cancel.cancelled() => bail!("interrompu"),
    };
    let images = crate::images::keep(&ctx.state.data_dir, &ctx.session_id, &shot.picture.into_iter().collect::<Vec<_>>());
    let mention = if images.is_empty() { "" } else { "\n\n[image image/png]" };
    Ok(ToolOutput { text: format!("{}{mention}", shot.text), handoff: None, images })
}

/// Outil du canevas de design. Dessiner ou retirer un cadre écrit dans le projet : autorisé comme
/// une modification de fichier, avec l'état d'avant gardé pour un retour en arrière, et
/// l'interface prévenue pour afficher le canevas. Regarder un cadre passe par le navigateur intégré.
async fn run_canvas(ctx: &Ctx, parent: Option<&str>, name: &str, args: &Value) -> Result<ToolOutput> {
    let (state, root) = (&ctx.state, &ctx.root);
    if name == "canvas_look" {
        let (canvas, frame) = crate::canvas::frame_of(root, args)?;
        let url = state.designs.frame_url(state, &ctx.session_id, &canvas, &frame.id).await?;
        let look = serde_json::json!({ "url": url, "width": frame.width, "height": frame.height });
        return run_browser(ctx, parent, "browser_open", &look).await;
    }
    let touched = crate::canvas::touched(root, args)?;
    if needs_permission(ctx, name) {
        let id = args["id"].as_str().unwrap_or_default();
        let (title, detail) = match name {
            "canvas_frame" => (format!("Dessiner le cadre « {id} »"), tools::clip(args["html"].as_str().unwrap_or_default(), 4000)),
            _ => (format!("Retirer le cadre « {id} »"), String::new()),
        };
        ask_permission(ctx, parent, name, title, detail).await?;
    }
    for path in &touched {
        snapshot(ctx, parent, Some(path)).await;
    }
    let text = if name == "canvas_frame" {
        let (canvas, frame) = crate::canvas::put_frame(root, args)?;
        // Le modèle peut ensuite modifier le cadre avec edit_file sans le relire.
        remember_file(ctx, &crate::canvas::frame_path(root, &canvas, &frame.id));
        let url = state.designs.frame_url(state, &ctx.session_id, &canvas, &frame.id).await?;
        crate::canvas::saved_text(&canvas, &frame, &url)
    } else {
        crate::canvas::remove_frame(root, args)?
    };
    state.signal("canvas", &ctx.session_id);
    Ok(text.into())
}

/// Outil de serveur. En lancer un demande l'autorisation, comme une commande ; l'arrêter ou lire
/// sa sortie, non. L'interface est prévenue de chaque changement pour mettre à jour la barre des
/// serveurs.
async fn run_server(ctx: &Ctx, parent: Option<&str>, name: &str, args: &Value) -> Result<String> {
    let servers = &ctx.state.servers;
    let notify = ctx.state.servers_notify(&ctx.session_id);
    match name {
        "server_start" => {
            if needs_permission(ctx, name) {
                let title = format!("Lancer le serveur « {} »", crate::servers::clean_name(args["name"].as_str()));
                ask_permission(ctx, parent, name, title, args["command"].as_str().unwrap_or_default().to_string()).await?;
            }
            servers.start(&ctx.state.data_dir, &ctx.root, &ctx.session_id, args, &ctx.cancel, notify).await
        }
        "server_stop" => servers.stop(&ctx.session_id, args["name"].as_str().unwrap_or_default(), &notify).await,
        _ => servers.logs(&ctx.session_id, args),
    }
}

/// Outil d'un connecteur MCP : ses images sont gardées pour le fil.
async fn run_mcp(ctx: &Ctx, parent: Option<&str>, name: &str, args: Value) -> Result<ToolOutput> {
    let tool = mcp_tools(&ctx.state, &ctx.session_id)
        .into_iter()
        .find(|t| t.full_name == name)
        .ok_or_else(|| anyhow!("outil MCP inconnu : {name}. Utilise tool_search pour trouver le bon nom."))?;
    if !tool.read_only && needs_permission_for(ctx, name, Access::Exec) {
        let title = format!("Outil MCP {} : {}", tool.server, tool.name);
        let detail = serde_json::to_string_pretty(&args).unwrap_or_default();
        ask_permission(ctx, parent, name, title, tools::clip(&detail, 4000)).await?;
    }
    let root = own_project_root(ctx);
    let reply = tokio::select! {
        reply = ctx.state.mcp.call(&root, &tool, &args) => reply?,
        _ = ctx.cancel.cancelled() => bail!("interrompu"),
    };
    let images = crate::images::keep(&ctx.state.data_dir, &ctx.session_id, &reply.pictures);
    Ok(ToolOutput { text: reply.text, handoff: None, images })
}

fn write_plan(ctx: &Ctx, policy: PlanPolicy, args: &Value) -> Result<ToolOutput> {
    let items: Vec<TodoItem> =
        serde_json::from_value(args["todos"].clone()).map_err(|e| anyhow!("liste de tâches invalide : {e}"))?;
    ctx.state.store.set_plan(&ctx.session_id, &items)?;
    ctx.emit(None, AgentEvent::Plan { items: items.clone() });
    let n = items.len();
    if crate::orchestrator::should_take_over(ctx, policy, &items) {
        let text = format!("Plan enregistré ({n} étapes). Willy va exécuter chaque étape avec un sous-agent.");
        return Ok(ToolOutput { text, handoff: Some(items), images: vec![] });
    }
    Ok(format!("Plan mis à jour ({n} tâches).").into())
}

async fn run_parsed(ctx: &Ctx, parent: Option<&str>, call: &ToolCall, args: Value, sub_slot: Option<u32>) -> Result<String> {
    match call.name.as_str() {
        "search_docs" => {
            let query = args["query"].as_str().ok_or_else(|| anyhow!("argument manquant : query"))?;
            let limit = args["limit"].as_u64().unwrap_or(6).clamp(1, 20) as usize;
            let project_id = ctx.state.store.session(&ctx.session_id)?.project_id;
            let search = async {
                let failed = ensure_index(ctx, &project_id).await?;
                let hits =
                    crate::index::search(&ctx.state.store, &ctx.state.http, &ctx.settings, &project_id, query, limit).await?;
                let text = crate::index::format_hits(&hits);
                Ok(match failed {
                    Some(why) => format!("{text}\n\n(recherche par mots seulement, le modèle d'embeddings ne répond pas : {why})"),
                    None => text,
                })
            };
            tokio::select! {
                found = search => found,
                _ = ctx.cancel.cancelled() => bail!("interrompu"),
            }
        }
        "task" => {
            let prompt = args["prompt"].as_str().ok_or_else(|| anyhow!("argument manquant : prompt"))?;
            let first = Message::user(prompt.to_string());
            ctx.state.store.add_message(&ctx.session_id, Some(&call.id), &first)?;
            let mut sub_history = vec![first];
            let research = args["mode"] == "research";
            // Le sous-agent de recherche d'un bot qui a le clavier : de quoi lire, et tous les outils MCP. Peu
            // de serveurs marquent les leurs « lecture seule » : ne garder que ceux-là l'en privait presque
            // tous. Les autres demandent l'autorisation comme ailleurs.
            let specs = if research {
                extended(tools::read_only_specs(), &skills(ctx), mcp_tools(&ctx.state, &ctx.session_id), true)
            } else {
                with_extensions(ctx, tools::specs(false), false)
            };
            let mut sub_ep = ctx.settings.endpoint(RoleName::Subagent);
            sub_ep.slot = sub_slot;
            let report = sub_agent_loop(ctx, &call.id, &mut sub_history, &specs, &sub_ep).await?;
            Ok(if report.trim().is_empty() { "(le sous-agent n'a rien renvoyé)".into() } else { report })
        }
        "skill" => {
            let name = args["name"].as_str().ok_or_else(|| anyhow!("argument manquant : name"))?;
            crate::skills::load(crate::skills::find(&skills(ctx), name)?)
        }
        "tool_search" => {
            let query = args["query"].as_str().unwrap_or_default();
            Ok(crate::mcp::search(&mcp_tools(&ctx.state, &ctx.session_id), query))
        }
        name => {
            let target = args["path"].as_str().map(|p| tools::resolve(&ctx.root, p));
            if let (Some(path), "edit_file" | "write_file") = (&target, name)
                && path.is_file() && !is_known_file(ctx, path) {
                    bail!(
                        "{} existe déjà et tu ne l'as pas lu dans cette session : lis-le avec read_file avant de le modifier",
                        args["path"].as_str().unwrap_or_default()
                    );
                }
            let written = target.as_deref().filter(|_| tools::access(name) == Access::Edit);
            let guard = written.and_then(|path| tools::guarded(&ctx.root, path));
            if guard.is_some() && !acts_alone(ctx) || needs_permission(ctx, name) {
                let (title, detail) = tools::describe(name, &args);
                let call = ctx.state.feed.open_call(&ctx.session_id, parent);
                ask_permission_for(ctx, parent, call, name, title, detail, written).await?;
            }
            match (&target, name) {
                (Some(path), "edit_file" | "write_file") => snapshot(ctx, parent, Some(path)).await,
                (_, "bash") => snapshot(ctx, parent, None).await,
                _ => {}
            }
            let out = tools::execute(name, &args, &ctx.root, &ctx.cancel).await?;
            if let (Some(path), "read_file" | "edit_file" | "write_file") = (&target, name) {
                remember_file(ctx, path);
            }
            // Un cadre modifié à la main par le modèle : le canevas se recharge.
            if let (Some(path), "edit_file" | "write_file") = (&target, name)
                && crate::canvas::is_design_path(&ctx.root, path)
            {
                ctx.state.signal("canvas", &ctx.session_id);
            }
            Ok(out)
        }
    }
}

/// Garde l'état d'avant pour un retour en arrière : celui du fichier que l'agent va écrire, ou
/// celui de tout le dossier (`path` absent) avant une commande. Un échec ne bloque pas l'outil :
/// l'utilisateur est prévenu que ce ne sera pas restaurable.
async fn snapshot(ctx: &Ctx, parent: Option<&str>, path: Option<&std::path::Path>) {
    use crate::checkpoint::{save, save_tree};
    // Rangé sous le dernier message de l'utilisateur : celui qui a lancé le tour, même repris
    // après un redémarrage ou relancé sans nouveau message.
    let (state, id, root, file) = (ctx.state.clone(), ctx.session_id.clone(), ctx.root.clone(), path.map(PathBuf::from));
    // Git parcourt tout le dossier : hors du fil asynchrone.
    let saved = tokio::task::spawn_blocking(move || match (state.store.last_user_id(&id)?, file) {
        (Some(turn), Some(path)) => save(&state.data_dir, &id, turn, &path),
        (Some(turn), None) => save_tree(&state.data_dir, &id, turn, &root),
        (None, _) => Ok(()),
    });
    if let Err(e) = saved.await.unwrap_or_else(|e| Err(e.into())) {
        let what = path.map_or("le dossier".to_string(), |p| p.display().to_string());
        let message = format!("État d'avant non gardé pour {what} ({e:#}) : un retour en arrière ne pourra pas le restaurer.");
        ctx.emit(parent, AgentEvent::Notice { message });
    }
}

pub(super) fn remember_file(ctx: &Ctx, path: &std::path::Path) {
    ctx.state.session(&ctx.session_id, |s| s.known_files.insert(path.to_path_buf()));
}

pub(super) fn is_known_file(ctx: &Ctx, path: &std::path::Path) -> bool {
    ctx.state.session(&ctx.session_id, |s| s.known_files.contains(path))
}

/// Met l'index à jour avant une recherche, sauf si une indexation tourne déjà
/// (on cherche alors dans ce qui est déjà indexé). Renvoie pourquoi les documents n'ont pas pu être
/// comparés par le sens, s'ils ne l'ont pas été.
pub(super) async fn ensure_index(ctx: &Ctx, project_id: &str) -> Result<Option<String>> {
    let Some(_indexing) = ctx.state.start_indexing(project_id) else { return Ok(None) };
    // L'index couvre le dossier du projet, même si la session travaille dans un worktree.
    let root = std::path::PathBuf::from(ctx.state.store.project(project_id)?.path);
    let status = crate::index::sync(&ctx.state.store, &ctx.state.http, &ctx.settings, project_id, &root, &|_| {}).await?;
    Ok(status.embed_error)
}

pub(super) fn needs_permission(ctx: &Ctx, name: &str) -> bool {
    needs_permission_for(ctx, name, tools::access(name))
}

/// Mode d'autorisation de la session (ou celui des réglages). Relu à chaque fois :
/// l'utilisateur peut le changer pendant un tour.
pub(crate) fn permission_mode(ctx: &Ctx) -> String {
    ctx
        .state
        .store
        .session(&ctx.session_id)
        .ok()
        .and_then(|s| s.permission_mode)
        .or_else(|| ctx.state.store.settings().map(|s| s.permission_mode).ok())
        .unwrap_or_else(|| "manual".into())
}

/// Les modes où rien ne se demande.
pub(crate) fn acts_alone(ctx: &Ctx) -> bool {
    matches!(permission_mode(ctx).as_str(), "full" | "yolo")
}

pub(super) fn needs_permission_for(ctx: &Ctx, name: &str, access: Access) -> bool {
    let mode = permission_mode(ctx);
    let ask = !matches!((mode.as_str(), access), (_, Access::Read) | ("full" | "yolo", _) | ("auto", Access::Edit));
    ask && !ctx.state.session(&ctx.session_id, |s| s.always_allowed.contains(name))
}

/// Erreur renvoyée au modèle quand une action n'est pas autorisée.
fn refused(ctx: &Ctx, decision: &Decision) -> anyhow::Error {
    if let Some(by) = &decision.by {
        return match decision.reason.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
            Some(reason) => anyhow!("refused by the supervisor ({by}): {reason}"),
            None => anyhow!("refused by the supervisor ({by})"),
        };
    }
    if ctx.state.interactive {
        anyhow!("l'utilisateur a refusé cette action")
    } else {
        anyhow!(
            "action refusée : Willy tourne sans utilisateur (willy run) et son mode d'autorisation ne permet pas \
             cette action. Fais sans, ou indique dans ton résumé qu'elle reste à faire."
        )
    }
}

/// Demande l'autorisation à l'utilisateur et au superviseur s'il y en a un : le premier qui
/// répond l'emporte. Un refus revient en erreur, avec la raison du superviseur s'il en a donné une.
pub(crate) async fn ask_permission(ctx: &Ctx, parent: Option<&str>, tool: &str, title: String, detail: String) -> Result<()> {
    // Dans un fil, la boucle de Willy ne lance qu'un outil à la fois : c'est lui qui demande.
    let call = ctx.state.feed.open_call(&ctx.session_id, parent);
    ask_permission_for(ctx, parent, call, tool, title, detail, None).await
}

/// L'utilisateur a-t-il répondu « toujours » pour cet outil d'un agent CLI ? Ne vaut jamais pour
/// l'écriture (`written`) d'un fichier gardé (voir `tools::guarded`).
pub(crate) fn always_allowed(ctx: &Ctx, tool: &str, written: Option<&std::path::Path>) -> bool {
    written.and_then(|path| tools::guarded(&ctx.root, path)).is_none()
        && ctx.state.session(&ctx.session_id, |s| s.always_allowed.contains(tool))
}

/// La même, quand on sait quel appel (`call`) la demande : un agent CLI peut en avoir plusieurs en
/// route. `written` : le fichier à modifier, si ce n'est que cela.
pub(crate) async fn ask_permission_for(
    ctx: &Ctx,
    parent: Option<&str>,
    call: Option<String>,
    tool: &str,
    title: String,
    detail: String,
    written: Option<&std::path::Path>,
) -> Result<()> {
    let guard = written.and_then(|path| tools::guarded(&ctx.root, path));
    let title = guard.map_or(title.clone(), |why| format!("{title} ({why})"));
    // Une demande sans détail ne dit pas ce qui changerait.
    let ordinary = written.is_some() && guard.is_none() && !detail.trim().is_empty();
    if !ctx.state.interactive {
        ctx.emit(parent, AgentEvent::Notice { message: format!("Refusé sans utilisateur pour répondre : {title}") });
        return Err(refused(ctx, &Decision::default()));
    }
    let request_id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = oneshot::channel::<Decision>();
    ctx.state.pending.lock().unwrap().insert(request_id.clone(), tx);
    ctx.emit(
        parent,
        AgentEvent::PermissionRequest { request_id: request_id.clone(), call, tool: tool.into(), title: title.clone(), detail, ordinary },
    );
    crate::room::overseer::asked(&ctx.state, &ctx.session_id);
    let asked = std::time::Instant::now();
    let decision = tokio::select! {
        r = rx => r.unwrap_or_else(|_| Decision::default()),
        _ = ctx.cancel.cancelled() => Decision::default(),
    };
    let waited = asked.elapsed().as_millis() as u64;
    ctx.state.session(&ctx.session_id, |s| s.waited_ms += waited);
    ctx.state.pending.lock().unwrap().remove(&request_id);
    if decision.verdict == Verdict::Always {
        ctx.state.session(&ctx.session_id, |s| s.always_allowed.insert(tool.to_string()));
    }
    let allowed = decision.verdict != Verdict::Deny;
    ctx.emit(parent, AgentEvent::PermissionResolved { request_id, allowed });
    if let Some(by) = &decision.by {
        let message = match (allowed, decision.reason.as_deref()) {
            (true, _) => format!("Autorisé par {by} : {title}"),
            (false, Some(r)) if !r.trim().is_empty() => format!("Refusé par {by} : {}", r.trim()),
            (false, _) => format!("Refusé par {by} : {title}"),
        };
        ctx.emit(parent, AgentEvent::Notice { message });
    }
    if allowed { Ok(()) } else { Err(refused(ctx, &decision)) }
}
