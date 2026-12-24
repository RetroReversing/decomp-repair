//! member_run_pointer_view: a run of stores to neighbouring members of one record (`p->out[0] = x; p->out[1] = y;`,
//! or m2c's `(((Rec *) p)->m0) = x; (((Rec *) p)->m4) = y;`) written through a pointer to the first one:
//! `{ __typeof__(p->out[0]) *storeView = &p->out[0]; storeView[0] = x; storeView[1] = y; }`.
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 679-instruction N64 actor update, 365 -> 260 and then matched): the game
//! transformed a vertex by a matrix and stored the result through an `f32 *` (a helper macro's output pointer); a few
//! statements later it tested a field of a global record pointer, and the target loads that pointer again after the
//! stores (`lw $v0, %lo(G)($s2)` just above the last `swc1`). Written as member stores, the stores are
//! MEM_IN_STRUCT_P references, which never conflict with a scalar global at a fixed address (alias.c's in-struct rule),
//! so cse kept the pointer it had loaded before the stores in a register and the reload was gone. A store through a
//! plain pointer is not an in-struct reference: cse forgets the global at the first store and loads it again, while
//! the scheduler still lifts that load above the last store as the target has it. `*&p->f` is folded back to the
//! member by the front end, and a `char *` view with byte offsets scored worse (other address arithmetic); a pointer of
//! the members' own type, indexed, is the spelling that matched.
//!
//! Offered for each run of at least two adjacent stores through one base (an identifier or a cast of one) to the
//! elements `[k], [k+1], ..` of one array member, or to members of one scalar type at offsets a whole number of
//! elements apart (the layout read from the record's `typedef struct { .. } T;` in the source), when the code after
//! the run reads through a global (a name the function does not declare followed by `->`). One child per run (up to
//! LIMIT) and one with every run.
use super::arm_block_support::{brace_pairs, indentation, statements};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "member_run_pointer_view",
    families: &["member_run_pointer_view"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "member_run_pointer_view";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `text` without one pair of parentheses around all of it, repeatedly.
fn unwrap(mut text: &str) -> &str {
    loop {
        let t = text.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        for (i, c) in t.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 != t.len() {
                        return t;
                    }
                }
                _ => {}
            }
        }
        text = &t[1..t.len() - 1];
    }
}

/// One store `BASE->MEMBER[INDEX] = VALUE;`: (lvalue as written, base without spaces, member, index, value).
struct Store {
    lvalue: String,
    base: String,
    member: String,
    index: Option<i64>,
    value: String,
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn store(text: &str) -> Option<Store> {
    let t = text.trim();
    let t = t.strip_suffix(';')?;
    // the assignment's `=` at depth 0, not part of `==`, `<=`, `>=`, `!=` or a compound operator
    let chars: Vec<char> = t.chars().collect();
    let mut depth = 0i32;
    let mut at = None;
    for i in 0..chars.len() {
        match chars[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                if next == '=' || "=!<>+-*/%&|^".contains(prev) {
                    return None;
                }
                at = Some(i);
                break;
            }
            _ => {}
        }
    }
    let at = at?;
    let lvalue: String = chars[..at].iter().collect::<String>().trim().to_string();
    let value: String = chars[at + 1..].iter().collect::<String>().trim().to_string();
    if value.is_empty() || lvalue.contains("++") || lvalue.contains("--") {
        return None;
    }
    let inner = unwrap(&lvalue);
    let m = re(r"^([\s\S]+)->\s*([A-Za-z_]\w*)\s*(?:\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\])?$").search(&cs(inner), 0)?;
    let ic = cs(inner);
    let base = st(&ic[m[2]?..m[3]?]);
    let member = st(&ic[m[4]?..m[5]?]);
    let index = match (m[6], m[7]) {
        (Some(a), Some(b)) => Some(number(&st(&ic[a..b]))?),
        _ => None,
    };
    // the base names one pointer: identifiers, casts and parentheses only, no call, no side effect
    if !re(r"^[\w\s\*\(\)]+$").search(&cs(&base), 0).is_some() || re(r"[A-Za-z_]\w*\s*\(").search(&cs(&base), 0).is_some() {
        return None;
    }
    Some(Store { lvalue, base: base.chars().filter(|c| !c.is_whitespace()).collect(), member, index, value })
}

/// Size of a scalar member type, or `None` when it is not one this module can size.
pub fn scalar_size(ty: &str, stars: &str) -> Option<i64> {
    if !stars.is_empty() {
        return Some(4);
    }
    let words: Vec<&str> = ty.split_whitespace().filter(|w| *w != "const" && *w != "volatile").collect();
    let ty = words.join(" ");
    Some(match ty.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" | "signed short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "unsigned" | "signed int" | "f32" | "float" | "long" | "unsigned long" => 4,
        "s64" | "u64" | "f64" | "double" | "long long" | "unsigned long long" => 8,
        _ => return None,
    })
}

/// `{member: (type, stars, offset, size)}` of `typedef struct { .. } name;` in `source`, or `None` when a member's
/// size is unknown.
pub fn layout(source: &str, name: &str) -> Option<Vec<(String, String, String, i64, i64)>> {
    let t = cs(source);
    let m = re(&format!(r"typedef\s+struct\s*\w*\s*\{{([^{{}}]*)\}}\s*{name}\s*;")).search(&t, 0)?;
    let body = st(&t[m[2]?..m[3]?]);
    let decl = re(r"^\s*((?:(?:const|volatile|unsigned|signed|struct)\s+)*[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*?)\s*(\**)\s*([A-Za-z_]\w*)\s*(?:\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\])?\s*$");
    let mut out = vec![];
    let mut offset = 0i64;
    for piece in body.split(';') {
        if piece.trim().is_empty() {
            continue;
        }
        if piece.contains(':') || piece.contains('(') {
            return None;
        }
        // `f32 x, y, z;`: the later declarators take the first one's type, each with its own stars
        let mut shared = String::new();
        for declarator in piece.split(',') {
            let p = cs(&format!("{shared}{declarator}"));
            let d = decl.search(&p, 0)?;
            let ty = st(&p[d[2]?..d[3]?]);
            let stars = st(&p[d[4]?..d[5]?]);
            let member = st(&p[d[6]?..d[7]?]);
            let count = match (d[8], d[9]) {
                (Some(a), Some(b)) => number(&st(&p[a..b]))?,
                _ => 1,
            };
            let size = scalar_size(&ty, &stars)?;
            offset = (offset + size - 1) / size * size;
            shared = format!("{ty} ");
            out.push((member, ty, stars, offset, size));
            offset += size * count;
        }
    }
    Some(out)
}

/// The record type a base points to: `((T *) x)` / `(T *) x`, or a local or parameter declared `T *x`.
fn base_type(base: &str, function: &str) -> Option<String> {
    let b = unwrap(base);
    let b = b.replace(' ', "");
    if let Some(m) = re(r"^\(([A-Za-z_]\w*)\*\)\(?([A-Za-z_]\w*)\)?$").search(&cs(&b), 0) {
        let c = cs(&b);
        return Some(st(&c[m[2]?..m[3]?]));
    }
    if re(r"^[A-Za-z_]\w*$").search(&cs(&b), 0).is_some() {
        let f = cs(function);
        let m = re(&format!(r"\b([A-Za-z_]\w*)\s*\*\s*{b}\s*[;,=)]")).search(&f, 0)?;
        return Some(st(&f[m[2]?..m[3]?]));
    }
    None
}

/// The element index of each store in the run (`None` when the run is not one array's or one type's neighbours).
fn indices(run: &[Store], source: &str, function: &str) -> Option<Vec<i64>> {
    if run.iter().all(|s| s.index.is_some() && s.member == run[0].member) {
        let first = run[0].index?;
        let out: Vec<i64> = run.iter().map(|s| s.index.unwrap() - first).collect();
        return if out.iter().all(|&k| k >= 0) { Some(out) } else { None };
    }
    if run.iter().any(|s| s.index.is_some()) {
        return None;
    }
    let ty = base_type(&run[0].base, function)?;
    let fields = layout(source, &ty)?;
    let find = |m: &str| fields.iter().find(|f| f.0 == m);
    let first = find(&run[0].member)?;
    let mut out = vec![];
    for s in run {
        let f = find(&s.member)?;
        if f.1 != first.1 || f.2 != first.2 || (f.3 - first.3) % first.4 != 0 || f.3 < first.3 {
            return None;
        }
        out.push((f.3 - first.3) / first.4);
    }
    Some(out)
}

fn mentions(text: &str, name: &str) -> bool {
    re(&format!(r"\b{name}\b")).search(&cs(text), 0).is_some()
}

fn declared(text: &str, name: &str) -> bool {
    re(&format!(r"[\w*]\s+\**\s*\b{name}\s*[;,=)\[]")).search(&cs(text), 0).is_some()
}

/// Whether `text` reads through a global: a name `function` does not declare, followed by `->` (after closing
/// parentheses of a cast).
fn global_read(text: &str, function: &str) -> bool {
    let t = cs(text);
    re(r"\b([A-Za-z_]\w*)\s*\)*\s*->").find_all(&t).iter().any(|m| {
        let name = st(&t[m[2].unwrap()..m[3].unwrap()]);
        !declared(function, &name)
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize) {
        Some(Some(p)) if !p.is_empty() => p,
        _ => return vec![],
    };
    let source_text = st(source);
    let head = st(&clean[..part.opening]);
    let head_start = head.rfind(|c| c == ';' || c == '}').map_or(0, |k| k + 1);
    let function = st(&clean[head_start..part.end]);
    let mut fresh = "storeView".to_string();
    let mut k = 2;
    while mentions(&source_text, &fresh) {
        fresh = format!("storeView{k}");
        k += 1;
    }
    let mut sorted = pairs.clone();
    sorted.sort();
    let mut runs: Vec<Edit> = vec![];
    for (open, close) in sorted {
        let units = statements(clean, open as isize + 1, close as isize).unwrap_or_default();
        let mut i = 0;
        while i < units.len() {
            let Some(first) = store(&st(&clean[units[i].0..units[i].1])) else {
                i += 1;
                continue;
            };
            let mut run = vec![first];
            let mut j = i + 1;
            while j < units.len() {
                match store(&st(&clean[units[j].0..units[j].1])) {
                    Some(s) if s.base == run[0].base => {
                        run.push(s);
                        j += 1;
                    }
                    _ => break,
                }
            }
            if run.len() >= 2 {
                let (start, end) = (units[i].0, units[j - 1].1);
                let distinct = {
                    let mut seen: Vec<(String, Option<i64>)> = vec![];
                    run.iter().all(|s| {
                        let key = (s.member.clone(), s.index);
                        let fresh_key = !seen.contains(&key);
                        seen.push(key);
                        fresh_key
                    })
                };
                if distinct && global_read(&st(&clean[end..part.end]), &function) {
                    if let Some(ks) = indices(&run, &source_text, &function) {
                        // values as written in the source (comments kept), one per statement
                        let values: Vec<String> = (i..j)
                            .map(|u| store(&st(&source[units[u].0..units[u].1])).map(|s| s.value))
                            .collect::<Option<Vec<_>>>()
                            .unwrap_or_default();
                        if values.len() == run.len() && !values.iter().any(|v| mentions(v, &fresh)) {
                            let ind = st(&indentation(source, start as isize).unwrap_or_default());
                            let lv = &run[0].lvalue;
                            let mut text = format!("{{\n{ind}    __typeof__({lv}) *{fresh} = &{lv};\n");
                            for (k, v) in ks.iter().zip(&values) {
                                text.push_str(&format!("{ind}    {fresh}[{k}] = {v};\n"));
                            }
                            text.push_str(&format!("{ind}}}"));
                            runs.push((start, end, cs(&text)));
                        }
                    }
                }
            }
            i = j.max(i + 1);
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for e in runs.iter().take(LIMIT) {
        let child = edit(source, &[e.clone()]);
        if child != source && !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
    }
    if runs.len() > 1 {
        let child = edit(source, &runs);
        if child != source && !out.iter().any(|(_, t)| *t == child) {
            out.push((FAMILY.to_string(), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_run_pointer_view.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn array_member_run_before_a_global_read() {
        let src = "void f(Actor *a, f32 x, f32 y, f32 z) {\n    a->out[0] = x;\n    a->out[1] = y + 1.0f;\n    a->out[2] = z;\n    if (D_8007AFF8->m44 & 0x10) {\n        g();\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(
            k[0].contains("    {\n        __typeof__(a->out[0]) *storeView = &a->out[0];\n        storeView[0] = x;\n        storeView[1] = y + 1.0f;\n        storeView[2] = z;\n    }\n    if (D_8007AFF8->m44 & 0x10) {"),
            "{}",
            k[0]
        );
    }

    #[test]
    fn m2c_members_through_a_cast_use_the_typedef_layout() {
        let src = "typedef struct {\n    f32 m0;\n    f32 m4;\n    f32 m8;\n    char padC[0x10];\n    f32 m1C;\n} Rec_s1;\ntypedef struct {\n    char pad0[0x44];\n    s32 m44;\n} Rec_g;\nvoid f(void *s1, f32 x) {\n    (((Rec_s1 *) s1)->m0) = (f32) (x * 2.0f);\n    (((Rec_s1 *) s1)->m4) = x;\n    (((Rec_s1 *) s1)->m8) = x;\n    if ((((Rec_g *) D_8007AFF8)->m44) & 0x10) {\n        g();\n    }\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(
            k[0].contains("__typeof__((((Rec_s1 *) s1)->m0)) *storeView = &(((Rec_s1 *) s1)->m0);\n        storeView[0] = (f32) (x * 2.0f);\n        storeView[1] = x;\n        storeView[2] = x;\n    }"),
            "{}",
            k[0]
        );
    }

    #[test]
    fn two_runs_also_offered_together() {
        let src = "void f(Actor *a, Actor *b) {\n    a->out[0] = 1.0f;\n    a->out[1] = 2.0f;\n    G->x = 1;\n    b->out[1] = 3.0f;\n    b->out[2] = 4.0f;\n    h(G->y);\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 3, "{k:?}");
        assert!(k[2].contains("storeView[1] = 2.0f;") && k[2].contains("&b->out[1];\n        storeView[0] = 3.0f;\n        storeView[1] = 4.0f;"), "{}", k[2]);
    }

    #[test]
    fn left_alone() {
        // one store; no global read after the run; members of different types; a repeated member; a call in the base
        assert!(kids("void f(Actor *a) {\n    a->out[0] = 1.0f;\n    h(G->y);\n}\n").is_empty());
        assert!(kids("void f(Actor *a) {\n    a->out[0] = 1.0f;\n    a->out[1] = 2.0f;\n    h(a->y);\n}\n").is_empty());
        assert!(kids("typedef struct {\n    f32 m0;\n    s32 m4;\n} R;\nvoid f(R *a) {\n    a->m0 = 1.0f;\n    a->m4 = 2;\n    h(G->y);\n}\n").is_empty());
        assert!(kids("void f(Actor *a) {\n    a->out[0] = 1.0f;\n    a->out[0] = 2.0f;\n    h(G->y);\n}\n").is_empty());
        assert!(kids("void f(Actor *a) {\n    get(a)->out[0] = 1.0f;\n    get(a)->out[1] = 2.0f;\n    h(G->y);\n}\n").is_empty());
    }
}
