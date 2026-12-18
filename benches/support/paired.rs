// Compiled by compare.sh against two independent engine checkouts.
#[path = "mod.rs"]
mod support;
use current::Render as _;
use previous::Render as _;
use std::hint::black_box;
use support::compare;

fn main() {
    println!("case                     old (ns)  new (ns)   ratio");
    for (name, text) in [
        ("tiny", "abc".to_owned()),
        ("short", "Привет".to_owned()),
        ("early entity", format!("&{}", "ж".repeat(512))),
        ("late entity", format!("{}&", "ж".repeat(512))),
        ("dense", "<&>'\"".repeat(160)),
        ("mixed", "hello & everyone ".repeat(64)),
        ("unicode", "Сталь 🦀 ".repeat(96)),
    ] {
        compare(
            name,
            |out| previous::escape_str(out, black_box(&text)),
            |out| current::escape_str(out, black_box(&text)),
        );
    }
    for n in [7_i64, 42, 2026, 12345, 12345678, -987654321, i64::MIN] {
        compare(
            &format!("integer {n}"),
            |out| previous::Value(&black_box(n)).render::<false>(out).unwrap(),
            |out| current::Value(&black_box(n)).render::<false>(out).unwrap(),
        );
    }
    // Count construction and disposal, leaving the shared chunks unflattened.
    for len in [512, 768, 1024] {
        let html = &std::str::from_utf8(&[b'x'; 1024]).unwrap()[..len];
        compare(
            &format!("share {len}"),
            |_| {
                let mut page = previous::Segments::with_capacity(9216);
                for _ in 0..8 {
                    page.push('!');
                    page.push_str(black_box(html));
                }
                assert_eq!(black_box(&page).len(), 8 * (len + 1));
            },
            |_| {
                let mut page = current::Segments::with_threshold(9216, 512);
                for _ in 0..8 {
                    page.push('!');
                    page.push_str(black_box(html));
                }
                assert_eq!(black_box(&page).len(), 8 * (len + 1));
            },
        );
    }
}
