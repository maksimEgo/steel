# Steel Template

[![CI](https://github.com/maksimEgo/steel/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/maksimEgo/steel/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Steel compiles HTML templates into Rust at build time. Define a view as a Rust struct,
then render it to a new string or append to a buffer you already own. Rust checks the
expressions in your templates. Dynamic text is HTML-escaped by default.

**Rust 1.88+** · **Edition 2024** · [**0.16.0**](CHANGELOG.md)

[Template syntax](#syntax) · [Compiler and runtime](docs/reference.md) ·
[Async and Axum](async/README.md) · [Demo](demo/src/main.rs)

## Quick start

Create a binary crate with `cargo new hello-steel`. In its `Cargo.toml`, add this entry
under the existing `[dependencies]` heading.

```toml
steel-template = { git = "https://github.com/maksimEgo/steel.git", tag = "v0.16.0", features = ["derive"] }
```

Commit your application's `Cargo.lock` to keep the resolved revision. For a local checkout
next to the application, use `path = "../steel"` in place of both the `git` and `tag` keys.

Replace `src/main.rs` with this example and run `cargo run`.

```rust
use steel_template::Template;

#[derive(Template)]
#[template(source = "<h1>{{ title }}</h1>{% for item in items %}<p>{{ item }}</p>{% else %}Empty{% endfor %}")]
struct Page<'a> {
    title: &'a str,
    items: &'a [&'a str],
}

fn main() -> std::fmt::Result {
    let page = Page {
        title: "Tools & libraries",
        items: &["Rust", "<Steel>"],
    };
    println!("{}", page.render()?);
    Ok(())
}
```

The result is a single line of HTML.

```html
<h1>Tools &amp; libraries</h1><p>Rust</p><p>&lt;Steel&gt;</p>
```

## Move the markup into files

Keep the struct and replace the `source` attribute with `#[template(path = "page.html")]`.
Add these files under the consuming crate's `templates/` directory.

**`templates/base.html`**

```html
<main>{% block body %}{% endblock %}</main>
```

**`templates/page.html`**

```html
{% extends "base.html" %}
{% block body %}
<h1>{{ title }}</h1>
<ul>
{% for item in items %}
  {% include "item.html" %}
{% else %}
  <li>Empty</li>
{% endfor %}
</ul>
{% endblock %}
```

**`templates/item.html`**

```html
<li>{{ _index }}. {{ item }}</li>
```

Run `cargo run` again. Each item now has a one-based number. With `items: &[]`,
the loop renders the empty state. Cargo tracks the page, parent and includes.
Use `#[template(dir = "views", path = "page.html")]` to change their shared root.
The derive macro requires no build script.

## Choose a rendering path

| Need | API |
|---|---|
| Return one owned HTML string | `page.render()?` |
| Append HTML to an existing string | `page.render_into(&mut output)?` |
| Await values in a template | [`AsyncTemplate`](async/README.md#awaiting-values-in-templates) |
| Prepare independent data concurrently | [`steel_template_async::parallel!`](async/README.md) |
| Stream ordered fragments to Axum | [`Page` and `Fragment`](async/README.md#ordered-streaming) |
| Compile with a custom loader or without a proc macro | [Build scripts](docs/reference.md#build-scripts) |

`render_into` appends. Call `output.clear()` between independent documents to retain
the allocation. If a formatter fails, discard any partial output. For pages with independent
database queries, await the data concurrently before rendering. An `.await` inside a template
runs in source order.

## Syntax

- `{{ value }}` formats Display values with HTML escaping.
- `{{ markup|safe }}` outputs trusted markup verbatim. Spaces around `|` are allowed.
- `{% let name = expression %}`, `{% if condition %}`, `{% else if condition %}`,
  `{% else %}`, `{% endif %}` use Rust syntax.
- `{% for item in &items %}{{ _index }} {{ item }}{% endfor %}` exposes a
  one-based index. An optional `{% else %}` handles an empty iterator.
  In a derive template, use `in items` for an already borrowed field.
- `{% match item %}{% when Some(x) %}{{ x }}{% when None %}empty{% endmatch %}`
  emits a Rust match. The compiler checks pattern types and exhaustiveness.
  Only whitespace and comments can precede the first `when`.
- `{% include "row.html" %}` expands an include in a nested scope.
- A leading `{% extends "base.html" %}` overrides named
  `{% block name %}...{% endblock %}` sections in one parent. Leading
  whitespace before `extends` is ignored. Each override must name a block
  declared in that parent. An optional closing name (`{% endblock name %}`)
  must match the opening name. Spaces, tabs and newlines can separate a
  tag keyword from its argument.
- `{# comments #}` disappear.
- A dash inside a delimiter trims all whitespace on that side, including
  newlines. `{{- value -}}`, `{%- if ok -%}` and `{#- note -#}` trim both sides.
  Write `{{ -value }}` with a space for a unary minus.
- `{% raw %}...{% endraw %}` copies text literally up to the first
  `endraw` tag. Wrap minified CSS or scripts containing template delimiters
  in a raw block. Otherwise `{#` starts a comment even inside a style tag
  and consumes everything through the next `#}`.
- An explicit `{% revision %}...{% endrevision %}` caches one result per
  revision. The compiler rejects it inside a loop body, including through
  includes and block overrides. Only cache data determined by the revision.

```html
<style>{% raw %}@media print{#nav{display:none}}{% endraw %}</style>
```

## Scope

Only compile trusted application templates. Expressions are Rust source and
can execute arbitrary code. Escaping covers HTML text and quoted ordinary
attributes. URLs, scripts, styles and event handlers need context-specific
handling. Only use safe for already trusted HTML.

Steel supports one inheritance level, no nested blocks and a maximum
expansion depth of 32. Closing delimiters inside Rust string literals are
unsupported. The derive macro reports syntax errors with the template file and
line. Rust reports unknown names and type errors at the derive attribute, or
in the generated file when using a build script. Names `out`, `_index`, `__index`, `steel_revision`
and names starting with `__steel_` or `__STEEL_` are reserved.

## Run the workspace

```sh
git clone https://github.com/maksimEgo/steel.git
cd steel
cargo run --locked -p steel-demo
cargo test --locked --workspace --all-features
cargo doc --locked --workspace --all-features --no-deps
cargo bench --locked --bench render
```

| Crate | Purpose |
|---|---|
| `steel-template` | Runtime. Re-exports the compiler, and the macros with the `derive` feature |
| [`steel-template-compiler`](compiler/README.md) | Compiler for build scripts, without third-party dependencies |
| [`steel-template-derive`](derive/README.md) | Derive macros. Adds syn, quote and proc-macro2 |
| [`steel-template-async`](async/README.md) | Optional concurrency, streaming and Axum support |

The [demo](demo/build.rs) uses the compiler from its build script and needs no macros.

The render benchmark verifies output equality and measures individual writes against
scalar escaping and standard formatting. Measure your complete HTTP response separately.
