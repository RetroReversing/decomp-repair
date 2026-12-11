//! Rust-only repair: a block's result local made to outrank the value it is computed from, all at once.
//!
//! The shape (a pointer fix-up repeated in four blocks of a 319-instruction N64 loader, SN GCC 2.7.2
//! `-G0 -mips3 -O2`):
//!
//! ```c
//! { s32 base; Obj *obj; s32 off; s32 fld; s32 res;
//!   off = rec->data; base = (s32)D; off = off + base; rec->data = off; obj = (Obj *)off;
//!   fld = obj->x; res = fld + base;
//!   if (fld < 0) { res = ~fld; obj->x = res; } else { obj->x = res; }
//!   ... }
//! ```
//!
//! The target keeps `fld` in `$v1`, `res` in `$v0` and `base` in `$a0`; every spelling gave `fld $v0`, `res $v1`,
//! `base $v1` (160, register rows only). Three allocator facts decide it, and only all three together move it
//! (each alone, and any two, stayed at 160; together 0):
//! - `base` lives in one block, so local-alloc (which runs before global.c) colours it first and takes `$v1`, the
//!   register `fld` needs. Declared once at the top of the function, the four copies are one pseudo referenced in
//!   four blocks: a global, allocated after `fld`, and left `$a0`.
//! - global.c orders by `floor_log2(refs) * refs / live` (integer division) and breaks a tie by pseudo number, which
//!   follows declaration order: `res` declared before `fld` wins a tie.
//! - `res` lives one insn longer than `fld` (both arm stores count), so it needs more references: each of its stores
//!   wrapped in `do { } while (0)` adds loop-depth weight to `res` alone (two deep in the loop body that was already
//!   weighted four, one deep in the other).
//!
//! A child per depth (1, 2, 3; the stores of every matching block wrapped that deep), with and without the operand
//! made function-scope. A function that uses a statement macro is first written out (`statement_macro_expand`), since
//! a block inside a `#define` is invisible to the families that read the body.
//!
//! Matched: `R = <expr naming F and B>;` in a block that declares `R`, `F` and `B` (plain `TYPE name;`), where `B` is
//! never read after that statement, `F` is, and `R` is stored at least once through a non-local lvalue
//! (`p->x = R;`, `a[i] = R;`, `*p = R;`). Hypothesis for other compilers of the GCC 2.x family: the same three rules
//! (local-alloc before global.c, the priority formula and its tie-break) hold in 2.7.2 and 2.8.1.
use super::integer_repair_support::{edit, view, View};
use super::{statement_macro_expand, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "result_outranks_source",
    families: &["result_outranks_source"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "result_outranks_source";
const DEPTHS: [usize; 3] = [1, 2, 3];
const TRIPLES: usize = 4;
const LIMIT: usize = 24;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn cs(t: &str) -> Text {
    t.chars().collect()
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip_ws(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// The whole-identifier occurrences of `word` in `t[from..to]`.
fn occurrences(t: &[char], word: &[char], from: usize, to: usize) -> Vec<usize> {
    let mut out = vec![];
    let mut i = from;
    while i + word.len() <= to {
        if t[i..i + word.len()] == *word && (i == 0 || !ident_char(t[i - 1])) && (i + word.len() >= t.len() || !ident_char(t[i + word.len()])) {
            out.push(i);
            i += word.len();
        } else {
            i += 1;
        }
    }
    out
}

/// The position after the `}` that closes the `{` at `open`.
fn close_brace(t: &[char], open: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, &c) in t.iter().enumerate().take(end).skip(open) {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
    }
    None
}

const SCALARS: [&str; 14] = ["s8", "u8", "s16", "u16", "s32", "u32", "int", "short", "char", "long", "unsigned", "signed", "size_t", "uintptr_t"];

/// One leading `TYPE name;` of a block: its name, its type text and its span (through the `;`).
#[derive(Clone)]
struct Decl {
    name: Text,
    ty: Text,
    start: usize,
    end: usize,
}

/// The block's leading plain declarations (`s32 x;`, `T *p;`), stopping at the first other statement.
fn leading_decls(t: &[char], open: usize, close: usize) -> Vec<Decl> {
    let mut out = vec![];
    let mut i = skip_ws(t, open + 1, close);
    loop {
        let Some(semi) = (i..close).find(|&k| t[k] == ';') else { break };
        let stmt = &t[i..semi];
        if stmt.iter().any(|c| "=(){}[],".contains(*c)) {
            break;
        }
        let words: Vec<String> = s(stmt).split(|c: char| !(ident_char(c))).filter(|w| !w.is_empty()).map(String::from).collect();
        if words.len() < 2 || words.iter().any(|w| matches!(w.as_str(), "return" | "goto" | "break" | "continue" | "do" | "else" | "static" | "extern")) {
            break;
        }
        let name = words.last().unwrap();
        let Some(at) = occurrences(t, &cs(name), i, semi).last().copied() else { break };
        let ty = s(&t[i..at]).trim().to_string();
        out.push(Decl { name: cs(name), ty: cs(&ty), start: i, end: semi + 1 });
        i = skip_ws(t, semi + 1, close);
    }
    out
}

fn scalar(ty: &[char]) -> bool {
    let words: Vec<String> = s(ty).split_whitespace().map(String::from).collect();
    !ty.contains(&'*') && !words.is_empty() && words.iter().all(|w| SCALARS.contains(&w.as_str()) || w == "volatile" || w == "register")
}

/// `lhs = R;` statements in `t[from..to]` whose lvalue is not a plain identifier: (statement start, `;` + 1).
fn stores(t: &[char], r: &[char], from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for at in occurrences(t, r, from, to) {
        let after = skip_ws(t, at + r.len(), to);
        if after >= to || t[after] != ';' {
            continue;
        }
        let mut k = at;
        while k > from && t[k - 1].is_whitespace() {
            k -= 1;
        }
        if k == from || t[k - 1] != '=' || (k >= 2 && "=!<>+-*/%&|^".contains(t[k - 2])) {
            continue;
        }
        // The statement starts after the previous `;`, `{` or `}`.
        let mut st = k - 1;
        while st > from && !";{}".contains(t[st - 1]) {
            st -= 1;
        }
        let st = skip_ws(t, st, k - 1);
        let lhs: String = s(&t[st..k - 1]).trim().to_string();
        if lhs.is_empty() || lhs.chars().all(ident_char) || lhs.starts_with("do ") {
            continue;
        }
        out.push((st, after + 1));
    }
    out
}

/// The statement `R = <expr naming F and B>;` in `t[from..to]`: (its start, the position after its `;`).
fn computation(t: &[char], r: &[char], f: &[char], b: &[char], from: usize, to: usize) -> Option<(usize, usize)> {
    for at in occurrences(t, r, from, to) {
        let eq = skip_ws(t, at + r.len(), to);
        if eq + 1 >= to || t[eq] != '=' || t[eq + 1] == '=' {
            continue;
        }
        if at > from && !";{} \t\n".contains(t[at - 1]) {
            continue;
        }
        let semi = (eq..to).find(|&k| t[k] == ';')?;
        let rhs = &t[eq + 1..semi];
        if rhs.iter().any(|c| "{}".contains(*c)) {
            continue;
        }
        if !occurrences(rhs, f, 0, rhs.len()).is_empty() && !occurrences(rhs, b, 0, rhs.len()).is_empty() && occurrences(rhs, r, 0, rhs.len()).is_empty() {
            return Some((at, semi + 1));
        }
    }
    None
}

struct Site {
    decls: Vec<Decl>,
    stores: Vec<(usize, usize)>,
}

fn site(part: &View, open: usize, close: usize, r: &Decl, f: &Decl, b: &Decl) -> Option<Site> {
    let t = &part.clean;
    let body_from = b.end.max(f.end).max(r.end);
    let (_, done) = computation(t, &r.name, &f.name, &b.name, body_from, close)?;
    if !occurrences(t, &b.name, done, close).is_empty() || occurrences(t, &f.name, done, close).is_empty() {
        return None;
    }
    let st = stores(t, &r.name, done, close);
    if st.is_empty() {
        return None;
    }
    let _ = open;
    Some(Site { decls: vec![r.clone(), f.clone(), b.clone()], stores: st })
}

fn wrap(stmt: &[char], depth: usize) -> Text {
    let mut out = cs(&"do { ".repeat(depth));
    out.extend_from_slice(stmt);
    out.extend(cs(&" } while (0);".repeat(depth)));
    out
}

fn children(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    // Every block below the top level, and the (R, F, B) triples each one matches.
    let mut found: Vec<((Text, Text, Text), Site)> = vec![];
    for open in top..end {
        if t[open] != '{' {
            continue;
        }
        let Some(close) = close_brace(t, open, end) else { continue };
        let decls = leading_decls(t, open, close);
        let scalars: Vec<&Decl> = decls.iter().filter(|d| scalar(&d.ty)).collect();
        for r in &scalars {
            for f in &scalars {
                for b in &scalars {
                    if r.name == f.name || r.name == b.name || f.name == b.name {
                        continue;
                    }
                    if let Some(found_site) = site(&part, open, close, r, f, b) {
                        found.push(((r.name.clone(), f.name.clone(), b.name.clone()), found_site));
                    }
                }
            }
        }
    }
    // The triples, most blocks first.
    let mut keys: Vec<(Text, Text, Text)> = vec![];
    for (k, _) in &found {
        if !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    keys.sort_by_key(|k| std::cmp::Reverse(found.iter().filter(|(x, _)| x == k).count()));
    keys.truncate(TRIPLES);

    let before = &source[..part.opening];
    let mut out: Vec<Text> = vec![];
    for key in keys {
        let sites: Vec<&Site> = found.iter().filter(|(x, _)| *x == key).map(|(_, y)| y).collect();
        let b_ty = sites[0].decls[2].ty.clone();
        let b_name = &key.2;
        // The operand made function-scope only when that is the same name: no top-level declaration and no
        // file-scope name it would shadow.
        let top_level = {
            let mut depth = 0i64;
            let mut hit = false;
            for at in occurrences(t, b_name, top, end) {
                depth = t[top..at].iter().fold(0i64, |d, c| d + (*c == '{') as i64 - (*c == '}') as i64);
                if depth == 0 {
                    hit = true;
                }
            }
            let _ = depth;
            hit
        };
        let hoistable = !top_level && occurrences(before, b_name, 0, before.len()).is_empty() && sites.iter().all(|x| x.decls[2].ty == b_ty);
        for hoist in [true, false] {
            if hoist && !hoistable {
                continue;
            }
            for depth in DEPTHS {
                let mut edits: Vec<(usize, usize, Text)> = vec![];
                for x in &sites {
                    let (r, f, b) = (&x.decls[0], &x.decls[1], &x.decls[2]);
                    if f.start < r.start {
                        edits.push((r.start, r.end, vec![]));
                        let mut moved = source[r.start..r.end].to_vec();
                        moved.push(' ');
                        edits.push((f.start, f.start, moved));
                    }
                    if hoist {
                        edits.push((b.start, b.end, vec![]));
                    }
                    for &(a, z) in &x.stores {
                        edits.push((a, z, wrap(&source[a..z], depth)));
                    }
                }
                if hoist {
                    let mut decl = cs("\n    ");
                    decl.extend_from_slice(&b_ty);
                    decl.push(' ');
                    decl.extend_from_slice(b_name);
                    decl.push(';');
                    edits.push((top, top, decl));
                }
                let child = edit(source, &edits);
                if child != source && !out.contains(&child) {
                    out.push(child);
                }
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

/// `variants(source, name)`: the combined children; a function that uses a statement macro is written out first.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<Text> = children(source, name);
    if out.is_empty() {
        for (_, expanded) in statement_macro_expand::variants(source, name) {
            out.extend(children(&expanded, name));
        }
    }
    out.into_iter().map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "result_outranks_source.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: &str = "        {\n            s32 base;\n            T *obj;\n            s32 off;\n            s32 fld;\n            s32 res;\n            off = rec->data;\n            base = (s32)D;\n            off = off + base;\n            rec->data = off;\n            obj = (T *)off;\n            fld = obj->x;\n            res = fld + base;\n            if (fld < 0) {\n                res = ~fld;\n                obj->x = res;\n            } else {\n                obj->x = res;\n            }\n            g(obj);\n        }\n";

    fn func() -> String {
        format!("void f(void) {{\n    s32 i;\n    if (a) {{\n{BLOCK}    }} else {{\n{BLOCK}    }}\n}}\n")
    }

    #[test]
    fn hoists_the_operand_orders_the_result_and_weights_its_stores() {
        let res = variants(&cs(&func()), &cs("f"));
        assert_eq!(res.len(), 6, "{res:?}");
        let two = s(&res[1].1);
        assert!(two.starts_with("void f(void) {\n    s32 base;\n    s32 i;"), "{two}");
        assert!(!two.contains("            s32 base;"), "{two}");
        assert_eq!(two.matches("T *obj;\n            s32 off;\n            s32 res; s32 fld;\n").count(), 2, "{two}");
        assert_eq!(two.matches("do { do { obj->x = res; } while (0); } while (0);").count(), 4, "{two}");
        assert!(two.contains("res = fld + base;"), "{two}");
        let unhoisted = s(&res[4].1);
        assert_eq!(unhoisted.matches("            s32 base;").count(), 2, "{unhoisted}");
        assert_eq!(unhoisted.matches("do { do { obj->x = res; } while (0); } while (0);").count(), 4, "{unhoisted}");
    }

    #[test]
    fn writes_out_a_statement_macro_first() {
        let mac = "#define FIX(rec, field) \\\n    { \\\n        s32 base; \\\n        T *obj; \\\n        s32 fld; \\\n        s32 res; \\\n        base = (s32)D; \\\n        obj = (T *)(rec->data + base); \\\n        fld = obj->field; \\\n        res = fld + base; \\\n        if (fld < 0) { \\\n            res = ~fld; \\\n            obj->field = res; \\\n        } else { \\\n            obj->field = res; \\\n        } \\\n    }\n";
        let src = format!("{mac}void f(void) {{\n    if (a) {{\n        FIX(p, x)\n    }} else {{\n        FIX(p, y)\n    }}\n}}\n");
        let res = variants(&cs(&src), &cs("f"));
        assert!(!res.is_empty());
        let child = s(&res[0].1);
        assert!(!child.contains("#define FIX"), "{child}");
        assert!(child.contains("do { obj->x = res; } while (0);") && child.contains("do { obj->y = res; } while (0);"), "{child}");
        assert!(child.starts_with("void f(void) {\n    s32 base;") || child.contains("void f(void) {\n    s32 base;"), "{child}");
    }

    #[test]
    fn leaves_an_operand_read_later_or_a_result_never_stored() {
        let later = func().replace("            g(obj);\n", "            g(base);\n");
        assert!(variants(&cs(&later), &cs("f")).is_empty());
        let unstored = func().replace("obj->x = res;", "h(res);");
        assert!(variants(&cs(&unstored), &cs("f")).is_empty());
    }
}
