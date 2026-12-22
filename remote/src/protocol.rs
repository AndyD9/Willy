//! Ce que le téléphone et le Mac se disent, en JSON.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Version des messages de ce fichier. À augmenter quand l'un des deux côtés ne comprendrait plus
/// l'autre ; un champ ou une commande de plus n'y oblige pas.
pub const PROTOCOL: u32 = 1;
/// Plus vieille version de l'autre côté avec laquelle on sait encore parler.
pub const OLDEST: u32 = 1;

/// Le téléphone se présente. `protocol` reste à sa place dans toutes les versions.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// Nom du téléphone, montré sur le Mac.
    pub name: String,
    /// Code du QR code, la première fois.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// Le Mac accepte.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Welcome {
    pub protocol: u32,
    /// Nom du Mac.
    pub name: String,
    /// Version de Willy.
    pub willy: String,
}

/// Pourquoi le Mac coupe la liaison : le code de fermeture, seule chose qu'il dise alors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Ce Mac ne connaît pas ce téléphone (jamais ajouté, ou retiré).
    Unknown,
    /// Code périmé, déjà servi, ou faux.
    BadCode,
    /// Refusé sur le Mac, ou resté sans réponse.
    Declined,
    /// Le téléphone vient d'être retiré.
    Removed,
    PhoneTooOld,
    MacTooOld,
    /// Le téléphone a ouvert une autre liaison.
    Replaced,
    /// Willy se ferme.
    Closing,
    /// Message incompréhensible, ou trop long à venir.
    Malformed,
}

impl Refusal {
    const ALL: [Refusal; 9] = {
        use Refusal::*;
        [Unknown, BadCode, Declined, Removed, PhoneTooOld, MacTooOld, Replaced, Closing, Malformed]
    };

    /// 0 reste la fermeture ordinaire.
    pub fn code(self) -> u32 {
        Self::ALL.iter().position(|r| *r == self).unwrap_or_default() as u32 + 1
    }

    pub fn from_code(code: u64) -> Option<Self> {
        Self::ALL.get(usize::try_from(code).ok()?.checked_sub(1)?).copied()
    }
}

/// Première chose écrite sur un flux par le téléphone, une fois présenté.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Request {
    /// Réponse : `Answer`.
    Run { command: Command },
    /// Une image du fil. Réponse : `Answer`, puis ses octets jusqu'à la fin du flux.
    Image { session_id: String, name: String },
    /// Suivre ce qui se passe. Réponses : des `Update`, tant que dure le flux. Le téléphone peut y
    /// écrire des `Show` pour changer de session ouverte.
    Watch {
        /// Où il en était, pour ne recevoir que la suite.
        from: Option<Position>,
        /// Session à l'écran : la seule dont tout est envoyé.
        show: Option<String>,
    },
}

/// Ce qu'un téléphone peut demander, et rien d'autre : ce qui n'est pas ici n'existe pas pour lui.
/// Ni terminal, ni réglages, ni connecteurs, ni secrets, ni fichiers, ni suppression, ni mode
/// d'autorisation. Le contenu d'une session passe par `Watch`, une image par `Image`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum Command {
    // Voir.
    ListProjects,
    AssistantProject,
    ListSessions {
        project_id: String,
    },
    SessionChanges {
        id: String,
    },
    SessionDiff {
        id: String,
    },
    ObjectivesList,
    MachineStatus,
    /// Le modèle répond-il, et avec quelle autorisation travaille une session neuve. À lire : rien ici
    /// ne se change à distance.
    MacStatus,
    /// Les sessions au travail, les objectifs en cours, et les sessions où il s'est passé quelque
    /// chose depuis `since` (millisecondes depuis 1970). Réponse : une liste de `Recent`.
    Recent {
        since: i64,
    },
    // Agir.
    CreateSession {
        project_id: String,
        isolated: bool,
    },
    /// Du texte seulement : une pièce jointe est un chemin du Mac, lu sans demander.
    SendMessage {
        session_id: String,
        text: String,
        /// Donné par le téléphone. Le même message reçu deux fois ne part qu'une.
        sent_id: String,
    },
    CancelTurn {
        session_id: String,
    },
    /// Oui ou non, pour cette fois : « toujours » ne se donne que sur le Mac. Répond `false` si la
    /// demande n'attendait plus.
    RespondPermission {
        request_id: String,
        allow: bool,
    },
    ObjectiveCreate {
        goal: String,
        #[serde(default)]
        budget_minutes: Option<u32>,
    },
    ObjectiveSetState {
        session_id: String,
        value: ObjectiveState,
    },
    ObjectiveWakeNow {
        session_id: String,
    },
    ObjectiveSeen {
        session_id: String,
    },
    /// Arrête tous les tours et met les objectifs et la machine en pause.
    StopAll,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectiveState {
    Active,
    Paused,
    Done,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Ok(Value),
    Error(String),
}

/// Un bot, tel que le téléphone le montre à côté de ses réponses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BotFace {
    pub id: String,
    pub name: String,
    pub color: String,
    pub icon: String,
}

/// Réponse à `MacStatus`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacStatus {
    /// Modèle de l'agent principal ; vide si aucun n'est choisi.
    pub model: String,
    /// Son serveur répond.
    pub ready: bool,
    /// Mode d'autorisation d'une session neuve : `manual`, `auto` ou `full`.
    pub permission_mode: String,
    /// Tous les bots, ceux mis de côté compris : leurs réponses gardent leur nom.
    pub bots: Vec<BotFace>,
}

/// Une session, vue de l'accueil du téléphone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    /// `Session` dans src/api.ts.
    pub session: Value,
    /// Nom du projet.
    pub project: String,
    pub running: bool,
    /// Dernier outil lancé par le tour en cours.
    pub doing: Option<Doing>,
    /// Comment le dernier tour s'est fini ; rien si c'était avant le lancement de Willy.
    pub outcome: Option<String>,
    /// Erreur qui a arrêté le dernier tour.
    pub error: Option<String>,
    /// La dernière réponse, si rien n'a été écrit après elle. Longue, elle perd son milieu.
    pub said: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Doing {
    pub tool: String,
    /// Ses arguments en JSON, les textes longs coupés : de quoi dire ce qu'il fait, pas l'approuver.
    pub arguments: String,
}

/// Où en est le téléphone : le lancement de Willy qu'il suivait, et le dernier numéro reçu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub launch: String,
    pub seq: u64,
}

/// Change la session à l'écran ; le Mac répond par un `Update::Session`, puis sa suite.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Show {
    pub session: Option<String>,
}

/// Ce que le Mac raconte. Les événements et les sessions ont la forme que lit aussi la fenêtre de
/// Willy (`EventEnvelope` et `SessionData` dans src/api.ts).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Update {
    /// Au début du suivi, et chaque fois que le téléphone a pris trop de retard.
    Here {
        at: Position,
        /// Vrai : la suite de ce qu'il avait arrive. Faux : il relit ce qu'il montre.
        continued: bool,
        /// Sessions où un tour est en cours.
        running: Vec<String>,
        /// Demandes d'accord sans réponse, dans toutes les sessions.
        asks: Vec<Value>,
    },
    /// La session à l'écran, en entier. Ses événements suivants s'y ajoutent.
    Session { id: String, data: Value },
    /// La session demandée n'a pas pu être lue (supprimée, par exemple).
    Unreadable { id: String, message: String },
    /// Des événements, dans l'ordre. `seq` : où en est le téléphone après eux.
    Events { seq: u64, events: Vec<Value> },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parsed(v: Value) -> Result<Command, serde_json::Error> {
        serde_json::from_value(v)
    }

    #[test]
    fn what_is_not_on_the_list_does_not_exist() {
        for name in ["save_settings", "term_open", "delete_session", "set_session_mode", "save_file", "mcp_set_secret", ""] {
            assert!(parsed(json!({"name": name, "id": "s", "session_id": "s", "mode": "yolo"})).is_err(), "{name}");
        }
    }

    #[test]
    fn a_phone_cannot_say_always() {
        assert!(parsed(json!({"name": "respond_permission", "request_id": "r", "decision": "always"})).is_err());
        assert!(parsed(json!({"name": "respond_permission", "request_id": "r", "allow": "always"})).is_err());
        assert!(parsed(json!({"name": "respond_permission", "request_id": "r", "allow": false})).is_ok());
    }

    #[test]
    fn each_refusal_has_its_own_code() {
        for r in Refusal::ALL {
            assert_eq!(Refusal::from_code(r.code().into()), Some(r));
        }
        assert_eq!(Refusal::from_code(0), None);
        assert_eq!(Refusal::from_code(99), None);
    }
}
