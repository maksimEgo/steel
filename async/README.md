# Steel async components

Use the synchronous renderer for data already in memory. For independent
I/O, prepare a typed view with `parallel!` and render it once. This macro
re-exports Tokio's `try_join!`. It polls branches on the same task and
drops remaining futures after the first error. Blocking work still
occupies the runtime thread. Set concurrency according to the database
pool and the number of requests in flight.

```toml
[dependencies]
steel-template = { git = "https://github.com/maksimEgo/steel.git", tag = "v0.17.0", features = ["derive"] }
steel-template-async = { git = "https://github.com/maksimEgo/steel.git", tag = "v0.17.0", features = ["axum"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread", "time"] }
```

## Awaiting values in templates

```rust
use steel_template::AsyncTemplate;
use steel_template_async::parallel;

#[derive(AsyncTemplate)]
#[template(source = "<h1>{{ self.title().await }}</h1><p>{{ count }}</p>")]
struct Home<'a> {
    name: &'a str,
    count: usize,
}

impl Home<'_> {
    async fn title(&self) -> &str { self.name }
}

#[tokio::main]
async fn main() -> std::fmt::Result {
    let (name, count) = parallel!(
        async { Ok::<_, std::fmt::Error>("A & B") },
        async { Ok(42) },
    )?;
    let page = Home { name, count };
    assert_eq!(page.render_async().await?, "<h1>A &amp; B</h1><p>42</p>");
    Ok(())
}
```

Await expressions run in source order. The async derive uses the same
escaping, layout compiler, buffer hint and formatting errors as Template.
`render_into_async(&mut output)` appends and may leave a partial write on
failure or cancellation. Use `render_async()` for atomic rendering. Resolve
domain errors before rendering or handle them in your async helper.
The derive works without a Tokio dependency.

## Ordered streaming

`Page::new(window)` takes a nonzero number of queued chunks to poll at
once. Chain `.literal("...")` for trusted static HTML and `.component(future)`
for asynchronous fragments. Use `Fragment::text` for plain text and
`Fragment::html` only for trusted markup. The window limits active work
including literals and completed chunks awaiting their turn. The page
stores all declared futures upfront. Later chunks can wait behind a
slow first chunk. Dropping the stream cancels pending component futures.
Work spawned separately has its own lifetime.

With the optional Axum feature, return an owned Page directly from a handler.
The first error ends the stream. Once headers have been sent, an HTTP status
change is impossible. Resolve authorization and required data first. Use
`deadline(duration, future).await.unwrap_or_else(...)` for optional content.
For middleware that reads or rewrites the whole document, collect with
`Page::render_async()` and handle errors before returning a response.

Run the [loopback demo](examples/stream.rs) with a simulated 100 ms wait.
In another terminal, run the Python comparison. It verifies identical
content and reports the median time to the first body byte and completion.

```sh
cargo run -p steel-template-async --features axum --example stream
python3 async/examples/measure.py
```

## Experimental public fragment cache

Create one `PublicFragment<E>` per public content variant. Keep the number
of instances bounded. Give each locale, tenant and configuration revision
its own slot or invalidate on changes. Never cache user-specific output,
tokens or permission-dependent content.

```rust
use std::time::Duration;
use steel_template_async::{Fragment, PublicFragment};

#[tokio::main]
async fn main() {
    let slot = PublicFragment::<std::io::Error>::new(
        Duration::from_secs(30), // fresh
        Duration::from_secs(10), // additional stale window
        Duration::from_secs(2),  // load deadline
        16 * 1024,               // maximum retained HTML bytes
    );
    let html = slot.get(|| async { Ok(Fragment::text("News")) }).await.unwrap();
    assert_eq!(html.as_str(), "News");
    slot.invalidate();
}
```

Concurrent misses share one result or error. During the stale window the
previous value returns immediately while a single task refreshes it.
After expiry, readers wait for the refresh.

A failed load, including a timeout or a panic, pauses new loads for one second.
During the pause callers get the stale value if there is one, otherwise the
last error immediately. Set another pause with `.retry_after(duration)` after
`new`. Zero lets the next call retry at once. `invalidate` also ends the pause.

Oversized results reach current callers without being cached.
An invalidation detaches an in-flight refresh from future requests.
Refreshes run on Tokio and survive a client disconnect until completion
or their cooperative timeout. The cache has no distributed coordination.

## Splitting a layout at build time

Version 0.6 lets the application compile two sections of one layout.
Use a unique literal boundary outside blocks, loops and conditionals.
The compiler keeps all original whitespace. Pass data needed by both
sections explicitly since each section has a separate Rust scope.

```rust
let layout = "<head>{% block title %}{% endblock %}</head>\n<body>{{ name }}</body>";
let child = r#"{% extends "base.html" %}{% block title %}<title>News</title>{% endblock %}"#;
let (head, body) = steel_template::split_layout(layout, "</head>").unwrap();
// Each section accepts only overrides for blocks it declares.
for (section, child) in [(head, child), (body, r#"{% extends "base.html" %}"#)] {
    let code = steel_template::compile(child, |file| {
        assert_eq!(file, "base.html");
        Ok(section.to_owned())
    }, str::to_owned).unwrap();
    assert!(code.contains("out"));
}
```

Write each generated expression into a separate file in OUT_DIR.
Render the first section while the status and headers are still mutable.
A window of one ensures the prefix is yielded before the body loader runs.

```rust
use steel_template_async::{Fragment, Page};
use std::num::NonZeroUsize;

let head = String::from("<head><title>News</title></head>");
let page = Page::<std::io::Error>::new(NonZeroUsize::MIN)
    .ready(Fragment::html(head))
    .component(async {
        // Fetch the remaining data and render the second section here.
        Ok(Fragment::html("<body>News</body>"))
    });
```

The demo crate checks that split and buffered rendering produce identical
bytes with inherited blocks, escaping and includes.

## Pooled responses in 0.9

Enable the `axum` feature to use the HTTP adapters. `pooled_html(buffer)`
wraps the buffer in Bytes without copying its contents. Any cloned Bytes
keep the allocation alive. The last owner releases it. A compression
layer may still allocate a separate compressed representation.

```rust
# #[cfg(feature="axum")]
# async fn example() -> std::fmt::Result {
use steel_template::RenderBuffer;
use steel_template_async::stream_pooled;
let mut head = RenderBuffer::with_capacity(1024);
head.output().push_str("<head><title>News</title></head>");
let response = stream_pooled(head, async {
    let mut body = RenderBuffer::with_capacity(4096);
    body.output().push_str("<body>News</body>");
    Ok::<_, std::io::Error>(body)
});
assert_eq!(response.headers()["content-type"], "text/html; charset=utf-8");
# Ok(())
# }
```

`stream_pooled` sends a ready head followed by a single asynchronous tail.
Complete permission checks and header decisions first. Once the first chunk
is sent, a failing tail closes the stream. For a variable number of chunks,
use Page. Its `render_pooled_async()` method collects the chunks in a reusable
buffer. The ordinary `render_async()` can reuse the first owned chunk when
collecting into a String.

## Segmented responses in 0.11

Use this adapter for a completed page with large static or shared fragments.

```rust
# #[cfg(feature="axum")]
# fn main() -> std::fmt::Result {
use steel_template::Template;
use steel_template_async::segmented_html;

#[derive(Template)]
#[template(segmented, source = "<main>{{ message }}</main>")]
struct Page<'a> { message: &'a str }

let page = Page { message: "A&B" };
let response = segmented_html(page.render_segmented()?);
assert_eq!(response.headers()["content-type"], "text/html; charset=utf-8");
# Ok::<(), std::fmt::Error>(())
# }
# #[cfg(not(feature="axum"))]
# fn main() {}
```

The adapter emits ordered Bytes frames. Dynamic ranges share their pooled
backing storage, static HTML borrows literal bytes and cached blocks retain
their Arc owners. Descriptors and HTTP owners can allocate. Compression,
middleware and the network stack may buffer or copy data. Use `stream_pooled`
for a head that must leave before the body data is ready.
