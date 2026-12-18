//! Compare the same list with no slots, stable settings and changing settings.
use std::{collections::HashMap, fmt, hint::black_box, sync::Arc, time::Instant};

type Catalog = HashMap<&'static str, &'static str>;

fn render(
    out: &mut String,
    names: &[&str],
    steel_revision: &Arc<Catalog>,
    cache: bool,
) -> fmt::Result {
    let label = || steel_revision["heading"];
    if cache {
        include!(concat!(env!("OUT_DIR"), "/list.rs"))
    } else {
        include!(concat!(env!("OUT_DIR"), "/plain.rs"))
    }
}

fn main() {
    let first = Arc::new(HashMap::from([("heading", "<b>Rust</b>")]));
    let second = Arc::new(HashMap::from([("heading", "<i>Steel</i>")]));
    let catalogs = [&first, &second];
    println!("rows      plain     warm   alternating   ns/render");
    for n in [1, 8, 64, 256] {
        let names = vec!["A & B"; n];
        let mut out = String::new();
        for revision in catalogs {
            let mut reference = String::new();
            render(&mut reference, &names, revision, false).unwrap();
            out.clear();
            render(&mut out, &names, revision, true).unwrap();
            assert_eq!(out, reference);
        }
        let mut samples = [vec![], vec![], vec![]];
        let iterations = 16384 / n;
        for round in 0..24 {
            for j in 0..3 {
                let mode = (round + j) % 3;
                let start = Instant::now();
                for i in 0..iterations {
                    out.clear();
                    let index = if mode == 2 { i % 2 } else { 0 };
                    render(
                        &mut out,
                        black_box(&names),
                        black_box(catalogs[index]),
                        mode != 0,
                    )
                    .unwrap();
                    black_box(out.as_str());
                }
                if round >= 3 {
                    samples[mode].push(start.elapsed().as_nanos() / iterations as u128);
                }
            }
        }
        let [plain, warm, changing] = samples.map(|mut v| {
            v.sort_unstable();
            v[10]
        });
        println!("{n:4} {plain:10} {warm:8} {changing:12}");
    }
}
