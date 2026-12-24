//! Derive render() and render_into() for named structs with trusted HTML templates.
use proc_macro::TokenStream;
use quote::quote;
use std::{cell::RefCell, collections::BTreeSet, env, fs, path::PathBuf};
use syn::{Data, DeriveInput, Error, Fields, LitStr, Type, parse_macro_input};

// Compile and run the examples of the guides with cargo test.
#[cfg(doctest)]
#[doc = include_str!("../../README.md")]
struct Readme;
#[cfg(doctest)]
#[doc = include_str!("../../docs/reference.md")]
struct Reference;

#[proc_macro_derive(Template, attributes(template))]
pub fn derive_template(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input, false)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

/// Generate async methods for templates that explicitly await a value.
#[proc_macro_derive(AsyncTemplate, attributes(template))]
pub fn derive_async_template(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input, true)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

// Check fragments one at a time while their location is still known. The
// spans of a whole parsed block all point at the derive attribute.
fn check(rust: &str) -> Result<(), String> {
    syn::parse_str::<syn::Expr>(rust)
        .map(drop)
        .map_err(|e| e.to_string())
}

fn expand(input: &DeriveInput, asynchronous: bool) -> syn::Result<proc_macro2::TokenStream> {
    let name = &input.ident;
    let fail = |msg: &str| Error::new_spanned(name, msg);
    let Data::Struct(data) = &input.data else {
        return Err(fail("Template requires a named struct"));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(fail("Template requires named fields"));
    };
    let mut path = None;
    let mut source = None;
    let mut dir = None;
    let mut segmented = false;
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("template")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("segmented") {
                if segmented {
                    return Err(meta.error("duplicate template parameter"));
                }
                segmented = true;
                return Ok(());
            }
            let dest = if meta.path.is_ident("path") {
                &mut path
            } else if meta.path.is_ident("source") {
                &mut source
            } else if meta.path.is_ident("dir") {
                &mut dir
            } else {
                return Err(meta.error("expected path, source, dir or segmented"));
            };
            if dest.is_some() {
                return Err(meta.error("duplicate template parameter"));
            }
            *dest = Some(meta.value()?.parse::<LitStr>()?.value());
            Ok(())
        })?;
    }
    let manifest =
        env::var_os("CARGO_MANIFEST_DIR").ok_or_else(|| fail("missing CARGO_MANIFEST_DIR"))?;
    let root = PathBuf::from(manifest).join(dir.as_deref().unwrap_or("templates"));
    let dependencies = RefCell::new(BTreeSet::new());
    let load = |file: &str| -> Result<String, String> {
        let file = root.join(file);
        let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        dependencies.borrow_mut().insert(file);
        Ok(text)
    };
    // Errors in an inline source already point at its struct.
    let (text, entry) = match (source, path) {
        (Some(text), None) => (text, String::new()),
        (None, Some(file)) => (load(&file).map_err(|e| fail(&e))?, format!("{file}: ")),
        _ => {
            return Err(fail(
                "set exactly one of #[template(path = \"...\")] or #[template(source = \"...\")]",
            ));
        }
    };
    let block = steel_template_compiler::compile_checked(&text, load, check)
        .map_err(|e| fail(&format!("{entry}{e}")))?;
    let body = block
        .parse::<proc_macro2::TokenStream>()
        .map_err(|e| fail(&format!("{entry}invalid Rust in template: {e}")))?;
    let files = dependencies
        .into_inner()
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned());
    let bindings: Vec<_> = fields
        .named
        .iter()
        .filter_map(|field| {
            let id = field.ident.as_ref()?;
            if id == "out" {
                return None;
            }
            // Avoid borrowing slices twice. Path aliases and user-defined types
            // stay borrowed, so the derive never requires Clone or Copy.
            let copy = match &field.ty {
                Type::Reference(r) => r.mutability.is_none(),
                Type::Path(t) => t.path.get_ident().is_some_and(|i| {
                    matches!(
                        i.to_string().as_str(),
                        "bool"
                            | "char"
                            | "u8"
                            | "u16"
                            | "u32"
                            | "u64"
                            | "u128"
                            | "usize"
                            | "i8"
                            | "i16"
                            | "i32"
                            | "i64"
                            | "i128"
                            | "isize"
                            | "f32"
                            | "f64"
                    )
                }),
                _ => false,
            };
            let value = if copy {
                quote!(self.#id)
            } else {
                quote!(&self.#id)
            };
            Some(quote! {#[allow(unused_variables)] let #id = #value;})
        })
        .collect();
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let (modifier, into, render) = if asynchronous {
        (
            quote!(async),
            quote!(render_into_async),
            quote! {
                pub async fn render_pooled_async(&self) -> ::std::result::Result<::steel_template::RenderBuffer, ::std::fmt::Error> {
                    static HINT: ::steel_template::CapacityHint = ::steel_template::CapacityHint::new(256,256*1024);
                    let mut out = ::steel_template::RenderBuffer::with_capacity(HINT.capacity());
                    self.render_into_async(out.output()).await?;
                    HINT.observe(out.len());
                    Ok(out)
                }
                pub async fn render_async(&self) -> ::std::result::Result<::std::string::String, ::std::fmt::Error> {
                    static HINT: ::steel_template::CapacityHint = ::steel_template::CapacityHint::new(256,256*1024);
                    let mut out = ::std::string::String::with_capacity(HINT.capacity());
                    self.render_into_async(&mut out).await?;
                    HINT.observe(out.len());
                    Ok(out)
                }
            },
        )
    } else {
        (
            quote!(),
            quote!(render_into),
            quote! {
                pub fn render_pooled(&self) -> ::std::result::Result<::steel_template::RenderBuffer, ::std::fmt::Error> {
                    static HINT: ::steel_template::CapacityHint = ::steel_template::CapacityHint::new(256,256*1024);
                    HINT.render_pooled(|out|self.render_into(out))
                }
                pub fn render(&self)->::std::result::Result<::std::string::String,::std::fmt::Error>{
                    static HINT: ::steel_template::CapacityHint = ::steel_template::CapacityHint::new(256,256*1024);
                    HINT.render(|out|self.render_into(out))
                }
            },
        )
    };
    let parts=segmented.then(|| {
        let method=if asynchronous {quote!(render_segmented_async)} else {quote!(render_segmented)};
        quote!{
            pub #modifier fn #method(&self)->::std::result::Result<::steel_template::Segments,::std::fmt::Error>{
                static HINT: ::steel_template::CapacityHint = ::steel_template::CapacityHint::new(256,256*1024);
                let mut __steel_parts=::steel_template::Segments::with_capacity(HINT.capacity());
                {
                    let out=&mut __steel_parts;
                    #(#bindings)*
                    #body?;
                }
                HINT.observe(__steel_parts.len()-__steel_parts.shared_len());
                Ok(__steel_parts)
            }
        }
    });
    Ok(quote! {
        impl #impl_generics #name #ty_generics #where_clause {
            pub #modifier fn #into(&self, out:&mut ::std::string::String) -> ::std::fmt::Result {
                #(const _: &str = ::std::include_str!(#files);)*
                #(#bindings)*
                #body
            }
            #render
            #parts
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_name_the_template_file() {
        for (path, expected) in [
            ("broken.html", "broken.html: line 2: unsupported"),
            (
                "broken_parent.html",
                "broken_parent.html: \"broken.html\": line 2: unsupported",
            ),
        ] {
            let input = format!(
                r#"#[template(dir="tests/templates/invalid",path="{path}")] struct Broken {{}}"#
            );
            let input = syn::parse_str::<DeriveInput>(&input).unwrap();
            let error = expand(&input, false).unwrap_err().to_string();
            assert!(error.contains(expected), "{path}: {error}");
        }
    }

    #[test]
    fn invalid_expressions_report_their_line() {
        for fragment in [
            "{{ foo( }}",
            "{{ a b }}",
            "{{ }}",
            "{{ x // y }}",
            "{{ x; y }}",
            "{{ \"open }}",
            "{% let x %}{% let = 1 %}",
            "{% if a b %}{% endif %}",
            "{% if a %}{% else if %}{% endif %}",
            "{% for in x in y %}{% endfor %}",
            "{% for x in y z %}{% endfor %}",
            "{% match a b %}{% when _ %}{% endmatch %}",
            "{% match a %}{% when Some( %}{% endmatch %}",
        ] {
            let source = format!("first\n\n{fragment}");
            let input: DeriveInput = syn::parse_quote!(
                #[template(source = #source)]
                struct Broken {}
            );
            let error = expand(&input, false).unwrap_err().to_string();
            assert!(
                error.starts_with("line 3: invalid Rust in `"),
                "{fragment}: {error}"
            );
        }
    }

    #[test]
    fn valid_expressions_pass_the_syntax_check() {
        for source in [
            "{{ if a { 1 } else { 2 } }}{{ x.y().await }}{{ m!(\"{}\", a)|safe }}",
            "{% if let Some(x) = &a && x.ok() %}{% else if !b %}{% else %}{% endif %}",
            "{% let (a, mut b): (u8, _) = (1, 2) %}{% let Some(x) = y else { return Ok(()) } %}",
            "{% for (i, x) in S { a: 1 } %}{{ x }}{% else %}{% endfor %}",
            "{% match x %}{% when Some(1 | 2) if y %}{% when S { a, .. } %}{% when _ %}{% endmatch %}",
        ] {
            let input: DeriveInput = syn::parse_quote!(
                #[template(source = #source)]
                struct Valid {}
            );
            if let Err(error) = expand(&input, false) {
                panic!("{source}: {error}");
            }
        }
    }

    // Combine syntax fragments at random. The compiler must never panic, and
    // everything it accepts must be one complete Rust expression.
    #[test]
    fn random_templates_fail_cleanly_or_generate_valid_rust() {
        const PARTS: &[&str] = &[
            "text",
            " ",
            "\n",
            "Ж",
            "{",
            "}",
            "{{",
            "}}",
            "{%",
            "%}",
            "{#",
            "#}",
            "-",
            "|safe",
            "{{ x }}",
            "{{- x | safe -}}",
            "{{ x // y }}",
            "{{ x; y }}",
            "{# c -#}",
            "{#-#}",
            "{% raw %}",
            "{%- endraw -%}",
            "{% if a %}",
            "{% if let Some(b) = a -%}",
            "{% else %}",
            "{% else if b %}",
            "{% endif %}",
            "{% for x in y %}",
            "{{ _index }}",
            "{% endfor %}",
            "{% match x %}",
            "{% when 1 %}",
            "{% when _ %}",
            "{% endmatch %}",
            "{% let a = 1 %}",
            "{% block a %}",
            "{% endblock a %}",
            "{% endblock %}",
            "{% extends \"a\" %}",
            "{% include \"a\" %}",
            "{% include \"b\" %}",
            "{% revision %}",
            "{% endrevision %}",
        ];
        let load = |name: &str| match name {
            "a" => Ok("<{% block a %}{{ x }}{% endblock %}>".to_owned()),
            _ => Err("missing".to_owned()),
        };
        // A fixed xorshift seed keeps failures reproducible.
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |limit: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 32) as usize % limit
        };
        let mut accepted = 0;
        for _ in 0..50_000 {
            let source: String = (0..=next(7)).map(|_| PARTS[next(PARTS.len())]).collect();
            if let Ok(code) = steel_template_compiler::compile_checked(&source, load, check) {
                accepted += 1;
                if let Err(error) = syn::parse_str::<syn::Expr>(&code) {
                    panic!("{source:?}: {error}\n{code}");
                }
            }
        }
        assert!(accepted > 5_000, "only {accepted} templates were accepted");
    }

    #[test]
    fn rejects_ambiguous_or_missing_settings() {
        for (source, expected) in [
            ("struct Missing {}", "exactly one"),
            (
                r#"#[template(source="a",path="b")] struct Both {}"#,
                "exactly one",
            ),
            (
                r#"#[template(source="a",source="b")] struct Twice {}"#,
                "duplicate",
            ),
            (
                r#"#[template(source="",mode="html")] struct Unknown {}"#,
                "expected path",
            ),
            (
                r#"#[template(source="")] struct Tuple(u8);"#,
                "named fields",
            ),
            (
                r#"#[template(source="{% if a %}")] struct Broken {}"#,
                "missing endif",
            ),
            (
                r#"#[template(path="nonexistent-template.html")] struct Absent {}"#,
                "nonexistent-template.html",
            ),
        ] {
            let input = syn::parse_str::<DeriveInput>(source).unwrap();
            let error = expand(&input, false).unwrap_err().to_string();
            assert!(error.contains(expected), "{source}: {error}");
        }
    }
}
