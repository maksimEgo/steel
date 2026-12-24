//! Runtime for templates compiled by the derive macro or in build.rs.
mod buffer;
mod segments;
pub use buffer::RenderBuffer;
pub use segments::{Output, Segment, Segments};
mod cache;
pub use cache::{CapacityHint, FlagCache, Flags, Memo, SnapshotCache};
use std::fmt::{self, Write};
pub use steel_template_compiler::{
    Helpers, build, compile, compile_cached, compile_optimized, split_layout,
};
#[cfg(feature = "derive")]
pub use steel_template_derive::{AsyncTemplate, Template};

// Compile and run the examples of the guides with cargo test.
#[cfg(all(doctest, feature = "derive"))]
#[doc = include_str!("../README.md")]
struct Readme;
#[cfg(all(doctest, feature = "derive"))]
#[doc = include_str!("../docs/reference.md")]
struct Reference;

// The low bit distinguishes & from apostrophe, and bit 1 distinguishes
// < from >. Independent reductions let LLVM compare all lanes at once.
// Only split UTF-8 at an actual ASCII match.
#[inline(always)]
fn clean_chunk<const N: usize>(chunk: &[u8; N]) -> bool {
    let contains = |mask: u8, target: u8| {
        chunk
            .iter()
            .fold(false, |found, &b| found | ((b | mask) == target))
    };
    !(contains(0, b'"') | contains(1, b'\'') | contains(2, b'>'))
}

/// Append HTML-escaped text, copying an unchanged string in a single write.
#[inline(never)]
pub fn escape_str(out: &mut String, s: &str) {
    let bytes = s.as_bytes();
    if let Some(offset) = suspect(bytes) {
        escape_from(out, s, offset);
    } else {
        out.push_str(s);
    }
}

// Return the start of a possibly dirty byte range. The offset can be
// inside a codepoint, so only use it for byte indexing.
#[inline(always)]
fn suspect(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 16 {
        let Some(first) = bytes.first_chunk::<8>() else {
            return Some(0);
        };
        if !clean_chunk(first) {
            return Some(0);
        }
        return (bytes.len() > 8 && !clean_chunk(bytes.last_chunk::<8>().unwrap())).then_some(8);
    }
    let (chunks, tail) = bytes.as_chunks::<16>();
    for (i, chunk) in chunks.iter().enumerate() {
        if !clean_chunk(chunk) {
            return Some(i * 16);
        }
    }
    (!tail.is_empty() && !clean_chunk(bytes.last_chunk::<16>().unwrap()))
        .then_some(bytes.len() - tail.len())
}

#[inline(never)]
fn escape_from(out: &mut String, s: &str, mut i: usize) {
    let bytes = s.as_bytes();
    let mut start = 0;
    while i < bytes.len() {
        let end = (i + 32).min(bytes.len());
        for (j, &byte) in bytes[i..end].iter().enumerate() {
            let entity = match byte {
                b'&' => "&amp;",
                b'<' => "&lt;",
                b'>' => "&gt;",
                b'"' => "&quot;",
                39 => "&#039;",
                _ => continue,
            };
            let at = i + j;
            if at > start {
                out.push_str(&s[start..at]);
            }
            out.push_str(entity);
            start = at + 1;
        }
        i = end;
        if bytes.len() - i >= 16 {
            let Some(skip) = suspect(&bytes[i..]) else {
                break;
            };
            i += skip;
        }
    }
    out.push_str(&s[start..]);
}

struct Html<'a>(&'a mut String);
impl Write for Html<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        escape_str(self.0, s);
        Ok(())
    }
}

/// Write HTML text or a quoted attribute without allocating a temporary string.
#[inline]
pub fn escape(out: &mut String, value: &(impl fmt::Display + ?Sized)) -> fmt::Result {
    write!(Html(out), "{value}")
}

// Method lookup prefers Value<T> over &Value<T>. This selects the direct
// implementation at the call site while keeping arbitrary Display types usable.
#[doc(hidden)]
pub struct Value<'a, T: ?Sized>(pub &'a T);

#[doc(hidden)]
pub trait Render {
    fn render<const RAW: bool>(self, out: &mut impl Output) -> fmt::Result;
}

impl<T: fmt::Display + ?Sized> Render for &Value<'_, T> {
    #[inline]
    fn render<const RAW: bool>(self, out: &mut impl Output) -> fmt::Result {
        let out = out.dynamic();
        if RAW {
            write!(out, "{}", self.0)
        } else {
            escape(out, self.0)
        }
    }
}

trait Direct {
    fn append<const RAW: bool>(&self, out: &mut String);
}

impl<T: Direct + ?Sized> Render for Value<'_, T> {
    #[inline]
    fn render<const RAW: bool>(self, out: &mut impl Output) -> fmt::Result {
        let out = out.dynamic();
        self.0.append::<RAW>(out);
        Ok(())
    }
}

impl<T: Direct + ?Sized> Direct for &T {
    #[inline]
    fn append<const RAW: bool>(&self, out: &mut String) {
        T::append::<RAW>(*self, out);
    }
}

impl Direct for str {
    #[inline]
    fn append<const RAW: bool>(&self, out: &mut String) {
        if RAW {
            out.push_str(self);
        } else {
            escape_str(out, self);
        }
    }
}

impl Direct for String {
    #[inline]
    fn append<const RAW: bool>(&self, out: &mut String) {
        self.as_str().append::<RAW>(out);
    }
}

impl Direct for std::borrow::Cow<'_, str> {
    #[inline]
    fn append<const RAW: bool>(&self, out: &mut String) {
        str::append::<RAW>(self, out);
    }
}

impl Direct for bool {
    #[inline]
    fn append<const RAW: bool>(&self, out: &mut String) {
        out.push_str(if *self { "true" } else { "false" });
    }
}

// Static digit pairs avoid temporary buffers and repeated UTF-8 validation.
const PAIRS: [&str; 100] = [
    "00", "01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "12", "13", "14", "15",
    "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31",
    "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47",
    "48", "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63",
    "64", "65", "66", "67", "68", "69", "70", "71", "72", "73", "74", "75", "76", "77", "78", "79",
    "80", "81", "82", "83", "84", "85", "86", "87", "88", "89", "90", "91", "92", "93", "94", "95",
    "96", "97", "98", "99",
];

#[inline]
fn decimal(out: &mut String, n: u64) {
    if n < 10 {
        out.push((b'0' + n as u8) as char);
    } else if n < 100 {
        out.push_str(PAIRS[n as usize]);
    } else if n < 10_000 {
        let high = (n / 100) as usize;
        if high < 10 {
            out.push((b'0' + high as u8) as char)
        } else {
            out.push_str(PAIRS[high])
        }
        out.push_str(PAIRS[(n % 100) as usize]);
    } else {
        decimal_long(out, n);
    }
}

#[inline(never)]
fn decimal_long(out: &mut String, mut n: u64) {
    // Split medium IDs into a variable-width prefix and four padded digits.
    // Keep this on the slow path to preserve inlining for small integers.
    if n < 100_000_000 {
        let n = n as u32;
        let high = n / 10_000;
        if high >= 100 {
            if high < 1000 {
                out.push((b'0' + (high / 100) as u8) as char);
            } else {
                out.push_str(PAIRS[(high / 100) as usize]);
            }
            out.push_str(PAIRS[(high % 100) as usize]);
        } else if high >= 10 {
            out.push_str(PAIRS[high as usize]);
        } else {
            out.push((b'0' + high as u8) as char);
        }
        let low = n % 10_000;
        out.push_str(PAIRS[(low / 100) as usize]);
        out.push_str(PAIRS[(low % 100) as usize]);
        return;
    }
    let mut buf = [0; 20];
    let mut pos = buf.len();
    while n >= 100 {
        let pair = (n % 100) as u8;
        n /= 100;
        pos -= 2;
        buf[pos] = b'0' + pair / 10;
        buf[pos + 1] = b'0' + pair % 10;
    }
    if n >= 10 {
        pos -= 1;
        buf[pos] = b'0' + n as u8 % 10;
        n /= 10;
    }
    buf[pos - 1] = b'0' + n as u8;
    out.push_str(std::str::from_utf8(&buf[pos - 1..]).expect("decimal digits"));
}

macro_rules! integers {
    ($($ty:ty),*) => {$(
        impl Direct for $ty {
            #[inline]
            fn append<const RAW: bool>(&self, out: &mut String) {
                let n = *self as i128;
                if n.unsigned_abs() >= 10_000_000_000 {
                    write!(out, "{}", self).expect("String writes cannot fail");
                    return;
                }
                if n < 0 { out.push('-'); }
                decimal(out, n.unsigned_abs() as u64);
            }
        }
    )*};
}
integers!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

/// A formatter that writes into the template buffer without constructing
/// a temporary String. Template autoescaping still applies.
pub struct Inline<F>(F);

pub fn inline<F: Fn(&mut Writer<'_>)>(write: F) -> Inline<F> {
    Inline(write)
}

/// A template-scoped writer. Escaping is chosen by the compiled expression.
pub struct Writer<'a> {
    out: &'a mut String,
    raw: bool,
}

impl Writer<'_> {
    /// Write a precomputed component using the current escaping mode.
    /// Missing variants leave the output untouched for a dynamic fallback.
    #[inline]
    #[must_use]
    pub fn variant(&mut self, variants: &'static [&'static str], index: usize) -> bool {
        if let Some(html) = variants.get(index) {
            self.push_str(html);
            true
        } else {
            false
        }
    }

    /// Write literal markup only in a trusted |safe context. In a normal
    /// expression the entire value is escaped.
    #[inline(always)]
    pub fn push_str(&mut self, s: &str) {
        if self.raw {
            self.out.push_str(s);
        } else if let [byte] = s.as_bytes() {
            self.text_char(char::from(*byte));
        } else {
            self.text(s);
        }
    }

    /// Escape one Unicode scalar even inside a trusted markup writer.
    #[inline]
    pub fn text_char(&mut self, c: char) {
        match c {
            '&' => self.out.push_str("&amp;"),
            '<' => self.out.push_str("&lt;"),
            '>' => self.out.push_str("&gt;"),
            '"' => self.out.push_str("&quot;"),
            '\'' => self.out.push_str("&#039;"),
            _ => self.out.push(c),
        }
    }

    /// Always escape dynamic HTML text, even inside a |safe helper.
    #[inline]
    pub fn text(&mut self, s: &str) {
        escape_str(self.out, s);
    }

    #[inline]
    pub fn integer(&mut self, n: i64) {
        if n < 0 {
            self.out.push('-');
        }
        decimal(self.out, n.unsigned_abs());
    }

    /// Insert a space between groups of three digits, without a temporary String.
    pub fn grouped(&mut self, n: i64) {
        let mut digits = [0u8; 25];
        let mut i = digits.len();
        let mut value = n.unsigned_abs();
        loop {
            i -= 1;
            digits[i] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
            if (digits.len() - i) % 4 == 3 {
                i -= 1;
                digits[i] = b' ';
            }
        }
        if n < 0 {
            self.out.push('-');
        }
        self.out
            .push_str(std::str::from_utf8(&digits[i..]).expect("ASCII digits"));
    }

    /// Decimal with a minimum width of two, including leading zero.
    #[inline]
    pub fn two_digits(&mut self, n: u32) {
        if let Some(pair) = PAIRS.get(n as usize) {
            self.out.push_str(pair);
        } else {
            decimal(self.out, u64::from(n));
        }
    }
}

impl fmt::Write for Writer<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

impl<F: Fn(&mut Writer<'_>)> Direct for Inline<F> {
    #[inline]
    fn append<const RAW: bool>(&self, out: &mut String) {
        (self.0)(&mut Writer { out, raw: RAW });
    }
}
