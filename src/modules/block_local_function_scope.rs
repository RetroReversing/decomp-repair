//! Rust-only repair: a block-scoped local that several blocks declare, declared once at the top of the function.
//!
//! A local declared inside a block (`{ s8 v = *p; v++; ... *p = v; }`) is a new pseudo at every copy of that block.
//! GCC 2.8's global allocator orders pseudos by `floor_log2(refs) * refs / live_length`, so a short-lived copy can
//! lose its register to the temporary it feeds (`v + 1`), while one function-scope variable written at every copy
//! sums the references of all of them and wins. In a 5,800-instruction N64 menu handler (SN GCC 2.8.1 `-O2`) the four
//! copies of a table-increment macro each declared `s8 v_ = *p_;`; the target keeps `v` in `$a0` and its `v + 1` in
//! `$a1`, which only one `s8 v_;` at the top of the function (the macro writing `v_ = *p_;`) gave: 650 -> 600, and
//! with the store in `$a0` the decrement copies then cross-jumped into the first one as in the target.
//!
//! A macro used once whose declaration the function also writes out by hand in another block (`TYPE name = ...;`
//! in the macro and in a nested block) counts both sites. In a 548-instruction N64 path builder (SN GCC 2.7.2 `-O1`)
//! a prefix macro and the hand-written copy of it each declared `s32 doubled = (u8)pos * 2;`: one function-scope
//! local took the doubled value out of the `andi` register it was tied to (60 -> 10), and the same local declared
//! `s16` (the halfword pseudo the target allocated last) matched (10 -> 0). A name whose type is `s32`/`int` also gets
//! that `s16` child: the field it is stored to decides, which only the judge can tell.
//!
//! Two shapes, one child per name (and its `s16` sibling):
//! - a `#define` body (continued with `\`) that declares `TYPE name = ...;`, used at least twice in the function: the
//!   macro's declaration becomes an assignment and `TYPE name;` opens the function;
//! - inside the function, the same `TYPE name = ...;` declared in at least two blocks below the top level and never
//!   at the top level: every such declaration becomes an assignment and `TYPE name;` opens the function.
use super::integer_repair_support::{edit, view_with_defines, IDENT, INTEGER};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "block_local_function_scope",
    families: &["block_local_function_scope"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "block_local_function_scope";
const LIMIT: usize = 24;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// How many times `word` appears as a whole identifier followed by `(` in `t`.
fn calls(t: &[char], word: &[char]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i + word.len() <= t.len() {
        if t[i..i + word.len()] == *word
            && (i == 0 || !ident_char(t[i - 1]))
            && t.get(i + word.len()).is_none_or(|c| !ident_char(*c))
        {
            let mut k = i + word.len();
            while k < t.len() && (t[k] == ' ' || t[k] == '\t') {
                k += 1;
            }
            if t.get(k) == Some(&'(') {
                n += 1;
            }
            i += word.len();
            continue;
        }
        i += 1;
    }
    n
}

/// The brace depth inside the body at each position of `clean` (0 = the function's top level).
fn depths(clean: &[char], open: usize, end: usize) -> Vec<i64> {
    let mut out = vec![-1i64; clean.len()];
    let mut depth = 0i64;
    for i in open + 1..end.saturating_sub(1) {
        out[i] = depth;
        match clean[i] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
    }
    out
}

/// Whether `word` is declared (`TYPE word;`, `TYPE word =`, `TYPE *word`) at the top level of the body.
fn top_level_declared(clean: &[char], open: usize, end: usize, depth: &[i64], word: &str) -> bool {
    let decl = re(&format!(r"\b(?:{INTEGER}|f32|f64|float|double)\s*\**\s*{word}\s*[;=\[,]"));
    finditer(&decl, clean, open + 1, end.saturating_sub(1)).iter().any(|m| depth[m[0].unwrap()] == 0)
}

/// The `(start, end)` of every `#define NAME(...)` whose body is continued with `\`, before `limit`.
fn defines(source: &[char], limit: usize) -> Vec<(Text, usize, usize)> {
    let head = re(&format!(r"(?m)^[ \t]*#[ \t]*define[ \t]+({IDENT})\("));
    let mut out = vec![];
    let mut at = 0;
    while let Some(m) = head.search(&source[..limit], at) {
        let (start, name) = (m[0].unwrap(), source[m[2].unwrap()..m[3].unwrap()].to_vec());
        let mut stop = m[1].unwrap();
        loop {
            let eol = (stop..source.len()).find(|&k| source[k] == '\n').unwrap_or(source.len());
            let mut back = eol;
            while back > stop && matches!(source[back - 1], ' ' | '\t' | '\r') {
                back -= 1;
            }
            stop = eol;
            if back > 0 && source[back - 1] == '\\' && eol < source.len() {
                stop = eol + 1;
                continue;
            }
            break;
        }
        out.push((name, start, stop));
        at = stop.max(m[1].unwrap());
    }
    out
}

/// How often the body expands the macro `wanted`, through the macros that name it too (`PASS()` calling `ROT()` twice
/// makes two copies of its local), followed four deep.
fn expansions(source: &[char], body: &[char], macros: &[(Text, usize, usize)], wanted: &[char], depth: usize) -> usize {
    let mut n = calls(body, wanted);
    if depth < 4 {
        for (other, start, stop) in macros {
            let inner = calls(&source[*start..*stop], wanted).saturating_sub(usize::from(other.as_slice() == wanted));
            if other.as_slice() != wanted && inner > 0 {
                n += inner * expansions(source, body, macros, other, depth + 1);
            }
        }
    }
    n
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    // A body holding one-line `#define`s (`#define rows buf.rows`) is read with those lines blanked.
    let Some((part, _)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = &clean[part.opening + 1..part.end.saturating_sub(1)];
    let decl = re(&format!(r"\b({INTEGER}|f32|f64|float|double)[ \t]+({IDENT})[ \t]*=[^=]"));
    let top = part.opening + 1;
    let depth = depths(clean, part.opening, part.end);
    let mut out: Vec<(Text, Text)> = vec![];
    // the parameters' names, which a function-level declaration would clash with
    let head = clean[..part.opening].iter().rposition(|&c| c == '(').unwrap_or(part.opening);
    let parameters = s(&clean[head..part.opening]);
    // every mention of `word` in the body is inside a block that declares it (at its `declared` places): one outside
    // means another variable (a global), which the hoisted declaration would hide
    let covered = |word: &str, declared: &[usize]| {
        let named = re(&format!(r"(?<![\w.])(?<!->){word}\b"));
        let holds = |at: usize, to: usize| {
            let mut level = 0i64;
            for &c in &clean[at..to] {
                level += i64::from(c == '{') - i64::from(c == '}');
                if level < 0 {
                    return false;
                }
            }
            true
        };
        !named.search(&cs(&parameters), 0).is_some()
            && finditer(&named, clean, part.opening + 1, part.end.saturating_sub(1))
                .iter()
                .all(|m| declared.iter().any(|&d| d <= m[0].unwrap() && holds(d, m[0].unwrap())))
    };
    // `s16` holds what each declaration sets only when that is narrow already and nothing else writes it
    let narrows = |word: &str, spans: &[(&[char], usize)]| {
        let fits = re(r"\A\s*(?:\((?:u8|s8|s16)\)\s*\*?\s*\w+(?:\s*[*+]\s*[1-9]\b)?|\*\s*\(\s*(?:u8|s8|s16)\s*\*\s*\)[^;+*]*|-?\d{1,4})\s*;");
        let writes = re(&format!(r"(?<![\w.>]){word}\s*(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{word}\b"));
        writes.find_all(source).len() == spans.len()
            && spans.iter().all(|&(text, at)| {
                let rest: Text = text[at..].iter().copied().skip_while(|&c| c != '=').skip(1).collect();
                fits.match_at(&rest, 0).is_some()
            })
    };
    let push = |edits: Vec<(usize, usize, Text)>, ty: &str, word: &str, narrow_fits: bool, out: &mut Vec<(Text, Text)>| {
        let mut all = edits;
        all.push((top, top, cs(&format!("\n    {ty} {word};"))));
        let child = edit(source, &all);
        if child != source {
            out.push((cs(FAMILY), child));
        }
        if (ty == "s32" || ty == "int") && narrow_fits {
            let last = all.len() - 1;
            all[last].2 = cs(&format!("\n    s16 {word};"));
            let narrow = edit(source, &all);
            if narrow != source {
                out.push((cs(FAMILY), narrow));
            }
        }
    };

    // Every nested-block declaration in the function.
    let mut sites: Vec<(String, String, usize, usize)> = vec![];
    for m in finditer(&decl, clean, part.opening + 1, part.end.saturating_sub(1)) {
        if depth[m[0].unwrap()] < 1 {
            continue;
        }
        let ty = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        let word = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        sites.push((ty, word, m[2].unwrap(), m[4].unwrap()));
    }
    // A macro body that declares a local, used at least twice in the function, or once beside a hand-written
    // block declaration of the same local.
    let macros = defines(source, part.opening);
    for (macro_name, start, stop) in macros.clone() {
        let uses = expansions(source, body, &macros, &macro_name, 0);
        if uses == 0 {
            continue;
        }
        let mut seen: Vec<String> = vec![];
        let mut at = start;
        while let Some(m) = decl.search(&source[..stop], at) {
            at = m[1].unwrap() - 1;
            let ty = s(&source[m[2].unwrap()..m[3].unwrap()]);
            let word = s(&source[m[4].unwrap()..m[5].unwrap()]);
            if seen.contains(&word) || top_level_declared(clean, part.opening, part.end, &depth, &word) {
                continue;
            }
            let inline: Vec<&(String, String, usize, usize)> = sites.iter().filter(|x| x.1 == word).collect();
            if uses < 2 && (inline.is_empty() || inline.iter().any(|x| x.0 != ty)) {
                continue;
            }
            seen.push(word.clone());
            let mut edits = vec![(m[2].unwrap(), m[4].unwrap(), vec![])];
            if inline.iter().all(|x| x.0 == ty) {
                edits.extend(inline.iter().map(|x| (x.2, x.3, vec![])));
            }
            let places: Vec<usize> = inline.iter().map(|x| x.2).collect();
            if !covered(&word, &places) {
                continue;
            }
            let mut spans: Vec<(&[char], usize)> = vec![(source, m[4].unwrap())];
            spans.extend(inline.iter().map(|x| (source, x.3)));
            push(edits, &ty, &word, narrows(&word, &spans), &mut out);
            if out.len() >= LIMIT {
                return out;
            }
        }
    }

    let mut done: Vec<String> = vec![];
    for (ty, word, _, _) in &sites {
        if done.contains(word) {
            continue;
        }
        done.push(word.clone());
        let same: Vec<&(String, String, usize, usize)> = sites.iter().filter(|x| &x.1 == word).collect();
        if same.len() < 2 || same.iter().any(|x| &x.0 != ty) || top_level_declared(clean, part.opening, part.end, &depth, word) {
            continue;
        }
        let places: Vec<usize> = same.iter().map(|x| x.2).collect();
        if !covered(word, &places) {
            continue;
        }
        let edits = same.iter().map(|x| (x.2, x.3, vec![])).collect();
        let spans: Vec<(&[char], usize)> = same.iter().map(|x| (source, x.3)).collect();
        push(edits, ty, word, narrows(word, &spans), &mut out);
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "block_local_function_scope.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hoists_a_macro_local_used_twice() {
        let src = "#define INC(t) { \\\n    u8 *p_ = &t; \\\n    s8 v_ = *p_; v_++; \\\n    *p_ = v_; }\nvoid f(void) {\n    s32 a;\n    if (a) INC(x)\n    else INC(y)\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let child = s(&res[0].1);
        assert!(child.contains("    u8 *p_ = &t; \\\n    v_ = *p_; v_++; \\"), "{child}");
        assert!(child.contains("void f(void) {\n    s8 v_;\n    s32 a;"), "{child}");
    }

    #[test]
    fn leaves_a_macro_used_once_or_a_name_declared_at_the_top() {
        let once = "#define INC(t) { \\\n    s8 v_ = t; \\\n    t = v_ + 1; }\nvoid f(void) {\n    INC(x)\n}\n";
        assert!(variants(&cs(once), &cs("f")).is_empty());
        let top = "#define INC(t) { \\\n    s8 v_ = t; \\\n    t = v_ + 1; }\nvoid f(void) {\n    s8 v_;\n    INC(x)\n    INC(y)\n}\n";
        assert!(variants(&cs(top), &cs("f")).is_empty());
    }

    #[test]
    fn keeps_a_name_the_function_uses_elsewhere_and_a_value_s16_cannot_hold() {
        let src = "void f(void) {\n    if (a) {\n        s32 v = (u8)*p;\n        g(v);\n    } else {\n        s32 v = (u8)*q;\n        g(v);\n    }\n}\n";
        assert_eq!(variants(&cs(src), &cs("f")).len(), 2);
        assert_eq!(variants(&cs(&src.replace("(u8)*q", "load(q)")), &cs("f")).len(), 1);
        assert!(variants(&cs(&src.replace("f(void)", "f(s32 v)")), &cs("f")).is_empty());
        assert!(variants(&cs(&src.replace("    if (a) {", "    h(v);\n    if (a) {")), &cs("f")).is_empty());
    }

    #[test]
    fn hoists_repeated_block_declarations() {
        let src = "void f(void) {\n    if (a) {\n        s8 v = *p;\n        *p = v + 1;\n    } else {\n        s8 v = *q;\n        *q = v - 1;\n    }\n    {\n        s32 w = 1;\n        g(w);\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let child = s(&res[0].1);
        assert!(child.starts_with("void f(void) {\n    s8 v;\n    if (a) {\n        v = *p;"), "{child}");
        assert!(child.contains("    } else {\n        v = *q;"), "{child}");
        assert!(child.contains("s32 w = 1;"), "{child}");
    }

    #[test]
    fn hoists_a_macro_used_once_beside_a_hand_written_copy() {
        let src = "#define PRE() do { s32 d = (u8)pos * 2; r[0] = 9; r[1] = d; } while (0)\nvoid f(s16 pos) {\n    if (a) {\n        s32 d = (u8)pos * 2;\n        r[0] = 9;\n        r[1] = d;\n    }\n    if (b) PRE();\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 2, "{res:?}");
        let wide = s(&res[0].1);
        assert!(wide.contains("#define PRE() do { d = (u8)pos * 2;"), "{wide}");
        assert!(wide.contains("void f(s16 pos) {\n    s32 d;\n    if (a) {\n        d = (u8)pos * 2;"), "{wide}");
        let narrow = s(&res[1].1);
        assert!(narrow.contains("void f(s16 pos) {\n    s16 d;\n"), "{narrow}");
        assert!(narrow.contains("        d = (u8)pos * 2;"), "{narrow}");
    }

    #[test]
    fn reads_a_body_with_one_line_defines() {
        let src = "#define PRE() do { s32 d = (u8)pos * 2; r[0] = d; } while (0)\nvoid f(s16 pos) {\n    #define r buf.r\n    if (a) {\n        s32 d = (u8)pos * 2;\n        r[0] = d;\n    }\n    if (b) PRE();\n}\n#undef r\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 2, "{res:?}");
        assert!(s(&res[1].1).contains("void f(s16 pos) {\n    s16 d;\n    #define r buf.r"), "{:?}", res[1].1);
    }

    #[test]
    fn counts_a_macro_expanded_through_another() {
        let src = "#define ROT() { u16 t = v[0]; v[0] = v[1]; v[1] = t; }\n#define BOTH() ROT(); ROT()\nvoid f(void) {\n    BOTH();\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(s(&res[0].1).contains("#define ROT() { t = v[0];"), "{:?}", res[0].1);
    }

    #[test]
    fn leaves_differently_typed_copies() {
        let src = "void f(void) {\n    if (a) {\n        s8 v = *p;\n        *p = v;\n    } else {\n        s16 v = *q;\n        *q = v;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
