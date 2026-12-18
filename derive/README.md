# steel-template-derive

Optional proc macro for the Steel Template runtime. Add both crates to
your dependencies. The [workspace README](../README.md) covers setup,
template syntax, escaping and restrictions.

The derive macro accepts named structs and preserves lifetimes, type
parameters and where clauses. Use exactly one of `source` or `path`.
The default root is the consuming crate's templates directory. Set
`dir` to change the root for the entry, parent and all included files.
All templates must be trusted Rust source.

Use `#[derive(AsyncTemplate)]` for `render_async()` and
`render_into_async(&mut String)`. See the [examples](../async/README.md).
