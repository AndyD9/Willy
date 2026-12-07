use super::*;

#[test]
fn todos_sent_as_a_truncated_string_without_status_are_accepted() {
    let mut args = json!({"todos": "[{\"content\": \"Un\", \"independent\": true}, {\"content\": \"Deux\"}"});
    validate_args("todo_write", &mut args).unwrap();
    let items: Vec<crate::types::TodoItem> = serde_json::from_value(args["todos"].clone()).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|i| i.status == "pending") && items[0].independent);
    let mut bad = json!({"todos": "{\"content\": \"Un\"}"});
    assert!(validate_args("todo_write", &mut bad).is_err());
}

#[test]
fn loose_edit_fixes_indentation() {
    let text = "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\n";
    let Loose::Done(out) = loose_replace(text, "let x = 1;\nprintln!(\"{x}\");", "let x = 2;\nprintln!(\"{x}\");") else {
        panic!("pas de correspondance")
    };
    assert_eq!(out, "fn main() {\n    let x = 2;\n    println!(\"{x}\");\n}\n");
    assert!(matches!(loose_replace("a\n b\na\n b\n", "a\nb", "c"), Loose::Ambiguous(2)));
    assert!(closest_lines(text, "let y = 1;").contains("2\t    let x = 1;"));
}

#[test]
fn repairs_common_json_mistakes() {
    assert_eq!(parse_args("{'path': 'a.txt',}").unwrap(), json!({"path": "a.txt"}));
    assert_eq!(parse_args("```json\n{\"a\": True, \"b\": None}\n```").unwrap(), json!({"a": true, "b": null}));
    assert_eq!(parse_args("{\"content\": \"l1\nl2\"}").unwrap(), json!({"content": "l1\nl2"}));
    assert_eq!(parse_args("{\"path\": \"a\"").unwrap(), json!({"path": "a"}));
    assert_eq!(parse_args("\"{\\\"path\\\": \\\"a\\\"}\"").unwrap(), json!({"path": "a"}));
    assert_eq!(parse_args("{'s': 'it\\'s'}").unwrap(), json!({"s": "it's"}));
}

#[test]
fn validation_coerces_and_explains() {
    let mut a = json!({"path": "x", "offset": "10", "limit": 5});
    validate_args("read_file", &mut a).unwrap();
    assert_eq!(a["offset"], json!(10));
    let err = validate_args("edit_file", &mut json!({"path": "x"})).unwrap_err().to_string();
    assert!(err.contains("old_string") && err.contains("obligatoire"), "{err}");
    assert!(validate_args("read_file", &mut json!({"path": "x", "offset": "abc"})).is_err());
}
