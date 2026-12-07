//! Rust-only repair: a function-scope local that a statement macro assigns first, declared inside the macro instead.
//!
//! A bit reader written as a `#define` (`n = bpp; dst = 0; if (bits < n) { ... n -= bits; } dst |= cur >> (8 - n);
//! ...`) and expanded eight times gives one pseudo for `n` across every expansion when `n` is declared once at the top
//! of the function. GCC 2.7.2's CSE then keeps `n` as the canonical copy of `bpp` (`make_regs_eqv` prefers the
//! register that lives longest), so every `8 - bpp` is spelled `8 - n` and loop.c cannot hoist it. When the macro opens
//! its own block (`{ s32 n = bpp; ... }`) each expansion has a short-lived `n`, `bpp` stays canonical, `8 - bpp` is
//! hoisted into a register before the loop, and the comparisons read `bpp` directly as the target does: a KMC GCC
//! 2.7.2 texture block decoder (343 instructions) went 4420 -> 2868, and the same edit on its word reader 940 -> 875.
//! This is the inverse of `block_local_function_scope` (which hoists a macro's local to the function).
//!
//! One child per name: a `#define NAME(...)` body (continued with `\`) used at least twice in the function whose first
//! statement naming `word` is the plain assignment `word = EXPR;`, where `word` is declared alone at the function's top
//! level (`TYPE word;`) and never named in the function body outside that declaration. The assignment becomes
//! `{ TYPE word = EXPR;`, the macro body gains a closing ` }`, and the top-level declaration goes.
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "macro_copy_block_local",
    families: &["macro_copy_block_local"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "macro_copy_block_local";
const LIMIT: usize = 24;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every position where `word` appears as a whole identifier in `t[from..to]`.
fn mentions(t: &[char], word: &[char], from: usize, to: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut i = from;
    while i + word.len() <= to {
        if t[i..i + word.len()] == *word
            && (i == 0 || !ident_char(t[i - 1]))
            && t.get(i + word.len()).is_none_or(|c| !ident_char(*c))
        {
            out.push(i);
            i += word.len();
            continue;
        }
        i += 1;
    }
    out
}

/// How many times `word` is followed by `(` (a macro call) in `t`.
fn calls(t: &[char], word: &[char]) -> usize {
    mentions(t, word, 0, t.len())
        .into_iter()
        .filter(|&i| {
            let mut k = i + word.len();
            while k < t.len() && (t[k] == ' ' || t[k] == '\t') {
                k += 1;
            }
            t.get(k) == Some(&'(')
        })
        .count()
}

/// Every `#define NAME(params)` continued with `\` before `limit`: (name, params, body start, end of its last line).
fn defines(source: &[char], limit: usize) -> Vec<(Text, Vec<Text>, usize, usize)> {
    let head = re(&format!(r"(?m)^[ \t]*#[ \t]*define[ \t]+({IDENT})\(([^)\n]*)\)"));
    let mut out = vec![];
    let mut at = 0;
    while let Some(m) = head.search(&source[..limit], at) {
        let name = source[m[2].unwrap()..m[3].unwrap()].to_vec();
        let params: Vec<Text> = s(&source[m[4].unwrap()..m[5].unwrap()])
            .split(',')
            .map(|p| cs(p.trim()))
            .filter(|p| !p.is_empty())
            .collect();
        let body = m[1].unwrap();
        let mut stop = body;
        let mut continued = false;
        loop {
            let eol = (stop..source.len()).find(|&k| source[k] == '\n').unwrap_or(source.len());
            let mut back = eol;
            while back > stop && matches!(source[back - 1], ' ' | '\t' | '\r') {
                back -= 1;
            }
            if back > stop && source[back - 1] == '\\' && eol < source.len() {
                stop = eol + 1;
                continued = true;
                continue;
            }
            stop = back;
            break;
        }
        if continued {
            out.push((name, params, body, stop));
        }
        at = stop.max(m[1].unwrap());
    }
    out
}

/// The `(type, start, end)` of the only top-level declaration `TYPE word;` of the function (the line, newline included).
fn lone_declaration(clean: &[char], open: usize, end: usize, word: &str) -> Option<(String, usize, usize)> {
    let decl = re(&format!(
        r"(?m)^[ \t]*((?:{INTEGER}|f32|f64|float|double|[A-Z]\w*)(?:[ \t]*\*+[ \t]*|[ \t]+)\**){word}[ \t]*;[ \t]*\n"
    ));
    let mut depth = 0i64;
    let mut depths = vec![0i64; clean.len()];
    for (i, d) in depths.iter_mut().enumerate().take(end.saturating_sub(1)).skip(open + 1) {
        *d = depth;
        match clean[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
    }
    let found: Vec<_> = finditer(&decl, clean, open + 1, end.saturating_sub(1))
        .into_iter()
        .filter(|m| depths[m[2].unwrap()] == 0)
        .collect();
    if found.len() != 1 {
        return None;
    }
    let m = &found[0];
    let ty: String = s(&clean[m[2].unwrap()..m[3].unwrap()]).trim_end().to_string();
    Some((ty, m[0].unwrap(), m[1].unwrap()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = &clean[part.opening + 1..part.end.saturating_sub(1)];
    let assign = re(&format!(r"({IDENT})[ \t]*=[ \t]*([^=;][^;]*);"));
    let mut out: Vec<(Text, Text)> = vec![];
    for (macro_name, params, start, stop) in defines(source, part.opening) {
        if calls(body, &macro_name) < 2 {
            continue;
        }
        let mut seen: Vec<Text> = vec![];
        let mut at = start;
        while let Some(m) = assign.search(&source[..stop], at) {
            at = m[1].unwrap();
            let (ws, we) = (m[2].unwrap(), m[3].unwrap());
            let word = source[ws..we].to_vec();
            if seen.contains(&word) || params.contains(&word) {
                continue;
            }
            seen.push(word.clone());
            // A statement of its own: only blanks, continuations, `;`, `{` or `}` before it in the macro.
            let mut k = ws;
            while k > start && matches!(source[k - 1], ' ' | '\t' | '\\' | '\n' | '\r') {
                k -= 1;
            }
            if k > start && !matches!(source[k - 1], ';' | '{' | '}') {
                continue;
            }
            if ws > 0 && ident_char(source[ws - 1]) {
                continue;
            }
            // The first time the macro names it, and the function names it only in its declaration.
            if !mentions(source, &word, start, ws).is_empty() {
                continue;
            }
            let Some((ty, ds, de)) = lone_declaration(clean, part.opening, part.end, &s(&word)) else { continue };
            if mentions(clean, &word, part.opening + 1, part.end.saturating_sub(1)).iter().any(|&i| i < ds || i >= de) {
                continue;
            }
            let child = edit(
                source,
                &[(ws, ws, cs(&format!("{{ {ty} "))), (stop, stop, cs(" }")), (ds, de, vec![])],
            );
            if child != source {
                out.push((cs(FAMILY), child));
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "macro_copy_block_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READER: &str = "#define BGET(dst) \\\n    bn = bpp; \\\n    dst = 0; \\\n    if (bbits < bn) { \\\n        dst = bcur >> (8 - bn); \\\n        bn -= bbits; \\\n    } \\\n    dst |= bcur >> (8 - bn);\n\nvoid f(s32 bpp) {\n    s32 bn;\n    s32 p;\n    s32 word;\n    BGET(p); word = p << 8;\n    BGET(p); word |= p;\n    g(word);\n}\n";

    #[test]
    fn declares_the_macro_copy_in_its_own_block() {
        let res = variants(&cs(READER), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let child = s(&res[0].1);
        assert!(child.contains("#define BGET(dst) \\\n    { s32 bn = bpp; \\\n"), "{child}");
        assert!(child.contains("    dst |= bcur >> (8 - bn); }\n"), "{child}");
        assert!(child.contains("void f(s32 bpp) {\n    s32 p;\n"), "{child}");
        assert!(!child.contains("    s32 bn;\n"), "{child}");
    }

    #[test]
    fn leaves_a_name_the_function_uses_or_a_macro_used_once() {
        let used = READER.replace("    g(word);", "    g(word + bn);");
        assert!(variants(&cs(&used), &cs("f")).is_empty());
        let once = READER.replace("    BGET(p); word |= p;\n", "");
        assert!(variants(&cs(&once), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_name_read_before_its_assignment_or_a_compound_update() {
        let read = READER.replace("    bn = bpp; \\\n    dst = 0;", "    dst = bn; \\\n    bn = bpp;");
        assert!(variants(&cs(&read), &cs("f")).is_empty());
        let compound = READER.replace("    bn = bpp; \\\n", "    bn += bpp; \\\n");
        assert!(variants(&cs(&compound), &cs("f")).is_empty());
    }
}
