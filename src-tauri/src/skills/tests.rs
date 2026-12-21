use super::*;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("willy-skills-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_skill(folder: &Path, dir: &str, text: &str) -> PathBuf {
    let d = folder.join(dir);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(FILE), text).unwrap();
    d
}

#[test]
fn front_matter_gives_the_name_and_the_description() {
    let (front, body) = split_front("---\nname: Revue PR\ndescription: \"Relire une PR: sécurité, tests\"\n---\n\n# Titre\nTexte");
    assert_eq!(front["name"], "Revue PR");
    assert_eq!(front["description"], "Relire une PR: sécurité, tests");
    assert_eq!(body.trim(), "# Titre\nTexte");

    // Description repliée sur plusieurs lignes, comme l'écrit YAML avec « > ».
    let (front, body) = split_front("---\nname: a\ndescription: >\n  Première ligne\n  deuxième ligne\nlicense: MIT\n---\nCorps");
    assert_eq!(front["description"], "Première ligne deuxième ligne");
    assert_eq!(front["license"], "MIT");
    assert_eq!(body, "Corps");

    // Sans en-tête, tout est du texte.
    let (front, body) = split_front("# Juste un titre\n");
    assert!(front.is_empty());
    assert_eq!(body, "# Juste un titre\n");
    assert_eq!(slug("  Revue de PR !"), "revue-de-pr");
}

#[test]
fn project_skills_win_over_global_ones_and_load_lists_their_files() {
    let global = temp("global");
    let project = temp("projet");
    write_skill(&global, "commit", "---\nname: commit\ndescription: Version globale\n---\nGlobal");
    write_skill(&global, "notes", "# Prendre des notes\nTexte");
    let dir = write_skill(&project, "commit", "---\nname: commit\ndescription: Version du projet\n---\nSuis `modele.txt`.");
    std::fs::write(dir.join("modele.txt"), "x").unwrap();
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("scripts/check.sh"), "x").unwrap();
    // Un dossier sans SKILL.md n'est pas un skill.
    std::fs::create_dir_all(project.join("vide")).unwrap();

    let skills = list_in(&[("global", global.clone()), ("projet", project.clone())]);
    let names: Vec<(&str, &str, &str)> = skills.iter().map(|s| (s.name.as_str(), s.scope, s.description.as_str())).collect();
    assert_eq!(names, [("commit", "projet", "Version du projet"), ("notes", "global", "Prendre des notes")]);

    let prompt = prompt_section(&skills);
    assert!(prompt.contains("- commit: Version du projet\n- notes: Prendre des notes\n"), "{prompt}");
    assert!(prompt_section(&[]).is_empty() && spec(&[]).is_none());
    assert_eq!(spec(&skills).unwrap()["function"]["parameters"]["properties"]["name"]["enum"], json!(["commit", "notes"]));

    let loaded = load(find(&skills, "Commit").unwrap()).unwrap();
    assert!(loaded.contains(&format!("Skill folder: {}", dir.display())), "{loaded}");
    assert!(loaded.contains("modele.txt, scripts/check.sh"), "{loaded}");
    assert!(loaded.ends_with("Suis `modele.txt`."), "l'en-tête ne part pas au modèle : {loaded}");
    let err = find(&skills, "inconnu").unwrap_err().to_string();
    assert!(err.contains("commit, notes"), "{err}");

    let names = |text: &str| invoked(&skills, text).iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    assert_eq!(names("/commit le correctif"), ["commit"]);
    assert_eq!(names("/commit"), ["commit"]);
    // Au milieu d'une phrase aussi, plusieurs à la fois, dans l'ordre où ils sont cités.
    assert_eq!(names("relis puis /notes et /commit."), ["notes", "commit"]);
    assert!(names("/compact").is_empty() && names("voir src/commit").is_empty());
    let both = invocation_context(&invoked(&skills, "/notes puis /commit")).unwrap();
    assert!(both.contains("cites /notes") && both.contains("cites /commit") && both.contains("Suis `modele.txt`."), "{both}");
    for d in [global, project] {
        std::fs::remove_dir_all(d).ok();
    }
}

#[test]
fn create_then_import_and_refuse_duplicates() {
    let folder = temp("creation");
    let file = create(&folder, "Revue PR", "Relire une PR : \"sécurité\", tests").unwrap();
    assert_eq!(file, folder.join("revue-pr").join(FILE));
    let skills = list_in(&[("global", folder.clone())]);
    assert_eq!(skills[0].name, "revue-pr");
    assert_eq!(skills[0].description, "Relire une PR : \"sécurité\", tests");
    assert!(create(&folder, "revue pr", "x").unwrap_err().to_string().contains("existe déjà"));
    assert!(create(&folder, "sans-description", " ").is_err());

    // Import : le dossier est copié sous le nom du skill, sans ses fichiers cachés.
    let source = temp("source");
    let dir = write_skill(&source, "dossier-quelconque", "---\nname: deploy\ndescription: Déployer\n---\nÉtapes");
    std::fs::write(dir.join("notes.md"), "n").unwrap();
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::write(dir.join(".git/config"), "c").unwrap();
    assert_eq!(import(&folder, &dir.join(FILE)).unwrap(), folder.join("deploy"));
    assert!(list_in(&[("projet", folder.clone())]).iter().any(|s| s.name == "deploy" && s.scope == "projet"));
    assert!(folder.join("deploy/notes.md").is_file() && !folder.join("deploy/.git").exists());
    assert!(import(&folder, &dir).unwrap_err().to_string().contains("existe déjà"));
    assert!(import(&folder, &source).unwrap_err().to_string().contains("pas un skill"));
    for d in [folder, source] {
        std::fs::remove_dir_all(d).ok();
    }
}

#[test]
fn remove_only_deletes_a_listed_skill() {
    let root = temp("racine");
    let dir = write_skill(&project_dir(&root), "a", "---\ndescription: A\n---\nA");
    let other = root.join("src");
    std::fs::create_dir_all(&other).unwrap();
    assert!(remove(Some(&root), &other).is_err());
    assert!(other.is_dir());
    remove(Some(&root), &dir).unwrap();
    assert!(!dir.exists());
    std::fs::remove_dir_all(root).ok();
}
