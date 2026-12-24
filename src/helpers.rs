//! Opt-in build-time rules for trusted helper calls.
use std::collections::{HashMap, HashSet};

type Rewrite = fn(&[&str]) -> Option<String>;

/// Rules are matched on complete calls. Unknown expressions fall through to
/// the application adapter. Register only helpers with the documented purity.
#[derive(Default, Clone)]
pub struct Helpers {
    cached: HashSet<String>,
    grouped: bool,
    pub(crate) known: HashMap<String, bool>,
    conditions: HashSet<String>,
    methods: HashMap<String, Rewrite>,
    folded: HashMap<String, Rewrite>,
    writers: HashMap<String, Rewrite>,
    lists: HashMap<String, String>,
}

impl Helpers {
    /// Specialize a simple if/else by its exact, trimmed predicate in all
    /// templates, including layouts and includes. The caller must guarantee
    /// the result for every occurrence. Else-if chains and true if-let
    /// bindings remain dynamic. Discarded includes are never loaded.
    pub fn specialize(&mut self, predicate: &str, value: bool) -> &mut Self {
        self.known.insert(predicate.trim().into(), value);
        self
    }

    /// Permit automatic revision blocks around pure if/else branches.
    /// Register only predicates entirely determined by the immutable revision.
    pub fn cache_condition(&mut self, name: &str) -> &mut Self {
        self.conditions.insert(name.into());
        self
    }
    pub(crate) fn has_conditions(&self) -> bool {
        !self.conditions.is_empty()
    }
    pub(crate) fn stable_condition(&self, expr: &str) -> bool {
        expr.split("&&").all(|term| {
            let s = term.trim();
            self.literal_call(s.strip_prefix('!').unwrap_or(s).trim())
                .is_some_and(|(name, _)| self.conditions.contains(name))
        })
    }
    pub(crate) fn stable_value(&self, expr: &str) -> bool {
        self.literal_call(expr).is_some_and(|(name, args)| {
            self.cached.contains(name)
                || self
                    .folded
                    .get(name)
                    .is_some_and(|eval| eval(&args).is_some())
        })
    }

    /// Combine adjacent revision-pure values and literal text in one cached
    /// fragment. Dynamic values and control flow always end a group.
    pub fn group_fragments(&mut self) -> &mut Self {
        self.grouped = true;
        self
    }

    /// Rewrite zero-argument methods on simple field paths. The callback
    /// receives the receiver as its only argument. Opt in only when all
    /// matching receivers have compatible semantics.
    pub fn method_writer(&mut self, name: &str, emit: Rewrite) -> &mut Self {
        self.methods.insert(name.into(), emit);
        self
    }

    /// Cache rendered output for literal calls depending only on steel_revision.
    pub fn cache(&mut self, name: &str) -> &mut Self {
        self.cached.insert(name.into());
        self
    }
    /// Replace calls on simple string literals with a build-time result.
    /// Arguments are passed without quotes. Normal expression escaping applies.
    pub fn fold(&mut self, name: &str, eval: Rewrite) -> &mut Self {
        self.folded.insert(name.into(), eval);
        self
    }
    /// Generate an inline writer body using the variable __steel_writer.
    /// Arguments are simple Rust paths, decimal digits or quoted strings. Return None to skip.
    pub fn writer(&mut self, name: &str, emit: Rewrite) -> &mut Self {
        self.writers.insert(name.into(), emit);
        self
    }
    /// Memoize a `Vec<T>` in a direct for source or simple let binding. Use the
    /// Rust type of T. The binding borrows the cached Vec for this render.
    pub fn list(&mut self, name: &str, element: &str) -> &mut Self {
        self.lists.insert(name.into(), element.into());
        self
    }
    fn literal_call<'a>(&self, expr: &'a str) -> Option<(&'a str, Vec<&'a str>)> {
        let (name, args) = call(expr)?;
        let values = args
            .into_iter()
            .map(|a| a.strip_prefix('"')?.strip_suffix('"'))
            .collect::<Option<_>>()?;
        Some((name, values))
    }

    /// Compile a template, including its parent and all includes, with this
    /// rule set. Cache and list rules require steel_revision in render scope.
    pub fn compile(
        &self,
        source: &str,
        load: impl Fn(&str) -> Result<String, String>,
        adapt: impl Fn(&str) -> String,
    ) -> Result<String, String> {
        crate::compiler::compile_rules(
            source,
            crate::compiler::Env {
                load,
                rules: Some(self),
                check: &|_| Ok(()),
            },
            &adapt,
            |expr| {
                self.literal_call(expr)
                    .is_some_and(|(name, _)| self.cached.contains(name))
                    .then_some(self.grouped)
            },
            |expr| {
                let (name, args) = self.literal_call(expr)?;
                self.folded.get(name)?(&args)
            },
            |expr| {
                let (name, args) = call(expr)?;
                let body = if let Some(rule) = self.writers.get(name) {
                    rule(&args)?
                } else {
                    let (receiver, method) = name.rsplit_once('.')?;
                    if !args.is_empty() || !simple_path(receiver) {
                        return None;
                    }
                    self.methods.get(method)?(&[receiver])?
                };
                Some(format!(
                    "::steel_template::inline(|__steel_writer| {{ {body} }})"
                ))
            },
            |expr| {
                let (name, _) = self.literal_call(expr)?;
                let ty = self.lists.get(name)?;
                Some(format!(
                    "&*{{ static __STEEL_LIST: ::steel_template::Memo<::std::vec::Vec<{ty}>> = ::steel_template::Memo::new(); __STEEL_LIST.get(steel_revision, || {expr}) }}"
                ))
            },
        )
    }
}

// Accept only dotted paths, decimal digits and strings without Rust escapes. This is
// deliberately narrower than Rust syntax, so arbitrary expressions fall back.
fn call(expr: &str) -> Option<(&str, Vec<&str>)> {
    let (name, rest) = expr.strip_suffix(')')?.split_once('(')?;
    let mut tail = rest.trim();
    let mut args = Vec::new();
    while !tail.is_empty() {
        let end = if let Some(s) = tail.strip_prefix('"') {
            let end = s.find('"')?;
            if s[..end].contains('\\') {
                return None;
            }
            end + 2
        } else {
            let end = tail.find(',').unwrap_or(tail.len());
            let path = tail[..end].trim();
            if !(simple_path(path) || !path.is_empty() && path.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
            end
        };
        args.push(tail[..end].trim());
        tail = tail[end..].trim_start();
        if !tail.is_empty() {
            tail = tail.strip_prefix(',')?.trim_start();
        }
    }
    Some((name.trim(), args))
}

fn simple_path(path: &str) -> bool {
    path.split('.').all(|p| {
        p.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic())
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}
