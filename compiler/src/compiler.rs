use std::collections::{HashMap, HashSet};
use std::fmt::Write;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy)]
enum Token<'a> {
    Text(&'a str),
    Value(&'a str),
    Tag(&'a str),
    Scope,
    InferredRevision,
}

#[derive(Clone, Copy)]
struct Located<'a> {
    kind: Token<'a>,
    line: usize,
    // Set for tokens of a parent layout, which are emitted together with
    // overrides from the page. Includes add their name to the whole error.
    file: Option<&'a str>,
}

impl<'a> Located<'a> {
    fn new(kind: Token<'a>, line: usize) -> Self {
        Self {
            kind,
            line,
            file: None,
        }
    }
    /// Prefix an error from an included file with the path leading to it.
    fn within(&self, include: &str, error: &str) -> String {
        match self.file {
            Some(file) => format!("{file}: {include}: {error}"),
            None => format!("{include}: {error}"),
        }
    }
}

impl std::fmt::Display for Located<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(file) = self.file {
            write!(f, "{file}: ")?;
        }
        write!(f, "line {}", self.line)
    }
}

fn parts(tag: &str) -> (&str, &str) {
    let (op, arg) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
    (op, arg.trim_start())
}

// Split off a trailing safe filter. A logical or with a variable named safe
// remains an expression.
fn safe_filter(value: &str) -> (&str, bool) {
    value
        .strip_suffix("safe")
        .and_then(|v| v.trim_end().strip_suffix('|'))
        .filter(|v| !v.ends_with('|'))
        .map_or((value, false), |v| (v.trim_end(), true))
}

// A dash next to a delimiter trims the whitespace on that side of the tag.
fn trim_marks(body: &str) -> (bool, &str, bool) {
    let (left, body) = match body.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, body),
    };
    let (body, right) = match body.strip_suffix('-') {
        Some(rest) => (rest, true),
        None => (body, false),
    };
    (left, body.trim(), right)
}

fn lex(mut input: &str) -> Result<Vec<Located<'_>>> {
    let mut tokens = Vec::new();
    let mut line = 1;
    while let Some(i) = input.match_indices('{').find_map(|(i, _)| {
        matches!(input.as_bytes().get(i + 1), Some(b'{' | b'%' | b'#')).then_some(i)
    }) {
        let text = &input[..i];
        let text_line = line;
        line += text.matches('\n').count();
        input = &input[i..];
        let mark = &input[..2];
        let end = match mark {
            "{{" => "}}",
            "{%" => "%}",
            _ => "#}",
        };
        let (body, mut tail) = input[2..]
            .split_once(end)
            .ok_or_else(|| format!("line {line}: missing {end}"))?;
        let (left, body, mut right) = trim_marks(body);
        let text = if left { text.trim_end() } else { text };
        if !text.is_empty() {
            tokens.push(Located::new(Token::Text(text), text_line));
        }
        let kind = match mark {
            "{{" => Some(Token::Value(body)),
            "{%" if body == "raw" => {
                let raw = tail;
                let (text, rest, trim) = raw
                    .match_indices("{%")
                    .find_map(|(pos, _)| {
                        let (tag, rest) = raw[pos + 2..].split_once("%}")?;
                        let (left, name, trim) = trim_marks(tag);
                        let text = &raw[..pos];
                        let text = if left { text.trim_end() } else { text };
                        (name == "endraw").then_some((text, rest, trim))
                    })
                    .ok_or_else(|| format!("line {line}: missing endraw"))?;
                let text = if right { text.trim_start() } else { text };
                right = trim;
                tail = rest;
                Some(Token::Text(text))
            }
            "{%" => Some(Token::Tag(body)),
            _ => None,
        };
        if right {
            tail = tail.trim_start();
        }
        if let Some(kind) = kind {
            tokens.push(Located::new(kind, line));
        }
        line += input[..input.len() - tail.len()].matches('\n').count();
        input = tail;
    }
    if !input.is_empty() {
        tokens.push(Located::new(Token::Text(input), line));
    }
    Ok(tokens)
}

// Mark dead ranges before resolving includes or assigning fragment slots.
// Keep a lexical scope for local bindings in the selected arm.
fn validate_and_specialize(
    tokens: &mut Vec<Located<'_>>,
    rules: Option<&crate::Helpers>,
) -> Result<()> {
    struct Frame {
        end: &'static str,
        start: usize,
        branch: Option<usize>,
        known: Option<bool>,
    }
    let mut stack = Vec::<Frame>::new();
    let mut skip = vec![0; tokens.len()];
    for i in 0..tokens.len() {
        let line = tokens[i].line;
        let Token::Tag(tag) = tokens[i].kind else {
            continue;
        };
        let (op, arg) = parts(tag);
        match op {
            "if" | "for" | "block" | "revision" | "match" => {
                let end = match op {
                    "if" => "endif",
                    "for" => "endfor",
                    "block" => "endblock",
                    "match" => "endmatch",
                    _ => "endrevision",
                };
                if op == "block" && (arg.is_empty() || arg.contains(char::is_whitespace)) {
                    return Err(format!("line {line}: expected a block name"));
                }
                if op == "block" && stack.iter().any(|f| f.end == "endblock") {
                    return Err(format!("line {line}: nested blocks are unsupported"));
                }
                let known = rules.and_then(|r| r.known.get(arg)).copied().filter(|v| {
                    // A true let-chain can introduce bindings anywhere in
                    // the predicate. Conservatively keep such chains intact.
                    op == "if"
                        && (!*v
                            || !arg
                                .split(|c: char| !c.is_alphanumeric() && c != '_')
                                .any(|word| word == "let"))
                });
                stack.push(Frame {
                    end,
                    start: i,
                    branch: None,
                    known,
                });
            }
            "else" => {
                let f = stack
                    .last_mut()
                    .ok_or_else(|| format!("line {line}: unexpected else"))?;
                if f.branch.is_some() || !matches!(f.end, "endif" | "endfor") {
                    return Err(format!("line {line}: unexpected {tag}"));
                }
                if arg.is_empty() {
                    f.branch = Some(i);
                } else if f.end == "endif" && parts(arg).0 == "if" {
                    f.known = None;
                } else {
                    return Err(format!("line {line}: unexpected {tag}"));
                }
            }
            "endif" | "endfor" | "endblock" | "endrevision" | "endmatch" => {
                let f = stack
                    .pop()
                    .filter(|f| f.end == op && (arg.is_empty() || op == "endblock"))
                    .ok_or_else(|| format!("line {line}: unexpected {tag}"))?;
                if op == "endblock" && !arg.is_empty() {
                    let Token::Tag(open) = tokens[f.start].kind else {
                        unreachable!()
                    };
                    let name = parts(open).1;
                    if name != arg {
                        return Err(format!("line {line}: expected endblock {name}, got {tag}"));
                    }
                    tokens[i].kind = Token::Tag("endblock");
                }
                if let Some(keep_first) = f.known {
                    tokens[f.start].kind = Token::Scope;
                    match (keep_first, f.branch) {
                        (true, Some(mid)) => skip[mid] = i,
                        (false, Some(mid)) => skip[f.start + 1] = mid + 1,
                        (false, None) => skip[f.start] = i + 1,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(f) = stack.pop() {
        return Err(format!("line {}: missing {}", tokens[f.start].line, f.end));
    }
    let mut resume = 0;
    let mut index = 0;
    tokens.retain(|_| {
        let current = index;
        index += 1;
        if current < resume {
            return false;
        }
        resume = skip[current];
        resume == 0
    });
    Ok(())
}

// A candidate survives only when every expression in both branches is
// revision-pure. A rejected parent may still contain eligible children.
fn regions<'a>(
    mut tokens: Vec<Located<'a>>,
    rules: Option<&crate::Helpers>,
) -> Result<Vec<Located<'a>>> {
    validate_and_specialize(&mut tokens, rules)?;
    let Some(rules) = rules.filter(|r| r.has_conditions()) else {
        return Ok(tokens);
    };
    let mut ends = vec![0; tokens.len()];
    let mut stack = Vec::<(usize, bool)>::new();
    let mut explicit = 0usize;
    for (i, token) in tokens.iter().enumerate() {
        let pure = match token.kind {
            Token::Text(_) => true,
            Token::Value(v) => rules.stable_value(safe_filter(v).0),
            Token::Tag("revision") | Token::InferredRevision => {
                explicit += 1;
                false
            }
            Token::Tag("endrevision") => {
                explicit = explicit.saturating_sub(1);
                false
            }
            Token::Scope => {
                stack.push((i, false));
                continue;
            }
            Token::Tag("else") => true,
            Token::Tag("endif") => {
                if let Some((start, ok)) = stack.pop() {
                    if ok {
                        ends[start] = i + 1;
                    }
                    ok
                } else {
                    false
                }
            }
            Token::Tag(t) if parts(t).0 == "if" => {
                stack.push((i, explicit == 0 && rules.stable_condition(parts(t).1)));
                continue;
            }
            Token::Tag(t) => {
                let (op, arg) = parts(t);
                let (branch, cond) = parts(arg);
                op == "else" && branch == "if" && rules.stable_condition(cond)
            }
        };
        if !pure && let Some((_, ok)) = stack.last_mut() {
            *ok = false;
        }
    }
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        if ends[i] == 0 {
            out.push(tokens[i]);
            i += 1;
            continue;
        }
        let start = i;
        i = ends[i];
        // Combine neighboring invariant branches separated by literal HTML.
        let mut next = i;
        while next < tokens.len() {
            if ends[next] > 0 {
                i = ends[next];
                next = i;
            } else if matches!(tokens[next].kind, Token::Text(_)) {
                next += 1;
            } else {
                break;
            }
        }
        out.push(Located::new(Token::InferredRevision, tokens[start].line));
        out.extend_from_slice(&tokens[start..i]);
        out.push(Located::new(Token::Tag("endrevision"), tokens[i - 1].line));
    }
    Ok(out)
}

fn filename(s: &str) -> Result<&str> {
    s.strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| format!("expected quoted filename: {s}"))
}

/// Return a Rust expression of type fmt::Result. The caller provides
/// `out: &mut String`, the template scope and a loader for trusted files.
/// The adapter can translate application-specific expression conventions.
pub fn compile(
    source: &str,
    load: impl Fn(&str) -> Result<String>,
    adapt: impl Fn(&str) -> String,
) -> Result<String> {
    compile_cached(source, load, adapt, |_| false)
}

/// Select pure expressions by their original source before adaptation.
/// Only select expressions determined entirely by an immutable snapshot.
/// Generated code with selected values expects `steel_revision: &Arc<T>`.
/// Each distinct Arc allocation invalidates the cached HTML.
pub fn compile_cached(
    source: &str,
    load: impl Fn(&str) -> Result<String>,
    adapt: impl Fn(&str) -> String,
    select: impl Fn(&str) -> bool,
) -> Result<String> {
    compile_optimized(source, load, adapt, select, |_| None)
}

/// Fold explicitly selected constants into Rust literals at build time.
/// The callback returns plain text, escaped once unless the expression uses |safe.
/// Never evaluate expressions depending on runtime data here.
pub fn compile_optimized(
    source: &str,
    load: impl Fn(&str) -> Result<String>,
    adapt: impl Fn(&str) -> String,
    select: impl Fn(&str) -> bool,
    constant: impl Fn(&str) -> Option<String>,
) -> Result<String> {
    compile_rules(
        source,
        Env {
            load,
            rules: None,
            check: &|_| Ok(()),
        },
        adapt,
        |expr| select(expr).then_some(false),
        constant,
        |_| None,
        |_| None,
    )
}

/// Used by the derive macro. Compile plain Rust templates and pass every
/// fragment to `check` as one complete Rust expression, so that syntax errors
/// are reported with the template file and line.
#[doc(hidden)]
pub fn compile_checked(
    source: &str,
    load: impl Fn(&str) -> Result<String>,
    check: impl Fn(&str) -> Result<()>,
) -> Result<String> {
    compile_rules(
        source,
        Env {
            load,
            rules: None,
            check: &check,
        },
        str::to_owned,
        |_| None,
        |_| None,
        |_| None,
        |_| None,
    )
}

/// Template sources and the build rules shared by a page, its parent and includes.
pub(crate) struct Env<'a, F> {
    pub load: F,
    pub rules: Option<&'a crate::Helpers>,
    pub check: &'a dyn Fn(&str) -> Result<()>,
}

pub(crate) fn compile_rules(
    source: &str,
    env: Env<impl Fn(&str) -> Result<String>>,
    adapt: impl Fn(&str) -> String,
    select: impl Fn(&str) -> Option<bool>,
    constant: impl Fn(&str) -> Option<String>,
    writer: impl Fn(&str) -> Option<String>,
    list: impl Fn(&str) -> Option<String>,
) -> Result<String> {
    let adapt_tag = |kind: &str, arg: &str| {
        if kind == "for"
            && let Some(value) = list(arg)
        {
            return value;
        }
        if kind == "let"
            && let Some((name, expr)) = arg.split_once('=')
            && name
                .trim()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && let Some(value) = list(expr.trim())
        {
            return format!("{name}= {value}");
        }
        adapt(arg)
    };
    let mut slots = HashMap::new();
    let mut group = String::new();
    // A boundary flushes all pending output before branches, includes,
    // unregistered values and the end of each lexical scope.
    let mut emit_value = |code: &mut String, pending: &mut String, emission: Emission| {
        let value = match emission {
            Emission::Value(expr, raw) => Some((expr, raw)),
            _ => None,
        };
        if let Some((expr, raw)) = value
            && let Some(text) = constant(expr)
        {
            if raw {
                pending.push_str(&text);
            } else {
                crate::escape_constant(pending, &text);
            }
            return;
        }
        let dynamic = value.map(|(expr, raw)| {
            let rust = writer(expr).unwrap_or_else(|| adapt(expr));
            (
                expr,
                raw,
                format!("::steel_template::Value(&({rust}))"),
                select(expr),
            )
        });
        if let Some((_, raw, rust, Some(true))) = &dynamic {
            push_literal(&mut group, pending);
            pending.clear();
            writeln!(group, "{rust}.render::<{raw}>(out)?;").unwrap();
            return;
        }
        if group.is_empty() {
            push_literal(code, pending);
        } else {
            push_literal(&mut group, pending);
            let next = slots.len();
            let index = slots.entry((group.clone(), None)).or_insert(next);
            writeln!(
                code,
                "__steel_slots.append({index}, out, |out| {{ {group} Ok(()) }})?;"
            )
            .unwrap();
            group.clear();
        }
        pending.clear();
        if matches!(emission, Emission::Revision) {
            let index = slots.len();
            // The NUL prefix cannot occur in generated fragment code.
            slots.insert((format!("\0{index}"), None), index);
            writeln!(code, "__steel_slots.append({index}, out, |out| {{").unwrap();
        }
        if let Some((expr, raw, rust, cache)) = dynamic {
            if cache.is_some() {
                let next = slots.len();
                let index = slots.entry((expr.to_owned(), Some(raw))).or_insert(next);
                writeln!(code, "__steel_slots.append({index}, out, |__steel_buf| {rust}.render::<{raw}>(__steel_buf))?;").unwrap();
            } else {
                writeln!(code, "{rust}.render::<{raw}>(out)?;").unwrap();
            }
        }
    };
    let tokens = regions(lex(source)?, env.rules)?;
    let mut code = String::new();
    let first = tokens
        .iter()
        .position(|t| !matches!(t.kind, Token::Text(s) if s.trim().is_empty()));
    if let Some(start) = first
        && let Token::Tag(tag) = tokens[start].kind
        && let ("extends", parent) = parts(tag)
    {
        let line = tokens[start].line;
        let base = filename(parent)
            .and_then(&env.load)
            .map_err(|e| format!("line {line}: {e}"))?;
        let parent_tokens = lex(&base).map_err(|e| format!("{parent}: {e}"))?;
        // A block in a specialized-away branch is still a valid override.
        let names: HashSet<_> = parent_tokens
            .iter()
            .filter_map(|t| match t.kind {
                Token::Tag(tag) if parts(tag).0 == "block" => Some(parts(tag).1),
                _ => None,
            })
            .collect();
        let mut parent_tokens =
            regions(parent_tokens, env.rules).map_err(|e| format!("{parent}: {e}"))?;
        for token in &mut parent_tokens {
            token.file = Some(parent);
        }
        let mut blocks = HashMap::new();
        let mut pos = start + 1;
        while pos < tokens.len() {
            let line = tokens[pos].line;
            match tokens[pos].kind {
                Token::Text(t) if t.trim().is_empty() => pos += 1,
                Token::Tag(t) if parts(t).0 == "block" => {
                    let name = parts(t).1;
                    if !names.contains(name) {
                        return Err(format!("line {line}: unknown block {name} in {parent}"));
                    }
                    let end = block_end(&tokens, pos)?;
                    if blocks.insert(name, &tokens[pos + 1..end]).is_some() {
                        return Err(format!("line {line}: duplicate block {name}"));
                    }
                    pos = end + 1;
                }
                _ => return Err(format!("line {line}: expected a block after extends")),
            }
        }
        emit(
            &parent_tokens,
            &blocks,
            &env,
            &adapt_tag,
            &mut emit_value,
            &mut code,
            (0, false),
        )?;
    } else {
        emit(
            &tokens,
            &HashMap::new(),
            &env,
            &adapt_tag,
            &mut emit_value,
            &mut code,
            (0, false),
        )?;
    }
    if !slots.is_empty() {
        let prefix = format!(
            "static __STEEL_CACHE: ::steel_template::SnapshotCache = ::steel_template::SnapshotCache::new();\n\
             let __steel_slots = __STEEL_CACHE.snapshot(steel_revision, {0});\nlet __steel_slots = __steel_slots.fixed::<{0}>();\n",
            slots.len()
        );
        code.insert_str(0, &prefix);
    }
    code.insert_str(
        0,
        "{ #[allow(unused_imports)] use ::steel_template::Render as _;\n",
    );
    code.push_str("Ok::<(),std::fmt::Error>(()) }");
    Ok(code)
}

fn block_end(tokens: &[Located], pos: usize) -> Result<usize> {
    tokens
        .iter()
        .enumerate()
        .skip(pos + 1)
        .find_map(|(i, t)| matches!(t.kind, Token::Tag("endblock")).then_some(i))
        .ok_or_else(|| format!("line {}: missing endblock", tokens[pos].line))
}

fn push_literal(code: &mut String, text: &str) {
    let mut chars = text.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        writeln!(code, "out.push({ch:?});").unwrap();
    } else if !text.is_empty() {
        writeln!(code, "out.push_str({text:?});").unwrap();
    }
}

enum Emission<'a> {
    Value(&'a str, bool),
    Boundary,
    Revision,
}

fn emit(
    tokens: &[Located],
    blocks: &HashMap<&str, &[Located]>,
    env: &Env<impl Fn(&str) -> Result<String>>,
    adapt: &impl Fn(&str, &str) -> String,
    emit_value: &mut impl FnMut(&mut String, &mut String, Emission),
    code: &mut String,
    (depth, in_loop): (usize, bool),
) -> Result<()> {
    let check = |at: Located, source: &str, rust: &str| {
        (env.check)(rust).map_err(|e| format!("{at}: invalid Rust in `{source}`: {e}"))
    };
    let mut stack = Vec::new();
    let mut loops = Vec::new();
    let mut pending = String::new();
    let mut i = 0;
    while i < tokens.len() {
        let at = tokens[i];
        match tokens[i].kind {
            Token::Scope => {
                emit_value(code, &mut pending, Emission::Boundary);
                stack.push("endif");
                code.push_str("if true {\n");
            }
            Token::InferredRevision => {
                stack.push("endrevision");
                emit_value(code, &mut pending, Emission::Revision);
            }
            Token::Text(t) => pending.push_str(t),
            Token::Value(v) => {
                let (expr, raw) = safe_filter(v);
                // The trailing comma exposes line comments and extra statements.
                check(at, v, &format!("match () {{ _ => {expr}, }}"))?;
                emit_value(code, &mut pending, Emission::Value(expr, raw));
            }
            Token::Tag(t) => {
                emit_value(code, &mut pending, Emission::Boundary);
                let (op, arg) = parts(t);
                let inside_loop = in_loop || stack.contains(&"endfor");
                if depth >= 32 && matches!(op, "include" | "block") {
                    return Err(format!("{at}: include depth exceeds 32"));
                }
                match op {
                    "block" => {
                        let end = block_end(tokens, i)?;
                        let body = blocks.get(arg).copied().unwrap_or(&tokens[i + 1..end]);
                        emit(
                            body,
                            &HashMap::new(),
                            env,
                            adapt,
                            emit_value,
                            code,
                            (depth + 1, inside_loop),
                        )?;
                        i = end;
                    }
                    "include" => {
                        let src = filename(arg)
                            .and_then(&env.load)
                            .map_err(|e| format!("{at}: {e}"))?;
                        code.push_str("{\n");
                        emit(
                            &lex(&src)
                                .and_then(|tokens| regions(tokens, env.rules))
                                .map_err(|e| at.within(arg, &e))?,
                            &HashMap::new(),
                            env,
                            adapt,
                            emit_value,
                            code,
                            (depth + 1, inside_loop),
                        )
                        .map_err(|e| at.within(arg, &e))?;
                        code.push_str("}\n");
                    }
                    "revision" if arg.is_empty() => {
                        if inside_loop {
                            return Err(format!(
                                "{at}: revision inside a for loop would reuse the first iteration"
                            ));
                        }
                        stack.push("endrevision");
                        emit_value(code, &mut pending, Emission::Revision);
                    }
                    "endrevision" if arg.is_empty() && stack.last() == Some(&"endrevision") => {
                        stack.pop();
                        code.push_str("Ok(()) })?;\n");
                    }
                    "match" => {
                        check(at, t, &format!("match {arg} {{}}"))?;
                        writeln!(code, "match {} {{", adapt(op, arg)).unwrap();
                        stack.push("when");
                        while matches!(tokens.get(i+1).map(|t| t.kind), Some(Token::Text(t)) if t.trim().is_empty())
                        {
                            i += 1;
                        }
                        if !matches!(tokens.get(i+1).map(|t| t.kind), Some(Token::Tag(t)) if parts(t).0 == "when")
                        {
                            return Err(format!("{at}: expected a when tag directly after {t}"));
                        }
                    }
                    "when" if matches!(stack.last(), Some(&"when" | &"endmatch")) => {
                        if stack.last() == Some(&"endmatch") {
                            code.push_str("},\n");
                        }
                        *stack.last_mut().unwrap() = "endmatch";
                        let arm = arg.replace(" with {", " {");
                        check(at, t, &format!("match () {{ {arm} => {{}} }}"))?;
                        writeln!(code, "{arm} => {{").unwrap();
                    }
                    "endmatch" if stack.last() == Some(&"endmatch") => {
                        stack.pop();
                        code.push_str("} }\n");
                    }
                    "if" => {
                        check(at, t, &format!("if {arg} {{}}"))?;
                        stack.push("endif");
                        writeln!(code, "if {} {{", adapt(op, arg)).unwrap();
                    }
                    "else" if arg.is_empty() && stack.last() == Some(&"endfor") => {
                        *stack.last_mut().unwrap() = "endfor_else";
                        code.push_str("} if __steel_empty {\n");
                    }
                    "else"
                        if stack.last() == Some(&"endif")
                            && (arg.is_empty() || parts(arg).0 == "if") =>
                    {
                        check(at, t, &format!("if true {{}} else {arg} {{}}"))?;
                        writeln!(code, "}} else {} {{", adapt(op, arg)).unwrap();
                    }
                    "let" => {
                        check(at, t, &format!("{{ let {arg}; }}"))?;
                        writeln!(code, "let {};", adapt(op, arg)).unwrap();
                    }
                    "for" => {
                        let (pat, expr) = arg
                            .split_once(" in ")
                            .ok_or_else(|| format!("{at}: expected for PAT in EXPR"))?;
                        check(at, t, &format!("for {pat} in ({expr}) {{}}"))?;
                        stack.push("endfor");
                        loops.push((code.len(), pat, adapt(op, expr)));
                    }
                    "endfor" if matches!(stack.last(), Some(&"endfor" | &"endfor_else")) => {
                        let has_else = stack.pop() == Some("endfor_else");
                        let (start, pat, expr) = loops.pop().unwrap();
                        // Inspect expanded Rust, including adapted expressions and includes.
                        // False positives only keep the original enumerated loop.
                        let indexed = code[start..].contains("_index");
                        let mut header = String::from("{ ");
                        if has_else {
                            header.push_str("let mut __steel_empty = true; ");
                        }
                        if code[start..].contains("__steel_last") {
                            write!(header, "let mut __steel_iter = ::std::iter::IntoIterator::into_iter({expr}).enumerate().peekable(); while let Some((__index,{pat})) = __steel_iter.next() {{ let _index = __index + 1; let __steel_last = __steel_iter.peek().is_none(); ").unwrap();
                        } else if indexed {
                            write!(header,"for (__index,{pat}) in ::std::iter::IntoIterator::into_iter({expr}).enumerate() {{ let _index = __index + 1; ").unwrap();
                        } else {
                            write!(
                                header,
                                "for {pat} in ::std::iter::IntoIterator::into_iter({expr}) {{ "
                            )
                            .unwrap();
                        }
                        if has_else {
                            header.push_str("__steel_empty = false; ");
                        }
                        header.push('\n');
                        code.insert_str(start, &header);
                        code.push_str("} }\n");
                    }
                    "endif" if stack.last() == Some(&"endif") => {
                        stack.pop();
                        code.push_str("}\n");
                    }
                    _ => return Err(format!("{at}: unsupported or mismatched tag: {t}")),
                }
            }
        }
        i += 1;
    }
    emit_value(code, &mut pending, Emission::Boundary);
    if let Some(end) = stack.pop() {
        return Err(format!("{}: missing {end}", tokens.last().unwrap()));
    }
    Ok(())
}

/// Compile a trusted file from a template directory into Cargo's OUT_DIR.
/// All include paths are relative to the same root. Cargo reruns the build
/// script when any file in that directory changes.
///
/// ```no_run
/// // build.rs
/// fn main() -> Result<(), String> {
///     steel_template_compiler::build("templates", "page.html", "page.rs")
/// }
/// ```
pub fn build(root: impl AsRef<std::path::Path>, entry: &str, output: &str) -> Result<()> {
    use std::{env, fs, path::Path};
    let root = root.as_ref();
    if Path::new(output)
        .file_name()
        .is_none_or(|name| name != output)
    {
        return Err(format!("expected an output filename, got {output:?}"));
    }
    let out = env::var_os("OUT_DIR").ok_or("build requires Cargo's OUT_DIR")?;
    println!("cargo:rerun-if-changed={}", root.display());
    let load = |name: &str| {
        let path = root.join(name);
        fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
    };
    let code = compile(&load(entry)?, load, str::to_owned).map_err(|e| format!("{entry}: {e}"))?;
    let path = Path::new(&out).join(output);
    fs::write(&path, code).map_err(|e| format!("{}: {e}", path.display()))
}

/// Split a trusted layout immediately after a unique literal boundary.
/// Give each half only the overrides for blocks declared in that half.
/// Keep local bindings within one half. Rust checks their scopes at build time.
pub fn split_layout<'a>(layout: &'a str, boundary: &str) -> Result<(&'a str, &'a str)> {
    if boundary.is_empty() {
        return Err("empty layout boundary".into());
    }
    let (before, after) = layout
        .split_once(boundary)
        .ok_or("missing layout boundary")?;
    if after.contains(boundary) {
        return Err("ambiguous layout boundary".into());
    }
    let prefix = &layout[..before.len() + boundary.len()];
    let mut tokens = lex(prefix)?;
    validate_and_specialize(&mut tokens, None)?;
    if !matches!(tokens.last().map(|t| t.kind), Some(Token::Text(t)) if t.ends_with(boundary)) {
        let line = before.matches('\n').count() + 1;
        return Err(format!(
            "line {line}: layout boundary must be literal and at top level"
        ));
    }
    Ok((prefix, after))
}
