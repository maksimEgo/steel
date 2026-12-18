//! Compare a revision block with the same template stripped of the annotation.
use std::{fmt, hint::black_box, sync::Arc, time::Instant};
use steel_template::{CapacityHint, RenderBuffer};

type Rows = Arc<Vec<&'static str>>;

fn render(steel_revision: &Rows, user: &str, cached: bool) -> Result<RenderBuffer, fmt::Error> {
    static HINT: CapacityHint = CapacityHint::new(1024, 256 * 1024);
    let rows = steel_revision.as_slice();
    let enabled = || !rows.is_empty();
    HINT.render_pooled(|out| {
        if cached {
            include!(concat!(env!("OUT_DIR"), "/region.rs"))
        } else {
            include!(concat!(env!("OUT_DIR"), "/plain_region.rs"))
        }
    })
}

fn segments(steel_revision: &Rows, user: &str) -> Result<steel_template::Segments, fmt::Error> {
    let mut html = steel_template::Segments::with_capacity(1024);
    let out = &mut html;
    let rows = steel_revision.as_slice();
    let enabled = || !rows.is_empty();
    include!(concat!(env!("OUT_DIR"), "/region.rs"))?;
    Ok(html)
}

fn main() {
    println!("rows     plain      warm  alternating   segments   ns/render");
    for n in [1, 8, 64, 256, 2048] {
        let versions = [Arc::new(vec!["A & B"; n]), Arc::new(vec!["C < D"; n])];
        for settings in &versions {
            for visitor in ["Alice", "Bob & Co"] {
                let reference = render(settings, visitor, false).unwrap();
                let result = render(settings, visitor, true).unwrap();
                assert_eq!(result.as_str(), reference.as_str());
                for _ in 0..2 {
                    let parts = segments(settings, visitor).unwrap();
                    assert_eq!(parts.to_string(), reference.as_str());
                }
            }
        }
        let iterations = (16384 / n).max(32);
        let mut samples = [vec![], vec![], vec![], vec![]];
        for round in 0..24 {
            for offset in 0..4 {
                let mode = (round + offset) % 4;
                let start = Instant::now();
                for i in 0..iterations {
                    let settings = &versions[if mode == 2 { i % 2 } else { 0 }];
                    if mode == 3 {
                        let html = segments(black_box(settings), black_box("Bob & Co")).unwrap();
                        black_box(&html);
                        continue;
                    }
                    let result =
                        render(black_box(settings), black_box("Bob & Co"), mode != 0).unwrap();
                    black_box(result.as_str());
                }
                if round >= 3 {
                    samples[mode].push(start.elapsed().as_nanos() / iterations as u128);
                }
            }
        }
        let [plain, warm, alternating, segmented] = samples.map(|mut v| {
            v.sort_unstable();
            v[v.len() / 2]
        });
        println!("{n:4} {plain:9} {warm:9} {alternating:12} {segmented:10}");
    }
}
