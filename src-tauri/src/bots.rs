//! Les bots : des voix nommées, reliées chacune à une IA, qui prennent part aux mêmes conversations.
//! L'utilisateur choisit l'IA de chacun, d'où qu'elle vienne : un modèle d'un serveur (chez lui ou en
//! ligne), ou un agent CLI sur son abonnement. Aucun nom n'en suppose une. Voir docs/PLAN-bots.md.
//!
//! Ici : ce qu'est un bot et les préréglages. Qui est dans une session est dans `store.rs` (table
//! `session_bots`) ; qui répond à un message est décidé par `runner.rs`.

use crate::types::{ExternalAgent, Role, Settings};
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// Préréglage qui mène les nouvelles sessions tant que l'utilisateur n'en choisit pas un autre ; il
/// signe les réponses du modèle local enregistrées avant les bots.
pub const ZABRICO: &str = "zabrico";
/// Préréglage qui signe celles de Claude Code enregistrées avant les bots.
pub const LEZA: &str = "leza";
/// Willy lui-même, par le modèle de l'agent principal : l'Assistant, et `willy run` quand tous les
/// bots passent par un agent CLI. Il n'est pas dans les réglages.
pub const WILLY: &str = "willy";

static WILLY_BOT: LazyLock<Bot> = LazyLock::new(|| Bot {
    id: WILLY.into(),
    name: "Willy".into(),
    color: "yellow".into(),
    icon: "bot".into(),
    card: String::new(),
    engine: Engine::Model(Role::default()),
    retired: false,
});

/// L'IA d'un bot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Engine {
    /// Un modèle, par la boucle de Willy. Sans modèle choisi, c'est celui du rôle principal.
    Model(Role),
    /// Un agent CLI des réglages (`Settings::agents`) avec lequel Willy converse dans le fil.
    Cli {
        agent: String,
        /// Modèle demandé au CLI ; vide = le sien.
        #[serde(default)]
        model: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bot {
    pub id: String,
    pub name: String,
    /// Couleur et pictogramme, par leur nom dans l'interface (`src/bots.ts`).
    pub color: String,
    pub icon: String,
    /// Sa fiche : ce qu'il sait faire et comment il travaille, écrit pour lui.
    pub card: String,
    pub engine: Engine,
    /// Retiré par l'utilisateur : il ne répond plus, mais ses réponses passées gardent son nom.
    #[serde(default)]
    pub retired: bool,
}

impl Bot {
    /// L'agent CLI qui le fait parler, s'il ne passe pas par la boucle de Willy.
    pub fn cli(&self) -> Option<&str> {
        match &self.engine {
            Engine::Cli { agent, .. } => Some(agent),
            Engine::Model(_) => None,
        }
    }

    /// Le modèle que l'utilisateur impose à son agent CLI ; None = celui de l'agent.
    pub fn cli_model(&self) -> Option<&str> {
        match &self.engine {
            Engine::Cli { model, .. } => Some(model.trim()).filter(|m| !m.is_empty()),
            Engine::Model(_) => None,
        }
    }

    /// Sa fiche, telle qu'elle lui est donnée avec ses consignes ; None si elle est vide.
    pub fn card_note(&self) -> Option<String> {
        let card = self.card.trim();
        (!card.is_empty()).then(|| format!("Your role, as the user wrote it: {card}"))
    }

    /// Ce qu'un agent CLI, qui a ses propres consignes, doit savoir pour parler en tant que ce bot.
    pub fn introduction(&self) -> String {
        let who = format!(
            "In this conversation you are {}, one of the bots of Willy, an app where several of them can talk with the \
             same user. Lines starting with [Willy] come from the app, not from the user.",
            self.name
        );
        std::iter::once(who).chain(self.card_note()).collect::<Vec<_>>().join("\n\n")
    }

    /// Un bot pour un agent CLI qui n'en a pas : il garde l'id et le nom de l'agent.
    pub fn for_agent(agent: &ExternalAgent) -> Bot {
        Bot {
            id: agent.id.clone(),
            name: agent.name.clone(),
            color: "gray".into(),
            icon: "bot".into(),
            card: String::new(),
            engine: Engine::Cli { agent: agent.id.clone(), model: String::new() },
            retired: false,
        }
    }
}

/// Les bots fournis avec Willy : un point de départ, tout s'y change.
pub fn presets() -> Vec<Bot> {
    vec![
        Bot {
            id: ZABRICO.into(),
            name: "Zabrico".into(),
            color: "yellow".into(),
            icon: "apricot".into(),
            card: "Tu fais les tâches courantes, vite et simplement. Quand une question te dépasse, tu le dis.".into(),
            engine: Engine::Model(Role::default()),
            retired: false,
        },
        Bot {
            id: LEZA.into(),
            name: "Léza".into(),
            color: "coral".into(),
            icon: "gecko".into(),
            card: "Tu écris et corriges le code. Tu lis avant de modifier, tu fais le changement le plus petit qui \
                   règle le problème, et tu le vérifies avec les tests."
                .into(),
            engine: Engine::Cli { agent: "claude".into(), model: String::new() },
            retired: false,
        },
        Bot {
            id: "pelikan".into(),
            name: "Pélikan".into(),
            color: "blue".into(),
            icon: "pelican".into(),
            card: "Tu relis ce que les autres ont fait et tu cherches ce qui manque : cas oubliés, erreurs, tests absents. \
                   Tu cites le fichier et la ligne."
                .into(),
            engine: Engine::Cli { agent: "codex".into(), model: String::new() },
            retired: false,
        },
        Bot {
            id: "zandoli".into(),
            name: "Zandoli".into(),
            color: "green".into(),
            icon: "anole".into(),
            card: "Tu donnes un avis franc et des idées auxquelles les autres n'ont pas pensé. Tu dis ce qui te gêne, et \
                   ce que tu ferais à la place."
                .into(),
            engine: Engine::Model(Role::default()),
            retired: false,
        },
    ]
}

/// Ajoute à `bots` les préréglages qui lui manquent (apparus depuis son enregistrement), sauf ceux
/// dont l'utilisateur a déjà donné le nom à un bot à lui : on ne saurait plus lequel est cité.
pub fn complete(bots: &mut Vec<Bot>) {
    for preset in presets() {
        let name = crate::text::fold(&preset.name);
        let taken = |b: &Bot| b.id == preset.id || (!b.retired && crate::text::fold(b.name.trim()) == name);
        if !bots.iter().any(taken) {
            bots.push(preset);
        }
    }
}

/// L'id du bot derrière un agent CLI, d'après l'id de l'agent : c'est lui qui signe les messages
/// enregistrés avant les bots, qui ne portent que l'agent.
pub fn of_agent(agent: &str) -> &str {
    if agent == "claude" { LEZA } else { agent }
}

impl Settings {
    pub fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.iter().find(|b| b.id == id).or_else(|| (id == WILLY).then(|| &*WILLY_BOT))
    }

    /// Les bots que l'utilisateur n'a pas retirés.
    pub fn active_bots(&self) -> impl Iterator<Item = &Bot> {
        self.bots.iter().filter(|b| !b.retired)
    }

    /// Le bot qui mène une nouvelle session : celui des réglages, sinon le premier qui est encore là.
    pub fn default_bot(&self) -> &Bot {
        self.active_bots().find(|b| b.id == self.default_bot).or_else(|| self.active_bots().next()).unwrap_or(&WILLY_BOT)
    }

    /// Pour un tour que seule la boucle de Willy sait mener (superviseur, `willy run`) : le bot par
    /// défaut s'il a un modèle, sinon le premier qui en a un, sinon Willy.
    pub fn model_bot(&self) -> &Bot {
        std::iter::once(self.default_bot()).chain(self.active_bots()).find(|b| b.cli().is_none()).unwrap_or(&WILLY_BOT)
    }

    pub fn known_bot(&self, id: &str) -> Result<&Bot> {
        self.bot(id).ok_or_else(|| anyhow!("bot inconnu : {id}"))
    }

    /// Nom affiché d'un bot (son id s'il a disparu des réglages).
    pub fn bot_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.bot(id).map_or(id, |b| b.name.as_str())
    }

    /// Le modèle propre à ce bot ; None s'il n'en a pas (il prend celui du rôle principal) ou s'il
    /// passe par un agent CLI.
    pub fn bot_role_mut(&mut self, id: &str) -> Option<&mut Role> {
        self.bots.iter_mut().find(|b| b.id == id).and_then(|b| match &mut b.engine {
            Engine::Model(role) if !role.model.trim().is_empty() => Some(role),
            _ => None,
        })
    }

    /// Les réglages tels qu'une session les voit : ses bots y ont le modèle qu'elle leur a choisi.
    pub fn in_session(mut self, session: &crate::types::Session) -> Settings {
        let main = self.roles.main.clone();
        for (id, chosen) in &session.models {
            let Some(bot) = self.bots.iter_mut().find(|b| &b.id == id) else { continue };
            match &mut bot.engine {
                Engine::Cli { model, .. } => *model = chosen.model.clone(),
                Engine::Model(role) if (role.server.as_str(), role.model.as_str()) != (chosen.server.as_str(), chosen.model.as_str()) => {
                    // Ses réglages de réflexion et de température restent, ceux de l'agent principal s'il le suivait.
                    let base = if role.model.trim().is_empty() { main.clone() } else { role.clone() };
                    // Ce que Willy savait de l'ancien modèle ne dit rien de celui-ci : il le relit au tour.
                    *role = Role {
                        server: chosen.server.clone(),
                        model: chosen.model.clone(),
                        context_window: None,
                        vision: None,
                        tools: None,
                        max_output: None,
                        ..base
                    };
                }
                Engine::Model(_) => {}
            }
        }
        self
    }

    /// Les réglages d'un tour de ce bot : son modèle tient le rôle principal, et toute la boucle
    /// s'en sert sans savoir qu'il y a plusieurs bots. Les autres rôles ne changent pas de serveur.
    pub fn for_bot(mut self, id: &str) -> Settings {
        let main = self.role_target(crate::types::RoleName::Main).0.id;
        let Some(mut role) = self.bot_role_mut(id).map(|r| r.clone()) else { return self };
        let roles = &mut self.roles;
        let others = [&mut roles.subagent, &mut roles.summary, &mut roles.title, &mut roles.embed];
        for r in others.into_iter().chain([&mut role]) {
            // Un serveur vide veut dire « celui du rôle principal » : il va changer de sens.
            if r.server.is_empty() && !r.model.trim().is_empty() {
                r.server = main.clone();
            }
        }
        roles.main = role;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{RoleName, Server};

    #[test]
    fn saved_bots_keep_their_changes_and_gain_the_new_presets() {
        let saved = serde_json::json!({
            "servers": [],
            "bots": [{
                "id": "leza", "name": "Margouillat", "color": "blue", "icon": "gecko", "card": "Relis.",
                "engine": { "kind": "cli", "agent": "claude" },
            }],
        });
        let s = Settings::from_json(saved);
        assert_eq!(s.bots.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["leza", "zabrico", "pelikan", "zandoli"]);
        assert_eq!(s.bot_name("leza"), "Margouillat");
        assert_eq!(s.bot("leza").unwrap().cli(), Some("claude"));
        assert_eq!(s.bot_name("parti"), "parti");
        // Des réglages d'avant les bots les reçoivent tous, et se relisent tels quels.
        let before = Settings::from_json(serde_json::json!({ "servers": [] }));
        assert_eq!(before.bots, presets());
        assert_eq!(Settings::from_json(serde_json::to_value(&before).unwrap()).bots, presets());
    }

    #[test]
    fn a_session_gives_its_bots_their_model() {
        let mut s = Settings::default();
        s.roles.main = Role { model: "local".into(), thinking: "on".into(), context_window: Some(8192), ..Role::default() };
        let mut session = crate::types::Session::default();
        let pick = |server: &str, model: &str| crate::types::SessionModel { server: server.into(), model: model.into() };
        session.models.insert(LEZA.into(), pick("", "opus"));
        session.models.insert(ZABRICO.into(), pick("venice", "grand"));
        session.models.insert("parti".into(), pick("", "rien"));
        let seen = s.clone().in_session(&session);
        assert_eq!(seen.bot(LEZA).unwrap().cli_model(), Some("opus"));
        // Zabrico suivait l'agent principal : il en garde la réflexion, pas ce qui a été lu de son modèle.
        let Engine::Model(role) = &seen.bot(ZABRICO).unwrap().engine else { panic!() };
        assert_eq!(
            (role.server.as_str(), role.model.as_str(), role.thinking.as_str(), role.context_window),
            ("venice", "grand", "on", None)
        );
        assert_eq!(seen.roles.main, s.roles.main, "l'agent principal ne change pas");
    }

    /// Le modèle d'un bot prend le rôle principal pour son tour, sans déplacer les autres rôles.
    #[test]
    fn a_turn_runs_on_the_model_of_its_bot() {
        let mut s = Settings::single("openai", "http://localhost:1", "local", 32768);
        s.servers.push(Server { id: "venice".into(), base_url: "https://ailleurs".into(), ..Server::default() });
        s.roles.summary.model = "petit".into();
        s.bots.push(Bot {
            id: "z".into(),
            engine: Engine::Model(Role { server: "venice".into(), model: "grand".into(), ..Role::default() }),
            ..presets().remove(0)
        });
        let turn = s.clone().for_bot("z");
        let main = turn.endpoint(RoleName::Main);
        assert_eq!((main.base_url.as_str(), main.model.as_str()), ("https://ailleurs", "grand"));
        let summary = turn.endpoint(RoleName::Summary);
        assert_eq!((summary.base_url.as_str(), summary.model.as_str()), ("http://localhost:1", "petit"));
        // Sans modèle à lui, un bot prend celui des réglages.
        assert_eq!(s.for_bot(ZABRICO).endpoint(RoleName::Main).model, "local");
    }

    /// Un bot créé par l'utilisateur sous le nom d'un préréglage garde ce nom pour lui seul.
    #[test]
    fn a_preset_does_not_take_a_name_already_used() {
        let mine = Bot { id: "bot-1".into(), name: "zandoli ".into(), ..presets().remove(0) };
        let mut bots = vec![mine];
        complete(&mut bots);
        assert_eq!(bots.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["bot-1", "zabrico", "leza", "pelikan"]);
        bots[0].name = "Anolis".into();
        complete(&mut bots);
        assert_eq!(bots.last().unwrap().id, "zandoli");
    }

    /// Aucun nom n'est lié à une IA : Zabrico peut passer par un CLI, et le bot par défaut se choisit.
    #[test]
    fn any_bot_can_lead_whatever_its_ai() {
        let mut s = Settings::default();
        s.bots.truncate(2);
        assert_eq!((s.default_bot().id.as_str(), s.model_bot().id.as_str()), (ZABRICO, ZABRICO));
        s.bots[0].engine = Engine::Cli { agent: "claude".into(), model: String::new() };
        assert_eq!((s.default_bot().id.as_str(), s.model_bot().id.as_str()), (ZABRICO, WILLY));
        s.bots[1].engine = Engine::Model(Role { model: "grand".into(), ..Role::default() });
        assert_eq!(s.model_bot().id, LEZA);
        s.default_bot = LEZA.into();
        assert_eq!(s.default_bot().id, LEZA);
        // Retiré, il ne mène plus rien ; son nom reste connu, et il ne revient pas à la relecture.
        s.bots[1].retired = true;
        assert_eq!((s.default_bot().id.as_str(), s.bot_name(LEZA)), (ZABRICO, "Léza"));
        let again = Settings::from_json(serde_json::to_value(&s).unwrap());
        assert_eq!(again.bots[..2], s.bots);
        s.bots[0].retired = true;
        assert_eq!(s.default_bot().id, WILLY);
    }

    /// Ce que le serveur annonce pour le modèle d'un bot se range chez ce bot.
    #[test]
    fn what_a_server_says_about_a_bot_stays_with_it() {
        let mut s = Settings::single("openai", "http://localhost:1", "local", 32768);
        s.bots.push(Bot {
            id: "z".into(),
            engine: Engine::Model(Role { model: "grand".into(), ..Role::default() }),
            ..presets().remove(0)
        });
        let mut live = s.clone().for_bot("z");
        live.roles.main.context_window = Some(131072);
        s.take_detected(&live, "z");
        assert_eq!(s.roles.main.context_window, None);
        assert_eq!(s.bot_role_mut("z").unwrap().context_window, Some(131072));
        let mut live = s.clone().for_bot(ZABRICO);
        live.roles.main.context_window = Some(8192);
        s.take_detected(&live, ZABRICO);
        assert_eq!(s.roles.main.context_window, Some(8192));

        // Ce qu'on lit du modèle qu'une session a choisi ne vaut pas pour celui des réglages.
        let mut session = crate::types::Session::default();
        session.models.insert(ZABRICO.into(), crate::types::SessionModel { server: String::new(), model: "autre".into() });
        let mut live = s.clone().in_session(&session).for_bot(ZABRICO);
        live.roles.main.context_window = Some(4096);
        s.take_detected(&live, ZABRICO);
        assert_eq!(s.roles.main.context_window, Some(8192));
    }
}
