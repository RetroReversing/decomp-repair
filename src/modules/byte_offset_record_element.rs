//! Rust-only repair: one record element of a byte pointer that m2c wrote as byte sums with a constant past the
//! record's start, `p = D + i * 0x18 + 0xFFC;` beside reads `*(s32 *)(D + i * 0x18 + 0x1008)`, written as the
//! element of a record array that sits `0xFFC` bytes into the object,
//! `p = ((U8Bytes24At0xFFC *) D)->e[i].b;` and `*(s32 *)(((U8Bytes24At0xFFC *) D)->e[i].b + 0xC)`, with
//! `typedef struct { u8 b[24]; } U8Bytes24;` and `typedef struct { u8 pad[0xFFC]; U8Bytes24 e[1]; } U8Bytes24At0xFFC;`
//! declared before the function.
//!
//! IDO 5.3 `-O1` (one function, a hypothesis read from the output; IDO's source is not public): a 391-instruction N64
//! score-table printer kept the element address `D + i * 0x18` in one register for the assignment and both guard
//! reads (`addu $t5,$t2,$t4; addiu $t6,$t5,0xFFC; lw $t7,0x1008($t5)`), with the global's `lw` given the lower
//! temporary before the counter's. The byte sums compile to the same instructions with the counter's load and the
//! global's in each other's registers (270). Only every sum of the group written through one record element at once
//! matched (270 -> 0); the assignment alone was 1255, the reads alone 1365, and a record array cast off the offset
//! base (`((R *)(D + 0xFFC))[i]`) 1180, so the pad has to be inside the record the base points to. One child per
//! group (base, index and stride) with every site of it, and one with all groups.
//!
//! The children compute the same addresses: `((P *) D)->e[i].b` is `D + C + i * K` with the pad `C` the smallest
//! constant of the group and `sizeof(e[0]) == K` (a struct of bytes has no padding); each other site adds its own
//! constant minus `C`, kept below `K` so every read stays inside its element. `.b` decays to the base's own byte type.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "byte_offset_record_element";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 434,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Edit = (usize, usize, String);

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn ident(t: &str) -> bool {
    !t.is_empty() && !t.as_bytes()[0].is_ascii_digit() && t.bytes().all(word)
}

fn balanced(t: &str) -> bool {
    let mut depth = 0i32;
    for c in t.bytes() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn unwrap(t: &str) -> &str {
    let mut t = t.trim();
    while t.starts_with('(') && t.ends_with(')') && balanced(&t[1..t.len() - 1]) {
        t = t[1..t.len() - 1].trim();
    }
    t
}

/// Split `t` at every top-level binary `sep` (`+` or `*`, not `++`, not a unary sign or dereference).
fn split_top(t: &str, sep: u8) -> Vec<&str> {
    let b = t.as_bytes();
    let mut parts = vec![];
    let (mut depth, mut last) = (0i32, 0usize);
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            c if c == sep && depth == 0 => {
                let doubled = (i + 1 < b.len() && b[i + 1] == sep) || (i > 0 && b[i - 1] == sep);
                let operand_before = t[last..i].trim();
                if !doubled && !operand_before.is_empty() {
                    parts.push(&t[last..i]);
                    last = i + 1;
                }
            }
            _ => {}
        }
    }
    parts.push(&t[last..]);
    parts
}

/// The terms of a sum, with parenthesised inner sums flattened (`(D + i * K) + C` is three terms).
fn terms(t: &str) -> Vec<String> {
    let mut out = vec![];
    for p in split_top(unwrap(t), b'+') {
        let inner = unwrap(p);
        if inner.len() < p.trim().len() && split_top(inner, b'+').len() > 1 {
            out.extend(terms(inner));
        } else {
            out.push(p.trim().to_string());
        }
    }
    out
}

fn literal(t: &str) -> Option<u64> {
    let t = unwrap(t).trim_end_matches(['u', 'U']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()) {
        t.parse().ok()
    } else {
        None
    }
}

/// `index * K` or `K * index` as `(index, K)`.
fn product(t: &str) -> Option<(String, u64)> {
    let parts = split_top(unwrap(t), b'*');
    if parts.len() != 2 {
        return None;
    }
    let (a, b) = (parts[0].trim(), parts[1].trim());
    let (index, k) = match (literal(a), literal(b)) {
        (None, Some(k)) => (a, k),
        (Some(k), None) => (b, k),
        _ => return None,
    };
    let index = unwrap(index);
    if index.is_empty() || index.contains(['=', ',', '?']) || !balanced(index) {
        return None;
    }
    Some((index.to_string(), k))
}

const BYTE_TYPES: [&str; 5] = ["u8", "s8", "char", "unsigned char", "signed char"];

/// Byte pointers `[extern|register] T *name` declared in `t` (parameters, locals, globals), name -> byte type.
fn byte_pointers(t: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    let b = t.as_bytes();
    for (i, _) in t.match_indices('*') {
        let after = t[i + 1..].trim_start();
        let end = after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(after.len());
        let name = &after[..end];
        let rest = after[end..].trim_start();
        if !ident(name) || !(rest.starts_with(';') || rest.starts_with(',') || rest.starts_with(')')) {
            continue;
        }
        let pre = t[..i].trim_end();
        let kind = BYTE_TYPES.iter().find(|k| {
            pre.ends_with(**k) && {
                let s = pre.len() - k.len();
                s == 0 || !word(b[s - 1])
            }
        });
        let Some(kind) = kind else { continue };
        let s = pre.len() - kind.len();
        let before = t[..s].trim_end();
        let lead_ok = before.is_empty()
            || before.ends_with(['(', ',', ';', '{', '}', '\n'])
            || ["extern", "register", "static", "const", "volatile"].iter().any(|w| before.ends_with(w));
        if lead_ok && !out.iter().any(|(n, _)| n == name) {
            out.push((name.to_string(), kind.to_string()));
        }
    }
    out
}

fn tag(kind: &str) -> &'static str {
    match kind {
        "u8" | "unsigned char" => "U8",
        "s8" | "signed char" => "S8",
        _ => "Char",
    }
}

/// One sum `base + index * K + C` in the body: the span it replaces, whether it is an assignment's right side, and its parts.
struct Site {
    span: (usize, usize),
    assigned: bool,
    base: String,
    kind: String,
    index: String,
    stride: u64,
    offset: u64,
}

/// The expression around position `at`: out to the nearest unmatched `(` / `)`, or an assignment's `=` / `;`.
fn enclosing(clean: &str, at: usize, opening: usize, end: usize) -> Option<(usize, usize, bool)> {
    let b = clean.as_bytes();
    let stop = |c: u8| matches!(c, b',' | b';' | b'{' | b'}' | b'?' | b':' | b'<' | b'>' | b'!' | b'|' | b'&' | b'[' | b']');
    let (mut i, mut depth) = (at, 0i32);
    let (start, assigned) = loop {
        if i <= opening {
            return None;
        }
        i -= 1;
        match b[i] {
            b')' => depth += 1,
            b'(' if depth > 0 => depth -= 1,
            b'(' => break (i + 1, false),
            b'=' if depth == 0 => {
                if matches!(b[i - 1], b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^' | b'%') {
                    return None;
                }
                break (i + 1, true);
            }
            c if depth == 0 && stop(c) => return None,
            _ => {}
        }
    };
    let (mut j, mut depth) = (at, 0i32);
    let finish = loop {
        if j >= end {
            return None;
        }
        match b[j] {
            b'(' => depth += 1,
            b')' if depth > 0 => depth -= 1,
            b')' if !assigned => break j,
            b';' if depth == 0 && assigned => break j,
            c if depth == 0 && (stop(c) || c == b'=' || c == b')') => return None,
            _ => {}
        }
        j += 1;
    };
    Some((start, finish, assigned))
}

fn sites(clean: &str, opening: usize, end: usize, pointers: &[(String, String)]) -> Vec<Site> {
    let b = clean.as_bytes();
    let mut out: Vec<Site> = vec![];
    for (base, kind) in pointers {
        for (at, _) in clean[opening..end].match_indices(base.as_str()) {
            let at = opening + at;
            let e = at + base.len();
            if (at > 0 && word(b[at - 1])) || (e < b.len() && word(b[e])) {
                continue;
            }
            let Some((mut s, mut f, mut assigned)) = enclosing(clean, at, opening, end) else { continue };
            let mut parts = terms(&clean[s..f]);
            // `(D + i * K) + C`: the base's own parentheses hold part of the sum, so look one group further out
            let mut tries = 0;
            while parts.len() < 3 && !assigned && tries < 3 {
                let Some(outer) = enclosing(clean, s - 1, opening, end) else { break };
                (s, f, assigned) = outer;
                parts = terms(&clean[s..f]);
                tries += 1;
            }
            if out.iter().any(|o| o.span == (s, f)) {
                continue;
            }
            if parts.len() != 3 {
                continue;
            }
            let bases: Vec<usize> = (0..3).filter(|&j| unwrap(&parts[j]) == base).collect();
            let products: Vec<(usize, (String, u64))> = (0..3).filter_map(|j| product(&parts[j]).map(|p| (j, p))).collect();
            let offsets: Vec<(usize, u64)> = (0..3).filter_map(|j| literal(&parts[j]).map(|v| (j, v))).collect();
            if bases.len() != 1 || products.len() != 1 || offsets.len() != 1 {
                continue;
            }
            let (index, stride) = products[0].1.clone();
            if !(2..=0x1000).contains(&stride) || index.contains(base.as_str()) {
                continue;
            }
            out.push(Site { span: (s, f), assigned, base: base.clone(), kind: kind.clone(), index, stride, offset: offsets[0].1 });
        }
    }
    out
}

fn apply(source: &str, edits: &[Edit]) -> Option<String> {
    let mut ordered = edits.to_vec();
    ordered.sort();
    let mut out = String::new();
    let mut at = 0;
    for (s, e, r) in ordered {
        if s < at {
            return None;
        }
        out.push_str(&source[at..s]);
        out.push_str(&r);
        at = e;
    }
    out.push_str(&source[at..]);
    Some(out)
}

fn declared(t: &str, name: &str) -> bool {
    let b = t.as_bytes();
    t.match_indices(name).any(|(s, _)| {
        let e = s + name.len();
        (s == 0 || !word(b[s - 1])) && (e >= b.len() || !word(b[e]))
    })
}

/// A group of sites over one element: its edits and the typedefs it needs (name, text).
struct Group {
    edits: Vec<Edit>,
    types: Vec<(String, String)>,
}

fn group(sites: &[&Site]) -> Option<Group> {
    let first = sites[0];
    let pad = sites.iter().map(|s| s.offset).min()?;
    let k = first.stride;
    // one element: every other constant lands inside it, and some site is the element's own address or an assignment
    if sites.iter().any(|s| s.offset - pad >= k) || !sites.iter().any(|s| s.assigned || s.offset == pad) {
        return None;
    }
    let kind = &first.kind;
    let bytes = format!("{}Bytes{k}", tag(kind));
    let mut types = vec![(bytes.clone(), format!("typedef struct {{ {kind} b[{k}]; }} {bytes};\n"))];
    let element = if pad == 0 {
        format!("(({bytes} *) {})[{}].b", first.base, first.index)
    } else {
        let rec = format!("{bytes}At0x{pad:X}");
        types.push((rec.clone(), format!("typedef struct {{ {kind} pad[0x{pad:X}]; {bytes} e[1]; }} {rec};\n")));
        format!("(({rec} *) {})->e[{}].b", first.base, first.index)
    };
    let edits = sites
        .iter()
        .map(|s| {
            let text = if s.offset == pad { element.clone() } else { format!("{element} + 0x{:X}", s.offset - pad) };
            let lead = if s.assigned { " " } else { "" };
            (s.span.0, s.span.1, format!("{lead}{text}"))
        })
        .collect();
    Some(Group { edits, types })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let text: String = part.source.iter().collect();
    let clean: String = part.clean.iter().collect();
    if !text.is_ascii() || clean.len() != text.len() {
        return vec![];
    }
    let (opening, end) = (part.opening, part.end.min(clean.len()));
    let header: String = super::csource::blank(header).iter().collect();
    let start = clean[..opening].rfind([';', '}']).map_or(0, |p| p + 1);
    let scope = format!("{header}\n{}\n{}", &clean[..start], &clean[start..end]);
    let pointers = byte_pointers(&scope);
    if pointers.is_empty() {
        return vec![];
    }
    let found = sites(&clean, opening, end, &pointers);
    // groups by base, index and stride, in first-site order; a group needs two sites (the shared element)
    let mut keys: Vec<(String, String, u64)> = vec![];
    for s in &found {
        let key = (s.base.clone(), s.index.clone(), s.stride);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    let groups: Vec<Group> = keys
        .iter()
        .filter_map(|(b, i, k)| {
            let members: Vec<&Site> = found.iter().filter(|s| &s.base == b && &s.index == i && s.stride == *k).collect();
            if members.len() < 2 {
                return None;
            }
            group(&members)
        })
        .collect();
    let line = clean[start..opening].find(|c: char| !c.is_whitespace()).map_or(start, |p| start + p);
    let child = |chosen: &[&Group]| -> Option<String> {
        let mut types: Vec<(String, String)> = vec![];
        let mut edits: Vec<Edit> = vec![];
        for g in chosen {
            for t in &g.types {
                if !types.iter().any(|(n, _)| *n == t.0) {
                    if declared(&text, &t.0) || declared(&header, &t.0) {
                        // the plain byte record may be the file's already; the padded one must be new
                        if t.0.contains("At0x") {
                            return None;
                        }
                        continue;
                    }
                    types.push(t.clone());
                }
            }
            edits.extend(g.edits.iter().cloned());
        }
        let defs: String = types.iter().map(|(_, d)| d.as_str()).collect();
        edits.push((line, line, defs));
        apply(&text, &edits)
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |c: Option<String>| {
        if let Some(c) = c {
            let c = cs(&c);
            if c != source && !out.iter().any(|(_, o)| *o == c) {
                out.push((cs(FAMILY), c));
            }
        }
    };
    if groups.len() > 1 {
        push(child(&groups.iter().collect::<Vec<_>>()));
    }
    for g in groups.iter().take(LIMIT) {
        push(child(&[g]));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_offset_record_element.variants" => {
            let header = a.get(2).map(|h| text(h)).unwrap_or_default();
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "extern u8 *D_8011FCF0;\nvoid f(f32 arg1) {\n    u8 *sp44;\n    s32 sp3C;\n\n    for (sp3C = 0; sp3C < 5; sp3C++) {\n        sp44 = D_8011FCF0 + sp3C * 0x18 + 0xFFC;\n        if ((*(s32 *)(D_8011FCF0 + sp3C * 0x18 + 0x1008) != 0) && (*(s32 *)(D_8011FCF0 + sp3C * 0x18 + 0x100C) != 0)) {\n            g(sp44, *(u16 *)(sp44 + 0x14));\n        }\n    }\n}\n";

    fn kids(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(header)).into_iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn writes_every_sum_of_the_element_through_one_padded_record() {
        let out = kids(BEST, "");
        assert_eq!(out.len(), 1, "{out:?}");
        let c = &out[0];
        assert!(c.contains("typedef struct { u8 b[24]; } U8Bytes24;\ntypedef struct { u8 pad[0xFFC]; U8Bytes24 e[1]; } U8Bytes24At0xFFC;\nvoid f(f32 arg1) {"), "{c}");
        assert!(c.contains("        sp44 = ((U8Bytes24At0xFFC *) D_8011FCF0)->e[sp3C].b;\n"), "{c}");
        assert!(c.contains("if ((*(s32 *)(((U8Bytes24At0xFFC *) D_8011FCF0)->e[sp3C].b + 0xC) != 0) && (*(s32 *)(((U8Bytes24At0xFFC *) D_8011FCF0)->e[sp3C].b + 0x10) != 0))"), "{c}");
        // reads through the local are left alone
        assert!(c.contains("g(sp44, *(u16 *)(sp44 + 0x14));"), "{c}");
    }

    #[test]
    fn reads_other_spellings_and_declines_what_is_not_one_element() {
        // parenthesised sums, the stride first, the base declared in the header
        let other = BEST
            .replace("extern u8 *D_8011FCF0;\n", "")
            .replace("D_8011FCF0 + sp3C * 0x18 + 0xFFC", "(D_8011FCF0 + (0x18 * sp3C)) + 0xFFC");
        let out = kids(&other, "extern s8 *D_8011FCF0;\n");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("typedef struct { s8 pad[0xFFC]; S8Bytes24 e[1]; } S8Bytes24At0xFFC;"), "{}", out[0]);
        assert!(out[0].contains("sp44 = ((S8Bytes24At0xFFC *) D_8011FCF0)->e[sp3C].b;"), "{}", out[0]);
        // a lone sum, a word pointer, a read past the element, and the padded name already taken
        let lone = BEST.replace("(*(s32 *)(D_8011FCF0 + sp3C * 0x18 + 0x1008) != 0) && (*(s32 *)(D_8011FCF0 + sp3C * 0x18 + 0x100C) != 0)", "sp3C");
        assert!(kids(&lone, "").is_empty());
        assert!(kids(&BEST.replace("extern u8 *D_8011FCF0", "extern s32 *D_8011FCF0"), "").is_empty());
        assert!(kids(&BEST.replace("0x100C)", "0x1020)"), "").is_empty());
        assert!(kids(BEST, "typedef struct { u8 pad[0xFFC]; U8Bytes24 e[1]; } U8Bytes24At0xFFC;\n").is_empty());
        // the plain byte record already declared is reused
        let out = kids(BEST, "typedef struct { u8 b[24]; } U8Bytes24;\n");
        assert_eq!(out.len(), 1);
        assert!(!out[0].contains("typedef struct { u8 b[24]; } U8Bytes24;"));
        assert!(out[0].contains("typedef struct { u8 pad[0xFFC]; U8Bytes24 e[1]; } U8Bytes24At0xFFC;"));
    }

    #[test]
    fn reads_of_the_element_start_without_a_pad_use_the_plain_record() {
        let src = BEST.replace("0xFFC;", "0x0;").replace("0x1008", "0xC").replace("0x100C", "0x10");
        let out = kids(&src, "");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("sp44 = ((U8Bytes24 *) D_8011FCF0)[sp3C].b;"), "{}", out[0]);
        assert!(out[0].contains("(*(s32 *)(((U8Bytes24 *) D_8011FCF0)[sp3C].b + 0xC) != 0)"), "{}", out[0]);
    }
}
