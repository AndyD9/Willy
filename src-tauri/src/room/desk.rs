//! Les outils du salon pour les bots qui passent par un agent CLI : un serveur MCP (`mcp_http.rs`) sur un
//! port que le système choisit, ouvert quand le premier en a besoin. Chaque bot a son propre jeton dans
//! chaque salon : il dit qui appelle, et où. Le CLI le reçoit dans son environnement (`TOKEN_VAR`), jamais
//! en argument : la ligne de commande d'un programme se lit depuis les autres.

use crate::agent::Ctx;
use crate::mcp_http::Desk;
use crate::state::AppState;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;

/// Nom du serveur chez le CLI.
pub const SERVER: &str = "salon";
pub const TOKEN_VAR: &str = "WILLY_ROOM_TOKEN";

/// Un outil du salon, sous le nom que lui donnent les CLI : le sien chez Willy.
pub fn own_name(cli_name: &str) -> Option<&str> {
    cli_name.strip_prefix("mcp__")?.strip_prefix(SERVER)?.strip_prefix("__")
}

#[derive(Clone, PartialEq)]
pub struct Place {
    room: String,
    bot: String,
}

/// Le serveur et les jetons donnés.
#[derive(Default)]
pub struct Desks {
    port: OnceCell<u16>,
    places: Mutex<HashMap<String, Place>>,
}

impl Desks {
    /// Les jetons de ce salon ne valent plus rien.
    pub fn forget(&self, room: &str) {
        self.places.lock().unwrap().retain(|_, p| p.room != room);
    }

    fn token(&self, place: Place) -> String {
        let mut places = self.places.lock().unwrap();
        if let Some((token, _)) = places.iter().find(|(_, p)| **p == place) {
            return token.clone();
        }
        let token = crate::secrets::token();
        places.insert(token.clone(), place);
        token
    }
}

/// Ce qu'il faut à un CLI pour joindre le serveur.
pub struct Seat {
    pub url: String,
    pub token: String,
}

/// La place du bot du tour. None hors d'un salon.
pub async fn seat(ctx: &Ctx) -> Result<Option<Seat>> {
    if !ctx.in_room() {
        return Ok(None);
    }
    let desks = &ctx.state.desks;
    let port = desks
        .port
        .get_or_try_init(|| async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
            let port = listener.local_addr()?.port();
            tokio::spawn(crate::mcp_http::serve::<RoomDesk>(listener, ctx.state.clone(), CancellationToken::new()));
            anyhow::Ok(port)
        })
        .await?;
    let place = Place { room: ctx.session_id.clone(), bot: ctx.bot.clone() };
    Ok(Some(Seat { url: format!("http://127.0.0.1:{port}/mcp"), token: desks.token(place) }))
}

struct RoomDesk;

impl Desk for RoomDesk {
    type Caller = Place;
    const INSTRUCTIONS: &'static str = "Get work done in this project in separate sessions.";

    fn caller(state: &AppState, token: &str) -> Option<Place> {
        let places = state.desks.places.lock().unwrap();
        places.iter().find(|(known, _)| crate::secrets::same(token, known)).map(|(_, place)| place.clone())
    }

    fn tools(state: &AppState, Place { room, bot }: &Place) -> Value {
        let specs = state.store.session(room).map(|room| super::specs(&room, bot)).unwrap_or_default();
        let tools = specs.into_iter().map(|mut spec| {
            let spec = &mut spec["function"];
            json!({
                "name": spec["name"].take(),
                "description": spec["description"].take(),
                "inputSchema": spec["parameters"].take(),
                "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false},
            })
        });
        tools.collect()
    }

    async fn call(state: &Arc<AppState>, Place { room, bot }: Place, _: Option<&str>, tool: &str, args: &Value) -> Result<String> {
        // Le processus d'un bot peut lui survivre : il n'agit que pendant son tour.
        if !state.session(&room, |s| s.running.is_some() && s.last_bot.as_ref() == Some(&bot)) {
            bail!("it is not your turn");
        }
        super::call(state, &room, &bot, tool, args).await
    }
}
