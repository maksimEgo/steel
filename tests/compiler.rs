use steel_template::{compile, escape};

#[test]
fn entities_and_unicode() {
    let mut out = String::from("prefix:");
    escape(&mut out, "Привет 👋<&>\"'").unwrap();
    assert_eq!(out, "prefix:Привет 👋&lt;&amp;&gt;&quot;&#039;");
}

#[test]
fn invalid_templates_fail_at_build_time() {
    for s in [
        "{% if a %}",
        "{% endif %}",
        "{% for a in b %}{% endif %}",
        "{{ x",
        "{% unknown %}",
        "{% include \"404\" %}",
    ] {
        assert!(
            compile(s, |_| Err("missing".into()), str::to_owned).is_err(),
            "{s}"
        );
    }
}

#[test]
fn recursive_include_is_bounded() {
    let cycle = "{% include \"a\" %}";
    assert!(
        compile(cycle, |_| Ok(cycle.into()), str::to_owned)
            .unwrap_err()
            .contains("depth")
    );
}

#[test]
fn malformed_inheritance_and_foreign_tags_fail() {
    for input in [
        "{% extends \"base\" %}{% block body %}",
        "{% extends \"base\" %}{% block body %}1{% endblock %}{% block body %}2{% endblock %}",
        "{% extends \"base\" %}outside",
        "{% include bare %}",
        "{% for x %}{% endfor %}",
        "{% else %}",
    ] {
        assert!(
            compile(input, |_| Ok(String::new()), str::to_owned).is_err(),
            "{input}"
        );
    }
}

#[test]
fn plain_html_is_emitted_as_a_literal() {
    let html = "<script>if (ready) { alert(\"привет\"); }</script>\n";
    let generated = compile(html, |_| unreachable!(), str::to_owned).unwrap();
    assert!(generated.contains(&format!("out.push_str({html:?});")));
}

#[test]
fn non_displayable_output_errors_propagate() {
    struct Fallible;
    impl std::fmt::Display for Fallible {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            Err(std::fmt::Error)
        }
    }
    assert!(escape(&mut String::new(), &Fallible).is_err());
}

#[test]
fn merges_literal_spans_without_removing_whitespace() {
    let source = "A {# ignored #}B{# ignored #} В {{ value }}!";
    let code = compile(source, |_| unreachable!(), str::to_owned).unwrap();
    assert!(code.contains("out.push_str(\"A B В \");"));
    assert_eq!(code.matches("out.push_str").count(), 1);
    assert!(code.contains("out.push('!');"));
}

#[test]
fn build_rejects_invalid_output_paths() {
    for output in ["", ".", "..", "dir/file.rs", "/tmp/file.rs", "../file.rs"] {
        assert!(
            steel_template::build("templates", "page.html", output)
                .unwrap_err()
                .contains("filename")
        );
    }
}

#[test]
fn constants_respect_escaping_before_cache_selection() {
    let code = steel_template::compile_optimized(
        "{{ icon() }}{{ icon()|safe }}{{ viewer }}",
        |_| unreachable!(),
        str::to_owned,
        |expr| expr == "icon()",
        |expr| (expr == "icon()").then(|| "<svg>&".to_owned()),
    )
    .unwrap();
    assert!(code.contains("out.push_str(\"&lt;svg&gt;&amp;<svg>&\");"));
    assert!(code.contains("Value(&(viewer))"));
    assert!(!code.contains("icon()"));
    assert!(!code.contains("__STEEL_CACHE"));
}

#[test]
fn malformed_for_else_is_rejected() {
    for invalid in [
        "{% for x in rows %}{% else %}{% else %}{% endfor %}",
        "{% for x in rows %}{% else if x %}{% endfor %}",
        "{% for x in rows %}{% else %}{% endif %}",
    ] {
        assert!(compile(invalid, |_| unreachable!(), str::to_owned).is_err());
    }
}

#[test]
fn split_layout_preserves_whitespace_and_unicode() {
    let layout = "<head>{% block title %}Я{% endblock %}</head>\n  <body>✔</body>";
    let (head, body) = steel_template::split_layout(layout, "</head>").unwrap();
    assert!(head.ends_with("</head>"));
    assert_eq!(body, "\n  <body>✔</body>");
    assert_eq!(format!("{head}{body}"), layout);
}

#[test]
fn split_layout_rejects_ambiguous_or_nested_cuts() {
    for layout in [
        "no head",
        "</head></head>",
        "{% if ok %}</head>{% endif %}",
        "{% for n in nums %}</head>{% endfor %}",
        "{% block title %}</head>{% endblock %}",
        "{# </head> #}",
        "{{ \"</head>\" }}",
        "{% endif %}</head>",
    ] {
        assert!(
            steel_template::split_layout(layout, "</head>").is_err(),
            "{layout}"
        );
    }
    assert!(steel_template::split_layout("a", "").is_err());
}

#[test]
fn folds_adjacent_constants_without_crossing_control_flow() {
    let generated = steel_template::compile_optimized(
        "A{{ lit }}{# ignored #}B{{ lit|safe }}C{% if on %}D{{ lit }}E{% endif %}F{{ x }}G",
        |_| unreachable!(),
        str::to_owned,
        |_| false,
        |expr| (expr == "lit").then(|| "<>".into()),
    )
    .unwrap();
    assert!(generated.contains("A&lt;&gt;B<>C"));
    assert!(generated.contains("D&lt;&gt;E"));
    assert!(generated.contains("if on {"));
    assert!(generated.contains("Value(&(x))"));
    assert_eq!(generated.matches("out.push_str").count(), 2);
}

#[test]
fn specialize_loops_after_includes_and_adapter() {
    let build = |source| {
        compile(
            source,
            |_| Ok("{{ loop.index }}".into()),
            |s| s.replace("loop.index", "_index"),
        )
        .unwrap()
    };
    let plain = build("{% for item in rows %}{{ item }}{% endfor %}");
    assert!(!plain.contains("enumerate") && !plain.contains("__steel_empty"));
    let fallback = build("{% for item in rows %}{{ item }}{% else %}none{% endfor %}");
    assert!(fallback.contains("__steel_empty") && !fallback.contains("enumerate"));
    let numbered = build(r#"{% for item in rows %}{% include "row" %}{% endfor %}"#);
    assert!(numbered.contains("enumerate") && !numbered.contains("__steel_empty"));
}

#[test]
fn revision_scope_checks() {
    for s in [
        "{% revision %}",
        "{% endrevision %}",
        "{% revision user %}{% endrevision %}",
        "{% revision %}{% if ok %}{% endrevision %}{% endif %}",
    ] {
        assert!(compile(s, |_| unreachable!(), str::to_owned).is_err());
    }
    assert!(
        steel_template::split_layout("{% revision %}</head>{% endrevision %}", "</head>").is_err()
    );
}

#[test]
fn match_arms_keep_nested_scopes_and_bindings() {
    let code=compile("{% match item %}\n {% when Some(Row with { name, .. }) %}{% if show %}{{ name }}{% endif %}{% when None %}empty{% endmatch %}", |_| unreachable!(),str::to_owned).unwrap();
    assert!(code.contains("match item {"));
    assert!(code.contains("Some(Row { name, .. }) => {"));
    assert!(code.contains("None => {"));
    for template in [
        "{% when Foo %}",
        "{% match x %}{% endmatch %}",
        "{% match x %}{% when _ %}",
    ] {
        assert!(compile(template, |_| unreachable!(), str::to_owned).is_err());
    }
}

#[test]
fn trimming_and_last_item_lookahead() {
    let code=compile("{# heading -#}\n  <ul>{% for x in items %}{{ x }}{% if !loop.last %},{% endif %}{% else %}empty{% endfor %}</ul>", |_| unreachable!(), |expr|expr.replace("loop.last","__steel_last")).unwrap();
    assert!(code.contains("push_str(\"<ul>\")"));
    assert!(code.contains("peekable()"));
    assert!(code.contains("__steel_empty"));
    assert!(code.contains("if !__steel_last"));
}

#[test]
fn inheritance_checks_names_and_accepts_whitespace() {
    let load = |_: &str| Ok("<{% block\tbody %}fallback{% endblock body %}>".to_owned());
    let code = compile(" \n{% extends  \"base\" %}\n{% block  body %}{% if\nok %}yes{% endif %}{% endblock body %}", load, str::to_owned).unwrap();
    assert!(code.contains("if ok {"));
    assert!(code.contains("yes"));
    assert!(!code.contains("fallback"));
    for (source, expected) in [
        (
            "{% extends \"base\" %}\n{% block boddy %}{% endblock %}",
            "unknown block boddy",
        ),
        (
            "{% block body %}\n{% endblock other %}",
            "expected endblock body",
        ),
        (
            "{% extends \"base\" %}\n{% block %}{% endblock %}",
            "block name",
        ),
    ] {
        let err = compile(source, load, str::to_owned).unwrap_err();
        assert!(err.contains("line 2") && err.contains(expected), "{err}");
    }
}

#[test]
fn raw_preserves_template_delimiters_and_resumes_parsing() {
    let css = "@media print{#nav{display:none}} {{ x }} {% if %} #}";
    let source = format!("{{% raw %}}{css}{{%  endraw\n%}}{{# hidden #}}{{{{ value }}}}");
    let code = compile(&source, |_| unreachable!(), str::to_owned).unwrap();
    assert!(code.contains(&format!("out.push_str({css:?})")));
    assert!(code.contains("Value(&(value))"));
    assert!(!code.contains("hidden"));
}

#[test]
fn errors_point_to_original_opening_lines() {
    for (source, line) in [
        ("Я\n{% raw %}{{", 2),
        ("a\n{# multi\nline -#}\n  {{", 4),
        ("{% raw %}\n{% endif %}\n{% endraw %}\n{% unknown %}", 4),
        ("\n{% if\nok %}\n", 2),
        ("\n{% if ok %}\n{% endfor %}", 3),
    ] {
        let err = compile(source, |_| unreachable!(), str::to_owned).unwrap_err();
        assert!(err.contains(&format!("line {line}:")), "{err}");
    }
}

#[test]
fn explicit_revision_cannot_capture_an_enclosing_iteration() {
    let fragment = "\n{% revision %}{{ item }}{% endrevision %}";
    let loop_body = |body: &str| format!("{{% for item in items %}}{body}{{% endfor %}}");
    for source in [
        loop_body(fragment),
        loop_body("{% include \"row\" %}"),
        format!("{{% extends \"base\" %}}{{% block row %}}{fragment}{{% endblock %}}"),
    ] {
        let err = compile(
            &source,
            |name| {
                Ok(match name {
                    "base" => loop_body("{% block row %}{% endblock %}"),
                    "row" => fragment.into(),
                    _ => unreachable!(),
                })
            },
            str::to_owned,
        )
        .unwrap_err();
        assert!(
            err.contains("line 2") && err.contains("revision") && err.contains("loop"),
            "{err}"
        );
    }
    compile(
        "{% revision %}{% for x in xs %}{{ x }}{% endfor %}{% endrevision %}",
        |_| unreachable!(),
        str::to_owned,
    )
    .unwrap();
}

#[test]
fn errors_name_the_file_they_come_from() {
    let load = |name: &str| {
        Ok(match name {
            "base.html" => "\n\n{% block body %}{% endblock %}{% include \"row.html\" %}",
            "bad.html" => "\n\n\n{% unknown %}{% block body %}{% endblock %}",
            _ => "\n{% unknown %}",
        }
        .to_owned())
    };
    for (source, expected) in [
        // A bad tag in the parent, in its include and in the page itself.
        (
            "{% extends \"bad.html\" %}",
            "\"bad.html\": line 4: unsupported",
        ),
        (
            "{% extends \"base.html\" %}",
            "\"base.html\": \"row.html\": line 2: unsupported",
        ),
        (
            "{% extends \"base.html\" %}\n{% block body %}{% unknown %}{% endblock %}",
            "line 2: unsupported",
        ),
        (
            "{% include \"row.html\" %}",
            "\"row.html\": line 2: unsupported",
        ),
    ] {
        let err = compile(source, load, str::to_owned).unwrap_err();
        assert!(err.starts_with(expected), "{err}");
    }
}

#[test]
fn dashes_trim_whitespace_on_their_side() {
    let compiled = |source: &str| compile(source, |_| unreachable!(), str::to_owned).unwrap();
    for (trimmed, plain) in [
        ("a \n {{- x }} b", "a{{ x }} b"),
        ("a {{ x -}} \n b", "a {{ x }}b"),
        ("a {{- -x -}} b", "a{{ -x }}b"),
        (
            "<ul>\n  {%- for x in y -%}\n  <li>\n  {%- endfor -%}\n</ul>",
            "<ul>{% for x in y %}<li>{% endfor %}</ul>",
        ),
        ("a {#- c #} b", "a b"),
        ("a {# c -#} b", "a b"),
        ("a {#-#} b", "a b"),
        (
            "a {%- raw -%} {{- x -}} {%- endraw -%} b",
            "a{% raw %}{{- x -}}{% endraw %}b",
        ),
        // Only a tag trims. Raw text keeps its own whitespace.
        (
            "{% raw %} a {% endraw %}{{- x }}",
            "{% raw %} a {% endraw %}{{ x }}",
        ),
    ] {
        assert_eq!(compiled(trimmed), compiled(plain), "{trimmed}");
    }
    // A space keeps the unary minus.
    assert!(compiled("{{ -x }}").contains("(-x)"));
    // Trimmed newlines still count towards reported lines.
    let source = "a\n\n{{- x -}}\n\n{% unknown %}";
    let err = compile(source, |_| unreachable!(), str::to_owned).unwrap_err();
    assert!(err.starts_with("line 5:"), "{err}");
}

#[test]
fn safe_filter_accepts_spaces() {
    let compiled = |source: &str| compile(source, |_| unreachable!(), str::to_owned).unwrap();
    for source in ["{{ x | safe }}", "{{ x| safe }}", "{{x |\nsafe}}"] {
        assert_eq!(compiled(source), compiled("{{ x|safe }}"), "{source}");
    }
    for expr in ["a || safe", "a | unsafe", "(a | safe)", "safe"] {
        let code = compiled(&format!("{{{{ {expr} }}}}"));
        assert!(
            code.contains(&format!("({expr})).render::<false>")),
            "{code}"
        );
    }
}

#[test]
fn match_requires_a_leading_arm() {
    for body in [
        "text{% when _ %}",
        "{{ x }}{% when _ %}",
        "",
        "{% let a = 1 %}",
    ] {
        let source = format!("\n{{% match x %}}{body}{{% endmatch %}}");
        let err = compile(&source, |_| unreachable!(), str::to_owned).unwrap_err();
        assert!(err.starts_with("line 2: expected a when tag"), "{err}");
    }
    let source = "{% match x %}\n {# note #}\n{% when _ %}a{% endmatch %}";
    assert!(compile(source, |_| unreachable!(), str::to_owned).is_ok());
}
