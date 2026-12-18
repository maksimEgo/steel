use steel_template::{CapacityHint, RenderBuffer};

#[test]
fn recycles_only_after_drop_and_keeps_one_spare() {
    std::thread::spawn(|| {
        let mut first = RenderBuffer::with_capacity(1024);
        first.output().push_str("private");
        let ptr = first.as_ptr();
        let mut second = RenderBuffer::with_capacity(8);
        second.output().push_str("other");
        assert_ne!(ptr, second.as_ptr());
        assert_eq!(first.as_str(), "private");
        drop(first);
        drop(second);
        let again = RenderBuffer::with_capacity(512);
        assert_eq!(ptr, again.as_ptr());
        assert!(again.is_empty());
        assert!(again.capacity() >= 1024);
        let empty = RenderBuffer::with_capacity(0);
        assert_eq!(empty.capacity(), 0);
    })
    .join()
    .unwrap();
}

#[test]
fn oversized_buffers_do_not_displace_the_spare() {
    std::thread::spawn(|| {
        let first = RenderBuffer::with_capacity(128);
        let ptr = first.as_ptr();
        drop(first);
        drop(RenderBuffer::with_capacity(RenderBuffer::RETAIN_LIMIT + 1));
        let small = RenderBuffer::with_capacity(64);
        assert_eq!(small.as_ptr(), ptr);
        let mut grown = RenderBuffer::with_capacity(16);
        grown.output().reserve(RenderBuffer::RETAIN_LIMIT + 1);
        drop(grown);
        assert_eq!(RenderBuffer::with_capacity(0).capacity(), 0);
    })
    .join()
    .unwrap();
}

#[test]
fn nested_render_and_failures_leave_an_empty_buffer() {
    let hint = CapacityHint::new(256, 4096);
    let result = hint.render_pooled(|out| {
        out.push_str("not emitted");
        let inner = hint
            .render_pooled(|nested| {
                assert!(nested.is_empty());
                nested.push_str("nested");
                Ok::<_, ()>(())
            })
            .unwrap();
        assert_eq!(inner.as_str(), "nested");
        assert_eq!(out, "not emitted");
        Err("invalid")
    });
    assert_eq!(result.err(), Some("invalid"));
    let next = hint
        .render_pooled(|s| {
            assert!(s.is_empty());
            Ok::<_, ()>(())
        })
        .unwrap();
    assert!(next.is_empty());
}

#[test]
fn detach_and_move_between_threads() {
    let mut buffer = RenderBuffer::with_capacity(64);
    buffer.output().push_str("steel");
    let ptr = buffer.as_ptr();
    let text = std::thread::spawn(move || buffer.into_string())
        .join()
        .unwrap();
    assert_eq!(text, "steel");
    assert_eq!(ptr, text.as_ptr());
}
