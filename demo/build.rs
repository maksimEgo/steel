use std::{env, fs, path::Path};

fn main() -> Result<(), String> {
    steel_template_compiler::build("templates", "page.html", "page.rs")?;
    let source = include_str!("templates/list.html");
    let dir = env::var_os("OUT_DIR").unwrap();
    let dir = Path::new(&dir);
    let (head, body) =
        steel_template_compiler::split_layout(include_str!("templates/base.html"), "<main>")?;
    // Only the second section declares the body block.
    for (name, parent, child) in [
        ("first.rs", head, r#"{% extends "base.html" %}"#),
        ("rest.rs", body, include_str!("templates/page.html")),
    ] {
        let code = steel_template_compiler::compile(
            child,
            |name| match name {
                "base.html" => Ok(parent.to_owned()),
                "item.html" => Ok(include_str!("templates/item.html").to_owned()),
                other => Err(format!("unknown template {other}")),
            },
            str::to_owned,
        )?;
        fs::write(dir.join(name), code).map_err(|e| e.to_string())?;
    }
    for (name, guest) in [("guest.rs", true), ("member.rs", false)] {
        let code = steel_template_compiler::Helpers::default()
            .specialize("guest", guest)
            .compile(
                r#"{% if guest %}{% let label = "guest" %}{{ label }}{% else %}{{ user }}{% endif %}/{{ label }}"#,
                |_| unreachable!(),
                str::to_owned,
            )?;
        fs::write(dir.join(name), code).map_err(|e| e.to_string())?;
    }
    let mut rules = steel_template_compiler::Helpers::default();
    rules
        .cache("label")
        .list("nav", "String")
        .fold("icon", |a| match a {
            ["bag"] => Some("<i>bag</i>".into()),
            _ => None,
        })
        .writer("amount", |args| match args {
            [path] => Some(format!("__steel_writer.grouped({path})")),
            _ => None,
        });
    for (name, input) in [
        ("catalog.rs", include_str!("templates/catalog.html")),
        ("receipt.rs", include_str!("templates/receipt.html")),
    ] {
        let load = |name: &str| match name {
            "base.html" => Ok(include_str!("templates/base.html").to_owned()),
            "price.html" => Ok(include_str!("templates/price.html").to_owned()),
            other => Err(format!("unknown template {other}")),
        };
        let code = rules.compile(input, load, str::to_owned)?;
        fs::write(dir.join(name), code).map_err(|e| e.to_string())?;
        let plain = steel_template_compiler::compile(input, load, str::to_owned)?;
        fs::write(dir.join(format!("plain_{name}")), plain).map_err(|e| e.to_string())?;
    }
    let plain_region = include_str!("templates/region.html")
        .replace("{% revision %}", "")
        .replace("{% endrevision %}", "");
    let plain_region =
        steel_template_compiler::compile(&plain_region, |_| unreachable!(), str::to_owned)?;
    fs::write(dir.join("plain_region.rs"), plain_region).map_err(|e| e.to_string())?;
    let region = steel_template_compiler::compile(
        include_str!("templates/region.html"),
        |_| unreachable!(),
        str::to_owned,
    )?;
    fs::write(dir.join("region.rs"), region).map_err(|e| e.to_string())?;
    let inferred=rules.cache_condition("enabled").compile(
        r#"{% if enabled("nav") %}{{ label("title") }}{% else %}off{% endif %} / {% if enabled("login") %}{{ user }}{% endif %}"#,
        |_| unreachable!(),str::to_owned)?;
    fs::write(dir.join("inferred.rs"), inferred).map_err(|e| e.to_string())?;
    let grouped = rules.group_fragments().compile(
        r#"<h1>{{ label("a") }} - {{ label("b")|safe }}</h1>{{ user }}{% if visible %}{{ label("a") }}{% endif %}"#,
        |_| unreachable!(), str::to_owned)?;
    fs::write(dir.join("groups.rs"), grouped).map_err(|e| e.to_string())?;
    let plain = steel_template_compiler::compile(source, |_| unreachable!(), str::to_owned)?;
    fs::write(dir.join("plain.rs"), plain).map_err(|e| e.to_string())?;
    let code = steel_template_compiler::compile_cached(
        source,
        |_| unreachable!(),
        str::to_owned,
        |expr| expr == "label()",
    )?;
    fs::write(dir.join("list.rs"), code).map_err(|e| e.to_string())
}
