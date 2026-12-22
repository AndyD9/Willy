//! Un message de la conversation, tel que le modèle le lit et que la base le garde, et celui que
//! l'utilisateur envoie.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Arguments JSON sous forme de texte (format OpenAI).
    pub arguments: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// Nom de l'outil, pour les messages "tool".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_error: Option<bool>,
    /// Images renvoyées par l'outil, gardées par `images` pour le fil.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// Le modèle reçoit ces images (il sait les lire) : `Some(true)` tant qu'elles lui sont envoyées,
    /// `Some(false)` une fois retirées de ce qu'il voit pour faire de la place. Absent : il n'en
    /// lit que la mention.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<bool>,
    /// Estimation des tokens que ces images coûtent au modèle, à la taille où elles lui partent.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub image_tokens: u32,
    /// Les images à joindre à la requête, chargées juste avant l'envoi (jamais enregistrées).
    #[serde(skip)]
    pub pictures: Vec<crate::images::Encoded>,
    /// Fichiers et dossiers joints par l'utilisateur (affichage).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    /// Contenu des pièces jointes, figé au moment de l'envoi (envoyé au modèle, pas affiché).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Ce message est un résumé des messages précédents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_summary: Option<bool>,
    /// Id du dernier message couvert par le résumé (agent principal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_until: Option<i64>,
    /// Message écrit par le superviseur de ce nom (voir `Session::supervisor`), pas par l'utilisateur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Le bot qui a écrit cette réponse (ou lancé cet outil). Absent des messages de l'utilisateur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
    /// Dans un salon, ce message donne des nouvelles de la session lancée par cette proposition (voir
    /// `room.rs`) : Willy l'a écrit, pas l'utilisateur.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
    /// Id de la ligne en base (non enregistré dans le JSON).
    #[serde(skip)]
    pub db_id: Option<i64>,
}

impl Message {
    pub fn system(content: String) -> Self {
        Self { role: "system".into(), content, ..Default::default() }
    }
    pub fn user(content: String) -> Self {
        Self { role: "user".into(), content, ..Default::default() }
    }
    /// Une réponse du modèle, sans appel d'outil.
    pub fn assistant(content: String) -> Self {
        Self { role: "assistant".into(), content, ..Default::default() }
    }
    pub fn tool_result(id: &str, name: &str, content: String, is_error: bool) -> Self {
        Self {
            role: "tool".into(),
            content,
            tool_call_id: Some(id.into()),
            name: Some(name.into()),
            is_error: Some(is_error),
            ..Default::default()
        }
    }
    /// Message du superviseur, affiché comme tel et marqué pour le modèle.
    pub fn supervisor(content: String, origin: &str) -> Self {
        Self { role: "user".into(), content, origin: Some(origin.into()), ..Default::default() }
    }
    /// Écrit par l'utilisateur, ou par un superviseur à sa place.
    pub fn is_from_user(&self) -> bool {
        self.role == "user" && self.is_summary != Some(true) && self.report.is_none()
    }
    /// Texte réellement envoyé au modèle.
    pub fn wire_content(&self) -> String {
        let content = match &self.origin {
            _ if self.report.is_some() => format!("{REPORT_TAG}\n{}", self.content),
            Some(_) => format!("{SUPERVISOR_TAG} {}", self.content),
            None => self.content.clone(),
        };
        match &self.context {
            Some(ctx) if !ctx.is_empty() => format!("{ctx}\n\n{content}"),
            _ => content,
        }
    }
}

/// En tête des nouvelles d'une session, dans le salon qui l'a lancée.
pub const REPORT_TAG: &str = "[Willy] News of a session started from this room:";

/// Marque des messages du superviseur dans ce que lit le modèle local.
pub const SUPERVISOR_TAG: &str = "[Supervisor]";

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Serialize)]
pub struct StoredMessage {
    /// Id de l'appel `task` pour les messages d'un sous-agent, sinon None.
    pub parent: Option<String>,
    pub message: Message,
}

/// Un message de l'utilisateur à envoyer, ou qui attend la fin du tour en cours.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<String>,
    /// Donné par le client qui l'écrit et l'affiche déjà : il reconnaît son message quand Willy
    /// l'annonce à tous (`UserMessage`), et ne l'affiche pas deux fois.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_id: Option<String>,
}

impl Draft {
    /// Ajoute un message à celui-ci : textes à la suite, pièces jointes sans doublon.
    pub fn append(&mut self, other: Draft) {
        self.text = [self.text.as_str(), &other.text].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
        for a in other.attachments {
            if !self.attachments.contains(&a) {
                self.attachments.push(a);
            }
        }
    }
}

impl<T: Into<String>> From<T> for Draft {
    fn from(text: T) -> Self {
        Draft { text: text.into(), ..Draft::default() }
    }
}
