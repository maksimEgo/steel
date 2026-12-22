use std::sync::Arc;
use steel_template::{Helpers, Memo, Render, Value, inline};

fn compile(expr: &str) -> String {
    Helpers::default()
        .cache("settings.title")
        .fold("logo", |args| match args {
            [name] => Some(format!("<{name}>")),
            _ => None,
        })
        .writer("amount", |args| match args {
            [path] => Some(format!("__steel_writer.grouped({path})")),
            _ => None,
        })
        .list("settings.rows", "String")
        .compile(expr, |_| unreachable!(), str::to_owned)
        .unwrap()
}

#[test]
fn constants_fold_only_for_complete_literal_arguments() {
    let code = compile(r#"{{ logo("a, b") }} {{ logo("b")|safe }} {{ logo(user.name) }}"#);
    assert!(code.contains("&lt;a, b&gt; <b> "));
    assert!(code.contains("logo(user.name)"));
    for expr in [
        r#"logo("x\"y")"#,
        r#"logo("a", "b")"#,
        "logo(other())",
        "logo(name).trim()",
        "other.logo(\"a\")",
    ] {
        assert!(compile(&format!("{{{{ {expr} }}}}")).contains(expr));
    }
}

#[test]
fn dynamic_args_never_enter_the_cache() {
    for expr in [
        "settings.title(viewer.id)",
        "settings.title(\"x\", viewer.id)",
        "settings.title(\"x\".to_owned())",
        "settings.title(\"x\") + extra",
        "settings.title(get_key())",
        "settings.title(\"a\" /* comment */)",
    ] {
        let code = compile(&format!("{{{{ {expr} }}}}"));
        assert!(!code.contains("__STEEL_CACHE"), "{expr}");
        assert!(code.contains(expr));
    }
    let literal = compile(r#"{{ settings.title("public") }}{{ settings.title("public")|safe }}"#);
    assert!(literal.contains("snapshot(steel_revision, 2)"));
}

#[test]
fn writer_follows_variable_names_and_falls_back_for_other_calls() {
    let code = compile("{{ amount(first.total) }}{{ amount(second.count) }}{{ amount(f()) }}");
    assert!(code.contains("__steel_writer.grouped(first.total)"));
    assert!(code.contains("__steel_writer.grouped(second.count)"));
    assert!(code.contains("amount(f())"));
}

#[test]
fn lists_are_opt_in_and_require_static_arguments() {
    let source = r#"{% let rows = settings.rows("links") %}{% for item in settings.rows(user.id) %}{{ item }}{% endfor %}"#;
    let code = compile(source);
    assert_eq!(code.matches("::steel_template::Memo<").count(), 1);
    assert!(code.contains("into_iter(settings.rows(user.id))"));
}

#[test]
fn typed_values_do_not_hold_revisions_and_remain_valid_after_reloads() {
    let cache = Memo::new();
    let first = Arc::new("first");
    let weak = Arc::downgrade(&first);
    let old = cache.get(&first, || vec![1, 2]);
    assert!(Arc::ptr_eq(&old, &cache.get(&first, || panic!())));
    drop(first);
    assert!(weak.upgrade().is_none());
    let next = cache.get(&Arc::new("first"), || vec![3]);
    assert_eq!(*old, vec![1, 2]);
    assert_eq!(*next, vec![3]);
}

#[test]
fn grouped_preserves_sign_and_full_range() {
    for (n, expected) in [
        (0, "0"),
        (-99, "-99"),
        (1000, "1 000"),
        (1234567, "1 234 567"),
        (i64::MAX, "9 223 372 036 854 775 807"),
        (i64::MIN, "-9 223 372 036 854 775 808"),
    ] {
        let mut out = String::new();
        Value(&inline(|w| w.grouped(n)))
            .render::<false>(&mut out)
            .unwrap();
        assert_eq!(out, expected);
    }
}

#[test]
fn registered_methods_require_a_simple_receiver() {
    let code = Helpers::default()
        .method_writer("show", |args| {
            Some(format!("draw(__steel_writer, &{})", args[0]))
        })
        .compile(
            "{{ item.date.show() }} {{ f().show() }} {{ item.show(arg) }}",
            |_| unreachable!(),
            str::to_owned,
        )
        .unwrap();
    assert!(code.contains("draw(__steel_writer, &item.date)"));
    assert!(code.contains("f().show()"));
    assert!(code.contains("item.show(arg)"));
}

#[test]
fn groups_end_at_dynamic_expressions_and_branches() {
    let source = r#"A{{ t("x") }} B {{ t("y")|safe }}{{ name }}{{ t("z") }}{% if show %}{{ t("x") }}{% endif %}"#;
    let mut rules = Helpers::default();
    rules.cache("t");
    let before = rules
        .compile(source, |_| unreachable!(), str::to_owned)
        .unwrap();
    let after = rules
        .group_fragments()
        .compile(source, |_| unreachable!(), str::to_owned)
        .unwrap();
    assert_eq!(before.matches("__steel_slots.append").count(), 4);
    assert_eq!(after.matches("__steel_slots.append").count(), 3);
    assert!(after.contains("Value(&(name))"));
}

#[test]
fn decimal_arguments_only_extend_writer_selection() {
    assert!(compile("{{ amount(99) }}").contains("__steel_writer.grouped(99)"));
    for arg in ["-1", "1u64", "1_000", "0xff", "3.14", "1 + 2"] {
        let code = compile(&format!("{{{{ amount({arg}) }}}}"));
        assert!(!code.contains("__steel_writer.grouped"));
    }
    assert!(!compile("{{ settings.title(99) }}").contains("snapshot("));
}

#[test]
fn inferred_regions_stop_at_per_request_dependencies() {
    let mut rules = Helpers::default();
    rules.cache_condition("enabled").cache("label");
    let compile = |s| {
        rules
            .compile(s, |_| Ok("{{ visitor }}".to_owned()), str::to_owned)
            .unwrap()
    };
    let code = compile(
        r#"{% if enabled("a") %}A{% else %}B{% endif %} - {% if !enabled("b") && enabled("c") %}C{% endif %}"#,
    );
    assert_eq!(code.matches("__steel_slots.append").count(), 1);
    for s in [
        r#"{% if enabled("a") %}x{% else %}{{ visitor }}{% endif %}"#,
        r#"{% if enabled("a") %}{% include "name" %}{% endif %}"#,
        r#"{% if enabled("a") %}{% if member %}x{% endif %}{% endif %}"#,
        r#"{% if enabled("a") %}a{% else if member %}b{% endif %}"#,
        r#"{% if enabled(user) %}x{% endif %}"#,
        r#"{% if enabled("a") %}{{ label(user) }}{% endif %}"#,
        r#"{% if enabled("a") && member %}x{% endif %}"#,
    ] {
        assert!(!compile(s).contains("__steel_slots"), "{s}");
    }
}

#[test]
fn generated_layout_checks_the_shape_once_for_repeated_values() {
    let code =
        compile(r#"{{ settings.title("a") }}{{ settings.title("b") }}{{ settings.title("a") }}"#);
    assert_eq!(code.matches(".fixed::<2>()").count(), 1);
    assert_eq!(code.matches("__steel_slots.append(0,").count(), 2);
    assert_eq!(code.matches("__steel_slots.append(1,").count(), 1);
}

#[test]
fn specialization_prunes_includes_in_layout_and_child_before_loading() {
    let code = Helpers::default().specialize(" guest ", true).specialize("member",false)
        .compile(r#"{% extends "layout" %}{% block main %}{% if guest %}{% include "card" %}{% else %}{% include "private" %}{% endif %}{% endblock %}"#,
            |name| Ok(match name {
                "layout" => "{% if member %}private{% endif %}{% block main %}{% endblock %}",
                "card" => "{% if member %}private{% else %}public{% endif %}",
                _ => panic!("loaded discarded include {name}"),
            }.into()), |_| panic!("no dynamic expressions")).unwrap();
    assert!(code.contains("public"));
    assert!(!code.contains("private"));
}

#[test]
fn specialization_preserves_loops_bindings_and_unknown_branches() {
    let code=Helpers::default().specialize("guest",true).specialize("hidden",false)
        .compile("{% if guest %}{% let x = 1 %}{% for row in rows %}{% if hidden %}omit{% else %}show{% endif %}{% else %}empty{% endfor %}{% else %}omit{% endif %}{{ x }}{% if guest_extra %}extra{% endif %}", |_|unreachable!(),str::to_owned).unwrap();
    for part in [
        "let x = 1;",
        "show",
        "empty",
        "if guest_extra",
        "__steel_empty",
    ] {
        assert!(code.contains(part), "{code}");
    }
    assert!(!code.contains("omit"));
}

#[test]
fn specialization_keeps_else_if_chains_and_required_patterns() {
    let mut rules = Helpers::default();
    rules
        .specialize("flag", false)
        .specialize("let Some(x) = item", true);
    let code=rules.compile("{% if flag %}a{% else if other %}b{% endif %}{% if let Some(x) = item %}{{ x }}{% endif %}", |_|unreachable!(),str::to_owned).unwrap();
    assert!(code.contains("if flag") && code.contains("else if other"));
    assert!(code.contains("if let Some(x) = item"));
    rules.specialize("let Some(x) = item", false);
    let code = rules
        .compile(
            "{% if let Some(x) = item %}{{ x }}{% endif %}tail",
            |_| unreachable!(),
            str::to_owned,
        )
        .unwrap();
    assert!(!code.contains("item") && code.contains("tail"));
}

#[test]
fn specialization_rejects_broken_discarded_scopes() {
    for template in [
        "{% if hidden %}{% for x in rows %}{% endif %}",
        "{% if hidden %}{% else %}{% else %}{% endif %}",
        "{% if hidden %}{% revision %}{% endif %}{% endrevision %}",
        "{% if hidden %}",
    ] {
        assert!(
            Helpers::default()
                .specialize("hidden", false)
                .compile(template, |_| unreachable!(), str::to_owned)
                .is_err()
        );
    }
}

#[test]
fn variants_respect_escaping_and_leave_misses_untouched() {
    let value = inline(|w| {
        assert!(!w.variant(&[], 0));
        assert!(!w.variant(&["unused"], usize::MAX));
        assert!(w.variant(&["a", "<b>★</b>"], 1));
    });
    let mut out = String::new();
    Value(&value).render::<false>(&mut out).unwrap();
    assert_eq!(out, "&lt;b&gt;★&lt;/b&gt;");
    out.clear();
    Value(&value).render::<true>(&mut out).unwrap();
    assert_eq!(out, "<b>★</b>");
}

#[test]
fn true_let_chains_still_bind_names() {
    let condition = "enabled && let(x, y) = pair";
    let code = Helpers::default()
        .specialize(condition, true)
        .compile(
            "{% if enabled && let(x, y) = pair %}{{ x }}{{ y }}{% endif %}",
            |_| unreachable!(),
            str::to_owned,
        )
        .unwrap();
    assert!(code.contains(condition));
}

#[test]
fn multiline_conditions_and_named_blocks_survive_specialization() {
    let code = steel_template::Helpers::default().specialize("on", true)
        .compile("{% extends \"base\" %}{% block body %}{% if\non %}shown{% endif %}{% endblock body %}{% block hidden %}hidden_content{% endblock %}",
        |_| Ok("{% block body %}{% endblock body %}{% if on %}{% else %}{% block hidden %}{% endblock %}{% endif %}".into()),
        str::to_owned).unwrap();
    assert!(code.contains("shown"));
    assert!(!code.contains("hidden_content"));
}
