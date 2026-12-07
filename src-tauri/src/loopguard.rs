//! Détecteur de boucle dans le flux du modèle : les petits modèles se mettent parfois à
//! répéter le même passage sans fin (texte, réflexion ou contenu d'un appel d'outil).
//! Sans garde-fou, la génération continue jusqu'à remplir le contexte.
//!
//! Deux signaux, calculés au fil de l'eau :
//! - mots : sur les derniers n-grammes de mots, la part de ceux déjà vus au moins deux fois
//!   (donc au moins à la troisième copie). Une réécriture unique d'un brouillon ne compte pas.
//! - caractères : la fin du texte est strictement périodique (période courte) sur une
//!   longueur suffisante (« !!!!!… », lignes vides, texte sans espaces comme le chinois…).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// Longueur des n-grammes de mots.
const N: usize = 8;
/// N-grammes examinés à chaque vérification.
const WINDOW: usize = 200;
/// Vérification tous les `EVERY` nouveaux mots.
const EVERY: usize = 16;
/// Signal caractères : longueur de la fin périodique et période maximale (en octets).
const PERIOD_SPAN: usize = 400;
const MAX_PERIOD: usize = 100;
/// Nombre de n-grammes répétés d'affilée qui marque le début de la deuxième copie.
const RUN: usize = 16;

pub struct LoopGuard {
    text: String,
    /// Octet à partir duquel chercher les prochains mots complets.
    scan: usize,
    /// Début (en octets) et empreinte de chaque mot retenu.
    words: Vec<(usize, u64)>,
    /// Empreinte d'un n-gramme -> nombre d'occurrences.
    counts: HashMap<u64, u32>,
    /// Pour chaque n-gramme (indexé par son premier mot) : occurrences avant lui.
    priors: Vec<u32>,
    next_word_check: usize,
    next_char_check: usize,
    /// Part des n-grammes déjà vus deux fois qui déclenche l'alerte.
    share: f64,
    cut: Option<usize>,
}

fn hash<T: Hash + ?Sized>(v: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

impl LoopGuard {
    /// Texte et réflexion : tolère une boucle « presque » identique (un numéro qui change).
    pub fn for_text() -> Self {
        Self::with_share(0.6)
    }

    /// Arguments d'outil (contenu de fichier, code) : le code répète légitimement des
    /// motifs, on n'arrête que sur une répétition quasi exacte.
    pub fn for_code() -> Self {
        Self::with_share(0.9)
    }

    fn with_share(share: f64) -> Self {
        LoopGuard {
            text: String::new(),
            scan: 0,
            words: Vec::new(),
            counts: HashMap::new(),
            priors: Vec::new(),
            next_word_check: WINDOW,
            next_char_check: PERIOD_SPAN,
            share,
            cut: None,
        }
    }

    /// Ajoute un morceau du flux. Renvoie `true` dès qu'une boucle est repérée (et ensuite).
    pub fn push(&mut self, s: &str) -> bool {
        if self.cut.is_some() {
            return true;
        }
        self.text.push_str(s);
        let mut spans = Vec::new();
        let mut start = None;
        let mut consumed = self.scan;
        for (i, c) in self.text[self.scan..].char_indices() {
            let i = i + self.scan;
            if c.is_whitespace() {
                if let Some(s) = start.take() {
                    spans.push((s, i));
                }
                consumed = i + c.len_utf8();
            } else if start.is_none() {
                start = Some(i);
            }
        }
        self.scan = consumed;
        for (s, e) in spans {
            self.add_word(s, e);
            if self.cut.is_some() {
                return true;
            }
        }
        if self.text.len() >= self.next_char_check {
            self.next_char_check = self.text.len() + 64;
            self.check_period();
        }
        self.cut.is_some()
    }

    /// Le texte reçu, coupé juste avant la répétition si une boucle a été repérée.
    pub fn kept(&self) -> &str {
        &self.text[..self.cut.unwrap_or(self.text.len())]
    }

    fn add_word(&mut self, s: usize, e: usize) {
        let norm: String = self.text[s..e].chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
        // Ponctuation seule (tableaux Markdown, puces…) : ne compte pas.
        if norm.is_empty() {
            return;
        }
        self.words.push((s, hash(&norm)));
        if self.words.len() < N {
            return;
        }
        let gram: Vec<u64> = self.words[self.words.len() - N..].iter().map(|w| w.1).collect();
        let c = self.counts.entry(hash(&gram)).or_insert(0);
        self.priors.push(*c);
        *c += 1;
        if self.priors.len() >= self.next_word_check {
            self.next_word_check = self.priors.len() + EVERY;
            let dup = self.priors[self.priors.len() - WINDOW..].iter().filter(|p| **p >= 2).count();
            if dup as f64 >= self.share * WINDOW as f64 {
                self.cut = Some(self.word_cut());
            }
        }
    }

    /// Début de la deuxième copie : premier endroit d'où partent `RUN` n-grammes déjà vus.
    fn word_cut(&self) -> usize {
        let mut run = 0;
        for (i, p) in self.priors.iter().enumerate() {
            run = if *p >= 1 { run + 1 } else { 0 };
            if run == RUN {
                return self.words[i + 1 - RUN].0;
            }
        }
        self.words[self.priors.len() - WINDOW].0
    }

    fn check_period(&mut self) {
        let b = self.text.as_bytes();
        let len = b.len();
        let tail = &b[len - PERIOD_SPAN..];
        let Some(p) = (1..=MAX_PERIOD).find(|&p| (0..PERIOD_SPAN - p).all(|i| tail[i] == tail[i + p])) else {
            return;
        };
        // Remonte au début de la zone périodique et garde une seule période.
        let mut k = len - PERIOD_SPAN;
        while k > 0 && b[k - 1] == b[k - 1 + p] {
            k -= 1;
        }
        let mut cut = (k + p).min(len);
        while !self.text.is_char_boundary(cut) {
            cut -= 1;
        }
        self.cut = Some(cut);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Envoie le texte par petits morceaux, comme un flux de tokens.
    fn stream(guard: &mut LoopGuard, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        chars.chunks(5).any(|c| guard.push(&c.iter().collect::<String>()))
    }

    const PARAGRAPH: &str = "Le réseau d'échange internet permet aux opérateurs de s'interconnecter \
        localement, ce qui réduit la latence et les coûts de transit. Chaque membre installe un \
        routeur dans un point de présence et établit des sessions BGP avec les autres membres. ";

    fn prose() -> String {
        // Texte varié : chaque phrase est différente.
        (0..80).map(|i| format!("Phrase numéro {i} qui parle du sujet {} avec un angle {} différent. ", i * 7, i % 13)).collect()
    }

    #[test]
    fn varied_prose_is_not_a_loop() {
        let mut g = LoopGuard::for_text();
        assert!(!stream(&mut g, &prose()));
        assert_eq!(g.kept().len(), prose().len());
    }

    #[test]
    fn a_draft_rewritten_once_is_not_a_loop() {
        // Le même texte deux fois (brouillon puis version finale) : pas une boucle.
        let two = format!("Brouillon :\n{p}\nVersion finale :\n{p}", p = prose());
        let mut g = LoopGuard::for_text();
        assert!(!stream(&mut g, &two));
    }

    #[test]
    fn repeated_paragraph_is_cut_after_the_first_copy() {
        let intro = "Voici l'article demandé.\n\n";
        let text = format!("{intro}{}", PARAGRAPH.repeat(12));
        let mut g = LoopGuard::for_text();
        assert!(stream(&mut g, &text));
        let kept = g.kept();
        assert!(kept.starts_with(intro));
        // Une copie, plus au plus quelques mots de la deuxième.
        assert!(kept.len() >= intro.len() + PARAGRAPH.len() - 2, "{kept}");
        assert!(kept.len() < intro.len() + PARAGRAPH.len() + 200, "{kept}");
    }

    #[test]
    fn loop_with_a_changing_number_is_caught() {
        let text: String = (1..40).map(|i| format!("Étape {i} : on vérifie la configuration du routeur, puis on relance la session BGP et on regarde les journaux pour voir si tout va bien. ")).collect();
        let mut g = LoopGuard::for_text();
        assert!(stream(&mut g, &text));
    }

    #[test]
    fn short_period_without_words_is_caught() {
        let mut g = LoopGuard::for_text();
        assert!(stream(&mut g, &format!("Bonjour{}", "！".repeat(300))));
        assert_eq!(g.kept(), "Bonjour！");
        let mut g = LoopGuard::for_text();
        assert!(stream(&mut g, &format!("好的{}", "我们继续检查。".repeat(60))));
        assert!(g.kept().starts_with("好的我们继续检查。"));
    }

    #[test]
    fn markdown_table_is_not_a_loop() {
        let mut t = String::from("| Opérateur | IPv4 | IPv6 |\n| --- | --- | --- |\n");
        for i in 0..200 {
            t += &format!("| AS{} | ✅ | ✅ |\n", 64500 + i);
        }
        let mut g = LoopGuard::for_text();
        assert!(!stream(&mut g, &t));
    }

    #[test]
    fn similar_code_blocks_are_not_a_loop_for_code() {
        let css: String = (0..150).map(|i| format!(".card-{i} {{ padding: {}px; color: var(--c{i}); }}\n", i % 8 * 4)).collect();
        let mut g = LoopGuard::for_code();
        assert!(!stream(&mut g, &css));
    }

    #[test]
    fn exact_repetition_in_tool_arguments_is_caught() {
        let body = serde_json::to_string(&PARAGRAPH.repeat(10)).unwrap();
        let mut g = LoopGuard::for_code();
        assert!(stream(&mut g, &format!("{{\"path\":\"article.md\",\"content\":{body}")));
    }
}
