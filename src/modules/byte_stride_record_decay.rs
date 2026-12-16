//! Rust-only repair: a byte pointer advanced by a scaled index, `p = base + i * K;`, written as the decayed byte
//! array of the `K`-byte record the game indexed, `p = ((BytesK *) base)[i].b;`, with
//! `typedef struct { u8 b[K]; } BytesK;` declared before the function.
//!
//! IDO 5.3 `-O1` (a 67-instruction N64 range test, 5 -> 0 after `load_before_bump_fold`, 52 -> 47 alone; a hypothesis
//! read from the output, IDO's source is not public): the byte sum adds the scaled index first,
//! `addu $t0, $t9, $a0`, where the target has the base first, `addu $t0, $a0, $t9`. Every other spelling of the sum
//! compiled to the index-first order: the base last, casts to `s32`, `&base[i * K]`, the record's address
//! `(u8 *)&((R *)base)[i]`, and a member element `&((R *)base)[i].b[7]` (nine variants). Only the member array read
//! as a value, which C decays to a pointer to its first byte, put the base first. `ido_record_element_index` is the
//! two-stride (row and column) form of the same operand order for global pointers; this one takes one stride and any
//! byte pointer: a parameter, a local or a global.
//!
//! The child is the same address: `((R *)base)[i].b` is `base + i * sizeof(R)` with `sizeof(R) == K` (a struct of
//! bytes has no padding), and the decayed `b` has the base's own byte type. The other terms of the sum
//! (`+ 7`) stay after it. One child per assignment, and all of them together when there are several.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "byte_stride_record_decay";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 433,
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
        // the type starts a declaration: after `(`, `,`, `;`, `{`, `}`, a line start or a storage word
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

fn type_name(kind: &str, k: u64) -> String {
    let tag = match kind {
        "u8" | "unsigned char" => "U8",
        "s8" | "signed char" => "S8",
        _ => "Char",
    };
    format!("{tag}Bytes{k}")
}

struct Site {
    span: (usize, usize),
    replacement: String,
    typedef: (String, String),
}

/// `x = base + index * K [+ more];` assignments in the body whose base is a byte pointer and whose sum has one product.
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
        if rhs.contains(['{', '}', '?', ',']) || !balanced(rhs) {
            continue;
        }
        let parts: Vec<&str> = split_top(unwrap(rhs), b'+');
        if parts.len() < 2 || parts.iter().any(|p| p.trim().is_empty()) {
            continue;
        }
        let bases: Vec<usize> = (0..parts.len()).filter(|&j| pointers.iter().any(|(n, _)| n == unwrap(parts[j]))).collect();
        let products: Vec<(usize, (String, u64))> = (0..parts.len()).filter_map(|j| product(parts[j]).map(|p| (j, p))).collect();
        if bases.len() != 1 || products.len() != 1 || products[0].1 .1 < 2 || products[0].1 .1 > 0x1000 {
            continue;
        }
        let base = unwrap(parts[bases[0]]).to_string();
        let kind = pointers.iter().find(|(n, _)| *n == base).map(|(_, k)| k.clone()).unwrap();
        let (j, (index, k)) = (products[0].0, products[0].1.clone());
        let rec = type_name(&kind, k);
        let mut text = format!("(({rec} *) {base})[{}].b", unwrap(&index));
        for (n, p) in parts.iter().enumerate() {
            if n != j && n != bases[0] {
                text.push_str(&format!(" + {}", p.trim()));
            }
        }
        out.push(Site {
            span: (i + 1, semi),
            replacement: format!(" {text}"),
            typedef: (rec.clone(), format!("typedef struct {{ {kind} b[{k}]; }} {rec};\n")),
        });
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

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let text: String = part.source.iter().collect();
    let clean: String = part.clean.iter().collect();
    if !text.is_ascii() || clean.len() != text.len() {
        return vec![];
    }
    let (opening, end) = (part.opening, part.end.min(clean.len()));
    let header: String = super::csource::blank(header).iter().collect();
    // the function's own declarations (parameters and locals) and the file scope above it
    let start = clean[..opening].rfind([';', '}']).map_or(0, |p| p + 1);
    let scope = format!("{header}\n{}\n{}", &clean[..start], &clean[start..end]);
    let pointers = byte_pointers(&scope);
    if pointers.is_empty() {
        return vec![];
    }
    let found: Vec<Site> = sites(&clean, opening, end, &pointers)
        .into_iter()
        .filter(|s| !declared(&text, &s.typedef.0) && !declared(&header, &s.typedef.0))
        .collect();
    // the typedefs go right before the function's definition (comments are blank in `clean`)
    let line = clean[start..opening].find(|c: char| !c.is_whitespace()).map_or(start, |p| start + p);
    let child = |chosen: &[&Site]| -> Option<String> {
        let mut types: Vec<String> = vec![];
        let mut edits: Vec<Edit> = vec![];
        for s in chosen {
            if !types.contains(&s.typedef.1) {
                types.push(s.typedef.1.clone());
            }
            edits.push((s.span.0, s.span.1, s.replacement.clone()));
        }
        edits.push((line, line, types.concat()));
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
    if found.len() > 1 {
        push(child(&found.iter().collect::<Vec<_>>()));
    }
    for s in found.iter().take(LIMIT) {
        push(child(&[s]));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_stride_record_decay.variants" => {
            let header = a.get(2).map(|h| text(h)).unwrap_or_default();
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEST: &str = "s32 f(u8 *arg0, u8 arg1)\n{\n  register s32 i;\n  register u8 *p;\n\n  for (i = 0; i < *arg0; i++) {\n    p = arg0 + (*((s8 *) (arg0 + i + 1))) * 3;\n    p = p + 7;\n    if (arg1 >= p[0]) {\n      return 1;\n    }\n  }\n  return 0;\n}\n";

    fn kids(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(header)).into_iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn writes_the_decayed_record_member() {
        let out = kids(BEST, "");
        assert_eq!(out.len(), 1);
        assert!(out[0].starts_with("typedef struct { u8 b[3]; } U8Bytes3;\ns32 f(u8 *arg0, u8 arg1)\n"), "{}", out[0]);
        assert!(out[0].contains("    p = ((U8Bytes3 *) arg0)[*((s8 *) (arg0 + i + 1))].b;\n"), "{}", out[0]);
        // the stride first, and further terms kept after the member
        let other = BEST.replace("p = arg0 + (*((s8 *) (arg0 + i + 1))) * 3;", "p = 3 * arg1 + arg0 + 7;");
        assert!(kids(&other, "")[0].contains("p = ((U8Bytes3 *) arg0)[arg1].b + 7;"));
    }

    #[test]
    fn reads_globals_from_the_header_and_declines_other_shapes() {
        let global = BEST.replace("arg0 + (*((s8 *) (arg0 + i + 1))) * 3", "D_80001234 + i * 12");
        assert!(kids(&global, "").is_empty());
        let out = kids(&global, "extern s8 *D_80001234;\n");
        assert!(out[0].contains("typedef struct { s8 b[12]; } S8Bytes12;"));
        assert!(out[0].contains("p = ((S8Bytes12 *) D_80001234)[i].b;"));
        // a word pointer, a stride of one, two products, and a type name already taken
        assert!(kids(&BEST.replace("u8 *arg0", "s32 *arg0"), "").is_empty());
        assert!(kids(&BEST.replace(") * 3;", ") * 1;"), "").is_empty());
        assert!(kids(&BEST.replace("p = arg0 + (*((s8 *) (arg0 + i + 1))) * 3;", "p = arg0 + i * 3 + arg1 * 6;"), "").is_empty());
        assert!(kids(BEST, "typedef struct { u8 b[3]; } U8Bytes3;\n").is_empty());
    }
}
