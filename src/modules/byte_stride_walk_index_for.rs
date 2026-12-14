//! Rust-only repair: m2c's guarded byte-stride pointer walk over a global array, written back as the indexed `for`
//! loop it came from.
//!
//! m2c writes a counted loop over a global word table as a `char *` cursor stepped by the element size beside a
//! separate counter, under a guard on the bound, and a search often leaves it in the `for (;;)` exit-by-`goto` form:
//!
//! ```c
//! if (D_count != 0) {
//!     i = 0;
//!     p = &D_table;
//!     for (;;) {
//!         { { r = f(*(s32 *)p, arg0); }      /* or do { ... } while (0) fences */
//!         i += 1;
//!         if (r != 0) { ...; return -1; }
//!         p += 4; }
//!         if (i >= (u32) D_count) { goto block_5; }
//!         continue;
//!         break;
//!     }
//! }
//! block_5:
//! ```
//!
//! The game had `for (i = 0; i < D_count; i++) { r = f(((s32 *)&D_table)[i], arg0); ... }`. The three changes only
//! pay off together (an SN 2.8.1 N64 game: the guarded pointer walk scored 355, a plain do-while 270 and 50 with the
//! counter's step moved; only the `for` with the index and no cursor gives loop.c the giv whose registers and pre-header
//! order are the target's, 0), so they are one child. The existing walk families (`pointer_walk_index`,
//! `pointer_walk_to_index`) need a cursor stepped by one element and a plain `do { } while`, so neither fires on the
//! byte stride or the `for (;;)` exit.
//!
//! Also accepts the loop as `do { BODY } while (i < B);`. The guard (`B != 0` for an unsigned compare, `B > 0` for a
//! signed one) is what the `for` tests on its first pass, so it goes. The cursor may only be read as `*(T *)p` with
//! `sizeof(T)` its stride, the counter only stepped once, and neither read after the loop.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::scaffold_strip::unfence;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_stride_walk_index_for",
    families: &["byte_stride_walk_index_for"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_stride_walk_index_for";
const ID: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The index just past the `}` matching the `{` at `open` in `clean`.
fn matching(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in clean.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

fn skip_ws(t: &[char], mut k: usize) -> usize {
    while k < t.len() && t[k].is_whitespace() {
        k += 1;
    }
    k
}

/// Whole-word occurrences of `name` in `t` (not a member: no `.`/`->` before it).
fn words(t: &[char], name: &str) -> Vec<(usize, usize)> {
    let p = format!(r"(?<![\w.>]){}(?!\w)", regex_escape(name));
    finditer(&re(&p), t, 0, t.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

fn regex_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if !(c.is_alphanumeric() || c == '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The span of the statement at `s..e` widened to its whole line when it stands alone on it.
fn line_span(t: &[char], s: usize, e: usize) -> (usize, usize) {
    let mut a = s;
    while a > 0 && (t[a - 1] == ' ' || t[a - 1] == '\t') {
        a -= 1;
    }
    let mut b = e;
    while b < t.len() && (t[b] == ' ' || t[b] == '\t') {
        b += 1;
    }
    if (a == 0 || t[a - 1] == '\n') && b < t.len() && t[b] == '\n' {
        (a, b + 1)
    } else {
        (s, e)
    }
}

fn size_of(ty: &str) -> Option<usize> {
    match ty.split_whitespace().collect::<Vec<_>>().join(" ").as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(1),
        "s16" | "u16" | "short" | "unsigned short" => Some(2),
        "s32" | "u32" | "int" | "unsigned int" | "unsigned" | "f32" | "float" | "long" => Some(4),
        t if t.ends_with('*') => Some(4),
        _ => None,
    }
}

/// The rewrite of one guarded walk in `text`, or `None`.
fn rewrite(text: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(text, name) else { return vec![] };
    let clean = part.clean.clone();
    let mut out = vec![];
    let guard = re(&format!(r"\bif\s*\(\s*({ID})\s*(!=|>)\s*0\s*\)\s*\{{"));
    for g in finditer(&guard, &clean, part.opening, part.end) {
        if let Some(t) = one(text, &clean, &part, &g) {
            out.push(t);
        }
    }
    out
}

fn one(text: &[char], clean: &[char], part: &super::integer_repair_support::View, g: &[Option<usize>]) -> Option<Text> {
    let bound = st(&clean[g[2]?..g[3]?]);
    let unsigned_guard = st(&clean[g[4]?..g[5]?]) == "!=";
    let if_start = g[0]?;
    let guard_open = g[1]? - 1;
    let guard_end = matching(clean, guard_open)?;
    if guard_end > part.end {
        return None;
    }
    // The counter's and the cursor's set-up, in either order.
    let init = re(&format!(r"\s*({ID})\s*=\s*0\s*;\s*({ID})\s*=\s*(&\s*)?({ID})\s*;"));
    let init_swapped = re(&format!(r"\s*({ID})\s*=\s*(&\s*)?({ID})\s*;\s*({ID})\s*=\s*0\s*;"));
    let (counter, cursor, amp, array, after_init) = if let Some(m) = init.match_at(clean, guard_open + 1) {
        (st(&clean[m[2]?..m[3]?]), st(&clean[m[4]?..m[5]?]), m[6].is_some(), st(&clean[m[8]?..m[9]?]), m[1]?)
    } else if let Some(m) = init_swapped.match_at(clean, guard_open + 1) {
        (st(&clean[m[8]?..m[9]?]), st(&clean[m[2]?..m[3]?]), m[4].is_some(), st(&clean[m[6]?..m[7]?]), m[1]?)
    } else {
        return None;
    };
    if counter == cursor || counter == bound || cursor == array {
        return None;
    }
    let ce = regex_escape(&counter);
    let be = regex_escape(&bound);
    let cast = r"(?:\(\s*(?:u32|s32|unsigned(?:\s+int)?|int)\s*\)\s*)?";
    let forever = re(r"\s*for\s*\(\s*;\s*;\s*\)\s*\{");
    let do_open = re(r"\s*do\s*\{");
    let (body_s, body_e, loop_end, exit) = if let Some(m) = forever.match_at(clean, after_init) {
        let open = m[1]? - 1;
        let close = matching(clean, open)?;
        let inner = &clean[open + 1..close - 1];
        let tail = re(&format!(
            r"\bif\s*\(\s*{ce}\s*>=\s*{cast}{be}\s*\)\s*(?:\{{\s*)?(goto\s+({ID})|return\s+([^;{{}}]*?))\s*;\s*(?:\}}\s*)?continue\s*;\s*(?:break\s*;\s*)?\Z"
        ));
        let t = tail.search(inner, 0)?;
        let exit = if t[4].is_some() { Exit::Goto(st(&inner[t[4]?..t[5]?])) } else { Exit::Return(st(&inner[t[6]?..t[7]?])) };
        (open + 1, open + 1 + t[0]?, close, exit)
    } else if let Some(m) = do_open.match_at(clean, after_init) {
        let open = m[1]? - 1;
        let close = matching(clean, open)?;
        let w = re(&format!(r"\s*while\s*\(\s*{ce}\s*<\s*{cast}{be}\s*\)\s*;")).match_at(clean, close)?;
        (open + 1, close - 1, w[1]?, Exit::Fall)
    } else {
        return None;
    };
    // Nothing else in the guard's block.
    if skip_ws(clean, loop_end) != guard_end - 1 {
        return None;
    }
    // What follows the guard must be where the loop's exit goes.
    let after = skip_ws(clean, guard_end);
    let mut label_span = None;
    match &exit {
        Exit::Goto(label) => {
            let m = re(&format!(r"{}\s*:", regex_escape(label))).match_at(clean, after)?;
            // Drop the label only when this was its one goto.
            let gotos = finditer(&re(&format!(r"\bgoto\s+{}\s*;", regex_escape(label))), clean, part.opening, part.end).len();
            if gotos == 1 {
                label_span = Some(line_span(text, m[0]?, m[1]?));
            }
        }
        Exit::Return(value) => {
            let m = re(r"return\s+([^;{}]*?)\s*;").match_at(clean, after)?;
            if st(&clean[m[2]?..m[3]?]).split_whitespace().collect::<String>() != value.split_whitespace().collect::<String>() {
                return None;
            }
        }
        Exit::Fall => {}
    }
    let body = &clean[body_s..body_e];
    // The counter: stepped once, read nowhere else in the body.
    let step = |v: &str| {
        let e = regex_escape(v);
        re(&format!(r"(?<![\w.>])(?:{e}\s*\+=\s*(\w+)|{e}\s*\+\+|\+\+\s*{e}|{e}\s*=\s*{e}\s*\+\s*(\w+))\s*;"))
    };
    let csteps = finditer(&step(&counter), body, 0, body.len());
    if csteps.len() != 1 || words(body, &counter).len() != 1 {
        return None;
    }
    if csteps[0][2].or(csteps[0][4]).is_some() {
        let m = &csteps[0];
        let k = if m[2].is_some() { st(&body[m[2]?..m[3]?]) } else { st(&body[m[4]?..m[5]?]) };
        if k != "1" {
            return None;
        }
    }
    // The cursor: stepped once by the size of the one type it is read as.
    let psteps = finditer(&step(&cursor), body, 0, body.len());
    if psteps.len() != 1 {
        return None;
    }
    let pm = &psteps[0];
    let stride: usize = match pm[2].or(pm[4]) {
        Some(_) => {
            let k = if pm[2].is_some() { st(&body[pm[2]?..pm[3]?]) } else { st(&body[pm[4]?..pm[5]?]) };
            match k.strip_prefix("0x").or_else(|| k.strip_prefix("0X")) {
                Some(h) => usize::from_str_radix(h, 16).ok()?,
                None => k.parse().ok()?,
            }
        }
        None => 1,
    };
    let reads = finditer(&re(&format!(r"\*\s*\(\s*([A-Za-z_][\w ]*?\s*\**)\s*\*\s*\)\s*{}(?!\w)", regex_escape(&cursor))), body, 0, body.len());
    let uses = words(body, &cursor).len();
    if reads.is_empty() || uses != reads.len() + 1 {
        return None;
    }
    let ty = st(&body[reads[0][2]?..reads[0][3]?]).trim().to_string();
    if reads.iter().any(|m| st(&body[m[2].unwrap()..m[3].unwrap()]).trim() != ty) || size_of(&ty)? != stride {
        return None;
    }
    // Neither is read after the loop (the counter may be set afresh).
    let rest = &clean[guard_end..part.end];
    if !words(rest, &cursor).is_empty() {
        return None;
    }
    if let Some(&(s, _)) = words(rest, &counter).first() {
        if re(&format!(r"{ce}\s*=[^=]")).match_at(rest, s).is_none() {
            return None;
        }
    }
    // The signedness the guard proves the first pass of.
    let compare_unsigned = body_cast_unsigned(clean, &ce, &be) || declared_unsigned(clean, part.opening, &counter);
    if unsigned_guard != compare_unsigned {
        return None;
    }
    let bound_text = match bound_cast(clean, &ce, &be) {
        Some(c) => format!("{c}{bound}"),
        None => bound.clone(),
    };
    // Build the body: the steps dropped, each read an index.
    let base = if amp { format!("&{array}") } else { array.clone() };
    let mut edits = vec![];
    for m in [pm, &csteps[0]] {
        let (s, e) = line_span(text, body_s + m[0]?, body_s + m[1]?);
        edits.push((s, e, vec![]));
    }
    for m in &reads {
        edits.push((body_s + m[0]?, body_s + m[1]?, cs(&format!("(({ty} *){base})[{counter}]"))));
    }
    let new_body = edit(&text[..body_e], &edits);
    let new_body: Text = new_body[body_s..new_body.len()].to_vec();
    let head = format!("for ({counter} = 0; {counter} < {bound_text}; {counter} += 1) {{");
    let mut whole: Text = cs(&head);
    whole.extend(new_body);
    whole.extend(cs("}"));
    let mut top = vec![(if_start, guard_end, whole)];
    if let Some((s, e)) = label_span {
        top.push((s, e, vec![]));
    }
    // The cursor's declaration goes when nothing reads it any more.
    let decl = re(&format!(r"\b[A-Za-z_][\w \t]*\*[ \t]*{}[ \t]*;", regex_escape(&cursor)));
    if let Some(d) = decl.search(&clean[..if_start], part.opening) {
        if words(&clean[part.opening..part.end], &cursor).len() == 1 + uses + 1 {
            let (s, e) = line_span(text, d[0]?, d[1]?);
            top.push((s, e, vec![]));
        }
    }
    let out = edit(text, &top);
    if out == text {
        None
    } else {
        Some(out)
    }
}

fn bound_cast(clean: &[char], ce: &str, be: &str) -> Option<String> {
    let m = re(&format!(r"\b{ce}\s*(?:>=|<)\s*(\(\s*(?:u32|s32|unsigned(?:\s+int)?|int)\s*\)\s*){be}\b")).search(clean, 0)?;
    Some(st(&clean[m[2]?..m[3]?]).split_whitespace().collect::<Vec<_>>().join(" ") + " ")
}

fn body_cast_unsigned(clean: &[char], ce: &str, be: &str) -> bool {
    bound_cast(clean, ce, be).is_some_and(|c| c.contains("u32") || c.contains("unsigned"))
}

fn declared_unsigned(clean: &[char], from: usize, counter: &str) -> bool {
    re(&format!(r"\b(?:u32|u16|u8|unsigned(?:\s+int)?)\s+{}\s*;", regex_escape(counter))).search(clean, from).is_some()
}

enum Exit {
    Goto(String),
    Return(String),
    Fall,
}

/// `variants(source, name)`: the indexed `for` loop for each guarded byte-stride walk, read with the search's
/// `do { } while (0)` fences opened when the plain source has none to offer.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |t: Text| {
        if t != source && !out.iter().any(|(_, o)| *o == t) {
            out.push((cs(FAMILY), t));
        }
    };
    for t in rewrite(source, name) {
        push(t);
    }
    if let Some(open) = unfence(source, name) {
        for t in rewrite(&open, name) {
            push(t);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_stride_walk_index_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = "s32 func_8004CD7C();\nextern s32 D_8009C798;\nextern s32 D_8009C898;\nextern u32 D_8009C8A0;\n\n\
s32 func_8004CC50(s32 arg0) {\n    char *var_s2;\n    s32 temp_v0;\n    u32 var_s1;\n\n    if (D_8009C8A0 != 0) {\n        var_s1 = 0;\n        var_s2 = &D_8009C798;\n\
for (;;)\n{\n        do { do { temp_v0 = func_8004CD7C(*(s32 *)var_s2, arg0); } while (0);\n        var_s1 += 1;\n        if (temp_v0 != 0) {\n\
            func_80071700(temp_v0);\n            func_8007169C(D_8009C898, temp_v0);\n            return -1;\n        }\n        var_s2 += 4; } while (0);\n\
        if (var_s1 >= (u32) D_8009C8A0) {\n            goto block_5;\n        }\n        continue;\nbreak;\n}\n    }\nblock_5:\n    return 0;\n}\n";

    fn only(src: &str) -> String {
        // The source as it is and with its fences opened: two children.
        let v = variants(&cs(src), &cs("func_8004CC50"));
        assert_eq!(v.len(), 2);
        v[1].1.iter().collect()
    }

    #[test]
    fn rewrites_the_forever_goto_walk_with_fences() {
        let out = only(SAVED);
        assert!(out.contains("for (var_s1 = 0; var_s1 < (u32) D_8009C8A0; var_s1 += 1) {"), "{out}");
        assert!(out.contains("func_8004CD7C(((s32 *)&D_8009C798)[var_s1], arg0)"), "{out}");
        assert!(!out.contains("var_s2"), "{out}");
        assert!(!out.contains("block_5"), "{out}");
        assert!(!out.contains("if (D_8009C8A0 != 0)"), "{out}");
        assert!(!out.contains("var_s1 += 1;\n"), "{out}");
        assert!(!out.contains("while (0)"), "{out}");
        assert!(out.contains("return -1;"), "{out}");
    }

    #[test]
    fn rewrites_the_do_while_walk() {
        let src = "s32 f(s32 a) {\n    char *p;\n    u32 i;\n    s32 r;\n\n    if (N != 0) {\n        i = 0;\n        p = &T;\n        do {\n            r = g(*(s16 *)p);\n            i += 1;\n            p += 2;\n        } while (i < N);\n    }\n    return 0;\n}\n";
        let v = variants(&cs(src), &cs("f"));
        assert_eq!(v.len(), 1);
        let out: String = v[0].1.iter().collect();
        assert!(out.contains("for (i = 0; i < N; i += 1) {"), "{out}");
        assert!(out.contains("g(((s16 *)&T)[i])"), "{out}");
    }

    #[test]
    fn leaves_a_stride_that_is_not_the_element_size() {
        let src = "s32 f(s32 a) {\n    char *p;\n    u32 i;\n\n    if (N != 0) {\n        i = 0;\n        p = &T;\n        do {\n            g(*(s32 *)p);\n            i += 1;\n            p += 8;\n        } while (i < N);\n    }\n    return 0;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_cursor_read_after_the_loop() {
        let src = "s32 f(s32 a) {\n    char *p;\n    u32 i;\n\n    if (N != 0) {\n        i = 0;\n        p = &T;\n        do {\n            g(*(s32 *)p);\n            i += 1;\n            p += 4;\n        } while (i < N);\n    }\n    return (s32) p;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_signed_guard_on_an_unsigned_compare() {
        let src = "s32 f(s32 a) {\n    char *p;\n    u32 i;\n\n    if (N > 0) {\n        i = 0;\n        p = &T;\n        do {\n            g(*(s32 *)p);\n            i += 1;\n            p += 4;\n        } while (i < N);\n    }\n    return 0;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
