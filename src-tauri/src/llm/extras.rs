//! Les options d'une requête qui ne sont pas dans le format commun : chaque serveur a les siennes, et un
//! serveur strict refuse toute la requête pour une option qu'il ne connaît pas. Willy retient alors
//! laquelle, et s'en passe pour ce modèle.

use super::{Refused, base};
use crate::types::Endpoint;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

/// Celles dont Willy sait se passer.
const OPTIONAL: [&str; 7] =
    ["stream_options", "parallel_tool_calls", "chat_template_kwargs", "venice_parameters", "reasoning_effort", "reasoning", "max_tokens"];

/// Un modèle chez son serveur : adresse et nom.
type Place = (String, String);

static REFUSED: LazyLock<Mutex<HashMap<Place, HashSet<&'static str>>>> = LazyLock::new(Default::default);

fn place(ep: &Endpoint) -> Place {
    (base(&ep.base_url), ep.model.clone())
}

/// Cette adresse est-elle de ce domaine ?
fn at(url: &str, domain: &str) -> bool {
    let host = reqwest::Url::parse(url.trim()).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// Où vérifier une clé sans rien dépenser, chez ceux qui donnent la liste de leurs modèles à tout le monde :
/// une mauvaise clé n'y changerait rien.
pub(super) fn key_check(url: &str) -> Option<&'static str> {
    [("venice.ai", "api_keys/rate_limits"), ("openrouter.ai", "key"), ("refuseless.com", "credits")]
        .into_iter()
        .find_map(|(domain, path)| at(url, domain).then_some(path))
}

/// Demander au modèle de réfléchir ou non, dans les mots de son serveur.
pub(super) fn add(body: &mut Value, ep: &Endpoint) {
    let mut extra = Map::new();
    if at(&ep.base_url, "venice.ai") {
        // Sans cela, Venice ajoute ses propres consignes devant celles de Willy.
        extra.insert("venice_parameters".into(), json!({ "include_venice_system_prompt": false }));
        if ep.thinking == Some(false) {
            extra["venice_parameters"]["disable_thinking"] = json!(true);
        }
    } else if let Some(on) = ep.thinking {
        if at(&ep.base_url, "openrouter.ai") {
            extra.insert("reasoning".into(), json!({ "enabled": on }));
        } else if at(&ep.base_url, "refuseless.com") {
            if !on {
                extra.insert("reasoning_effort".into(), json!("off"));
            }
        } else {
            // llama.cpp (--jinja) et vLLM transmettent ces options au modèle de chat (Qwen, etc.).
            extra.insert("chat_template_kwargs".into(), json!({ "enable_thinking": on }));
        }
    }
    let Some(body) = body.as_object_mut() else { return };
    body.extend(extra);
    if let Some(refused) = REFUSED.lock().unwrap().get(&place(ep)) {
        body.retain(|name, _| !refused.contains(name.as_str()));
    }
}

/// Retire de la requête l'option que le serveur vient de refuser, et s'en souvient. Faux si le refus
/// vient d'autre chose. Un refus de `max_tokens` peut ne tenir qu'à sa valeur : il ne vaut que pour cette
/// requête, sauf si le serveur dit ne pas connaître l'option. Sans elle, rien ne borne une réponse.
pub(super) fn give_up(body: &mut Value, ep: &Endpoint, e: &anyhow::Error) -> bool {
    let Some(refusal) = e.downcast_ref::<Refused>().filter(|r| matches!(r.status, 400 | 422)) else { return false };
    let Some(body) = body.as_object_mut() else { return false };
    let Some(name) = OPTIONAL.into_iter().find(|name| body.contains_key(*name) && refusal.body.contains(name)) else { return false };
    body.remove(name);
    if name != "max_tokens" || unknown_option(&refusal.body) {
        REFUSED.lock().unwrap().entry(place(ep)).or_default().insert(name);
    }
    true
}

/// Le serveur dit-il ne pas connaître l'option, plutôt que refuser sa valeur ?
fn unknown_option(refusal: &str) -> bool {
    let refusal = refusal.to_lowercase();
    ["unsupported parameter", "not supported", "not permitted", "unrecognized", "unknown", "max_completion_tokens"]
        .iter()
        .any(|said| refusal.contains(said))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{complete, try_tools};
    use crate::mock_llm::{MockLlm, Reply};
    use crate::types::{Message, RoleName, Settings};
    use tokio_util::sync::CancellationToken;

    fn body(url: &str, thinking: Option<bool>) -> Value {
        let mut body = json!({ "model": "m" });
        add(&mut body, &Endpoint { base_url: url.into(), model: "m".into(), thinking, ..Default::default() });
        body
    }

    #[test]
    fn each_server_is_asked_in_its_own_words() {
        assert_eq!(
            body("https://api.venice.ai/api/v1", Some(false)),
            json!({ "model": "m", "venice_parameters": { "include_venice_system_prompt": false, "disable_thinking": true } })
        );
        assert_eq!(body("https://api.venice.ai/api/v1", None)["venice_parameters"], json!({ "include_venice_system_prompt": false }));
        assert_eq!(body("https://openrouter.ai/api/v1", Some(false))["reasoning"], json!({ "enabled": false }));
        assert_eq!(body("https://api.refuseless.com/v1", Some(false))["reasoning_effort"], "off");
        assert_eq!(body("http://localhost:8080/v1", Some(true))["chat_template_kwargs"], json!({ "enable_thinking": true }));
        // Un domaine qui se termine pareil n'est pas le même.
        assert!(body("https://fauxvenice.ai/v1", None).get("venice_parameters").is_none());
    }

    #[test]
    fn a_key_is_checked_where_the_list_is_public() {
        assert_eq!(key_check("https://api.venice.ai/api/v1"), Some("api_keys/rate_limits"));
        assert_eq!(key_check("https://openrouter.ai/api/v1"), Some("key"));
        assert_eq!(key_check("http://localhost:8080/v1"), None);
    }

    /// Un serveur strict refuse ce qu'il ne connaît pas : Willy s'en passe, et ne le redemande plus.
    #[tokio::test]
    async fn a_refused_option_is_left_out_from_then_on() {
        let mock = MockLlm::start(|req, _| match ["chat_template_kwargs", "stream_options"].into_iter().find(|o| req.get(*o).is_some()) {
            Some(option) => Reply::refuse(422, &format!("Extra inputs are not permitted: body.{option}")),
            None => Reply::text("ok"),
        })
        .await;
        let ep = Settings::single("openai", &mock.url, "m", 8192).endpoint(RoleName::Title);
        let ep = Endpoint { model: "m".into(), ..ep };
        let ask = || async {
            complete(&reqwest::Client::new(), &ep, &[Message::user("salut".into())], &[], &CancellationToken::new(), |_| {}).await
        };
        assert_eq!(ask().await.unwrap().content, "ok");
        assert_eq!(mock.requests.lock().unwrap().len(), 3);
        assert_eq!(ask().await.unwrap().content, "ok");
        assert_eq!(mock.requests.lock().unwrap().len(), 4, "la seconde fois, plus de refus");
    }

    /// Une limite trop grande pour le modèle n'ôte pas la limite des requêtes suivantes.
    #[test]
    fn a_length_refused_for_its_value_is_asked_again_next_time() {
        let limited = |model: &str, said: &str| {
            let ep = Endpoint { base_url: "http://ici/v1".into(), model: model.into(), ..Default::default() };
            let mut first = json!({ "max_tokens": 32768 });
            let refusal = anyhow::Error::new(Refused { status: 400, body: said.into(), retry_after: None });
            assert!(give_up(&mut first, &ep, &refusal) && first.get("max_tokens").is_none());
            let mut next = json!({ "max_tokens": 2000 });
            add(&mut next, &ep);
            next.get("max_tokens").is_some()
        };
        assert!(limited("petit", "max_tokens is too large: 32768. This model supports at most 4096"));
        assert!(!limited("autre", "Unsupported parameter: 'max_tokens'. Use 'max_completion_tokens' instead."));
    }

    #[tokio::test]
    async fn a_busy_server_is_asked_again_and_a_refusal_is_explained() {
        let mock = MockLlm::start(|_, n| match n {
            0 => Reply { retry_after: Some(0), ..Reply::refuse(429, "Model is busy") },
            1 => Reply::text("me voilà"),
            _ => Reply::refuse(402, "Out of credits"),
        })
        .await;
        let ep = Settings::single("openai", &mock.url, "m", 8192).endpoint(RoleName::Main);
        let ask = || async {
            complete(&reqwest::Client::new(), &ep, &[Message::user("salut".into())], &[], &CancellationToken::new(), |_| {}).await
        };
        assert_eq!(ask().await.unwrap().content, "me voilà");
        let said = ask().await.err().unwrap().to_string();
        assert!(said.contains("crédit épuisé") && said.contains("Out of credits") && !said.contains('{'), "{said}");
    }

    /// Un serveur qui accepte la connexion et ne dit rien : l'arrêt n'attend pas sa réponse.
    #[tokio::test]
    async fn stopping_does_not_wait_for_a_silent_server() {
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", silent.local_addr().unwrap());
        let ep = Settings::single("openai", &url, "m", 8192).endpoint(RoleName::Main);
        let (http, cancel, ask) = (reqwest::Client::new(), CancellationToken::new(), [Message::user("salut".into())]);
        let stop = async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            cancel.cancel();
        };
        let asked = complete(&http, &ep, &ask, &[], &cancel, |_| {});
        let (answer, _) = tokio::time::timeout(std::time::Duration::from_secs(5), async { tokio::join!(asked, stop) }).await.unwrap();
        assert_eq!(answer.err().unwrap().to_string(), "interrompu");
    }

    #[tokio::test]
    async fn the_tools_check_tells_yes_from_no_and_from_a_failure() {
        let server = |mock: &MockLlm| crate::types::Server { provider: "openai".into(), base_url: mock.url.clone(), ..Default::default() };
        let http = reqwest::Client::new();
        let yes = MockLlm::start(|_, _| Reply::call("read_file", json!({ "path": "notes.txt" }))).await;
        assert!(try_tools(&http, &server(&yes), "m").await.unwrap());
        let talks = MockLlm::start(|_, _| Reply::text("Je ne peux pas lire de fichier.")).await;
        assert!(!try_tools(&http, &server(&talks), "m").await.unwrap());
        let refuses = MockLlm::start(|_, _| Reply::refuse(400, "tools are not supported by this model")).await;
        assert!(!try_tools(&http, &server(&refuses), "m").await.unwrap());
        // Une clé refusée ne dit rien du modèle.
        let locked = MockLlm::start(|_, _| Reply::refuse(401, "invalid key")).await;
        assert!(try_tools(&http, &server(&locked), "m").await.is_err());
    }
}
