use std::fmt;
use steel_template::{Render, Value, escape, escape_str, inline};

fn reference(input: &str) -> String {
    let mut s = String::new();
    for ch in input.chars() {
        match ch {
            '&' => s.push_str("&amp;"),
            '<' => s.push_str("&lt;"),
            '>' => s.push_str("&gt;"),
            '"' => s.push_str("&quot;"),
            '\'' => s.push_str("&#039;"),
            _ => s.push(ch),
        }
    }
    s
}

#[test]
fn escape_at_all_chunk_offsets() {
    for n in 0..128 {
        for prefix in ["x", "ф", "☀", "🦀"] {
            let input = format!("{}{}", prefix.repeat(n), "xyz".repeat(40));
            for ch in ['&', '<', '>', '"', '\'', 'Ж', '\0', '💡'] {
                let s = format!("{}{ch}{input}", prefix.repeat(n));
                let mut result = String::from("before");
                escape_str(&mut result, &s);
                assert_eq!(&result[6..], reference(&s));
            }
        }
    }
}

#[test]
fn escapes_whole_ascii_range_and_dense_input() {
    let s = (0..=127).map(char::from).collect::<String>();
    for input in [
        "".to_owned(),
        s.repeat(4),
        "<>&\"'".repeat(1000),
        "🦀".repeat(1000),
    ] {
        let mut result = String::new();
        Value(&input).render::<false>(&mut result).unwrap();
        assert_eq!(result, reference(&input));
        result.clear();
        Value(&&&input.as_str())
            .render::<true>(&mut result)
            .unwrap();
        assert_eq!(result, input);
    }
}

#[test]
fn primitive_values_match_display() {
    let mut result = String::new();
    macro_rules! check {
        ($($value:expr),+) => {$({
            let value = $value;
            result.clear();
            Value(&value).render::<false>(&mut result).unwrap();
            Value(&&value).render::<true>(&mut result).unwrap();
            assert_eq!(result, format!("{value}{value}"));
        })+}
    }
    check!(
        true,
        false,
        i8::MIN,
        i16::MIN,
        i32::MIN,
        i64::MIN,
        isize::MIN,
        u8::MAX,
        u16::MAX,
        u32::MAX,
        u64::MAX,
        usize::MAX,
        i128::MIN,
        u128::MAX
    );
    for power in 0..=19 {
        let n = 10u64.pow(power);
        check!(n - 1, n, n + 1);
    }
    for n in -10000..=10000 {
        check!(n);
    }
}

#[test]
fn fallback_keeps_display_semantics_and_errors() {
    struct Custom(bool);
    impl fmt::Display for Custom {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("<a")?;
            if self.0 {
                return Err(fmt::Error);
            }
            f.write_str(">&")
        }
    }
    let mut out = String::new();
    Value(&Custom(false)).render::<false>(&mut out).unwrap();
    Value(&Custom(false)).render::<true>(&mut out).unwrap();
    assert_eq!(out, "&lt;a&gt;&amp;<a>&");
    assert!(Value(&Custom(true)).render::<false>(&mut out).is_err());
    assert!(Value(&Custom(true)).render::<true>(&mut out).is_err());
}

#[test]
fn reference_chains_and_temporaries() {
    let mut out = String::new();
    let s = String::from("A&B");
    Value(&&&s).render::<false>(&mut out).unwrap();
    Value(&format!("<{}>", 1)).render::<true>(&mut out).unwrap();
    Value(&std::borrow::Cow::Borrowed("é&"))
        .render::<false>(&mut out)
        .unwrap();
    assert_eq!(out, "A&amp;B<1>é&amp;");
}

#[test]
fn inline_escapes_dynamic_text_inside_trusted_markup() {
    let user = "<ж & \"'🦀>";
    let block = steel_template::inline(|out| {
        out.push_str("<b>");
        out.text(user);
        out.push_str("</b>");
    });
    let mut buf = String::with_capacity(128);
    let original = buf.as_ptr();
    Value(&block).render::<true>(&mut buf).unwrap();
    assert_eq!(buf, format!("<b>{}</b>", reference(user)));
    assert_eq!(original, buf.as_ptr());
    buf.clear();
    Value(&block).render::<false>(&mut buf).unwrap();
    assert_eq!(buf, reference(&format!("<b>{user}</b>")));
}

#[test]
fn inline_numeric_boundaries() {
    for n in [i64::MIN, -100, -1, 0, 9, 10, 1234567890, i64::MAX] {
        for m in [0, 1, 9, 10, 99, 100, u32::MAX] {
            let mut out = String::new();
            Value(&steel_template::inline(|w| {
                w.integer(n);
                w.push_str("/");
                w.two_digits(m);
            }))
            .render::<false>(&mut out)
            .unwrap();
            assert_eq!(out, format!("{n}/{m:02}"));
        }
    }
}

#[test]
fn inline_write_fmt_respects_escaping() {
    let value = "<&>";
    use std::fmt::Write;
    let mut buf = String::from("prefix");
    Value(&steel_template::inline(|w| write!(w, "[{value}]").unwrap()))
        .render::<false>(&mut buf)
        .unwrap();
    assert_eq!(buf, "prefix[&lt;&amp;&gt;]");
}

#[test]
fn overlapping_escape_tail_and_small_numbers() {
    for n in 0..=64 {
        for ch in ["<", "&", "'", ">", "\"", "🦀", ""] {
            let s = format!("Ж{}{ch}", "x".repeat(n));
            let mut out = String::new();
            escape_str(&mut out, &s);
            assert_eq!(out, reference(&s));
        }
    }
    for n in -101..=101 {
        let mut out = String::new();
        Value(&n).render::<false>(&mut out).unwrap();
        assert_eq!(out, n.to_string());
    }
}

#[test]
fn mixed_ascii_in_every_scan_lane() {
    for n in [16, 17, 31, 32, 33, 47, 48, 49] {
        for i in 0..n {
            for b in 0u8..=127 {
                let mut bytes = vec![b'z'; n];
                bytes[i] = b;
                let s = std::str::from_utf8(&bytes).unwrap();
                let mut out = String::new();
                escape_str(&mut out, s);
                assert_eq!(out, reference(s), "{n} {i} {b}");
            }
        }
    }
}

#[test]
fn inline_characters_preserve_escape_policy() {
    for c in (0u8..=127).map(char::from).chain("🦀Ёß".chars()) {
        let mut out = String::new();
        let s = c.to_string();
        let write = steel_template::inline(|w| {
            w.text_char(c);
            w.push_str(&s);
        });
        Value(&write).render::<true>(&mut out).unwrap();
        assert_eq!(out, reference(&s) + &s);
        out.clear();
        Value(&write).render::<false>(&mut out).unwrap();
        assert_eq!(out, reference(&s).repeat(2));
    }
}

#[test]
fn digit_pairs_cover_boundaries_and_padding() {
    for n in (0..=10_010_u32).chain([u32::MAX]) {
        let mut out = String::new();
        Value(&n).render::<false>(&mut out).unwrap();
        Value(&steel_template::inline(|w| w.two_digits(n)))
            .render::<false>(&mut out)
            .unwrap();
        assert_eq!(out, format!("{n}{n:02}"));
    }
}

#[test]
fn short_and_sparse_escape_boundaries() {
    for size in 0..=40 {
        for offset in 0..=size {
            for special in ['&', '<', '>', '"', '\'', '🦀'] {
                let sample = format!(
                    "{}{special}{}",
                    "a".repeat(offset),
                    "x".repeat(size - offset)
                );
                let mut output = String::from("prefix");
                escape_str(&mut output, &sample);
                assert_eq!(&output[6..], reference(&sample));
                let mixed = format!(
                    "&{sample}{}<{sample}>'{}",
                    "Ж🦀".repeat(size),
                    "a".repeat(65)
                );
                output.clear();
                escape_str(&mut output, &mixed);
                assert_eq!(output, reference(&mixed));
            }
        }
    }
}

#[test]
fn decimal_prefix_and_zero_padded_suffix() {
    let mut out = String::new();
    for prefix in 1..=10_000_i64 {
        for suffix in [0, 1, 10, 99, 100, 1001, 9999] {
            let n = prefix * 10_000 + suffix;
            out.clear();
            Value(&n).render::<false>(&mut out).unwrap();
            Value(&inline(|w| w.integer(-n)))
                .render::<true>(&mut out)
                .unwrap();
            assert_eq!(out, format!("{n}-{n}"));
        }
    }
}

#[test]
fn non_displayable_output_errors_propagate() {
    struct Fallible;
    impl std::fmt::Display for Fallible {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            Err(std::fmt::Error)
        }
    }
    assert!(escape(&mut String::new(), &Fallible).is_err());
}

#[test]
fn grouped_preserves_sign_and_full_range() {
    for (n, expected) in [
        (0, "0"),
        (-99, "-99"),
        (1000, "1 000"),
        (1234567, "1 234 567"),
        (i64::MAX, "9 223 372 036 854 775 807"),
        (i64::MIN, "-9 223 372 036 854 775 808"),
    ] {
        let mut out = String::new();
        Value(&inline(|w| w.grouped(n)))
            .render::<false>(&mut out)
            .unwrap();
        assert_eq!(out, expected);
    }
}

#[test]
fn variants_respect_escaping_and_leave_misses_untouched() {
    let value = inline(|w| {
        assert!(!w.variant(&[], 0));
        assert!(!w.variant(&["unused"], usize::MAX));
        assert!(w.variant(&["a", "<b>★</b>"], 1));
    });
    let mut out = String::new();
    Value(&value).render::<false>(&mut out).unwrap();
    assert_eq!(out, "&lt;b&gt;★&lt;/b&gt;");
    out.clear();
    Value(&value).render::<true>(&mut out).unwrap();
    assert_eq!(out, "<b>★</b>");
}

#[test]
fn entities_and_unicode() {
    let mut out = String::from("prefix:");
    escape(&mut out, "Привет 👋<&>\"'").unwrap();
    assert_eq!(out, "prefix:Привет 👋&lt;&amp;&gt;&quot;&#039;");
}

#[test]
fn cow_strings_match_str() {
    use std::borrow::Cow;
    for text in [
        "",
        "a",
        "Ж & <b>",
        "long text without entities, then \"quotes\"",
    ] {
        for cow in [Cow::Borrowed(text), Cow::Owned(text.to_owned())] {
            let mut escaped = String::new();
            Value(&cow).render::<false>(&mut escaped).unwrap();
            assert_eq!(escaped, reference(text));
            let mut raw = String::new();
            Value(&&cow).render::<true>(&mut raw).unwrap();
            assert_eq!(raw, text);
        }
    }
}
