use std::{fmt, sync::Arc};
use steel_template::{CapacityHint, Memo, SnapshotCache};

#[test]
fn bounded_prediction_learns_only_from_successful_writes() {
    let hint = CapacityHint::new(4, 256);
    assert_eq!(hint.capacity(), 4);
    let render = |n| {
        hint.render::<fmt::Error>(|s| {
            s.push_str(&"x".repeat(n));
            Ok(())
        })
        .unwrap()
    };
    assert_eq!(render(80).len(), 80);
    assert_eq!(hint.capacity(), 90);
    assert_eq!(render(81).capacity(), 90);
    assert!(
        hint.render(|s| {
            s.push_str("bad");
            Err(fmt::Error)
        })
        .is_err()
    );
    assert_eq!(hint.capacity(), 90);
    assert_eq!(render(1024).len(), 1024);
    assert_eq!(hint.capacity(), 256);
    render(16);
    assert_eq!(hint.capacity(), 18);
    assert_eq!(CapacityHint::new(usize::MAX, 32).capacity(), 32);
}

#[test]
fn failures_and_oversized_fragments_are_not_reused() {
    let cache = SnapshotCache::new();
    let revision = Arc::new(());
    let slots = cache.snapshot(&revision, 1);
    let mut out = String::new();
    assert!(
        slots
            .append(0, &mut out, |s| {
                s.push_str("partial");
                Err(fmt::Error)
            })
            .is_err()
    );
    out.clear();
    slots
        .append(0, &mut out, |s| {
            s.push_str(&"x".repeat(16385));
            Ok(())
        })
        .unwrap();
    assert_eq!(out.len(), 16385);
    out.clear();
    slots
        .append(0, &mut out, |s| {
            s.push_str("ok");
            Ok(())
        })
        .unwrap();
    slots.append(0, &mut out, |_| panic!("miss")).unwrap();
    assert_eq!(out, "okok");
}

#[test]
fn active_renders_keep_their_snapshot_without_pinning_the_source() {
    let cache = SnapshotCache::new();
    let first = Arc::new(String::from("first"));
    let weak = Arc::downgrade(&first);
    let old = cache.snapshot(&first, 1);
    let again = cache.snapshot(&first.clone(), 1);
    assert!(Arc::ptr_eq(&old, &again));
    drop(first);
    assert!(weak.upgrade().is_none());
    let new = cache.snapshot(&Arc::new("second"), 1);
    let mut out = String::new();
    for (slots, label) in [(&old, "old"), (&new, "new"), (&old, "old"), (&new, "new")] {
        slots
            .append(0, &mut out, |s| {
                s.push_str(label);
                Ok(())
            })
            .unwrap();
    }
    assert_eq!(out, "oldnewoldnew");
}

#[test]
fn concurrent_renderers_do_not_mix_revisions() {
    let cache = SnapshotCache::new();
    let revisions = [Arc::new("a"), Arc::new("b")];
    let barrier = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for worker in 0..8 {
            let cache = &cache;
            let revisions = &revisions;
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                for i in 0..500 {
                    let rev = &revisions[(i + worker) % 2];
                    let slots = cache.snapshot(rev, 1);
                    let mut out = String::new();
                    slots
                        .append(0, &mut out, |s| {
                            s.push_str(rev);
                            Ok(())
                        })
                        .unwrap();
                    assert_eq!(out, **rev);
                }
            });
        }
    });
}

#[test]
fn flags_distinguish_schema_revision_and_audience() {
    let public = steel_template::FlagCache::new();
    let staff = steel_template::FlagCache::new();
    let config = Arc::new(1);
    let schema = Arc::new(2);
    let old = public.snapshot(&config, &schema, 2);
    assert!(!old.get(0, || false));
    assert!(old.get(1, || true));
    assert!(!public.snapshot(&config, &schema, 2).get(0, || panic!()));
    assert!(staff.snapshot(&config, &schema, 2).get(0, || true));
    assert!(public.snapshot(&Arc::new(1), &schema, 2).get(0, || true));
    assert!(!public.snapshot(&config, &schema, 2).get(0, || false));
    assert!(public.snapshot(&config, &Arc::new(2), 2).get(0, || true));
    assert!(!old.get(0, || panic!()));
    drop(config);
    assert_eq!(Arc::strong_count(&schema), 1);
}

#[test]
fn snapshot_shape_change_preserves_existing_readers() {
    let cache = SnapshotCache::new();
    let rev = Arc::new(());
    let old = cache.snapshot(&rev, 1);
    let new = cache.snapshot(&rev, 2);
    let _ = old.fixed::<1>();
    let slots = new.fixed::<2>();
    assert!(!Arc::ptr_eq(&old, &new));
    assert!(Arc::ptr_eq(&new, &cache.snapshot(&rev, 2)));
    let mut out = String::new();
    slots
        .append(1, &mut out, |s| {
            s.push('x');
            Ok(())
        })
        .unwrap();
    assert_eq!(out, "x");
}

#[test]
#[should_panic(expected = "template slot count changed")]
fn wrong_fixed_layout_is_rejected_before_output() {
    let cache = SnapshotCache::new();
    let slots = cache.snapshot(&Arc::new(()), 1);
    let _ = slots.fixed::<2>();
}

#[test]
fn typed_values_do_not_hold_revisions_and_remain_valid_after_reloads() {
    let cache = Memo::new();
    let first = Arc::new("first");
    let weak = Arc::downgrade(&first);
    let old = cache.get(&first, || vec![1, 2]);
    assert!(Arc::ptr_eq(&old, &cache.get(&first, || panic!())));
    drop(first);
    assert!(weak.upgrade().is_none());
    let next = cache.get(&Arc::new("first"), || vec![3]);
    assert_eq!(*old, vec![1, 2]);
    assert_eq!(*next, vec![3]);
}

#[test]
fn four_recent_revisions_stay_cached() {
    let cache = SnapshotCache::new();
    let memo = Memo::new();
    let revisions: Vec<_> = (0..5).map(Arc::new).collect();
    let load = |i: usize| {
        (
            cache.snapshot(&revisions[i], 1),
            memo.get(&revisions[i], || i),
        )
    };
    let first: Vec<_> = (0..4).map(load).collect();
    // Reading revision 0 again leaves revision 1 as the least recent one.
    for i in [3, 2, 1, 3, 2, 0] {
        let (slots, value) = load(i);
        assert!(Arc::ptr_eq(&slots, &first[i].0) && Arc::ptr_eq(&value, &first[i].1));
    }
    load(4);
    for i in [0, 2, 3] {
        let (slots, value) = load(i);
        assert!(Arc::ptr_eq(&slots, &first[i].0) && Arc::ptr_eq(&value, &first[i].1));
    }
    let (slots, value) = load(1);
    assert!(!Arc::ptr_eq(&slots, &first[1].0) && !Arc::ptr_eq(&value, &first[1].1));
    assert_eq!(*value, 1);
}

#[test]
fn dropped_revisions_are_released_before_live_ones() {
    let memo = Memo::new();
    let live: Vec<_> = (0..3).map(Arc::new).collect();
    let kept: Vec<_> = live.iter().map(|r| memo.get(r, || **r)).collect();
    // Every reload replaces the previous one instead of a live revision.
    for reload in 10..20 {
        let revision = Arc::new(reload);
        let value = Arc::downgrade(&memo.get(&revision, || reload));
        assert_eq!(value.strong_count(), 1);
        drop(revision);
        memo.get(&Arc::new(0), || 0);
        assert_eq!(value.strong_count(), 0);
    }
    for (revision, value) in live.iter().zip(&kept) {
        assert!(Arc::ptr_eq(value, &memo.get(revision, || panic!())));
    }
}

#[test]
fn replaced_values_are_dropped_outside_the_lock() {
    static MEMO: Memo<Reenter> = Memo::new();
    struct Reenter(bool);
    impl Drop for Reenter {
        fn drop(&mut self) {
            if self.0 {
                MEMO.get(&Arc::new(()), || Reenter(false));
            }
        }
    }
    drop(MEMO.get(&Arc::new(()), || Reenter(true)));
    // The first revision is gone. Replacing it must not deadlock.
    MEMO.get(&Arc::new(()), || Reenter(false));
}
