use super::*;
use super::search::fts_query;

#[test]
fn chunks_cover_text_with_overlap() {
    let text: String = (0..200).map(|i| format!("Ligne numéro {i} avec un peu de texte.\n")).collect();
    let c = chunk(&text, 500, 100);
    assert!(c.len() > 5);
    assert!(c.iter().all(|x| x.len() <= 700));
    assert!(c[0].contains("Ligne numéro 0 "));
    assert!(c.last().unwrap().contains("Ligne numéro 199 "));
    // chevauchement : la dernière ligne d'un extrait réapparaît au début du suivant
    let last_line = c[0].lines().last().unwrap();
    assert!(c[1].contains(last_line));
}

#[test]
fn query_drops_stopwords() {
    assert_eq!(fts_query("Où est la config de la base ?").unwrap(), "\"où\" OR \"config\" OR \"base\"");
}

#[test]
fn full_text_search_with_fts5() {
    let dir = std::env::temp_dir().join(format!("willy-idx-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::write(dir.join("docs/deploiement.md"), "# Déploiement\nOn déploie le jeudi sur le serveur Hélios.\n").unwrap();
    std::fs::write(dir.join("docs/equipe.txt"), "L'équipe compte cinq personnes.\n").unwrap();
    std::fs::write(dir.join("image.png"), [0u8, 1, 2]).unwrap();
    let store = Store::open(&dir.join("t.db")).unwrap();
    let p = store.add_project(dir.to_str().unwrap()).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let http = reqwest::Client::new();
    let settings = Settings::default();
    let before = crate::clock::now_ms();
    let st = rt.block_on(sync(&store, &http, &settings, &p.id, &dir, &|_| {})).unwrap();
    assert_eq!(st.files, 2, "le PNG n'est pas indexé");
    // Date d'indexation en millisecondes UTC, comme avant.
    assert!(st.indexed_at.is_some_and(|t| (before..=crate::clock::now_ms()).contains(&t)));
    // Accents ignorés : « deploie » trouve « déploie ».
    let hits = rt.block_on(search(&store, &http, &settings, &p.id, "quand deploie-t-on helios", 5)).unwrap();
    assert_eq!(hits[0].path, "docs/deploiement.md");
    // Rien n'a changé : pas de relecture ; un fichier supprimé disparaît de l'index.
    std::fs::remove_file(dir.join("docs/equipe.txt")).unwrap();
    let st = rt.block_on(sync(&store, &http, &settings, &p.id, &dir, &|_| {})).unwrap();
    assert_eq!(st.files, 1);
    std::fs::remove_dir_all(&dir).ok();
}

/// Génère un PDF et un DOCX avec les outils de macOS, puis teste l'extraction,
/// et la recherche par le sens si un serveur d'embeddings répond (test_settings).
#[test]
#[ignore]
fn pdf_docx_and_semantic_search() {
    let dir = std::env::temp_dir().join(format!("willy-idx-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), "Rapport annuel. Le chiffre d'affaires a progressé de 12 % grâce à l'export.\n").unwrap();
    std::fs::write(dir.join("b.txt"), "Procédure : en cas d'incendie, évacuer par l'escalier nord.\n").unwrap();
    let ok = |c: &mut std::process::Command| c.status().map(|s| s.success()).unwrap_or(false);
    assert!(ok(std::process::Command::new("textutil").args(["-convert", "docx", "a.txt", "-output", "rapport.docx"]).current_dir(&dir)));
    let pdf = std::process::Command::new("cupsfilter").arg("b.txt").current_dir(&dir).output().unwrap();
    std::fs::write(dir.join("securite.pdf"), &pdf.stdout).unwrap();
    std::fs::remove_file(dir.join("a.txt")).unwrap();
    std::fs::remove_file(dir.join("b.txt")).unwrap();

    let docx = extract_text(&dir.join("rapport.docx")).unwrap();
    let pdf = extract_text(&dir.join("securite.pdf")).unwrap();
    println!("DOCX: {docx:?}\nPDF: {pdf:?}");
    assert!(docx.contains("chiffre d'affaires"));
    assert!(pdf.contains("escalier nord"));

    let store = Store::open(&dir.join("t.db")).unwrap();
    let p = store.add_project(dir.to_str().unwrap()).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let http = reqwest::Client::new();
    let mut settings = crate::types::test_settings();
    settings.roles.embed.model =
        std::env::var("WILLY_TEST_EMBED_MODEL").unwrap_or_else(|_| settings.roles.main.model.clone());
    let st = rt.block_on(sync(&store, &http, &settings, &p.id, &dir, &|_| {})).unwrap();
    println!("files={} chunks={} embedded={} embed_error={:?}", st.files, st.chunks, st.embedded, st.embed_error);
    if st.embed_error.is_some() {
        // Pas de serveur d'embeddings : l'index reste utilisable par mots-clés.
        let hits = rt.block_on(search(&store, &http, &settings, &p.id, "escalier incendie", 2)).unwrap();
        assert_eq!(hits[0].path, "securite.pdf");
        assert_eq!(hits[0].via, "mots");
        std::fs::remove_dir_all(&dir).ok();
        return;
    }
    assert_eq!(st.embedded, st.chunks);
    // Aucun mot en commun avec le texte : seule la recherche par le sens peut trouver.
    let hits = rt.block_on(search(&store, &http, &settings, &p.id, "fire safety emergency exit", 2)).unwrap();
    for h in &hits {
        println!("{} via {}", h.path, h.via);
    }
    // Le classement dépend de la qualité du modèle d'embeddings (un vrai modèle
    // d'embeddings met securite.pdf en tête) ; ici on vérifie le mécanisme.
    assert!(hits.iter().any(|h| h.path == "securite.pdf" && h.via == "sens"));
    std::fs::remove_dir_all(&dir).ok();
}
