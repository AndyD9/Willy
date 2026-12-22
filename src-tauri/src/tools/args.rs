//! Arguments d'outils : réparation du JSON des petits modèles et validation par rapport au schéma.

use super::*;

/// Lit des arguments JSON tels que les petits modèles les écrivent : bloc de code autour,
/// guillemets simples, virgules en trop, retours à la ligne non échappés, True/False/None,
/// accolades non fermées.
pub fn parse_args(raw: &str) -> Result<Value> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(json!({}));
    }
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        // Certains modèles encodent les arguments deux fois.
        if let Value::String(inner) = &v
            && let Ok(v2) = serde_json::from_str::<Value>(inner)
        {
            return Ok(v2);
        }
        return Ok(v);
    }
    let fixed = repair_json(raw);
    serde_json::from_str(&fixed).map_err(|e| anyhow!("arguments JSON invalides ({e}) : {}", clip(raw, 400)))
}

/// Les fichiers qu'un appel d'outil réussi a changés, d'après ses arguments : `delete_file` et `move_file`
/// viennent des agents en CLI.
pub fn written_paths(name: &str, args: &Value) -> Vec<String> {
    let fields: &[&str] = match name {
        "write_file" | "edit_file" | "delete_file" => &["path"],
        "move_file" => &["path", "to"],
        _ => &[],
    };
    fields.iter().filter_map(|f| args[*f].as_str().map(String::from)).collect()
}

pub(super) fn repair_json(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("```") {
        s = rest.trim_start_matches(|c: char| c.is_alphanumeric()).trim();
        s = s.strip_suffix("```").unwrap_or(s).trim();
    }
    let mut out = String::with_capacity(s.len() + 8);
    let mut quote: Option<char> = None;
    let mut stack: Vec<char> = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            match c {
                '\\' if i + 1 < chars.len() => {
                    // \' n'est pas un échappement JSON valide.
                    if chars[i + 1] == '\'' {
                        out.push('\'');
                    } else {
                        out.push(c);
                        out.push(chars[i + 1]);
                    }
                    i += 2;
                    continue;
                }
                c if c == q => {
                    out.push('"');
                    quote = None;
                }
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c => out.push(c),
            }
            i += 1;
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                out.push('"');
            }
            '{' => {
                stack.push('}');
                out.push(c);
            }
            '[' => {
                stack.push(']');
                out.push(c);
            }
            '}' | ']' => {
                // Virgule en trop avant la fermeture.
                let trimmed = out.trim_end().len();
                if out[..trimmed].ends_with(',') {
                    out.truncate(trimmed - 1);
                }
                stack.pop();
                out.push(c);
            }
            _ => {
                let word: String = chars[i..].iter().take_while(|c| c.is_alphabetic()).collect();
                let lit = match word.as_str() {
                    "True" => Some("true"),
                    "False" => Some("false"),
                    "None" => Some("null"),
                    _ => None,
                };
                if let Some(l) = lit {
                    out.push_str(l);
                    i += word.chars().count();
                    continue;
                }
                out.push(c);
            }
        }
        i += 1;
    }
    if quote.is_some() {
        out.push('"');
    }
    while let Some(c) = stack.pop() {
        let trimmed = out.trim_end().len();
        if out[..trimmed].ends_with(',') {
            out.truncate(trimmed - 1);
        }
        out.push(c);
    }
    out
}

/// Vérifie les arguments contre le schéma de l'outil et corrige les types évidents
/// ("5" pour un entier, "true" pour un booléen, un nombre pour une chaîne).
pub fn validate_args(name: &str, args: &mut Value) -> Result<()> {
    // Les outils de Code, puis ceux qui n'existent que dans l'Assistant (sa machine, ses objectifs) ou
    // dans un salon. Ceux des serveurs MCP ont leur propre schéma, que leur serveur vérifie.
    let known = specs(true)
        .into_iter()
        .chain(crate::servers::specs())
        .chain(crate::canvas::specs(true))
        .chain(crate::browser::specs())
        .chain(crate::machine::tools::specs())
        .chain(crate::objectives::specs())
        .chain(crate::room::every_spec());
    let Some(spec) = known.into_iter().find(|s| s["function"]["name"] == name) else { return Ok(()) };
    let schema = &spec["function"]["parameters"];
    let Some(obj) = args.as_object_mut() else { bail!("les arguments doivent être un objet JSON") };
    let props = schema["properties"].as_object().cloned().unwrap_or_default();
    let expected = || {
        let required: Vec<&str> = schema["required"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
        props
            .iter()
            .map(|(k, v)| {
                let t = v["type"].as_str().unwrap_or("any");
                if required.contains(&k.as_str()) { format!("{k} ({t}, obligatoire)") } else { format!("{k} ({t})") }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    for req in schema["required"].as_array().into_iter().flatten().filter_map(|v| v.as_str()) {
        if obj.get(req).is_none_or(Value::is_null) {
            bail!("argument manquant : {req}. Arguments de {name} : {}", expected());
        }
    }
    for (k, v) in obj.iter_mut() {
        let Some(t) = props.get(k).and_then(|p| p["type"].as_str()) else { continue };
        let ok = match (t, &*v) {
            ("string", Value::String(_)) | ("integer", Value::Number(_)) | ("boolean", Value::Bool(_)) => true,
            ("array", Value::Array(_)) | ("object", Value::Object(_)) | (_, Value::Null) => true,
            ("string", Value::Number(n)) => {
                *v = Value::String(n.to_string());
                true
            }
            ("integer", Value::String(x)) => match x.trim().parse::<i64>() {
                Ok(n) => {
                    *v = json!(n);
                    true
                }
                Err(_) => false,
            },
            ("boolean", Value::String(x)) => match x.trim().to_lowercase().as_str() {
                "true" | "yes" | "1" => {
                    *v = json!(true);
                    true
                }
                "false" | "no" | "0" => {
                    *v = json!(false);
                    true
                }
                _ => false,
            },
            // Tableau ou objet encodé en chaîne, parfois sans le crochet final.
            ("array" | "object", Value::String(x)) => {
                let parsed = serde_json::from_str::<Value>(x).or_else(|_| serde_json::from_str::<Value>(&repair_json(x)));
                match parsed {
                    Ok(inner) if (t == "array") == inner.is_array() && (t == "object") == inner.is_object() => {
                        *v = inner;
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        if !ok {
            bail!("argument {k} : {t} attendu, reçu {v}. Arguments de {name} : {}", expected());
        }
    }
    Ok(())
}
