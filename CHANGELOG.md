# Changelog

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

[0.14.0]: https://github.com/maksimEgo/steel/releases/tag/v0.14.0
