use steel_template_derive::Template;

#[derive(Template)]
#[template(dir = "tests/templates", path = "list.html")]
struct List<'a, T>
where
    T: std::fmt::Display,
{
    title: &'a str,
    items: Vec<T>,
}

#[test]
fn file_with_layout_and_includes() {
    let mut page = List {
        title: "A&B",
        items: vec!["<1>", "two"],
    };
    assert_eq!(
        page.render().unwrap(),
        "<main>A&amp;B:<b>1 &lt;1&gt;</b><b>2 two</b></main>"
    );
    page.items.clear();
    let mut out = String::from("prefix");
    page.render_into(&mut out).unwrap();
    assert_eq!(out, "prefix<main>A&amp;B:empty</main>");
}

#[derive(Template)]
#[template(
    source = "{% for row in rows %}[{% for cell in row %}{{ cell }}{% else %}—{% endfor %}]{% else %}nothing{% endfor %}"
)]
struct Table {
    rows: Vec<Vec<i64>>,
}

#[test]
fn nested_empty_loops() {
    assert_eq!(Table { rows: vec![] }.render().unwrap(), "nothing");
    assert_eq!(
        Table {
            rows: vec![vec![], vec![42]]
        }
        .render()
        .unwrap(),
        "[—][42]"
    );
}

#[derive(Template)]
#[template(
    source = "{% if visible %}{% for x in items %}{{ x }}{% else %}empty{% endfor %}{% endif %}"
)]
struct Slice<'a> {
    visible: bool,
    items: &'a [&'a str],
}

#[test]
fn borrowed_slice_is_iterable_and_bool_is_a_condition() {
    let mut page = Slice {
        visible: true,
        items: &["<x>"],
    };
    assert_eq!(page.render().unwrap(), "&lt;x&gt;");
    page.visible = false;
    assert_eq!(page.render().unwrap(), "");
}

#[derive(Template)]
#[template(source = "{{ self.badge()|safe }} {{ self.badge() }}")]
struct Badge<'a> {
    name: &'a str,
    count: i64,
}

impl Badge<'_> {
    fn badge(&self) -> steel_template::Inline<impl Fn(&mut steel_template::Writer<'_>) + '_> {
        steel_template::inline(|w| {
            w.push_str("<b>");
            w.text(self.name);
            w.push_str("</b> ");
            w.integer(self.count);
        })
    }
}

#[test]
fn inline_in_derived_template() {
    let html = Badge {
        name: "<&>",
        count: 42,
    }
    .render()
    .unwrap();
    assert_eq!(
        html,
        "<b>&lt;&amp;&gt;</b> 42 &lt;b&gt;&lt;&amp;&gt;&lt;/b&gt; 42"
    );
}

#[test]
fn pooled_result_has_the_same_escaping_and_independent_storage() {
    let a = Badge {
        name: "A & B",
        count: 1,
    };
    let b = Badge {
        name: "<C>",
        count: 2,
    };
    let first = a.render_pooled().unwrap();
    let second = b.render_pooled().unwrap();
    assert_eq!(first.as_str(), a.render().unwrap());
    assert_eq!(second.as_str(), b.render().unwrap());
}

#[test]
fn revision_block_retries_errors_and_keeps_request_data_separate() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    struct Label(AtomicUsize);
    impl std::fmt::Display for Label {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
                f.write_str("partial")?;
                return Err(std::fmt::Error);
            }
            f.write_str("Shop & Co")
        }
    }
    #[derive(Template)]
    #[template(
        source = "{% revision %}<b>{{ steel_revision.as_ref() }}</b>{% endrevision %}{{ visitor }}"
    )]
    struct Page<'a> {
        steel_revision: Arc<Label>,
        visitor: &'a str,
    }
    let mut page = Page {
        steel_revision: Arc::new(Label(AtomicUsize::new(0))),
        visitor: "A",
    };
    assert!(page.render_pooled().is_err());
    assert_eq!(page.render().unwrap(), "<b>Shop &amp; Co</b>A");
    page.visitor = "<B>";
    assert_eq!(page.render().unwrap(), "<b>Shop &amp; Co</b>&lt;B&gt;");
    assert_eq!(page.steel_revision.0.load(Ordering::Relaxed), 2);
}

#[test]
fn segmented_template_keeps_old_revisions_alive() {
    use std::sync::Arc;
    #[derive(Template)]
    #[template(
        segmented,
        source = "{{ visitor }}{% revision %}<b>{{ steel_revision.as_str() }}</b>{% endrevision %}!"
    )]
    struct Page<'a> {
        visitor: &'a str,
        steel_revision: Arc<String>,
    }
    let mut page = Page {
        visitor: "<A>",
        steel_revision: Arc::new("Сталь".repeat(200)),
    };
    let first = page.render_segmented().unwrap();
    let old = page.render_segmented().unwrap();
    assert_eq!(old.to_string(), page.render().unwrap());
    assert_eq!(old.segment_count(), 3);
    assert!(old.shared_len() > 1024);
    page.visitor = "B";
    page.steel_revision = Arc::new("New".into());
    assert_eq!(page.render_segmented().unwrap().to_string(), "B<b>New</b>!");
    assert_eq!(old.to_string(), first.to_string());
}

#[test]
fn raw_css_and_multiline_tags_render_in_a_child_template() {
    #[derive(Template)]
    #[template(
        dir = "tests/templates",
        source = r#"
{% extends "base.html" %}
{% block  body %}{% raw %}@media print{#nav{display:none}}{% endraw %}{% if
visible %}{{ label }}{% endif %}{% endblock body %}"#
    )]
    struct Page<'a> {
        visible: bool,
        label: &'a str,
    }

    let page = Page {
        visible: true,
        label: "A&B",
    };
    assert_eq!(
        page.render().unwrap(),
        "<main>@media print{#nav{display:none}}A&amp;B</main>"
    );
}
