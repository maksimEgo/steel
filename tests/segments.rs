use std::sync::Arc;
use steel_template::{Render, Segments, SnapshotCache, Value};
const BLOCK: &str = include_str!("../README.md");

#[test]
fn static_and_dynamic_keep_utf8_boundaries() {
    let mut out = Segments::with_capacity(1);
    assert!(out.is_empty());
    assert_eq!(out.segment_count(), 0);
    for _ in 0..90 {
        Value(&"Я<&").render::<false>(&mut out).unwrap();
        out.push_str(BLOCK);
    }
    let expected = format!("Я&lt;&amp;{BLOCK}").repeat(90);
    assert_eq!(out.len(), expected.len());
    assert_eq!(out.chunks().count(), out.segment_count());
    assert!(out.segment_count() <= 33);
    assert_eq!(out.to_string(), expected);
    assert_eq!(out.chunks().nth(1).unwrap().as_ptr(), BLOCK.as_ptr());
}

#[test]
fn failed_fragment_is_not_retained_and_small_pieces_coalesce() {
    let cache = SnapshotCache::new();
    let revision = Arc::new(());
    let slots = cache.snapshot(&revision, 1);
    let mut out = Segments::with_capacity(100);
    assert!(
        slots
            .append(0, &mut out, |s| {
                s.push_str("partial");
                Err(std::fmt::Error)
            })
            .is_err()
    );
    drop(out);
    let mut out = Segments::with_capacity(100);
    out.push_str("a");
    slots
        .append(0, &mut out, |s| {
            s.push_str("bc");
            Ok(())
        })
        .unwrap();
    slots.append(0, &mut out, |_| panic!()).unwrap();
    out.push('d');
    assert_eq!(out.to_string(), "abcbcd");
    assert_eq!(out.segment_count(), 1);
    assert_eq!(out.shared_len(), 0);
}

#[test]
fn configurable_threshold_applies_to_literals_and_warm_cache_entries() {
    let cache = SnapshotCache::new();
    let revision = Arc::new(());
    let slots = cache.snapshot(&revision, 1);
    let mut cold = String::new();
    slots
        .append(0, &mut cold, |s| {
            s.push_str("ЖЖ");
            Ok(())
        })
        .unwrap();
    for (threshold, shared) in [(0, 11), (4, 8), (5, 0), (usize::MAX, 0)] {
        let mut out = Segments::with_threshold(1, threshold);
        out.push_str("");
        assert_eq!(out.segment_count(), 0);
        out.push_str("abc");
        out.push_str("🦀");
        slots.append(0, &mut out, |_| panic!()).unwrap();
        assert_eq!(out.shared_len(), shared);
        assert_eq!(out.to_string(), "abc🦀ЖЖ");
    }
}

#[test]
fn sharing_small_fragments_still_caps_the_chunk_count() {
    let mut out = Segments::with_threshold(32, 1);
    for _ in 0..100 {
        out.push('a');
        out.push_str("b");
    }
    assert!(out.segment_count() <= 33);
    assert_eq!(out.to_string(), "ab".repeat(100));
}
