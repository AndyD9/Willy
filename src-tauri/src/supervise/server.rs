//! Le serveur MCP du superviseur (voir `mcp_http.rs`) : un jeton, gardé d'un lancement à l'autre, et les
//! outils `willy_*`. Chaque client garde le nom qu'il a donné en se présentant.

use super::tools;
use crate::mcp_http::Desk;
use crate::state::AppState;
use anyhow::Result;
use serde_json::Value;
use std::sync::Arc;

pub struct Supervisor;

impl Desk for Supervisor {
    type Caller = ();
    const INSTRUCTIONS: &'static str = "Willy runs a local LLM as a coding agent. Use these tools to delegate work to it and supervise \
it: start a session with willy_start, follow it with willy_wait, correct it with willy_send, answer its permission \
requests with willy_permission (give a reason when you deny), and check the result with willy_changes. Give short, \
precise tasks one at a time. Do not do the work yourself: have the model do it, then verify.";

    fn caller(state: &AppState, token: &str) -> Option<()> {
        super::token(state).is_ok_and(|known| crate::secrets::same(token, &known)).then_some(())
    }

    fn opened(state: &AppState, client: &str) -> Option<String> {
        Some(state.supervise.add_client(client))
    }

    fn tools(_: &AppState, _: &()) -> Value {
        tools::list()
    }

    async fn call(state: &Arc<AppState>, _: (), session: Option<&str>, tool: &str, args: &Value) -> Result<String> {
        let client = state.supervise.client_name(session);
        tools::call(state, &client, tool, args).await
    }
}
