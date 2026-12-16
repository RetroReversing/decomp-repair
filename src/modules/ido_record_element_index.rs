//! Rust-only repair: an element address m2c wrote as byte arithmetic off a global byte pointer,
//! `p = (B + (row * 0x4B0)) + (col * 3);`, written as the record the game indexed,
//! `p = (u8 *)&((B_rec *)B)[row].e[col];` (two typedefs: `B_ent`, `col`'s stride of bytes, and `B_rec`, the row's
//! stride of `B_ent`s), together with a same-type cast on the function's plain subscripts of that pointer,
//! `B[i]` -> `((u8 *)B)[i]`.
//!
//! IDO 5.3 `-O1` (one function, a hypothesis read from the output; IDO's source is not public): the byte sum puts the
//! column term first in its last `addu` (`addu $s7,$t4,$t3`) where the target has the row address first
//! (`addu $s7,$t3,$t4`); no spelling of the sum changed that (the base first or last, integer casts, `&B[..]`, `* 1`
//! fences: 40 variants, one instruction stream), and the record index does. The same function read `B[arg1]` with a
//! `u8` parameter twice; a controlled probe (`int f(u8 a) { g(); return D[a]; }` against `((u8 *)D)[a]`) shows that a
//! `u8` subscript of a plain pointer loads the index into the lower temporary and adds it first, and the same-type
//! cast loads the base first, as the target did. On a 114-instruction N64 list builder the record index alone was
//! 30 (from 25), the casts alone 25, the record and one cast 15, and all three 0, so `ido_record_element_index` offers
//! them as one child; `ido_record_element_index_plain` is the record alone and `ido_cast_base_subscript` the casts
//! alone (they also fire without a record sum, one child per function).
//!
//! The children compute the same address: `&((R *)B)[row].e[col]` is `B + row * sizeof(R) + col * sizeof(E)` with
//! `sizeof(E)` the column stride and `sizeof(R)` the row stride (a whole number of columns), and the cast changes no
//! type. m2c's comma fence on the stride (`(col * ((0, 3)))`) and an `(s32)` on the column are read through.
use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_record_element_index";
const PLAIN: &str = "ido_record_element_index_plain";
const CAST: &str = "ido_cast_base_subscript";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, PLAIN, CAST],
    needs: &["source", "name", "header"],
    order: 431,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Edit = (usize, usize, String);

fn is_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn ident(t: &str) -> bool {
    !t.is_empty() && !t.as_bytes()[0].is_ascii_digit() && t.bytes().all(is_word_char)
}

fn balanced(t: &str) -> bool {
    let mut depth = 0i32;
    for c in t.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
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

/// Split `t` at every top-level occurrence of `sep` (a one-byte operator not doubled: `+` but not `++`, `*`).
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
                if !doubled {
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

fn literal(t: &str) -> Option<u64> {
    let t = unwrap(t);
    // m2c's comma fence `(0, 3)`: the value is the last operand when the others are literals
    let items = split_top(t, b',');
    if items.len() > 1 {
        return items[..items.len() - 1].iter().all(|i| literal(i).is_some()).then(|| literal(items[items.len() - 1])).flatten();
    }
    let t = t.trim_end_matches(['u', 'U']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()) {
        t.parse().ok()
    } else {
        None
    }
}

/// The terms of a sum, nested parenthesised sums opened.
fn terms(t: &str, out: &mut Vec<String>) {
    let t = unwrap(t);
    let parts = split_top(t, b'+');
    if parts.len() == 1 {
        out.push(t.to_string());
        return;
    }
    for p in parts {
        terms(p, out);
    }
}

/// `index * stride` (either order): (index text, stride).
fn product(t: &str) -> Option<(String, u64)> {
    let parts = split_top(unwrap(t), b'*');
    if parts.len() != 2 {
        return None;
    }
    let (a, b) = (parts[0].trim(), parts[1].trim());
    let (index, stride) = match (literal(a), literal(b)) {
        (None, Some(k)) => (a, k),
        (Some(k), None) => (b, k),
        _ => return None,
    };
    let index = unwrap(index);
    let plain = index.strip_prefix("(s32)").or_else(|| index.strip_prefix("(int)")).map(str::trim).unwrap_or(index);
    if plain.is_empty() || plain.contains(['=', ',', '?']) || !balanced(plain) {
        return None;
    }
    Some((plain.to_string(), stride))
}

/// File-scope byte pointers: `[extern] u8 *NAME;` (or `s8`, `char`, `unsigned char`), name -> element type.
fn byte_pointers(context: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in context.lines() {
        let t = line.trim();
        let Some(decl) = t.strip_suffix(';') else { continue };
        let decl = decl.strip_prefix("extern").map(str::trim).unwrap_or(decl);
        let Some(star) = decl.find('*') else { continue };
        let (kind, name) = (decl[..star].trim(), decl[star + 1..].trim());
        if !ident(name) || !matches!(kind, "u8" | "s8" | "char" | "unsigned char" | "signed char") {
            continue;
        }
        out.push((name.to_string(), kind.to_string()));
    }
    out
}

fn word_hits(text: &str, word: &str, from: usize, to: usize) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut at = from;
    while at < to {
        let Some(p) = text[at..to].find(word) else { break };
        let s = at + p;
        let e = s + word.len();
        let before_ok = s == 0 || !is_word_char(b[s - 1]);
        let after_ok = e >= b.len() || !is_word_char(b[e]);
        let pre = text[..s].trim_end();
        if before_ok && after_ok && !pre.ends_with('.') && !pre.ends_with("->") {
            out.push(s);
        }
        at = e;
    }
    out
}

struct Site {
    span: (usize, usize),
    base: String,
    kind: String,
    row: String,
    col: String,
    row_stride: u64,
    col_stride: u64,
}

/// Assignments `x = <base> + <row> * K + <col> * N;` in the body whose base is a byte pointer.
fn sites(clean: &str, opening: usize, end: usize, pointers: &[(String, String)]) -> Vec<Site> {
    let b = clean.as_bytes();
    let mut out = vec![];
    for i in opening + 1..end {
        if b[i] != b'=' || matches!(b[i - 1], b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^' | b'%')
            || b.get(i + 1) == Some(&b'=')
        {
            continue;
        }
        let Some(semi) = clean[i..end].find(';').map(|p| i + p) else { continue };
        let rhs = &clean[i + 1..semi];
        if rhs.contains(['{', '}']) || !balanced(rhs) {
            continue;
        }
        let mut parts = vec![];
        terms(rhs, &mut parts);
        if parts.len() != 3 {
            continue;
        }
        let Some((base, kind)) = parts.iter().find_map(|p| pointers.iter().find(|(n, _)| n == unwrap(p))) else { continue };
        let products: Vec<(String, u64)> = parts.iter().filter(|p| unwrap(p) != base).filter_map(|p| product(p)).collect();
        if products.len() != 2 {
            continue;
        }
        let (row, col) = if products[0].1 >= products[1].1 { (&products[0], &products[1]) } else { (&products[1], &products[0]) };
        if col.1 < 2 || row.1 <= col.1 || row.1 % col.1 != 0 {
            continue;
        }
        out.push(Site {
            span: (i + 1, semi),
            base: base.clone(),
            kind: kind.clone(),
            row: row.0.clone(),
            col: col.0.clone(),
            row_stride: row.1,
            col_stride: col.1,
        });
    }
    out
}

/// `B[` subscripts of a byte-pointer global in the body (the pointer itself, not a member or an already cast one).
fn subscripts(clean: &str, opening: usize, end: usize, pointers: &[(String, String)]) -> Vec<Edit> {
    let mut edits = vec![];
    for (name, kind) in pointers {
        for hit in word_hits(clean, name, opening + 1, end) {
            let after = clean[hit + name.len()..end].trim_start();
            let before = clean[..hit].trim_end();
            if !after.starts_with('[') || before.ends_with(')') {
                continue;
            }
            edits.push((hit, hit + name.len(), format!("(({kind} *){name})")));
        }
    }
    edits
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

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let text: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    if !text.is_ascii() || clean.len() != text.len() {
        return vec![];
    }
    let Some(opening) = clean[span.0..span.1.min(clean.len())].find('{').map(|p| span.0 + p) else { return vec![] };
    let end = span.1.min(clean.len());
    let context = format!("{}\n{}", blank(header).iter().collect::<String>(), &clean[..span.0]);
    let pointers = byte_pointers(&context);
    if pointers.is_empty() {
        return vec![];
    }
    let casts = subscripts(&clean, opening, end, &pointers);
    let mut records: Vec<Edit> = vec![];
    let mut types: Vec<String> = vec![];
    for site in sites(&clean, opening, end, &pointers) {
        let (ent, rec) = (format!("{}_ent", site.base), format!("{}_rec", site.base));
        let declared = |t: &str| !word_hits(&text, t, 0, text.len()).is_empty() || !word_hits(&context, t, 0, context.len()).is_empty();
        if declared(&ent) || declared(&rec) {
            continue;
        }
        let typedef = format!(
            "typedef struct {{ {k} b[{c}]; }} {ent};\ntypedef struct {{ {ent} e[{n}]; }} {rec};\n",
            k = site.kind,
            c = site.col_stride,
            n = site.row_stride / site.col_stride
        );
        if !types.contains(&typedef) {
            types.push(typedef);
        }
        records.push((site.span.0, site.span.1, format!(" ({} *)&(({rec} *){})[{}].e[{}]", site.kind, site.base, site.row, site.col)));
    }
    let line = text[..span.0].rfind('\n').map_or(0, |p| p + 1);
    let with_types = |edits: &[Edit]| -> Option<String> {
        let mut all = edits.to_vec();
        if !records.is_empty() {
            all.push((line, line, types.concat()));
        }
        apply(&text, &all)
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut push = |family: &str, child: Option<String>| {
        if let Some(child) = child {
            let child = cs(&child);
            if child != source && !out.iter().any(|(_, c)| *c == child) {
                out.push((cs(family), child));
            }
        }
    };
    if !records.is_empty() {
        let mut both = records.clone();
        both.extend(casts.iter().cloned());
        if !casts.is_empty() {
            push(FAMILY, with_types(&both));
        }
        push(if casts.is_empty() { FAMILY } else { PLAIN }, with_types(&records));
    }
    if !casts.is_empty() {
        push(CAST, apply(&text, &casts));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_record_element_index.variants" => {
            let header = a.get(2).map(|h| text(h)).unwrap_or_default();
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "extern u8 *D_800E1F20;\nvoid g(u8, u8, u8);\nvoid f(u8 arg1)\n{\n  register u8 i;\n  register u8 *p;\n  for (i = 0; i < D_800E1F20[arg1]; i++)\n  {\n    p = (D_800E1F20 + (arg1 * 0x4B0)) + (i * ((0, 3)));\n    g(p[2], p[3], p[4]);\n  }\n}\n";

    fn kids(src: &str, header: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f"), &cs(header)).into_iter().map(|(f, c)| (f.iter().collect(), c.iter().collect())).collect()
    }

    #[test]
    fn writes_the_record_index_with_cast_subscripts() {
        let out = kids(BEST, "");
        let (family, child) = &out[0];
        assert_eq!(family, FAMILY);
        assert!(child.contains("typedef struct { u8 b[3]; } D_800E1F20_ent;\ntypedef struct { D_800E1F20_ent e[400]; } D_800E1F20_rec;\nvoid f(u8 arg1)"));
        assert!(child.contains("p = (u8 *)&((D_800E1F20_rec *)D_800E1F20)[arg1].e[i];"));
        assert!(child.contains("i < ((u8 *)D_800E1F20)[arg1];"));
        assert_eq!(out[1].0, PLAIN);
        assert!(out[1].1.contains("i < D_800E1F20[arg1];"));
        assert_eq!(out[2].0, CAST);
        assert!(!out[2].1.contains("typedef"));
    }

    #[test]
    fn reads_the_pointer_from_the_header_and_declines_ragged_rows() {
        let src = BEST.replace("extern u8 *D_800E1F20;\n", "");
        let out = kids(&src, "extern u8 *D_800E1F20;\n");
        assert_eq!(out.len(), 3);
        let ragged = BEST.replace("0x4B0", "0x4B1");
        let out = kids(&ragged, "");
        assert!(out.iter().all(|(f, _)| f == CAST));
        let wide = BEST.replace("extern u8 *", "extern s32 *");
        assert!(kids(&wide, "").is_empty());
    }
}
