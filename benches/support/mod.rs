use std::{hint::black_box, time::Instant};

pub fn compare(
    label: &str,
    mut reference: impl FnMut(&mut String),
    mut candidate: impl FnMut(&mut String),
) {
    let mut buf = String::new();
    reference(&mut buf);
    let expected = buf.clone();
    buf.clear();
    candidate(&mut buf);
    assert_eq!(expected, buf);
    let iterations = (500_000 / buf.len().max(1)).clamp(100, 20_000);
    let mut times = [vec![], vec![]];
    for i in 0..35 {
        for index in [i % 2, 1 - i % 2] {
            let start = Instant::now();
            for _ in 0..iterations {
                buf.clear();
                if index == 0 {
                    reference(&mut buf);
                } else {
                    candidate(&mut buf);
                }
                black_box(buf.as_str());
            }
            if i >= 5 {
                times[index].push(start.elapsed().as_nanos() as f64 / iterations as f64);
            }
        }
    }
    for t in &mut times {
        t.sort_by(f64::total_cmp);
    }
    let [a, b] = times.map(|v| (v[14] + v[15]) * 0.5);
    println!("{label:24} {a:9.1} {b:9.1} {ratio:6.2}x", ratio = a / b);
}
