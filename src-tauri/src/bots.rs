//! Les bots : des voix nommées, reliées chacune à une IA (un modèle, ou un agent CLI sur
//! l'abonnement de l'utilisateur), qui prennent part aux mêmes conversations. Voir docs/PLAN-bots.md.
//!
//! Ici : ce qu'est un bot et les préréglages. Qui est dans une session est dans `store.rs` (table
//! `session_bots`) ; qui répond à un message est décidé par `runner.rs`.

use crate::types::{ExternalAgent, Role, Settings};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

/// Le bot du modèle local : il mène une session tant qu'on n'en choisit pas un autre, et c'est
/// l'auteur des réponses enregistrées avant les bots.
pub const LOCAL: &str = "zabrico";
/// Le bot de Claude Code.
pub const CLAUDE: &str = "leza";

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
}

impl Bot {
    /// L'agent CLI qui le fait parler, s'il ne passe pas par la boucle de Willy.
    pub fn cli(&self) -> Option<&str> {
        match &self.engine {
            Engine::Cli { agent, .. } => Some(agent),
            Engine::Model(_) => None,
        }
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
        }
    }
}

/// Les bots fournis avec Willy.
pub fn presets() -> Vec<Bot> {
    vec![
        Bot {
            id: LOCAL.into(),
            name: "Zabrico".into(),
            color: "yellow".into(),
            icon: "apricot".into(),
            card: "Tu travailles en local, sur la machine de l'utilisateur : rien ne sort. Tu fais les tâches \
                   courantes, vite et simplement. Quand une question te dépasse, tu le dis."
                .into(),
            engine: Engine::Model(Role::default()),
        },
        Bot {
            id: CLAUDE.into(),
            name: "Léza".into(),
            color: "coral".into(),
            icon: "gecko".into(),
            card: "Tu écris et corriges le code. Tu lis avant de modifier, tu fais le changement le plus petit qui \
                   règle le problème, et tu le vérifies avec les tests."
                .into(),
            engine: Engine::Cli { agent: "claude".into(), model: String::new() },
        },
    ]
}

/// Ajoute à `bots` les préréglages qui lui manquent (apparus depuis son enregistrement).
pub fn complete(bots: &mut Vec<Bot>) {
    for preset in presets() {
        if !bots.iter().any(|b| b.id == preset.id) {
            bots.push(preset);
        }
    }
}

/// L'id du bot derrière un agent CLI, d'après l'id de l'agent : c'est lui qui signe les messages
/// enregistrés avant les bots, qui ne portent que l'agent.
pub fn of_agent(agent: &str) -> &str {
    if agent == "claude" { CLAUDE } else { agent }
}

impl Settings {
    pub fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.iter().find(|b| b.id == id)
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
        assert_eq!(s.bots.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["leza", "zabrico"]);
        assert_eq!(s.bot_name("leza"), "Margouillat");
        assert_eq!(s.bot("leza").unwrap().cli(), Some("claude"));
        assert_eq!(s.bot_name("parti"), "parti");
        // Des réglages d'avant les bots les reçoivent tous, et se relisent tels quels.
        let before = Settings::from_json(serde_json::json!({ "servers": [] }));
        assert_eq!(before.bots, presets());
        assert_eq!(Settings::from_json(serde_json::to_value(&before).unwrap()).bots, presets());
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
        assert_eq!(s.for_bot(LOCAL).endpoint(RoleName::Main).model, "local");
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
        let mut live = s.clone().for_bot(LOCAL);
        live.roles.main.context_window = Some(8192);
        s.take_detected(&live, LOCAL);
        assert_eq!(s.roles.main.context_window, Some(8192));
    }
}
