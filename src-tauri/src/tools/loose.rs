//! Remplacement tolérant pour `edit_file` : indentation et espaces approximatifs, lignes proches.

use super::*;

// ---------------- tolérance pour les petits modèles ----------------

pub(super) enum Loose {
    Done(String),
    Ambiguous(usize),
    NotFound,
}

/// Remplacement qui compare les lignes sans leurs espaces de début et de fin.
/// L'indentation du texte de remplacement est recalée sur celle du fichier.
pub(super) fn loose_replace(text: &str, old: &str, new: &str) -> Loose {
    let want: Vec<&str> = old.lines().map(str::trim).collect();
    let first = want.iter().position(|l| !l.is_empty());
    let last = want.iter().rposition(|l| !l.is_empty());
    let (Some(a), Some(b)) = (first, last) else { return Loose::NotFound };
    let want = &want[a..=b];
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let matches: Vec<usize> = (0..lines.len().saturating_sub(want.len() - 1))
        .filter(|&i| want.iter().enumerate().all(|(k, w)| lines[i + k].trim() == *w))
        .collect();
    match matches.len() {
        0 => return Loose::NotFound,
        1 => {}
        n => return Loose::Ambiguous(n),
    }
    let i = matches[0];
    let indent = |l: &str| l[..l.len() - l.trim_start().len()].to_string();
    // Correspondance indentation du modèle -> indentation du fichier, niveau par niveau.
    let old_lines: Vec<&str> = old.lines().skip(a).take(want.len()).collect();
    let mut map: Vec<(String, String)> = Vec::new();
    for (k, l) in old_lines.iter().enumerate() {
        if l.trim().is_empty() {
            continue;
        }
        let pair = (indent(l), indent(lines[i + k].trim_end_matches(['\n', '\r'])));
        if !map.iter().any(|(m, _)| *m == pair.0) {
            map.push(pair);
        }
    }
    map.sort_by_key(|(m, _)| std::cmp::Reverse(m.len()));
    let ending = if lines[i + want.len() - 1].ends_with('\n') { "\n" } else { "" };
    let mut replacement = String::new();
    let new_lines: Vec<&str> = new.lines().collect();
    for (k, l) in new_lines.iter().enumerate() {
        let fixed = if l.trim().is_empty() {
            l.to_string()
        } else {
            let own = indent(l);
            match map.iter().find(|(m, _)| own.starts_with(m.as_str())) {
                Some((m, f)) => format!("{f}{}", &l[m.len()..]),
                None => l.to_string(),
            }
        };
        replacement.push_str(&fixed);
        if k + 1 < new_lines.len() {
            replacement.push('\n');
        }
    }
    if !new_lines.is_empty() {
        replacement.push_str(ending);
    }
    let mut out = String::with_capacity(text.len() + new.len());
    lines[..i].iter().for_each(|l| out.push_str(l));
    out.push_str(&replacement);
    lines[i + want.len()..].iter().for_each(|l| out.push_str(l));
    Loose::Done(out)
}

/// Similarité de deux lignes (coefficient de Dice sur les bigrammes de caractères).
pub(super) fn similarity(a: &str, b: &str) -> f64 {
    let grams = |s: &str| -> Vec<(char, char)> {
        let c: Vec<char> = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
        c.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let (ga, mut gb) = (grams(a), grams(b));
    if ga.is_empty() || gb.is_empty() {
        return if a.trim() == b.trim() { 1.0 } else { 0.0 };
    }
    let total = ga.len() + gb.len();
    let mut common = 0;
    for g in &ga {
        if let Some(p) = gb.iter().position(|x| x == g) {
            gb.swap_remove(p);
            common += 1;
        }
    }
    2.0 * common as f64 / total as f64
}

/// Les passages du fichier qui ressemblent le plus au début de `old`, avec leurs numéros de ligne.
pub(super) fn closest_lines(text: &str, old: &str) -> String {
    let Some(probe) = old.lines().map(str::trim).find(|l| !l.is_empty()) else { return String::new() };
    let lines: Vec<&str> = text.lines().collect();
    let mut scored: Vec<(f64, usize)> = lines.iter().enumerate().map(|(i, l)| (similarity(probe, l), i)).collect();
    scored.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut out = String::new();
    let span = old.lines().count().clamp(1, 6);
    for (score, i) in scored.into_iter().take(2).filter(|(s, _)| *s > 0.3) {
        let _ = writeln!(out, "(ressemblance {:.0} %)", score * 100.0);
        for (k, l) in lines.iter().enumerate().skip(i).take(span) {
            let _ = writeln!(out, "{:>5}\t{}", k + 1, clip(l, 200));
        }
    }
    if out.is_empty() { "(aucune ligne ressemblante)".into() } else { out }
}
