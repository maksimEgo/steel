# Steel Template reference

Start with the [quick start](../README.md) for installation and the first render.

- [Build scripts](#build-scripts)
  - [Compile-time constants](#compile-time-constants)
  - [Shared helper rules](#shared-helper-rules)
  - [Specialized renderers](#specialized-renderers)
- [Writing values](#writing-values)
  - [Direct writers](#direct-writers)
  - [Static component tables](#static-component-tables)
- [Output buffers](#output-buffers)
  - [Adaptive capacity](#adaptive-capacity)
  - [Segmented HTML](#segmented-html)
- [Caching](#caching)
  - [Fragments](#fragments)
  - [Revision blocks](#revision-blocks)
  - [Inferred revision blocks](#inferred-revision-blocks)
  - [Revision-scoped flags](#revision-scoped-flags)
- [Benchmarks](#benchmarks)
- [Implementation notes](#implementation-notes)

## Build scripts

See [demo/build.rs](../demo/build.rs) and [demo/src/main.rs](../demo/src/main.rs)
for a complete application. Add steel-template as a dependency and
steel-template-compiler as a build dependency. The runtime re-exports the
compiler, so steel-template also works in both places. Rust 1.88 or newer
is required. In build.rs, use

```rust,no_run
fn main() -> Result<(), String> {
    steel_template_compiler::build("templates", "page.html", "page.rs")
}
```

This watches the template directory and writes generated Rust to OUT_DIR.
For custom loaders and syntax, call `compile(source, load, adapt)` instead.
The loader maps quoted names to source strings. The adapter receives Rust
expressions and control-flow fragments. Use `str::to_owned` for plain Rust.

In a function returning `std::fmt::Result`, bind `out: &mut String` and
include the generated expression. Rust checks the template against the
bindings in that scope. The caller chooses the capacity and clears a reused
buffer before rendering a new document.

```rust,ignore
fn render(items: &[&str], out: &mut String) -> std::fmt::Result {
    let heading = "<h1>Items</h1>";
    include!(concat!(env!("OUT_DIR"), "/page.rs"))
}
```

### Compile-time constants

`compile_optimized(source, load, adapt, select, constant)` adds a final
callback to the caching API. Return `Some(String)` only for values known
at build time, such as literal sprite markup. Return `None` to use normal
rendering. Constants are escaped at build time unless marked `|safe`.
They occupy no cache slots and the runtime does not evaluate the original
expression. The derive macro uses plain compilation without callbacks.

### Shared helper rules

Use one `Helpers` instance in your build script for multiple templates,
including inherited layouts and includes. Rules match complete calls by
helper name. Field names and loop variables can vary between pages.

```rust
let mut rules = steel_template::Helpers::default();
rules.cache("label")
    .list("nav", "String")
    .fold("icon", |args| match args {
        ["bag"] => Some("<i>bag</i>".into()),
        _ => None,
    })
    .writer("amount", |args| match args {
        [path] => Some(format!("__steel_writer.grouped({path})")),
        _ => None,
    });
let rust = rules.compile(
    r#"{{ icon("bag")|safe }} {{ label("shop") }} {{ amount(cart.total) }}"#,
    |name| std::fs::read_to_string(format!("templates/{name}")).map_err(|e| e.to_string()),
    str::to_owned,
).unwrap();
```

Write the returned Rust expression to OUT_DIR as in the
[demo build script](../demo/build.rs). See the [catalog](../demo/templates/catalog.html)
and [receipt](../demo/templates/receipt.html) for two pages using the same rules.

| Registration | Eligible calls | Effect |
| --- | --- | --- |
| fold | String literals only | Evaluate at build time, then escape unless marked safe |
| cache | String literals only | Save rendered output by revision, expression and escape mode |
| list | String literals in direct for sources or simple let bindings | Borrow a lazily initialized Vec per call site and revision |
| writer | Simple field paths, unsigned decimal literals and string literals | Generate direct writes into the current output buffer |

Fold callbacks receive unquoted strings. Writer callbacks receive Rust source
arguments and return the body of an inline writer using `__steel_writer`.
Unsupported arguments such as nested calls or strings containing escapes
fall back to ordinary compilation. A callback can also return None.
The generated code and template expressions must be trusted. The compiler
does not verify that the helpers are pure.

For cache and list rules, provide `steel_revision: &Arc<T>` in scope.
Use a new Arc when any relevant configuration changes. Lists keep the values
of the four most recent revisions per call site. Concurrent misses can compute twice. In-flight
renders hold the old value until completion. List memory is proportional to
the returned Vec, so only register bounded public data. Avoid viewer-specific
helpers, mutable globals, time-dependent output and local bindings that
shadow registered names. Each template has its own cache. No Tokio or
additional runtime dependency is required.

`rules.method_writer("display_date", emit)` recognizes calls such as
`row.created.display_date()`. The callback receives the receiver path as
a single source argument. The compiler skips complex receivers and
methods with arguments. Register methods only where all matching types
have compatible formatting.

### Specialized renderers

Use a separate set of build rules for each known page shape. For example,
the guest renderer below skips the member include before loading files
or assigning revision slots.

~~~rust
let mut guest = steel_template::Helpers::default();
guest.specialize("signed_in", false);
let code = guest.compile(
    r#"{% if signed_in %}{% include "member.html" %}{% else %}Welcome{% endif %}"#,
    |_| unreachable!(),
    str::to_owned,
).unwrap();
~~~

The caller must check the invariant before dispatch. A rule applies to
every exact match after trimming, including layouts and includes. Avoid
names shadowed by local bindings. Use pure predicates only. Keep per-user
permissions and other request data dynamic. Compile a general renderer
as well if the specialized cases do not cover all requests. Build each
variant in CI because discarded includes are not checked in that variant.
Selected arms retain their local scope. Else-if chains and true patterns
with bindings stay dynamic.

## Writing values

### Direct writers

Use `inline` when a helper would otherwise assemble temporary strings.
It returns a formatter that runs when the template writes the expression.
`push_str` follows the expression's escape mode. `text` always escapes HTML
text, including inside trusted markup. Use `integer` for signed decimal
numbers and `two_digits` for a minimum width of two. Standard `fmt::Write`
methods are also available.

```rust
use steel_template::{inline, Inline, Writer};
use steel_template::Template;

#[derive(Template)]
#[template(source = "{{ self.badge()|safe }}")]
struct Badge<'a> {
    name: &'a str,
    count: i64,
}

impl Badge<'_> {
    fn badge(&self) -> Inline<impl Fn(&mut Writer<'_>) + '_> {
        inline(|w| {
            w.push_str("<b>");
            w.text(self.name);
            w.push_str("</b> ");
            w.integer(self.count);
        })
    }
}

fn main() -> std::fmt::Result {
    let badge = Badge { name: "A & B", count: 12 };
    assert_eq!(badge.render()?, "<b>A &amp; B</b> 12");
    Ok(())
}
```

Only mark trusted markup helpers as safe. The writer provides HTML text
escaping. Other output contexts can require different escaping.
The compiler merges adjacent literals, comments and explicitly folded
constants into one write, preserving the escape mode of each constant.
Dynamic expressions and control flow end a run of static text.

Small integers and date components use a table of two-digit strings.
`Writer::text_char` writes one Unicode scalar with HTML escaping even in a
trusted markup helper. Use it for initials and other individual characters.

### Static component tables

For a small finite set of components, build a static table and write one
entry through a registered helper. Missing indices return false without
writing bytes. A normal expression escapes the selected entry. Use
|safe only with trusted markup.

~~~rust
fn status(w: &mut steel_template::Writer<'_>, index: usize) {
    const LABELS: &[&str] = &["<b>Off</b>", "<b>On</b>"];
    if !w.variant(LABELS, index) {
        w.push_str("Unknown");
    }
}
~~~

## Output buffers

| API | Output ownership |
| --- | --- |
| `render()` and `render_async()` | Caller owns an ordinary String |
| `render_into(&mut String)` and `render_into_async(&mut String)` | Append to the caller's buffer |
| `render_pooled()` and `render_pooled_async()` | Owned RenderBuffer, recycled on drop |

```rust
use steel_template::Template;

#[derive(Template)]
#[template(source="<p>{{ message }}</p>")]
struct Greeting<'a> { message: &'a str }

fn main() -> std::fmt::Result {
    let page = Greeting { message: "A & B" };
    let html = page.render_pooled()?;
    assert_eq!(html.as_str(), "<p>A &amp; B</p>");
    Ok(())
}
```

Each thread retains up to one empty String of at most 256 KiB. A response
owns the allocation until it is dropped. Nested renders and concurrent
requests can acquire independent buffers. The allocation returns to the
thread that drops it. The limit applies to retained memory per thread,
not the size of a response or the total number of live buffers. Clearing
the length leaves the previous bytes in memory. Choose a different
storage policy for data that must be erased. Calling `into_string()`
detaches the allocation and prevents its return to the pool.

Build-script users can call `CapacityHint::render_pooled` with the same
closure used for `CapacityHint::render`. See [Axum integration](../async/README.md)
for transferring ownership across HTTP responses.

### Adaptive capacity

Share a hint across renders of one template with similar output sizes.

```rust
static HINT: steel_template::CapacityHint =
    steel_template::CapacityHint::new(8192, 256 * 1024);

fn page(items: &[&str]) -> Result<String, std::fmt::Error> {
    HINT.render(|out| {
        // Call the generated renderer here.
        out.push_str(&items.join(", "));
        Ok(())
    })
}
```

The first number is the initial reservation in bytes, the second caps
future reservations. A successful output larger than the hint or smaller
than half the hint resets the estimate to its length plus 12.5%. Longer
responses can still grow. The hint stores one atomic number and no HTML.

### Segmented HTML

Use `#[template(segmented, ...)]` to generate `render_segmented()` on a
`Template` or `render_segmented_async()` on an `AsyncTemplate`. Build scripts
can pass `&mut Segments` as `out` to the same generated code used for a
String. Custom expressions that inspect the accumulated String must
support that destination too.

```rust
use std::sync::Arc;
use steel_template::Template;

#[derive(Template)]
#[template(segmented, source = "{% revision %}<nav>{{ steel_revision.as_str() }}</nav>{% endrevision %}<p>{{ user }}</p>")]
struct Page<'a> {
    steel_revision: Arc<String>,
    user: &'a str,
}

fn main() -> std::fmt::Result {
    let page = Page { steel_revision: Arc::new("catalog ".repeat(256)), user: "A&B" };
    let first = page.render_segmented()?;
    let warm = page.render_segmented()?;
    assert_eq!(first.to_string(), warm.to_string());
    assert!(warm.shared_len() >= 2048);
    assert_eq!(warm.chunks().last(), Some("<p>A&amp;B</p>"));
    Ok(())
}
```

The response owns one pooled String for request-specific values and small
pieces. Large static literals and warm revision fragments of at least
1 KiB can be referenced directly. The first render writes a cache miss
into the buffer. Each warm response retains its shared fragments even if
settings change. After 31 recorded descriptors, remaining output goes
into the dynamic buffer, bounding the response at 33 chunks. Metadata
can be reused on the same thread when a Segments value is dropped.
Transferring it with `into_parts()` transfers the descriptor vector too.

Use `chunks()` for ordered borrowed strings or `segmented_html` in the
[Axum adapter](../async/README.md). Calling `to_string()` materializes a
contiguous copy. For short responses or consumers that need one String,
measure against `render_pooled()`. The regions benchmark includes a
segmented column and checks identical bytes before timing.

Use `Segments::with_threshold(capacity, min_shared)` to tune the minimum
size of a static or warm cached fragment referenced directly. For
example, `Segments::with_threshold(32768, 512)` shares fragments of 512
bytes or more until the descriptor limit. Empty pieces are skipped.
The original `with_capacity` keeps the 1024-byte threshold. Smaller
thresholds may reduce copying while increasing transport overhead.
Measure the complete response before changing this setting.

## Caching

### Fragments

Use `compile_cached(source, load, adapt, select)` in a build script. The
selector receives the original trimmed expression without its final
`|safe`. Select exact expressions whose output depends **only** on the
immutable revision supplied by the application. For example, a label
defined by a shared translation catalog can be selected with
`|expr| expr == "label()"`. Unselected expressions still run on every use.

At render time, bind `steel_revision` to a reference to the same
`Arc<T>` used by those expressions. T must be Send, Sync and 'static.
When translations change, publish a fresh Arc. Cloning the original Arc
shares cached values. The first use of an expression populates its slot,
including inside loops. Escaped and raw output have separate slots.
See [the list template](../demo/templates/list.html) and its
[render test](../demo/src/main.rs) for a complete example.

The compiler cannot prove purity. Never select viewer data, counters,
loop variables, request paths, random values or time-dependent expressions.
Avoid shadowing a selected expression in other scopes or includes. A value
cached for the wrong scope may be served to other users. The standard
`compile` and `build` entry points leave caching disabled.

Each generated template keeps the four most recent revisions, so a few
locales or tenants can alternate without rendering fragments again. The
HTML of a dropped revision is released when a new one arrives. The cache uses a short
mutex acquisition per render. HTML generation runs outside the lock.
Concurrent first users may both evaluate the same expression. In-flight
renders keep their own slots during an update. Failed writes and fragments
larger than 16 KiB are never stored. More than four active revisions can
reduce hit rates. Benchmark under your expected concurrency.

To group neighboring cached values and static markup, call
`rules.group_fragments()` on a Helpers registry. Only values registered
with `cache` participate. Groups end at dynamic expressions, control flow
and include boundaries. Each group has the same 16 KiB retention limit
as a single fragment. Repeated expressions in different groups may be
evaluated more than once during a cold render. Enable grouping only
for pure computations. The method is opt-in.

### Revision blocks

Use a revision block when the entire result, including branch conditions,
iteration order and included templates, depends only on immutable shared
settings. A hit appends the finished HTML in one write and skips the block.

```rust
use steel_template::Template;
use std::sync::Arc;

struct Settings {
    links: Vec<String>,
}

#[derive(Template)]
#[template(source = "{% revision %}<nav>{% for name in &steel_revision.links %}<b>{{ name }}</b>{% endfor %}</nav>{% endrevision %}{{ visitor }}")]
struct Page<'a> {
    steel_revision: Arc<Settings>,
    visitor: &'a str,
}

fn main() -> std::fmt::Result {
    let settings = Arc::new(Settings { links: vec!["A&B".into()] });
    let page = Page { steel_revision: settings, visitor: "Sam" };
    assert_eq!(page.render()?, "<nav><b>A&amp;B</b></nav>Sam");
    Ok(())
}
```

With build scripts, bind `steel_revision` to a reference to an
`Arc<T>` where `T: Send + Sync + 'static`. The derive macro borrows the
field for you. Replace the Arc on every change. Concurrent cold renders
can evaluate a block more than once. Each call site keeps up to 16 KiB
per cached revision. A failed block is retried and oversized blocks
render normally on each call.

The compiler rejects explicit revision blocks inside a `for` body,
including in an included template or an overridden block. All iterations
would share one cache slot. You can put a loop **inside** a revision block
when the revision determines the entire sequence and its rendered output.

**The compiler cannot verify other data dependencies.** Never include user data, tokens,
per-request URLs, time, changing counters or loop values from outside
the block. A hit would replay another render's values. Keep side effects
and async work outside the block. Bindings inside the block are local.

### Inferred revision blocks

Register trusted predicates with `Helpers::cache_condition("feature")`.
The compiler recognizes literal calls to these predicates, optional
negation and conjunctions. Both branches must consist entirely of
literals, folded values, cached helpers or similarly eligible conditions.
Adjacent eligible branches separated by literal text share one slot.
Includes, loops, unknown expressions and local assignments prevent an
enclosing branch from being inferred. Explicit revision blocks retain
their original trust requirements.

For example, with `feature` registered as a condition and `label` as a
cached helper, this template can reuse the navigation block while
rendering the visitor on every request.

```html
{% if feature("nav") %}<nav>{{ label("menu") }}</nav>{% endif %}
<p>{{ visitor }}</p>
```

Only register predicates that are pure for every call in their scope.
Changing users, request headers, paths or time must never influence a
registered predicate unless the revision identity also changes. Avoid
shadowing helper names. A warm hit skips all evaluations in the block.

### Revision-scoped flags

Use `FlagCache<A, B>` to reuse expensive boolean decisions that depend only
on two immutable Arc snapshots, such as configuration and schema. Assign
each expression a stable index. Changing either Arc or the number of slots
creates a new set. In-flight renders keep their previous handles. Each slot
initializes on first use.

```rust
use std::sync::Arc;
use steel_template::FlagCache;

let settings = Arc::new(true);
let schema = Arc::new(1u32);
let cache = FlagCache::new();
let flags = cache.snapshot(&settings, &schema, 1);
assert!(flags.get(0, || *settings && *schema == 1));
```

Keep a separate cache per distinct audience. Do not share user-specific
decisions or permissions. In-place mutation of either input cannot invalidate
an Arc identity. Create a new snapshot when values change.

## Benchmarks

```sh
cargo run -p steel-demo
cargo test --workspace
cargo bench --bench render
cargo bench -p steel-demo --bench fragments
cargo clippy --workspace --all-targets -- -D warnings
```

The fragments benchmark compares the same list template with no cache,
one shared catalog and alternating catalogs. It verifies both catalogs
against uncached output before timing. The alternating case measures a
revision change on every render and still reuses repeated values within
that render. All variants reuse the output buffer.

Run `cargo bench -p steel-demo --bench helpers --locked` to compare the
same two templates with plain helpers, a warm revision, and alternating
revisions. The benchmark checks byte equality before timing, reuses the
output buffer and changes the customer and amount each iteration. With
two alternating revisions both stay cached.

Run `cargo bench -p steel-demo --bench regions` to compare the same
template with the annotation removed, a stable revision and alternating
revisions. The last row deliberately exceeds the retention limit. All
variants reuse a buffer and check the rendered bytes before timing.

Run `cargo bench --bench render` for isolated writes and
`cargo bench -p steel-demo --bench regions` for warm and changing settings.
The first benchmark uses a scalar escape loop and standard formatting as
references. It does not compare releases.

Run `benches/compare.sh /path/to/steel-template-0.13` for paired
runtime measurements with 1 and 16 code generation units. The script
builds both libraries and an alternating benchmark with rustc in a
temporary directory. The share cases compare 0.13 defaults with a
512-byte threshold and time construction and drop of eight interleaved
fragments. They exclude transport and flattening. The standard
`cargo bench --bench render` compares against scalar escaping and
standard formatting instead.

## Implementation notes

The HTML scanner checks 16 bytes at a time with three comparisons per
lane covering five escaped characters. It uses safe Rust and the existing
scalar fallback. A short string can still be faster with the earlier
scanner on some builds. The render benchmark includes 16-byte and 31-byte
cases alongside long text and dense entities.

The HTML scanner checks 8 to 15 bytes with overlapping blocks and
resumes the block scan after each 32-byte window containing special
characters. This helps long text with an early escape. Tiny strings
and frequent escapes can cost more. Decimal writes for 5 to 8 digits
use a short prefix and two zero-padded digit pairs.

Generated code checks the fragment count once when acquiring the snapshot.
Cache hits append directly. A separate cold function handles rendering
and storing a missing fragment. Oversized fragments and failures retain
the existing retry behavior. Regenerate templates when upgrading the
compiler and runtime together.

The compiler now omits enumeration for loops whose generated bodies
never reference the index. Only loops with an empty fallback track
whether they saw an item. Escaping and whitespace rules stay unchanged.
