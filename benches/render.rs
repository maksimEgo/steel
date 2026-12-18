//! Reuse the same buffer. This measures the writes, excluding allocation.
mod support;
use std::{fmt::Write, hint::black_box};
use steel_template::{Render, Value};
use support::compare;

// Scalar reference from the first release.
fn scalar(out: &mut String, s: &str) {
    let mut start = 0;
    for (i, b) in s.bytes().enumerate() {
        let escaped = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            39 => "&#039;",
            _ => continue,
        };
        out.push_str(&s[start..i]);
        out.push_str(escaped);
        start = i + 1;
    }
    out.push_str(&s[start..]);
}

fn main() {
    println!("case                     base (ns)  new (ns)   ratio");
    for (label, input) in [
        ("tiny", "abc".to_owned()),
        ("short", "Привет".to_owned()),
        ("exact block", "0123456789abcdef".to_owned()),
        ("overlapping tail", "x".repeat(31)),
        ("ascii", "hello world ".repeat(128)),
        ("unicode", "Сталь 🦀 ".repeat(96)),
        ("late entity", format!("{}&", "ж".repeat(512))),
        ("early entity", format!("&{}", "ж".repeat(512))),
        ("sparse", "hello & everyone ".repeat(64)),
        ("dense", "<&>'\"".repeat(160)),
    ] {
        compare(
            label,
            |out| scalar(out, black_box(&input)),
            |out| Value(black_box(&input)).render::<false>(out).unwrap(),
        );
    }
    compare(
        "date dd.mm.yyyy",
        |out| {
            let (d, m, y) = black_box((4u32, 9u32, 2026i64));
            Value(&format!("{d:02}.{m:02}.{y}"))
                .render::<false>(out)
                .unwrap();
        },
        |out| {
            let (d, m, y) = black_box((4u32, 9u32, 2026i64));
            Value(&steel_template::inline(|w| {
                w.two_digits(d);
                w.push_str(".");
                w.two_digits(m);
                w.push_str(".");
                w.integer(y);
            }))
            .render::<false>(out)
            .unwrap();
        },
    );
    for n in [7, 42, 2026, 12345, 12345678, -987654321, i64::MIN] {
        compare(
            &format!("integer {n}"),
            |out| write!(out, "{}", black_box(n)).unwrap(),
            |out| Value(&black_box(n)).render::<false>(out).unwrap(),
        );
    }
}
