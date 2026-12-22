//! Client MCP (Model Context Protocol) : JSON-RPC sur stdio ou HTTP (« streamable HTTP »).
//!
//! Configuration au format de Claude Code (`mcpServers`), dans `~/.willy/mcp.json` (global)
//! et `.mcp.json` à la racine du projet. Les serveurs sont lancés à la première utilisation,
//! relancés s'ils s'arrêtent ; ceux du projet attendent d'abord l'accord de l'utilisateur, demandé
//! une fois par projet (`Trust`). Leurs outils apparaissent sous le nom `mcp__serveur__outil`.
//! Un serveur distant qui demande une connexion passe par OAuth (`auth.rs`).

use anyhow::{Context as _, Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::oneshot;

mod auth;
mod client;
mod config;
mod manager;
#[cfg(test)]
mod tests;

pub use auth::{AuthRequired, AuthStore};
pub use client::*;
pub use config::*;
pub use manager::*;

const PROTOCOL: &str = "2025-06-18";

/// Au-delà de ce nombre d'outils MCP, la liste est remplacée par `tool_search`.
pub const MAX_DIRECT_TOOLS: usize = 10;

const START_TIMEOUT: Duration = Duration::from_secs(30);

const CALL_TIMEOUT: Duration = Duration::from_secs(300);

const LOG_LINES: usize = 200;

#[derive(Clone, Debug, Serialize)]
pub struct McpTool {
    /// Nom exposé au modèle : mcp__serveur__outil
    pub full_name: String,
    pub server: String,
    pub name: String,
    pub description: String,
    pub schema: Value,
    pub read_only: bool,
    #[serde(skip)]
    key: String,
}

impl McpTool {
    pub fn spec(&self) -> Value {
        json!({ "type": "function", "function": {
            "name": self.full_name,
            "description": format!("[MCP {}] {}", self.server, crate::tools::clip(&self.description, 1000)),
            "parameters": self.schema,
        }})
    }
}

/// État d'un serveur, pour les réglages.
#[derive(Clone, Debug, Serialize)]
pub struct ServerStatus {
    pub name: String,
    pub scope: String,
    pub source: String,
    pub transport: String,
    /// Ce que son lancement fait, à montrer avant de l'autoriser.
    pub runs: String,
    /// "à autoriser" | "arrêté" | "démarrage" | "prêt" | "à connecter" | "secret manquant" | "erreur"
    pub state: String,
    /// Secrets que la configuration désigne et que ce poste n'a pas : à ressaisir.
    pub missing_secrets: Vec<SecretUse>,
    /// Nombre de secrets écrits en clair dans le fichier de configuration.
    pub clear_secrets: usize,
    /// Willy a une connexion OAuth enregistrée pour ce serveur.
    pub signed_in: bool,
    /// Serveur distant : on peut s'y connecter (ou s'en déconnecter) depuis les réglages.
    pub remote: bool,
    pub error: Option<String>,
    pub tools: Vec<String>,
    pub log: Vec<String>,
}

// ---------------- transport ----------------

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// Outils proposés au modèle : tous, ou `tool_search` s'il y en a trop.
pub fn specs_for(tools: &[McpTool]) -> Vec<Value> {
    if tools.is_empty() {
        return Vec::new();
    }
    if tools.len() <= MAX_DIRECT_TOOLS {
        return tools.iter().map(McpTool::spec).collect();
    }
    let mut servers: Vec<&str> = Vec::new();
    for t in tools {
        if !servers.contains(&t.server.as_str()) {
            servers.push(&t.server);
        }
    }
    vec![json!({ "type": "function", "function": {
        "name": "tool_search",
        "description": format!(
            "Find extra tools from the connected MCP servers ({}: {} tools in all). Returns the matching tools with \
             their parameters; then call them directly by their full name (mcp__server__tool).",
            servers.join(", "), tools.len()
        ),
        "parameters": {"type": "object", "properties": {
            "query": {"type": "string", "description": "What you want to do, in a few words"}
        }, "required": ["query"]},
    }})]
}

/// Noms listés quand `tool_search` ne trouve rien : un serveur peut en avoir des centaines.
const SHOWN_WHEN_NO_MATCH: usize = 40;

/// `tool_search` : les outils les plus proches de la requête, avec leur schéma.
pub fn search(tools: &[McpTool], query: &str) -> String {
    let words: Vec<String> = query.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 1).map(String::from).collect();
    let mut scored: Vec<(usize, &McpTool)> = tools
        .iter()
        .map(|t| {
            let hay = format!("{} {} {}", t.server, t.name, t.description).to_lowercase();
            let name = t.name.to_lowercase();
            let score = words
                .iter()
                .map(|w| {
                    if name.contains(w.as_str()) {
                        3
                    } else if hay.contains(w.as_str()) {
                        1
                    } else {
                        0
                    }
                })
                .sum();
            (score, t)
        })
        .filter(|(s, _)| *s > 0)
        .collect();
    scored.sort_by_key(|x| std::cmp::Reverse(x.0));
    if scored.is_empty() {
        let names: Vec<&str> = tools.iter().take(SHOWN_WHEN_NO_MATCH).map(|t| t.full_name.as_str()).collect();
        let more = tools.len().saturating_sub(SHOWN_WHEN_NO_MATCH);
        let more = if more > 0 { format!(" … et {more} autres : essaie d'autres mots") } else { String::new() };
        return format!("Aucun outil ne correspond. Outils disponibles : {}{more}", names.join(", "));
    }
    scored
        .iter()
        .take(5)
        .map(|(_, t)| {
            format!(
                "{}{}\n{}\nParamètres : {}",
                t.full_name,
                if t.read_only { " (lecture seule)" } else { "" },
                crate::tools::clip(&t.description, 600),
                crate::tools::clip(&t.schema.to_string(), 1500)
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}
