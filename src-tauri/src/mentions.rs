//! Ce que l'utilisateur cite dans son message, à n'importe quelle place : « /skill » et « @connecteur ».
//! La zone de saisie les insère au curseur, au milieu d'une phrase comme en tête.


/// Ponctuation collée à la fin d'une citation (« voir /commit. ») : elle n'est pas dans le nom.
const TRAILING: &[char] = &['.', ',', ';', ':', '!', '?', ')', ']', '»', '"', '\'', '…'];

/// Les noms qui suivent `sigil` en début de message ou après un blanc, dans l'ordre et sans doublon.
pub fn cited(text: &str, sigil: char) -> Vec<&str> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let Some(name) = word.strip_prefix(sigil).map(|w| w.trim_end_matches(TRAILING)) else { continue };
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// Contexte joint au message qui cite des connecteurs MCP utilisables dans ce projet avec « @ »
/// (envoyé au modèle, pas affiché). Rien si aucun mot en « @ » n'est un connecteur.
pub fn mcp_context(home: &crate::mcp::Home, text: &str) -> Option<String> {
    let words = cited(text, '@');
    if words.is_empty() {
        return None;
    }
    let (servers, _) = home.runnable();
    let names: Vec<&str> = words.into_iter().filter(|w| servers.iter().any(|s| s.name == *w)).collect();
    mcp_note(&names)
}

/// La consigne pour ces connecteurs, déjà reconnus.
pub(crate) fn mcp_note(servers: &[&str]) -> Option<String> {
    if servers.is_empty() {
        return None;
    }
    let list = servers.iter().map(|s| format!("@{s} (tools mcp__{}__…)", crate::mcp::sanitize(s))).collect::<Vec<_>>().join(", ");
    Some(format!(
        "[Willy] The user's message below cites the MCP server{} {list}: where they cite one, they want you to use \
         its tools for that part of the request. If those tools are not in your list, find them with tool_search \
         and the server's name.",
        if servers.len() > 1 { "s" } else { "" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cited_anywhere_after_a_blank() {
        assert_eq!(cited("/commit le correctif", '/'), ["commit"]);
        assert_eq!(cited("relis puis /commit, et /notes.\n/commit encore", '/'), ["commit", "notes"]);
        // Collé à un mot, ce n'est pas une citation : un chemin, une adresse.
        assert!(cited("voir src/commit", '/').is_empty());
        assert!(cited("écris à a@figma.com", '@').is_empty());
        assert!(cited("un / seul et un @ seul", '/').is_empty() && cited("un @ seul", '@').is_empty());
        assert_eq!(cited("avec @figma (et @notion)", '@'), ["figma", "notion"]);
    }

    #[test]
    fn mcp_note_names_the_tools() {
        assert!(mcp_note(&[]).is_none());
        let note = mcp_note(&["figma", "my.server"]).unwrap();
        assert!(note.contains("servers @figma (tools mcp__figma__…), @my.server (tools mcp__my_server__…)"), "{note}");
        assert!(mcp_context(&crate::mcp::Home { root: "/nulle/part".into(), trust: Default::default() }, "sans citation").is_none());
    }
}
