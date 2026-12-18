use braint_core::{BuiltinVerb, normalize_tag, parse_shorthand, parse_verb};
use braint_proto::{EntryKind, TaskStatus};

#[test]
fn parses_all_builtin_verbs() {
    let cases = [
        ("idea", BuiltinVerb::Idea, Some(EntryKind::Note)),
        ("task", BuiltinVerb::Task, Some(EntryKind::Task)),
        ("todo", BuiltinVerb::Task, Some(EntryKind::Task)),
        ("note", BuiltinVerb::Note, Some(EntryKind::Note)),
        ("done", BuiltinVerb::Done, None),
        ("cancel", BuiltinVerb::Cancel, None),
        ("status", BuiltinVerb::Status, None),
        ("edit", BuiltinVerb::Edit, None),
        ("tag", BuiltinVerb::Tag, None),
        ("rm", BuiltinVerb::Rm, None),
        ("link", BuiltinVerb::Link, None),
        ("unlink", BuiltinVerb::Unlink, None),
        ("focus", BuiltinVerb::Focus, None),
    ];
    for (verb, expected_builtin, expected_kind) in cases {
        let inv = parse_verb(&format!("{verb} arg1")).unwrap();
        assert_eq!(inv.builtin, Some(expected_builtin));
        assert_eq!(inv.kind, expected_kind);
    }
}

#[test]
fn drops_voxtype_to_do_and_capture_builtins() {
    // "to do" is no longer a built-in verb; `parse_verb` treats "to" as unknown/plugin verb,
    // and `parse_shorthand` defaults it to an `idea`.
    let inv = parse_verb("to do buy milk").unwrap();
    assert_eq!(inv.builtin, None);
    assert_eq!(inv.kind, None);

    let shorthand = parse_shorthand("to do buy milk").unwrap();
    assert_eq!(shorthand.builtin, Some(BuiltinVerb::Idea));
    assert_eq!(shorthand.title, "to do buy milk");

    let cap = parse_verb("capture quick thought").unwrap();
    assert_eq!(cap.builtin, None);
    assert_eq!(cap.kind, None);
}

#[test]
fn drops_for_project_magic_so_english_for_stays_in_title() {
    let inv = parse_verb("task buy gifts for mom").unwrap();
    assert_eq!(inv.kind, Some(EntryKind::Task));
    assert!(inv.projects.is_empty());
    assert_eq!(inv.title, "buy gifts for mom");
}

#[test]
fn multiple_projects_and_principal_tags_parsed() {
    let inv = parse_verb(
        r#"task scope:hobbies project:music-app cat:sound category:apps pin:always when:today due:2026-12-20 repeat:weekdays priority:high status:doing #net "audit firewall rules""#,
    )
    .unwrap();
    assert_eq!(inv.kind, Some(EntryKind::Task));
    assert_eq!(inv.projects, vec!["music-app"]);
    assert_eq!(inv.status, Some(TaskStatus::Doing));
    assert_eq!(inv.title, "audit firewall rules");
    assert_eq!(
        inv.add_tags,
        vec![
            "scope:hobbies",
            "project:music-app",
            "category:sound",
            "category:apps",
            "pin:always",
            "when:today",
            "due:2026-12-20",
            "repeat:weekdays",
            "priority:high",
            "#net",
        ]
    );
}

#[test]
fn plus_and_minus_tag_syntax_for_tag_and_edit() {
    let inv = parse_verb("tag a1b2c3 +urgent -someday +project:braint -when:tomorrow").unwrap();
    assert_eq!(inv.builtin, Some(BuiltinVerb::Tag));
    assert_eq!(inv.positional, vec!["a1b2c3"]);
    assert_eq!(inv.add_tags, vec!["#urgent", "project:braint"]);
    assert_eq!(inv.remove_tags, vec!["#someday", "when:tomorrow"]);

    let edit =
        parse_verb("edit a1b2c3 +energy:low -blocked -- revise architecture\nadd details").unwrap();
    assert_eq!(edit.builtin, Some(BuiltinVerb::Edit));
    assert_eq!(edit.positional, vec!["a1b2c3"]);
    assert_eq!(edit.add_tags, vec!["energy:low"]);
    assert_eq!(edit.remove_tags, vec!["#blocked"]);
    assert_eq!(edit.title, "revise architecture");
    assert_eq!(edit.body, "add details");
}

#[test]
fn quoted_text_is_not_parsed_as_tags_or_separator() {
    let inv = parse_verb(r#"note project:braint "check -- #tag status:done""#).unwrap();
    assert_eq!(inv.kind, Some(EntryKind::Note));
    assert_eq!(inv.projects, vec!["braint"]);
    assert_eq!(inv.status, None);
    assert_eq!(inv.add_tags, vec!["project:braint"]);
    assert_eq!(inv.title, "check -- #tag status:done");
}

#[test]
fn shorthand_defaults_to_idea_and_preserves_explicit_verbs() {
    let idea = parse_shorthand("look into solar battery backup #homelab").unwrap();
    assert_eq!(idea.builtin, Some(BuiltinVerb::Idea));
    assert_eq!(idea.kind, Some(EntryKind::Note));
    assert_eq!(idea.title, "look into solar battery backup");
    assert_eq!(idea.add_tags, vec!["#idea", "#homelab"]);

    let task = parse_shorthand("task when:today write HLC tests").unwrap();
    assert_eq!(task.builtin, Some(BuiltinVerb::Task));
    assert_eq!(task.kind, Some(EntryKind::Task));
    assert_eq!(task.add_tags, vec!["when:today"]);
    assert_eq!(task.title, "write HLC tests");
}

#[test]
fn plugin_verb_yields_none_builtin_and_preserves_positional() {
    let inv = parse_verb("hello #greet world").unwrap();
    assert_eq!(inv.verb, "hello");
    assert_eq!(inv.builtin, None);
    assert_eq!(inv.kind, None);
    assert_eq!(inv.add_tags, vec!["#greet"]);
    assert_eq!(inv.positional, vec!["world"]);
}

#[test]
fn separator_routes_pre_separator_tokens_to_positional() {
    let inv = parse_verb("idea proj-id -- full title after dash").unwrap();
    assert_eq!(inv.kind, Some(EntryKind::Note));
    assert_eq!(inv.positional, vec!["proj-id"]);
    assert_eq!(inv.title, "full title after dash");
    assert_eq!(inv.add_tags, vec!["#idea"]);
}

#[test]
fn normalize_tag_handles_valid_and_malformed_inputs() {
    assert_eq!(normalize_tag("Urgent"), Some("#urgent".into()));
    assert_eq!(normalize_tag("#Net"), Some("#net".into()));
    assert_eq!(
        normalize_tag("Project:Braint"),
        Some("project:braint".into())
    );
    assert_eq!(normalize_tag("cat:Sound"), Some("category:sound".into()));
    assert_eq!(normalize_tag("energy:LOW"), Some("energy:low".into()));
    assert_eq!(normalize_tag(""), None);
    assert_eq!(normalize_tag("#"), None);
    assert_eq!(normalize_tag(":value"), None);
    assert_eq!(normalize_tag("key:"), None);
}

#[test]
fn rejects_unterminated_quote_and_malformed_status() {
    assert!(parse_verb(r#"idea "unclosed"#).is_err());
    assert!(parse_verb("task status:invalid do thing").is_err());
    assert!(parse_verb("   ").is_err());
}
