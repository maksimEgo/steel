# Changelog

## [0.17.0] - 2026-12-24

### Changed

- `PublicFragment` pauses new loads for one second after a failure, including a
  timeout or a panic in the loader. The next call used to retry at once, which
  kept a failing source under constant load. During the pause callers get the
  stale value if there is one, otherwise the last error immediately.
  **To keep the previous behavior**, add `.retry_after(Duration::ZERO)`.

### Added

- `PublicFragment::retry_after` sets the pause. `invalidate` ends it early.

## [0.16.1] - 2026-12-24

### Performance

- Fragment caches and `Memo` keep the four most recent revisions instead of one.
  A few locales or tenants can alternate without rendering fragments or loading
  lists again. A 1.6 KB page with two alternating revisions takes about 33 ns
  instead of 720 ns. Cached HTML and lists can use up to four times more memory.
  Cycling through more than four revisions makes each miss about 30 to 80 ns slower.
- Write `Cow<str>` values as fast as `&str`, saving 3 to 4 ns per value.

## [0.16.0] - 2026-12-24

### Added

- The `derive` feature of `steel-template` provides `Template` and `AsyncTemplate`.
  One dependency is enough: `features = ["derive"]` and `use steel_template::Template`.
- `steel-template-compiler` contains the template compiler and helper rules. Build
  scripts can depend on it directly without compiling the runtime.

### Changed

- The derive macro depends on the compiler crate instead of the runtime.

Existing code needs no changes. `steel-template-derive` still works as a direct
dependency, and `steel_template` re-exports the compiler API. Upgrade all Steel
crates to the same version together.

## [0.15.0] - 2026-12-24

### Changed

- A dash next to a delimiter now trims whitespace on that side of expressions,
  tags, comments and raw blocks. **`{{-x}}` no longer negates the value.** Write
  `{{ -x }}` instead. Comments that start with a dash now trim preceding whitespace.
- `{{ x | safe }}` with spaces is the safe filter. It was a bitwise or with a
  variable named `safe`. Write `{{ (x | safe) }}` for that expression.

### Added

- Name the template file in every compile error, including errors in a parent layout.
- The derive macro reports invalid Rust with the template file, line and fragment.
  This enables the `full` feature of syn. Unknown names and type errors still
  come from rustc without a template line.

### Fixed

- Reject content between `{% match %}` and the first `{% when %}` with a template
  error. It used to produce invalid Rust.

### Documentation and tests

- Organize the reference by topic and run its examples and the README as doctests.
- Test diagnostics with trybuild and the compiler with random templates.

## [0.14.1] - 2026-12-22

- Reject unknown block overrides and mismatched closing names. When compiling a
  split layout, pass each section only the overrides for blocks it declares.
- Reject explicit `{% revision %}` inside loop bodies, including through includes
  and overrides. This prevents replaying the first iteration's cached output.
- Preserve minified CSS and other literal template delimiters inside
  `{% raw %}...{% endraw %}`.
- Accept whitespace before `extends`, multiline tag arguments and matching
  `{% endblock name %}` tags. Report template line numbers in parser errors.

## [0.14.0] - 2026-12-18

First GitHub release of Steel Template. Requires Rust 1.88 or later.

### Rendering

- Compile trusted HTML templates into Rust through a derive macro or a build script.
  Use layouts, includes, pattern matching and loops with empty states.
- Escape dynamic HTML text by default. Append to a caller-owned string or reuse pooled buffers.
- Tune how segmented output shares static or cached HTML with `Segments::with_threshold`.
  The default sharing threshold is 1,024 bytes.
- Improve scanning of short strings and long strings with early escapes. Write five- to
  eight-digit decimal values using pairs of digits.

### Async and integrations

- Await values with `AsyncTemplate` or prepare independent data with `parallel!`.
- Stream components in document order with bounded concurrency. The optional `axum`
  feature provides response integration.

### Getting started

Install the core and derive crates from the same Git tag. See the
[quick start](https://github.com/maksimEgo/steel/blob/v0.14.0/README.md#quick-start)
and [async examples](https://github.com/maksimEgo/steel/blob/v0.14.0/async/README.md).

[0.17.0]: https://github.com/maksimEgo/steel/releases/tag/v0.17.0
[0.16.1]: https://github.com/maksimEgo/steel/releases/tag/v0.16.1
[0.16.0]: https://github.com/maksimEgo/steel/releases/tag/v0.16.0
[0.15.0]: https://github.com/maksimEgo/steel/releases/tag/v0.15.0
[0.14.1]: https://github.com/maksimEgo/steel/releases/tag/v0.14.1
[0.14.0]: https://github.com/maksimEgo/steel/releases/tag/v0.14.0
