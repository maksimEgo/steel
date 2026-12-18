fn render(items: &[&str], out: &mut String) -> std::fmt::Result {
    let heading = "<h1>Items</h1>";
    include!(concat!(env!("OUT_DIR"), "/page.rs"))
}
fn main() {
    let mut html = String::new();
    render(&["Rust", "A & B"], &mut html).unwrap();
    print!("{html}");
}
#[test]
fn rendered_output() {
    let mut html = String::new();
    render(&[], &mut html).unwrap();
    assert_eq!(html, "<main><h1>Items</h1>Empty</main>\n");
    html.clear();
    render(&["<", "Ж"], &mut html).unwrap();
    assert_eq!(html, "<main><h1>Items</h1><b>&lt;</b><b>Ж</b></main>\n");
}

#[test]
fn cached_values_are_lazy_and_isolate_escaping_and_revisions() {
    use std::{cell::Cell, sync::Arc};
    let calls = Cell::new(0);
    let render = |steel_revision: &Arc<String>, names: &[&str]| {
        let label = || {
            calls.set(calls.get() + 1);
            steel_revision.as_str()
        };
        let hint = steel_template::CapacityHint::new(32, 1024);
        hint.render(|out| include!(concat!(env!("OUT_DIR"), "/list.rs")))
            .unwrap()
    };
    let old = Arc::new("<i>".to_owned());
    assert_eq!(render(&old, &[]), "\n");
    assert_eq!(calls.get(), 0);
    assert_eq!(
        render(&old, &["A", "B"]),
        "&lt;i&gt;: A / <i>&lt;i&gt;: B / <i>\n"
    );
    assert_eq!(
        render(&old.clone(), &["<C>"]),
        "&lt;i&gt;: &lt;C&gt; / <i>\n"
    );
    assert_eq!(calls.get(), 2);
    let updated = Arc::new("New".to_owned());
    assert_eq!(render(&updated, &["D"]), "New: D / New\n");
    assert_eq!(calls.get(), 4);
}

#[test]
fn split_and_buffered_layouts_match() -> std::fmt::Result {
    for items in [&[][..], &["<", "A & B", "Ж"][..]] {
        let mut expected = String::new();
        render(items, &mut expected)?;
        let mut actual = String::new();
        let out = &mut actual;
        include!(concat!(env!("OUT_DIR"), "/first.rs"))?;
        assert_eq!(out, "<main>");
        let heading = "<h1>Items</h1>";
        include!(concat!(env!("OUT_DIR"), "/rest.rs"))?;
        assert_eq!(actual, expected);
    }
    Ok(())
}

#[test]
fn registered_helpers_cross_layouts_and_keep_customer_data_dynamic() {
    use std::{cell::Cell, sync::Arc};
    struct Cart {
        total: i64,
    }
    struct Order {
        sum: i64,
    }
    let calls = Cell::new(0);
    let render = |steel_revision: &Arc<String>, customer: &str, value: i64, receipt: bool| {
        let nav = |_: &str| {
            calls.set(calls.get() + 1);
            vec![format!("{} & help", steel_revision)]
        };
        let label = |_: &str| {
            calls.set(calls.get() + 1);
            steel_revision.as_str()
        };
        let mut html = String::new();
        let out = &mut html;
        if receipt {
            let order = Order { sum: value };
            include!(concat!(env!("OUT_DIR"), "/receipt.rs"))?;
        } else {
            let cart = Cart { total: value };
            include!(concat!(env!("OUT_DIR"), "/catalog.rs"))?;
        }
        Ok::<_, std::fmt::Error>(html)
    };
    let revision = Arc::new("A".to_owned());
    assert_eq!(
        render(&revision, "<John>", 1200, false).unwrap(),
        "<main><i>bag</i>A<b>A &amp; help</b>1 200 &lt;John&gt;\n</main>\n"
    );
    assert_eq!(
        render(&revision, "Ann", 9, false).unwrap(),
        "<main><i>bag</i>A<b>A &amp; help</b>9 Ann\n</main>\n"
    );
    assert_eq!(calls.get(), 2);
    assert_eq!(
        render(&revision, "<Jo>", -3500, true).unwrap(),
        "<i>bag</i>A<b>A &amp; help</b>-3 500 &lt;Jo&gt;\n"
    );
    assert_eq!(calls.get(), 4);
    let revision = Arc::new("<B>".to_owned());
    assert_eq!(
        render(&revision, "A&B", 0, true).unwrap(),
        "<i>bag</i>&lt;B&gt;<b>&lt;B&gt; &amp; help</b>0 A&amp;B\n"
    );
    assert_eq!(calls.get(), 6);
}

#[test]
fn grouped_cache_preserves_scopes_and_escape_modes() {
    use std::{cell::Cell, sync::Arc};
    let calls = Cell::new(0);
    let render = |steel_revision: &Arc<String>, user: &str, visible: bool| {
        let label = |key: &str| {
            calls.set(calls.get() + 1);
            format!("<{key}>{}", steel_revision)
        };
        let mut html = String::new();
        let out = &mut html;
        include!(concat!(env!("OUT_DIR"), "/groups.rs"))?;
        Ok::<_, std::fmt::Error>(html)
    };
    let a = Arc::new("X".to_owned());
    assert_eq!(
        render(&a, "A&B", false).unwrap(),
        "<h1>&lt;a&gt;X - <b>X</h1>A&amp;B"
    );
    assert_eq!(calls.get(), 2);
    assert_eq!(
        render(&a, "C", true).unwrap(),
        "<h1>&lt;a&gt;X - <b>X</h1>C&lt;a&gt;X"
    );
    assert_eq!(calls.get(), 3);
    assert_eq!(
        render(&a, "D", true).unwrap(),
        "<h1>&lt;a&gt;X - <b>X</h1>D&lt;a&gt;X"
    );
    assert_eq!(calls.get(), 3);
    let b = Arc::new("Y".to_owned());
    assert_eq!(
        render(&b, "E", false).unwrap(),
        "<h1>&lt;a&gt;Y - <b>Y</h1>E"
    );
    assert_eq!(calls.get(), 5);
}

#[test]
fn revision_block_skips_control_flow_on_hit() {
    use std::{cell::Cell, sync::Arc};
    let calls = Cell::new(0);
    let render = |steel_revision: &Arc<Vec<&'static str>>, user: &str| {
        let rows = steel_revision.as_slice();
        let enabled = || {
            calls.set(calls.get() + 1);
            true
        };
        let mut html = String::new();
        let out = &mut html;
        include!(concat!(env!("OUT_DIR"), "/region.rs"))?;
        Ok::<_, std::fmt::Error>(html)
    };
    let first = Arc::new(vec!["<&", "B"]);
    assert_eq!(render(&first, "Anne").unwrap(), "1=&lt;&amp;2=B:Anne\n");
    assert_eq!(render(&first, "C&D").unwrap(), "1=&lt;&amp;2=B:C&amp;D\n");
    assert_eq!(calls.get(), 1);
    assert_eq!(render(&Arc::new(vec![]), "Z").unwrap(), "empty:Z\n");
    assert_eq!(calls.get(), 2);
}

#[test]
fn only_invariant_conditions_are_skipped_on_warm_renders() {
    use std::{cell::Cell, sync::Arc};
    let calls = Cell::new(0);
    let render = |steel_revision: &Arc<bool>, user: &str| {
        let enabled = |name: &str| {
            calls.set(calls.get() + 1);
            name == "login" || **steel_revision
        };
        let label = |_: &str| "<nav>";
        let mut result = steel_template::Segments::with_capacity(32);
        let out = &mut result;
        include!(concat!(env!("OUT_DIR"), "/inferred.rs"))?;
        Ok::<_, std::fmt::Error>(result.to_string())
    };
    let first = Arc::new(true);
    assert_eq!(render(&first, "Tom").unwrap(), "&lt;nav&gt; / Tom");
    assert_eq!(calls.get(), 2);
    assert_eq!(render(&first, "A&B").unwrap(), "&lt;nav&gt; / A&amp;B");
    assert_eq!(calls.get(), 3);
    assert_eq!(render(&Arc::new(false), "Z").unwrap(), "off / Z");
    assert_eq!(calls.get(), 5);
}

#[test]
fn dispatch_preserves_scope_and_dynamic_member_data() {
    fn page(out: &mut String, viewer: Option<&str>) -> std::fmt::Result {
        let label = "home";
        match viewer {
            None => include!(concat!(env!("OUT_DIR"), "/guest.rs")),
            Some(user) => include!(concat!(env!("OUT_DIR"), "/member.rs")),
        }
    }
    let mut html = String::new();
    page(&mut html, None).unwrap();
    assert_eq!(html, "guest/home");
    html.clear();
    page(&mut html, Some("A&B")).unwrap();
    assert_eq!(html, "A&amp;B/home");
}
