//! Compare two templates with the same rules enabled and disabled.
use std::{fmt, hint::black_box, sync::Arc, time::Instant};

struct Settings {
    title: String,
    links: String,
}

fn render(
    out: &mut String,
    steel_revision: &Arc<Settings>,
    receipt: bool,
    optimized: bool,
    customer: &str,
    value: i64,
) -> fmt::Result {
    struct Cart {
        total: i64,
    }
    struct Order {
        sum: i64,
    }
    let label = |_: &str| steel_revision.title.clone();
    let nav = |_: &str| {
        steel_revision
            .links
            .split('|')
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let icon = |name: &str| format!("<i>{name}</i>");
    let amount = |n: i64| {
        let mut s = n.to_string();
        let mut i = s.len();
        while i > 3 + usize::from(n < 0) {
            i -= 3;
            s.insert(i, ' ');
        }
        s
    };
    let order = Order { sum: value };
    let cart = Cart { total: value };
    match (receipt, optimized) {
        (false, false) => include!(concat!(env!("OUT_DIR"), "/plain_catalog.rs")),
        (false, true) => include!(concat!(env!("OUT_DIR"), "/catalog.rs")),
        (true, false) => include!(concat!(env!("OUT_DIR"), "/plain_receipt.rs")),
        (true, true) => include!(concat!(env!("OUT_DIR"), "/receipt.rs")),
    }
}

fn main() {
    let configs = ["A & B", "<C>"].map(|title| {
        Arc::new(Settings {
            title: title.to_owned(),
            links: format!("{title}|Home|New|Help & Support|Catalog|Sale|Contact"),
        })
    });
    let users = ["A <B>", "Жанна"];
    println!("template   plain  warm  alternating    ns/render");
    for (receipt, name) in [(false, "catalog"), (true, "receipt")] {
        let mut out = String::new();
        for cfg in &configs {
            for customer in users {
                for value in [0, 12_345, -1_234_567, i64::MIN] {
                    let mut reference = String::new();
                    render(&mut reference, cfg, receipt, false, customer, value).unwrap();
                    out.clear();
                    render(&mut out, cfg, receipt, true, customer, value).unwrap();
                    assert_eq!(reference, out);
                }
            }
        }
        let mut samples = [vec![], vec![], vec![]];
        for round in 0..24 {
            for j in 0..3 {
                let mode = (round + j) % 3;
                let start = Instant::now();
                for i in 0..4096 {
                    out.clear();
                    let cfg = &configs[if mode == 2 { i % 2 } else { 0 }];
                    render(
                        &mut out,
                        black_box(cfg),
                        receipt,
                        mode != 0,
                        black_box(users[i % 2]),
                        black_box(i as i64 * 500),
                    )
                    .unwrap();
                    black_box(out.as_str());
                }
                if round >= 3 {
                    samples[mode].push(start.elapsed().as_nanos() / 4096);
                }
            }
        }
        let [plain, warm, changing] = samples.map(|mut s| {
            s.sort_unstable();
            s[10]
        });
        println!("{name:10} {plain:5} {warm:5} {changing:12}");
    }
}
