//! float_store_temp_chain: float arithmetic stored into integer fields, routed through one shared integer local.
//!
//! GCC 2.7.2's first scheduler (`sched.c`) sees each `field = x * K;` as an independent float-to-int conversion
//! (`fix_truncdfsi2`, `trunc.w.d` + `mfc1`) feeding its store; a conversion has no memory dependence, so the
//! scheduler hoists every one of them (and their multiplies) to the top of the block, the conversions land in a
//! different integer register each and the floats overflow the caller-saved FPRs. A target whose conversions all go
//! through one register right before their stores (`trunc.w.d; mfc1 $v0; sh $v0`, twelve times) was written with
//! one integer local reused for every converted value (`t = x * K; field = t;`): the reuse gives each conversion an
//! output dependence on the previous one and an anti dependence on the previous store, so the scheduler keeps them
//! in source order. On a 257-instruction SN64 vertex-ring builder the clean typed rewrite went 14744 -> 10064 with
//! only this change (docs/learnings in decompdecomp: finding/float-store-conversions-share-one-int-local).
//!
//! The rewrite: every statement `LHS = RHS;` whose left side is a memory store (a `->` field, an index, a deref or
//! m2c's `M2C_FIELD`) and whose right side reads a float (a local declared `f32`/`f64`/`float`/`double`, or a float
//! literal) becomes `T = RHS;` then `LHS = T;`, all with one fresh `s32 T` declared at the top of the function.
//! Offered once with an `s32` local and once with an `s16` one. Needs at least two such stores (one alone has
//! nothing to chain with).

use super::csource::find;
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_store_temp_chain",
    families: &["float_store_temp_chain"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_store_temp_chain";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The names the function body declares with a float type (`f32 a, b;`, `double d = 1.0;`).
fn float_locals(body: &[char]) -> Vec<String> {
    let decl = re_m(r"^[ \t]*(?:register[ \t]+|const[ \t]+)*(?:f32|f64|float|double)[ \t]+([^;(){}]+);");
    let mut out = vec![];
    for m in finditer(&decl, body, 0, body.len()) {
        for part in s(group(body, &m, 1)).split(',') {
            let name: String = part
                .split('=')
                .next()
                .unwrap_or("")
                .trim()
                .trim_start_matches('*')
                .trim()
                .to_string();
            if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                out.push(name);
            }
        }
    }
    out
}

/// The function's parameters declared with a float type.
fn float_params(head: &[char]) -> Vec<String> {
    let p = re(r"\b(?:f32|f64|float|double)\s+([A-Za-z_]\w*)\s*[,)]");
    finditer(&p, head, 0, head.len()).iter().map(|m| s(group(head, m, 1))).collect()
}

/// The type word the source declares the member, array or pointer a store's left side ends in, if it declares it.
fn destination(lhs: &str, source: &str) -> Vec<String> {
    let cast = cs(lhs);
    if let Some(m) = re(r"(?:\*\s*\(|M2C_FIELD\s*\([^,]*,)\s*([A-Za-z_]\w*)\s*\*").search(&cast, 0) {
        return vec![s(group(&cast, &m, 1))];
    }
    // the last member, else the array or pointer written through
    let named = re(r"(?:->|\.)\s*([A-Za-z_]\w*)\)*\s*(?:\[[^\]]*\])?\s*$");
    let based = re(r"^[\s*(]*([A-Za-z_]\w*)");
    let Some(m) = named.search(&cast, 0).or_else(|| based.search(&cast, 0)) else { return vec![] };
    let name = s(group(&cast, &m, 1));
    let text = cs(source);
    let declared = re(&format!(r"\b([A-Za-z_]\w*)[\s*]+(?:[A-Za-z_]\w*\s*,[\s*]*)*{name}\s*(?:\[[^\]]*\]\s*)?[;,)]"));
    finditer(&declared, &text, 0, text.len()).iter().map(|m| s(group(&text, m, 1))).collect()
}

/// The integer type `rhs` is cast to as a whole: its value is one already, so a local at least as wide keeps it.
fn cast_of(rhs: &str) -> Option<String> {
    let text = cs(rhs.trim());
    let cast = re(r"^\(\s*(s8|u8|s16|u16|s32|int|short|char)\s*\)\s*");
    let first = cast.match_at(&text, 0)?;
    let kind = s(group(&text, &first, 1));
    let mut at = first[1]?;
    while let Some(more) = re(r"^\(\s*[sfu](?:8|16|32|64)\s*\)\s*").match_at(&text[at..], 0) {
        at += more[1]?;
    }
    let mut rest: String = text[at..].iter().collect();
    if let Some(called) = rest.find('(') {
        // a name before the parenthesis is the function called
        if rest[..called].chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            rest = rest[called..].to_string();
        }
    }
    if !rest.starts_with('(') {
        return rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_').then_some(kind);
    }
    let mut depth = 0;
    for (k, c) in rest.char_indices() {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        if depth == 0 {
            return (k + 1 == rest.len()).then_some(kind);
        }
    }
    None
}

fn reads_float(rhs: &str, floats: &[String]) -> bool {
    let lit = re(r"(?:\b\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?[fF]?");
    let rc = cs(rhs);
    if !finditer(&lit, &rc, 0, rc.len()).is_empty() {
        return true;
    }
    let word = re(r"[A-Za-z_]\w*");
    finditer(&word, &rc, 0, rc.len()).iter().any(|m| floats.iter().any(|f| f.as_str() == s(group(&rc, m, 0))))
}

fn uses_word(body: &str, name: &str) -> bool {
    let b = cs(body);
    let w = re(&format!(r"\b{}\b", name));
    !finditer(&w, &b, 0, b.len()).is_empty()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let text = &source[start..end.min(source.len())];
    let Some(open) = text.iter().position(|&c| c == '{') else { return vec![] };
    let body = &text[open + 1..];
    let mut floats = float_locals(body);
    floats.extend(float_params(&text[..open]));
    if floats.is_empty() && !s(body).contains('.') {
        return vec![];
    }
    // A store statement on its own line: the left side reaches memory, the operator is a plain `=`.
    let stmt = re_m(r"^([ \t]*)([^;=\n{}]*?(?:->|\[|\*|M2C_FIELD)[^;=\n{}]*?)[ \t]*=[ \t]*([^;=\n{}][^;\n{}]*);[ \t]*$");
    let decl_like = re(r"^\s*(?:register\s+|const\s+|static\s+|volatile\s+|unsigned\s+|signed\s+)*(?:[su](?:8|16|32|64)|f32|f64|float|double|int|short|char|long|void|[A-Z]\w*)\s+\**\s*[A-Za-z_]");
    let assigns = re(r"(?<![=!<>])=(?!=)|<<=|>>=");
    let mut hits: Vec<(usize, usize, String, String, String)> = vec![];
    for m in finditer(&stmt, body, 0, body.len()) {
        let lhs = s(group(body, &m, 2));
        let rhs = s(group(body, &m, 3));
        let lc = cs(&lhs);
        if decl_like.search_from(&lc, 0, false).map(|c| c[0] == Some(0)).unwrap_or(false) {
            continue;
        }
        // `p->x -= f` would become `p->x - = conv`, and `a = b = f` would be split in the middle
        if lhs.trim_end().ends_with(['-', '+', '*', '/', '%', '&', '|', '^', '<', '>', '!']) || assigns.search(&cs(&rhs), 0).is_some() {
            continue;
        }
        // A float destination (`*(f32 *)p`, `M2C_FIELD(p, f64 *, 4)`) is no conversion.
        if lhs.contains("f32") || lhs.contains("f64") || lhs.contains("float") || lhs.contains("double") {
            continue;
        }
        // nor is a member or array the source declares float, and an unsigned word converts otherwise, unless the value
        // is cast to an integer already
        if cast_of(&rhs).is_none() && destination(lhs.trim(), &s(source)).iter().any(|t| matches!(t.as_str(), "f32" | "f64" | "float" | "double" | "u32")) {
            continue;
        }
        if !reads_float(&rhs, &floats) {
            continue;
        }
        hits.push((m[0].unwrap(), m[1].unwrap(), s(group(body, &m, 1)), lhs.trim().to_string(), rhs.trim().to_string()));
    }
    if hits.len() < 2 {
        return vec![];
    }
    let body_s = s(body);
    let mut temp = String::from("conv");
    let mut n = 2;
    while uses_word(&s(text), &temp) {
        temp = format!("conv{n}");
        n += 1;
    }
    // Where the declaration goes: after the opening brace's line.
    let mut out = vec![];
    // a halfword local cuts what a wider place would keep
    let narrow = hits.iter().all(|h| {
        if cast_of(&h.4).is_some_and(|t| matches!(t.as_str(), "s8" | "u8" | "s16" | "short" | "char")) {
            return true;
        }
        let kinds = destination(&h.3, &s(source));
        !kinds.is_empty() && kinds.iter().all(|t| matches!(t.as_str(), "s8" | "u8" | "s16" | "u16" | "char" | "short"))
    });
    for ty in ["s32", "s16"].into_iter().filter(|&ty| ty == "s32" || narrow) {
        let mut child = body_s.chars().collect::<Vec<char>>();
        for (a, b, indent, lhs, rhs) in hits.iter().rev() {
            let new = format!("{indent}{temp} = {rhs};\n{indent}{lhs} = {temp};");
            child.splice(*a..*b, new.chars());
        }
        let mut decl: Text = cs(&format!("\n    {ty} {temp};"));
        // keep the opening line break where it was
        let mut newbody = vec![];
        newbody.append(&mut decl);
        newbody.extend(child);
        let mut full: Text = source[..start + open + 1].to_vec();
        full.extend(newbody);
        full.extend_from_slice(&source[end.min(source.len())..]);
        if full != source {
            out.push((cs(FAMILY), full));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_store_temp_chain.variants" => {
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
    fn compound_and_chained_assignments_are_left_alone() {
        let src = "void f(f32 a, V *p) {\n    p->x -= a;\n    p->m *= a;\n    p->r = p->s = a;\n    p->y = a;\n    p->z = a == 1.0f;\n}\n";
        for child in run(src) {
            assert!(child.contains("    p->x -= a;\n    p->m *= a;\n    p->r = p->s = a;\n"), "{child}");
        }
        assert!(!run(src).is_empty());
    }

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn chains_float_stores_through_one_int_local() {
        let src = "typedef struct { s16 x; s16 y; } V;\nextern V *gv;\nvoid f(f32 a, f32 b) {\n    gv->x = a * 150.0;\n    gv->y = b * 140.0;\n    gv++;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("    s32 conv;\n"));
        assert!(out[0].contains("    conv = a * 150.0;\n    gv->x = conv;\n    conv = b * 140.0;\n    gv->y = conv;\n"));
        assert!(out[1].contains("    s16 conv;\n"));
    }

    #[test]
    fn reads_m2c_fields_and_float_locals() {
        let src = "void f(void) {\n    f64 d;\n    void *p;\n    M2C_FIELD(p, s16 *, 0) = (s16) (s32) (d * 2);\n    M2C_FIELD(p, s16 *, 2) = (s16) (s32) d;\n    M2C_FIELD(p, f32 *, 4) = d;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("conv = (s16) (s32) (d * 2);\n    M2C_FIELD(p, s16 *, 0) = conv;"));
        assert!(out[0].contains("conv = (s16) (s32) d;\n    M2C_FIELD(p, s16 *, 2) = conv;"));
        // the float destination is left alone
        assert!(out[0].contains("    M2C_FIELD(p, f32 *, 4) = d;"));
    }

    #[test]
    fn needs_two_float_stores_and_a_fresh_name() {
        assert!(run("void f(f32 a) {\n    *(s16 *)0x80000000 = a * 2.0;\n}\n").is_empty());
        assert!(run("void f(s32 a, s16 *p) {\n    p[0] = a * 2;\n    p[1] = a;\n}\n").is_empty());
        let out = run("void f(f32 a, s16 *p) {\n    s32 conv;\n    p[0] = a * 2.0;\n    p[1] = a;\n    conv = 1;\n}\n");
        assert!(out[0].contains("s32 conv2;"));
        assert!(out[0].contains("conv2 = a;\n    p[1] = conv2;"));
    }

    #[test]
    fn a_float_member_gets_no_integer_local() {
        let body = |k: &str| format!("typedef struct {{ {k} a; {k} b; }} R;\nvoid f(R *p, f32 x) {{\n    p->a = x;\n    p->b = x;\n}}\n");
        let made = |k: &str| variants(&cs(&body(k)), &cs("f")).len();
        assert_eq!((made("f32"), made("s32"), made("s16")), (0, 1, 2));
    }
    #[test]
    fn a_value_cast_to_an_integer_keeps_it_in_a_local_as_wide() {
        let body = |k: &str, v: &str| format!("typedef struct {{ {k} a; {k} b; }} R;\nvoid f(R *p, f32 x) {{\n    p->a = {v};\n    p->b = {v};\n}}\n");
        let made = |k: &str, v: &str| variants(&cs(&body(k, v)), &cs("f")).len();
        assert_eq!((made("f32", "(s16) (x * 2.0f)"), made("f32", "(s32) x"), made("u32", "(s32) (f32) g(x)")), (2, 1, 1));
        assert_eq!((made("f32", "(s32) x * 2.0f"), made("f32", "(u32) x")), (0, 0));
    }

}
