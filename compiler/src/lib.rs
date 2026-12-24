//! Compile trusted, local HTML templates to Rust expressions at build time.
//!
//! Generated code calls the `steel-template` runtime, which also re-exports
//! this API for build scripts.
mod compiler;
mod helpers;
#[doc(hidden)]
pub use compiler::compile_checked;
pub use compiler::{build, compile, compile_cached, compile_optimized, split_layout};
pub use helpers::Helpers;

// Escape constants folded at build time. The output has to match escape_str
// in the runtime, which cannot be used here without a dependency cycle.
fn escape_constant(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn constants_escape_like_the_runtime() {
        let text: String = (0..=0x24F).filter_map(char::from_u32).collect();
        let (mut constant, mut runtime) = (String::new(), String::new());
        super::escape_constant(&mut constant, &text);
        steel_template::escape_str(&mut runtime, &text);
        assert_eq!(constant, runtime);
    }
}
