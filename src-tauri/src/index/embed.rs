//! Embeddings : appel au serveur (API compatible OpenAI) et stockage des vecteurs.

use super::*;

pub(super) fn embeddings_enabled(s: &Settings) -> bool {
    !s.endpoint(crate::types::RoleName::Embed).model.trim().is_empty()
}

fn embed_base(ep: &crate::types::Endpoint) -> String {
    let u = ep.base_url.trim().trim_end_matches('/');
    // Ollama : l'API compatible OpenAI est sous /v1.
    if ep.provider == "ollama" { format!("{u}/v1") } else { u.to_string() }
}

pub(super) async fn embed(http: &reqwest::Client, s: &Settings, inputs: &[String]) -> Result<Vec<Vec<f32>>> {
    let ep = s.endpoint(crate::types::RoleName::Embed);
    let key = ep.api_key.trim();
    let mut req = http
        .post(format!("{}/embeddings", embed_base(&ep)))
        .json(&json!({ "model": ep.model, "input": inputs }));
    if !key.is_empty() {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await?;
    if !resp.status().is_success() {
        let st = resp.status();
        let body = resp.text().await.unwrap_or_default();
        bail!("serveur d'embeddings : {st} {}", body.chars().take(300).collect::<String>());
    }
    let v: Value = resp.json().await?;
    let mut data: Vec<(usize, Vec<f32>)> = v["data"]
        .as_array()
        .ok_or_else(|| anyhow!("réponse d'embeddings inattendue"))?
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let idx = d["index"].as_u64().map(|x| x as usize).unwrap_or(i);
            let vec: Vec<f32> =
                d["embedding"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect()).unwrap_or_default();
            (idx, normalize(vec))
        })
        .collect();
    data.sort_by_key(|d| d.0);
    if data.len() != inputs.len() {
        bail!("le serveur d'embeddings a renvoyé {} vecteurs pour {} textes", data.len(), inputs.len());
    }
    Ok(data.into_iter().map(|d| d.1).collect())
}

fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        v.iter_mut().for_each(|x| *x /= n);
    }
    v
}

pub(super) fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub(super) fn from_blob(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}
