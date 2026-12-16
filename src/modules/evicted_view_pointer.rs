//! Rust-only repair: a record view of a fixed address (`#define ROWS ((Row *)(buf + 0x618))`, or `((Row *)sym)[i]`
//! written inline) that a loop indexes, read through a pointer local set just before the function's first call.
//!
//! ```text
//! #define ROWS ((Row *)(buf + 0x618))        #define ROWS ((Row *)(buf + 0x618))
//! s32 f(void) {                              s32 f(void) {
//!     s32 i;                                     s32 i;
//!     total = 0;                         ->      Row *rows;
//!     show(1);                                   total = 0;
//!     for (i = 0; i < 60; i++)                   rows = ROWS;
//!         ROWS[i].a = 1;                         show(1);
//! ```                                            for (i = 0; i < 60; i++)
//!                                                    rows[i].a = 1;
//!
//! Why: the pointer is set once to a constant address, so it carries a REG_EQUIV note. Set before a call and used once
//! after it (the loop's cursor starts from it), it crosses the call, so GCC 2.x's global.c can only give it a saved
//! register. Its priority, two references over a few dozen instructions, puts it after the function's busy saved
//! registers but before a long-lived hoisted constant, so it takes the next saved register and pushes that
//! constant one register up. Then reload, with no register left unused, picks the least-used one as its spill
//! register: this pointer's. It evicts the pointer and writes the address back at its one use (the same
//! `lui`/`addiu`), so the pointer leaves no instruction of its own. What it leaves is the register order: the
//! constant one register higher and reload's register one lower.
//! On a 434-instruction N64 text screen (SN GCC 2.7.2 build 0001, `-G0 -mips3 -O2`) the target had the space
//! constant in `$s7` and reload's `mfhi` value in `$s6`; every source without the pointer had them the other way
//! round. With the pointer the score went from 145 to 130, and `local_web_split` then matched it (130 to 0). Where it
//! is set matters: before the first call, after the zero stores (0); before the loop, not crossing a call (560);
//! as the declaration's initialiser at the very top (2042, offered here as a second child because it is the other
//! natural spelling).
//!
//! `held_symbol_pointer` and `remat_symbol_pointer` read the pointer's register from the target; this one needs no
//! assembly, because the pointer leaves no trace there.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "evicted_view_pointer",
    families: &["evicted_view_pointer"],
    needs: &["source", "name"],
    order: 1002,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "evicted_view_pointer";
const LIMIT: usize = 4;
const KEYWORDS: &[&str] = &["if", "for", "while", "switch", "return", "sizeof", "do", "else", "case", "goto"];
const TYPE_WORDS: &[&str] = &[
    "const", "volatile", "unsigned", "signed", "struct", "union", "enum", "static", "register", "char", "short", "int",
    "long", "float", "double", "void",
];
type S = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A record view the body indexes: the text written at each use (`ROWS` or `((Row *)sym)`), the element type, the
/// value the pointer is set to, and the pointer's name.
struct View {
    key: S,
    ty: S,
    init: S,
    local: S,
    macro_name: bool,
}

/// `T` from `(T *)`, when T is a plain type name (`Row`, `struct Row`, `unsigned char`): never a pointer to pointer.
fn cast_type(text: &str) -> Option<String> {
    let inner = text.trim().strip_suffix('*')?.trim();
    if inner.is_empty() || inner.contains('*') || inner.contains('(') {
        return None;
    }
    if !inner.split_whitespace().all(|w| w.chars().all(ident_char) && !w.chars().next().unwrap().is_ascii_digit()) {
        return None;
    }
    let last = inner.split_whitespace().last()?;
    if KEYWORDS.contains(&last) || last == "void" {
        return None;
    }
    Some(inner.to_string())
}

/// `#define NAME ((T *)EXPR)` lines: `(NAME, T)`.
fn macro_views(clean: &[char]) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in st(clean).lines() {
        let l = line.trim_start();
        let Some(rest) = l.strip_prefix('#') else { continue };
        let Some(rest) = rest.trim_start().strip_prefix("define") else { continue };
        if !rest.starts_with([' ', '\t']) {
            continue;
        }
        let rest = rest.trim_start();
        let n = rest.chars().take_while(|&c| ident_char(c)).count();
        if n == 0 {
            continue;
        }
        let (name, value) = rest.split_at(n);
        if value.starts_with('(') {
            continue; // a function-like macro
        }
        let value = value.trim();
        let Some(inner) = value.strip_prefix("((").and_then(|v| v.strip_suffix(')')) else { continue };
        let Some(close) = inner.find(')') else { continue };
        let Some(ty) = cast_type(&inner[..close]) else { continue };
        if inner[close + 1..].trim().is_empty() {
            continue;
        }
        out.push((name.to_string(), ty));
    }
    out
}

/// Positions in `body` where `key` starts and is indexed (`key[`), `key` an identifier (a macro name) or a cast text.
fn indexed_uses(body: &[char], key: &[char], is_name: bool) -> Vec<usize> {
    let mut out = vec![];
    let n = key.len();
    let mut i = 0;
    while i + n <= body.len() {
        if body[i..i + n] == *key
            && (!is_name || ((i == 0 || !ident_char(body[i - 1]) && body[i - 1] != '.' && body[i - 1] != '>')
                && (i + n == body.len() || !ident_char(body[i + n]))))
        {
            let mut j = i + n;
            while j < body.len() && body[j].is_whitespace() {
                j += 1;
            }
            if j < body.len() && body[j] == '[' {
                out.push(i);
            }
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

/// `((T *)sym)` and `((T *)(sym + K))` written inline before `[`: `(text, T, sym)`.
fn inline_views(body: &[char]) -> Vec<(S, String, String)> {
    let mut out: Vec<(S, String, String)> = vec![];
    let mut i = 0;
    while i + 2 < body.len() {
        if !(body[i] == '(' && body[i + 1] == '(') || (i > 0 && ident_char(body[i - 1])) {
            i += 1;
            continue;
        }
        let Some(close) = (i + 2..body.len()).find(|&k| body[k] == ')') else { break };
        let Some(ty) = cast_type(&st(&body[i + 2..close])) else {
            i += 1;
            continue;
        };
        // the operand: an identifier, or one parenthesised `ident + number`, then the outer `)`
        let mut k = close + 1;
        let atom_start = k;
        let sym: String;
        if k < body.len() && body[k] == '(' {
            let Some(end) = (k + 1..body.len()).find(|&m| body[m] == ')') else { break };
            let inner = st(&body[k + 1..end]);
            let mut parts = inner.split('+').map(str::trim);
            let (Some(a), Some(b), None) = (parts.next(), parts.next(), parts.next()) else {
                i += 1;
                continue;
            };
            let num = b.starts_with("0x") && b[2..].chars().all(|c| c.is_ascii_hexdigit()) && b.len() > 2
                || !b.is_empty() && b.chars().all(|c| c.is_ascii_digit());
            if !(num && !a.is_empty() && a.chars().all(ident_char)) {
                i += 1;
                continue;
            }
            sym = a.to_string();
            k = end + 1;
        } else {
            let n = body[k..].iter().take_while(|&&c| ident_char(c)).count();
            if n == 0 || body[k].is_ascii_digit() {
                i += 1;
                continue;
            }
            sym = st(&body[k..k + n]);
            k += n;
        }
        if atom_start == k || k >= body.len() || body[k] != ')' {
            i += 1;
            continue;
        }
        let text: S = body[i..=k].to_vec();
        let mut j = k + 1;
        while j < body.len() && body[j].is_whitespace() {
            j += 1;
        }
        if j < body.len() && body[j] == '[' && !out.iter().any(|o| o.0 == text) {
            out.push((text, ty, sym));
        }
        i = k + 1;
    }
    out
}

/// Where the body's first call statement starts (an offset into `body`), when that statement is at the body's top
/// level and is not a declaration.
fn before_first_call(body: &[char]) -> Option<usize> {
    let (mut depth, mut parens) = (0i32, 0i32);
    let mut boundary = 0;
    let mut i = 0;
    while i < body.len() {
        let c = body[i];
        if ident_char(c) && (i == 0 || !ident_char(body[i - 1])) {
            let n = body[i..].iter().take_while(|&&c| ident_char(c)).count();
            let word = st(&body[i..i + n]);
            let mut j = i + n;
            while j < body.len() && body[j].is_whitespace() {
                j += 1;
            }
            let call = j < body.len() && body[j] == '(' && !word.chars().next().unwrap().is_ascii_digit()
                && !KEYWORDS.contains(&word.as_str()) && !TYPE_WORDS.contains(&word.as_str());
            if call {
                let stmt = st(&body[boundary..i]);
                return (!declaration(&stmt)).then_some(boundary);
            }
            i += n;
            continue;
        }
        match c {
            '(' => parens += 1,
            ')' => parens -= 1,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let rest = st(&body[i + 1..]);
                    let next = rest.trim_start();
                    let follows = |w: &str| next.starts_with(w) && !next[w.len()..].starts_with(ident_char);
                    if !follows("else") && !follows("while") {
                        boundary = i + 1;
                    }
                }
            }
            ';' if depth == 0 && parens == 0 => boundary = i + 1,
            _ => {}
        }
        i += 1;
    }
    None
}

/// Does a statement's text so far start like a declaration (`T x`, `T *x`, `unsigned x`)?
fn declaration(stmt: &str) -> bool {
    let words: Vec<&str> = stmt.split(|c: char| !ident_char(c)).filter(|w| !w.is_empty()).collect();
    let Some(first) = words.first() else { return false };
    if TYPE_WORDS.contains(first) {
        return true;
    }
    // `T x` / `T *x`: a type name followed directly by a name or a star
    let t = stmt.trim_start();
    if !t.starts_with(first) {
        return false;
    }
    let rest = &t[first.len()..];
    let rest = rest.trim_start();
    !KEYWORDS.contains(first) && (rest.starts_with('*') && !t.contains('=') || rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'))
}

fn used_name(clean: &[char], name: &str) -> bool {
    let key = cs(name);
    let n = key.len();
    (0..clean.len().saturating_sub(n - 1)).any(|i| {
        clean[i..i + n] == *key
            && (i == 0 || !ident_char(clean[i - 1]))
            && (i + n == clean.len() || !ident_char(clean[i + n]))
    })
}

fn local_name(clean: &[char], wanted: &str, taken: &[S]) -> Option<S> {
    for name in [wanted.to_string(), format!("view_{wanted}")] {
        if !used_name(clean, &name) && !taken.iter().any(|t| st(t) == name) && !KEYWORDS.contains(&name.as_str()) {
            return Some(cs(&name));
        }
    }
    None
}

fn replace_uses(body: &[char], view: &View) -> S {
    let uses = indexed_uses(body, &view.key, view.macro_name);
    let mut out = vec![];
    let mut last = 0;
    for u in uses {
        out.extend_from_slice(&body[last..u]);
        out.extend_from_slice(&view.local);
        last = u + view.key.len();
    }
    out.extend_from_slice(&body[last..]);
    out
}

/// One child: the views' pointers declared at the top and set before the first call (`at_call`), or declared with
/// their initialisers.
fn build(source: &[char], opening: usize, end: usize, views: &[&View], at_call: Option<usize>) -> S {
    let body = source[opening + 1..end].to_vec();
    let mut decls: S = vec![];
    for v in views {
        decls.extend(cs("\n    "));
        decls.extend_from_slice(&v.ty);
        decls.extend(cs(" *"));
        decls.extend_from_slice(&v.local);
        if at_call.is_none() {
            decls.extend(cs(" = "));
            decls.extend_from_slice(&v.init);
        }
        decls.push(';');
    }
    let (head, tail) = match at_call {
        Some(at) => (body[..at].to_vec(), body[at..].to_vec()),
        None => (vec![], body),
    };
    let mut sets: S = vec![];
    if at_call.is_some() {
        // the statement before the call ends its line; the assignments go on lines of their own after it
        for v in views {
            sets.extend(cs("\n    "));
            sets.extend_from_slice(&v.local);
            sets.extend(cs(" = "));
            sets.extend_from_slice(&v.init);
            sets.push(';');
        }
    }
    let mut new_body = head;
    new_body.extend(sets);
    new_body.extend(tail);
    for v in views {
        new_body = replace_uses(&new_body, v);
    }
    let mut out = source[..opening + 1].to_vec();
    out.extend(decls);
    out.extend(new_body);
    out.extend_from_slice(&source[end..]);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi_c = hi.min(clean.len());
    let Some(opening) = (lo..hi_c).find(|&i| clean[i] == '{') else { return vec![] };
    let body: S = clean[opening + 1..hi_c.max(opening + 1)].to_vec();
    let mut views: Vec<(usize, View)> = vec![];
    let mut taken: Vec<S> = vec![];
    for (mname, ty) in macro_views(&clean) {
        let key = cs(&mname);
        let Some(&first) = indexed_uses(&body, &key, true).first() else { continue };
        let Some(local) = local_name(&clean, &mname.to_ascii_lowercase(), &taken) else { continue };
        taken.push(local.clone());
        views.push((first, View { key: key.clone(), ty: cs(&ty), init: key, local, macro_name: true }));
    }
    for (text, ty, sym) in inline_views(&body) {
        let Some(&first) = indexed_uses(&body, &text, false).first() else { continue };
        let Some(local) = local_name(&clean, &format!("view_{sym}"), &taken) else { continue };
        taken.push(local.clone());
        views.push((first, View { key: text.clone(), ty: cs(&ty), init: text, local, macro_name: false }));
    }
    views.sort_by_key(|v| v.0);
    views.truncate(LIMIT);
    if views.is_empty() {
        return vec![];
    }
    // the pointer must cross a call to need a saved register: set before the first call, used after it
    let at_call = before_first_call(&body);
    let mut out: Vec<(S, S)> = vec![];
    for (first, v) in &views {
        if let Some(at) = at_call.filter(|at| at <= first) {
            out.push((cs(FAMILY), build(source, opening, hi, &[v], Some(at))));
        }
        out.push((cs(FAMILY), build(source, opening, hi, &[v], None)));
    }
    if views.len() > 1 {
        if let Some(at) = at_call.filter(|at| views.iter().all(|(f, _)| at <= f)) {
            let all: Vec<&View> = views.iter().map(|(_, v)| v).collect();
            out.push((cs(FAMILY), build(source, opening, hi, &all, Some(at))));
        }
    }
    out.into_iter().filter(|i| i.1 != source).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "evicted_view_pointer.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    const SRC: &str = "typedef struct { u32 a, b; } Row;\nextern char buf[];\nextern s32 total;\nvoid show(s32);\n\
#define ROWS ((Row *)(buf + 0x618))\n\
s32 f(void) {\n    s32 i;\n    char *text;\n\n    total = 0;\n    text = buf;\n    show(1);\n    for (i = 0; i < 60; i++) {\n        ROWS[i].a = 1;\n        ROWS[i].b = text[i];\n    }\n    return total;\n}\n";

    #[test]
    fn sets_the_view_pointer_before_the_first_call() {
        let k = kids(SRC);
        assert_eq!(k.len(), 2, "{k:#?}");
        let want = "typedef struct { u32 a, b; } Row;\nextern char buf[];\nextern s32 total;\nvoid show(s32);\n\
#define ROWS ((Row *)(buf + 0x618))\n\
s32 f(void) {\n    Row *rows;\n    s32 i;\n    char *text;\n\n    total = 0;\n    text = buf;\n    rows = ROWS;\n    show(1);\n    for (i = 0; i < 60; i++) {\n        rows[i].a = 1;\n        rows[i].b = text[i];\n    }\n    return total;\n}\n";
        assert_eq!(k[0], want);
        // the other spelling: the declaration's initialiser
        assert!(k[1].contains("    Row *rows = ROWS;\n    s32 i;") && k[1].contains("rows[i].b = text[i];"), "{k:#?}");
    }

    #[test]
    fn inline_casts_and_a_call_inside_a_block() {
        let src = "typedef struct { u32 a; } Row;\nextern char buf[];\nvoid show(s32);\n\
void f(s32 n) {\n    s32 i;\n    n = 0;\n    do {\n        show(1);\n    } while (0);\n    for (i = 0; i < 4; i++) {\n        ((Row *)(buf + 0x10))[i].a = n;\n    }\n}\n";
        let k = kids(src);
        assert!(!k.is_empty(), "{k:#?}");
        assert!(
            k[0].contains("    Row *view_buf;\n")
                && k[0].contains("    n = 0;\n    view_buf = ((Row *)(buf + 0x10));\n    do {")
                && k[0].contains("view_buf[i].a = n;"),
            "{k:#?}"
        );
    }

    #[test]
    fn declines_without_an_indexed_view() {
        // used whole, not indexed
        let whole = SRC.replace("ROWS[i].a = 1;", "show((s32)ROWS);").replace("ROWS[i].b = text[i];", "");
        assert!(kids(&whole).is_empty(), "{:#?}", kids(&whole));
        // a pointer to pointer and a function-like macro are not record views
        let pp = SRC.replace("((Row *)(buf + 0x618))", "((Row **)(buf + 0x618))");
        assert!(kids(&pp).is_empty(), "{:#?}", kids(&pp));
        let fnlike = SRC.replace("#define ROWS ((Row", "#define ROWS(x) ((Row").replace("ROWS[i]", "ROWS(0)[i]");
        assert!(kids(&fnlike).is_empty(), "{:#?}", kids(&fnlike));
    }

    #[test]
    fn the_before_call_child_needs_the_first_use_after_the_call() {
        // used before any call: only the initialiser child
        let early = SRC.replace("    show(1);\n", "").replace("    return total;", "    show(1);\n    return total;");
        let k = kids(&early);
        assert_eq!(k.len(), 1, "{k:#?}");
        assert!(k[0].contains("Row *rows = ROWS;"), "{k:#?}");
    }

    #[test]
    fn keeps_a_taken_name_free() {
        let taken = SRC.replace("char *text;", "char *rows;").replace("text", "rows");
        let k = kids(&taken);
        assert!(k[0].contains("    Row *view_rows;\n") && k[0].contains("view_rows[i].a = 1;"), "{k:#?}");
    }
}
