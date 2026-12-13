//! macro_call_unfence: a statement macro written `do { ... } while (0)` (an agent's or m2c's fence) written out
//! without its fence where it is called.
//!
//! `#define ADD(c, l) do { rows[n].code = c; rows[n].len = l; ++n; } while (0)` and the same statements written in
//! place are one program, but SN GCC 2.7.2 keeps the fence's loop notes and labels, which split the basic blocks
//! the scheduler and allocator see. In a 548-instruction N64 path builder (`-O1`) two back-to-back calls
//! `ADD(0, 13); ADD(255, 0);` kept `n + 1` in `n`'s own register where the target counts it in a new one
//! (`addiu $a0, $t1, 1` ... `addiu $t1, $a0, 1`); the same statements without the fences matched those rows (85 -> 70).
//! `statement_macro_expand` writes every macro out at once and keeps the fence, so it never offered this.
//!
//! One child per run of consecutive calls of one macro (calls separated only by white space), and one with every
//! call of it written out. A body with `break` or `continue` (the fence is their loop) is left alone; a body that
//! declares a local keeps its braces; a call that is not a statement of a block (`if (x) M(a);`) gets braces.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "macro_call_unfence";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const TYPES: &[&str] = &[
    "u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "f32", "f64", "int", "char", "short", "long", "unsigned",
    "signed", "float", "double", "struct", "union", "const", "volatile", "register",
];

fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte index of the bracket closing the one at `open` (`(`/`)` or `{`/`}`).
fn close_of(s: &str, open: usize) -> Option<usize> {
    let (o, c) = match s[open..].chars().next()? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, ch) in s[open..].char_indices() {
        if ch == o {
            depth += 1;
        } else if ch == c {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

/// Every whole-word occurrence of `word` in `s`.
fn words(s: &str, word: &str) -> Vec<usize> {
    let b = s.as_bytes();
    s.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| (i == 0 || !ident(b[i - 1] as char)) && b.get(i + word.len()).is_none_or(|c| !ident(*c as char)))
        .collect()
}

struct Macro {
    name: String,
    params: Vec<String>,
    body: String,
}

/// The `#define NAME(params) do { BODY } while (0)` macros before `limit` (continued lines joined).
fn macros(source: &str, limit: usize) -> Vec<Macro> {
    let mut out: Vec<Macro> = vec![];
    let mut lines = source[..limit].split_inclusive('\n');
    while let Some(first) = lines.next() {
        let mut line = first.to_string();
        while line.trim_end().ends_with('\\') {
            let cut = line.trim_end().len() - 1;
            line.truncate(cut);
            line.push(' ');
            match lines.next() {
                Some(next) => line.push_str(next),
                None => break,
            }
        }
        let t = line.trim();
        let Some(rest) = t.strip_prefix('#').map(str::trim_start).and_then(|r| r.strip_prefix("define")) else { continue };
        let rest = rest.trim_start();
        let Some(paren) = rest.find('(') else { continue };
        let name = &rest[..paren];
        if name.is_empty() || !name.chars().all(ident) {
            continue;
        }
        let Some(close) = close_of(rest, paren) else { continue };
        let params: Vec<String> =
            rest[paren + 1..close].split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
        let def = rest[close + 1..].trim();
        let Some(after_do) = def.strip_prefix("do") else { continue };
        let after_do = after_do.trim_start();
        if !after_do.starts_with('{') {
            continue;
        }
        let Some(end) = close_of(after_do, 0) else { continue };
        let tail: String = after_do[end + 1..].chars().filter(|c| !c.is_whitespace()).collect();
        if tail != "while(0)" {
            continue;
        }
        let body = after_do[1..end].trim().to_string();
        if !words(&body, "break").is_empty() || !words(&body, "continue").is_empty() {
            continue;
        }
        out.retain(|m| m.name != name);
        out.push(Macro { name: name.to_string(), params, body });
    }
    out
}

/// Statement keywords that a declaration never starts with (`return x;` is not `TYPE name;`).
const KEYWORDS: &[&str] = &["return", "goto", "case", "else", "do", "sizeof", "if", "while", "for", "switch"];

/// Whether a statement of `body` declares a local (`TYPE name ...`, or `Name *name = ...` with a typedef name: the
/// renderer's `GW` macro declares `Gfx *_g`, and written out unbraced it put a declaration after statements, which
/// C89 refuses, and declared `_g` twice in a run, so no child compiled).
fn declares(body: &str) -> bool {
    body.split([';', '{', '}']).any(|st| {
        let mut it = st.split_whitespace();
        let Some(first) = it.next() else { return false };
        if TYPES.contains(&first) {
            return it.next().is_some();
        }
        if KEYWORDS.contains(&first) || !first.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
            return false;
        }
        // `Name [*...] name` followed by `=`, `[`, `,` or the end of the statement
        let rest = st.trim_start()[first.len()..].trim_start();
        if !first.chars().all(ident) {
            return false;
        }
        let rest = rest.trim_start_matches(|c: char| c == '*' || c.is_whitespace());
        let id: String = rest.chars().take_while(|&c| ident(c)).collect();
        if id.is_empty() || id.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return false;
        }
        let after = rest[id.len()..].trim_start();
        after.is_empty() || after.starts_with('=') && !after.starts_with("==") || after.starts_with('[') || after.starts_with(',')
    })
}

/// The top-level comma-separated arguments of `args`.
fn split_args(args: &str) -> Vec<String> {
    let mut out = vec![];
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in args.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() || !out.is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// `body` with each parameter replaced by its argument (parenthesized unless a plain name or number).
fn substitute(m: &Macro, args: &[String]) -> Option<String> {
    if args.len() != m.params.len() {
        return None;
    }
    let mut text = m.body.clone();
    let mut marks: Vec<(usize, usize, String)> = vec![];
    for (p, a) in m.params.iter().zip(args) {
        let arg = if a.chars().all(|c| ident(c) || c == '.') { a.clone() } else { format!("({a})") };
        for at in words(&text, p) {
            marks.push((at, p.len(), arg.clone()));
        }
    }
    marks.sort_by_key(|m| std::cmp::Reverse(m.0));
    for (at, len, arg) in marks {
        text.replace_range(at..at + len, &arg);
    }
    Some(text)
}

struct Call {
    start: usize,
    end: usize,
    text: String,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some(open) = words(&src, &fname).into_iter().find_map(|at| {
        let after = src[at + fname.len()..].trim_start();
        let paren = src.len() - after.len();
        if !after.starts_with('(') {
            return None;
        }
        let close = close_of(&src, paren)?;
        let rest = src[close + 1..].trim_start();
        rest.starts_with('{').then(|| src.len() - rest.len())
    }) else {
        return vec![];
    };
    let Some(end) = close_of(&src, open) else { return vec![] };
    let mut out: Vec<(String, Vec<char>)> = vec![];
    for m in macros(&src, open) {
        let mut calls: Vec<Call> = vec![];
        for at in words(&src[open..end], &m.name).into_iter().map(|i| i + open) {
            let after = &src[at + m.name.len()..];
            let paren = at + m.name.len() + (after.len() - after.trim_start().len());
            if !src[paren..].starts_with('(') {
                continue;
            }
            let Some(close) = close_of(&src, paren) else { continue };
            let semi = src[close + 1..].trim_start();
            if !semi.starts_with(';') {
                continue;
            }
            let stop = src.len() - semi.len() + 1;
            let Some(mut text) = substitute(&m, &split_args(&src[paren + 1..close])) else { continue };
            let before = src[open..at].trim_end().chars().last();
            if declares(&text) || !matches!(before, Some('{' | ';' | '}' | ':')) {
                text = format!("{{ {text} }}");
            }
            calls.push(Call { start: at, end: stop, text });
        }
        if calls.is_empty() {
            continue;
        }
        let mut runs: Vec<Vec<usize>> = vec![];
        for (k, c) in calls.iter().enumerate() {
            match runs.last_mut() {
                Some(run) if src[calls[*run.last().unwrap()].end..c.start].trim().is_empty() => run.push(k),
                _ => runs.push(vec![k]),
            }
        }
        // every call written out first: a function with more runs than `LIMIT` lost it (an 4518-instruction
        // renderer's emit paths needed all six runs at once: 19201 -> 17486; each run alone was worse or neutral)
        if runs.len() > 1 {
            runs.insert(0, (0..calls.len()).collect());
        }
        for run in runs {
            let mut child = src.clone();
            for &k in run.iter().rev() {
                child.replace_range(calls[k].start..calls[k].end, &calls[k].text);
            }
            let child = cs(&child);
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((FAMILY.to_string(), child));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "macro_call_unfence.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn writes_a_run_of_calls_out_without_fences() {
        let src = "#define ADD(c,l) do { r[n].code=(c); r[n].len=(l); ++n; } while(0)\nvoid f(void) {\n    ADD(9,1);\n    if (k) { ADD(0,13); ADD(255,0); break; }\n}\n";
        let res = run(src);
        assert_eq!(res.len(), 3, "{res:?}");
        assert!(!res[0].contains("ADD(") || res[0].starts_with("#define"), "{}", res[0]);
        assert_eq!(res[0].matches("++n;").count(), 3 + 1, "{}", res[0]);
        assert!(res[1].contains("    r[n].code=(9); r[n].len=(1); ++n;\n"), "{}", res[1]);
        assert!(res[2].contains("if (k) { r[n].code=(0); r[n].len=(13); ++n; r[n].code=(255); r[n].len=(0); ++n; break; }"), "{}", res[2]);
    }

    #[test]
    fn braces_a_declaring_body_or_a_non_statement_call() {
        let src = "#define P(x) do { s32 d = x * 2; r = d; } while (0)\n#define Q(x) do { r = x; } while (0)\nvoid f(void) {\n    P(a + 1);\n    if (k) Q(b);\n}\n";
        let res = run(src);
        assert_eq!(res.len(), 2, "{res:?}");
        assert!(res[0].contains("    { s32 d = (a + 1) * 2; r = d; }\n"), "{}", res[0]);
        assert!(res[1].contains("if (k) { r = b; }"), "{}", res[1]);
    }

    #[test]
    fn braces_a_body_declaring_a_typedef_pointer() {
        // the renderer's display-list word macro: `Gfx` is the file's typedef, not a keyword type
        let src = "#define GW(g, a, b) do { Gfx *_g = (g); _g->w0 = (a); _g->w1 = (b); } while (0)\nvoid f(void) {\n    GW(c--, 1, 2);\n    GW(c--, 3, 4);\n    n++;\n    GW(c, 5, 6);\n}\n";
        let res = run(src);
        assert_eq!(res.len(), 3, "{res:?}");
        assert!(res[0].contains("    { Gfx *_g = ((c--)); _g->w0 = (1); _g->w1 = (2); }\n    { Gfx *_g = ((c--)); _g->w0 = (3); _g->w1 = (4); }\n    n++;\n    { Gfx *_g = (c); _g->w0 = (5); _g->w1 = (6); }\n"), "{}", res[0]);
        assert!(res.iter().all(|c| !c.contains("\n    Gfx *_g")), "{res:?}");
        assert!(declares("u8 x = 1;") && declares("Lit *lit = D;") && declares("Rec r;") && declares("Rec a[4];"));
        assert!(!declares("x = 1; return x; r[n].a = 2; ++n; use(v); a == b;"));
    }

    #[test]
    fn leaves_bodies_that_break_and_plain_macros() {
        let src = "#define B(x) do { if (x) break; r = x; } while (0)\n#define C(x) (x + 1)\nvoid f(void) {\n    B(a);\n    r = C(a);\n}\n";
        assert!(run(src).is_empty());
    }
}
