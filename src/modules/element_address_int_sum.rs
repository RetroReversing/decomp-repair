//! Rust-only repair: an element address `&B[i]` of a pointer or array whose element size is known, written as the
//! integer sum the original source spelled: `(T *)((i << k) + (s32)B)` or `(T *)((s32)B + (i << k))`, with a
//! constant step in the index kept as pointer arithmetic after it (`&B[i - 1]` -> `((T *)((s32)B + (i << k)) - 1)`).
//!
//! IDO 7.1 (`-O2 -mips2`) treats the spellings differently (a hypothesis read from the output; IDO's source is not
//! public):
//! - In a loop, `&B[i]` is an array reference and uopt strength-reduces `i * size` into a stepped pointer (an extra
//!   induction register and an `addiu` in the latch); the integer sum `(i << k) + (s32)B` keeps the target's
//!   `sll; addu` in the body. A light-list builder of an N64 game: 890 -> 0 with the index first; base first was 15
//!   and `i * 32` stayed 890, so the shift and the order are both bytes.
//! - Outside a loop, the order of the two operands decides which temporary register is numbered first: base first
//!   (`(s32)B + (i << 6)`) loads the base into the lower temporary as the target does. A matrix-stack push: 30 -> 0,
//!   with `&B[i - 1]` written as the sum minus one element (the step inside the shift was 420).
//!
//! Children: each of the four spellings (index or base first, shift or multiply) for every site at once, then each
//! site alone in each spelling, at most `LIMIT` sites. The judge decides.
use super::csource::{blank, find};
use super::pattern_repairs::close;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "element_address_int_sum",
    families: &["element_address_int_sum"],
    needs: &["source", "name", "header"],
    order: 430,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "element_address_int_sum";
const LIMIT: usize = 6;

type Text = Vec<char>;

const SCALARS: [(&str, u64); 18] = [
    ("char", 1), ("s8", 1), ("u8", 1), ("short", 2), ("s16", 2), ("u16", 2), ("int", 4), ("s32", 4), ("u32", 4),
    ("long", 4), ("f32", 4), ("float", 4), ("s64", 8), ("u64", 8), ("f64", 8), ("double", 8), ("Gfx", 8), ("Mtx", 64),
];

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn number(s: &str) -> Option<u64> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()) {
        s.parse().ok()
    } else {
        None
    }
}

/// Words and punctuation of a declaration, spaces dropped.
fn tokens(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
        } else if is_ident(c[i]) {
            let j = (i..c.len()).find(|&j| !is_ident(c[j])).unwrap_or(c.len());
            out.push(c[i..j].iter().collect());
            i = j;
        } else {
            out.push(c[i].to_string());
            i += 1;
        }
    }
    out
}

fn find_word(c: &[char], from: usize, word: &str) -> Option<usize> {
    let w: Vec<char> = word.chars().collect();
    let mut i = from;
    while i + w.len() <= c.len() {
        if c[i..i + w.len()] == w[..]
            && (i == 0 || !is_ident(c[i - 1]))
            && (i + w.len() == c.len() || !is_ident(c[i + w.len()]))
        {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Sizes of the type names the context declares (scalars, `typedef T N[a][b];`, `typedef struct {..} N;`).
struct Types {
    sizes: Vec<(String, u64, u64)>,
}

impl Types {
    fn new(context: &[char]) -> Types {
        let mut me = Types { sizes: SCALARS.iter().map(|(n, s)| (n.to_string(), *s, (*s).min(8))).collect() };
        for _ in 0..3 {
            me.scan(context);
        }
        me
    }

    fn get(&self, name: &str) -> Option<(u64, u64)> {
        self.sizes.iter().find(|(n, _, _)| n == name).map(|(_, s, a)| (*s, *a))
    }

    fn put(&mut self, name: String, size: u64, align: u64) {
        if self.get(&name).is_none() {
            self.sizes.push((name, size, align));
        }
    }

    /// A member or typedef declarator `T [*]NAME[dims]` -> (name, size, align).
    fn declarator(&self, toks: &[String]) -> Option<(String, u64, u64)> {
        let toks: Vec<&String> =
            toks.iter().filter(|t| !matches!(t.as_str(), "volatile" | "const" | "signed")).collect();
        let first_dim = toks.iter().position(|t| *t == "[").unwrap_or(toks.len());
        let head = &toks[..first_dim];
        let name = head.last()?.to_string();
        if !is_ident_start(name.chars().next()?) {
            return None;
        }
        let stars = head.iter().filter(|t| **t == "*").count();
        if head.len() != stars + 2 {
            return None;
        }
        let (mut size, align) = if stars > 0 { (4, 4) } else { self.get(head[0])? };
        let mut i = first_dim;
        while i < toks.len() {
            if toks[i] != "[" || i + 2 >= toks.len() || toks[i + 2] != "]" {
                return None;
            }
            size = size.checked_mul(number(toks[i + 1])?)?;
            i += 3;
        }
        Some((name, size, align))
    }

    fn scan(&mut self, c: &[char]) {
        let mut at = 0;
        while let Some(off) = find_word(c, at, "typedef") {
            at = off + 7;
            let Some(semi) = (at..c.len()).find(|&j| c[j] == ';' || c[j] == '{') else { break };
            if c[semi] == '{' {
                let head: String = c[at..semi].iter().collect();
                if tokens(&head).first().map(|s| s.as_str()) != Some("struct") {
                    continue;
                }
                let Some(end) = close(c, semi, '{', '}').map(|e| e - 1) else { break };
                let Some(tail) = (end..c.len()).find(|&j| c[j] == ';') else { break };
                let tname: String = c[end + 1..tail].iter().collect::<String>().trim().to_string();
                at = tail;
                if tname.is_empty() || !tname.chars().all(is_ident) {
                    continue;
                }
                let body: String = c[semi + 1..end].iter().collect();
                let (mut offset, mut align_all, mut ok) = (0u64, 1u64, true);
                for member in body.split(';').map(str::trim).filter(|m| !m.is_empty()) {
                    match self.declarator(&tokens(member)) {
                        Some((_, size, align)) => {
                            offset = offset.div_ceil(align) * align + size;
                            align_all = align_all.max(align);
                        }
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok && offset > 0 {
                    self.put(tname, offset.div_ceil(align_all) * align_all, align_all);
                }
            } else {
                let decl: String = c[at..semi].iter().collect();
                at = semi;
                if let Some((name, size, align)) = self.declarator(&tokens(&decl)) {
                    self.put(name, size, align);
                }
            }
        }
    }
}

/// The element type and size of `name` when the text declares it `T *name` or `T name[N]`.
fn element(clean: &[char], name: &str, types: &Types) -> Option<(String, u64)> {
    let mut at = 0;
    while let Some(i) = find_word(clean, at, name) {
        at = i + 1;
        let start = (0..i).rev().find(|&j| matches!(clean[j], ';' | '{' | '}' | '(' | ',')).map(|j| j + 1).unwrap_or(0);
        let Some(stop) = (i..clean.len()).find(|&j| matches!(clean[j], ';' | ',' | ')' | '=' | '{')) else { continue };
        let before: String = clean[start..i].iter().collect();
        let after: String = clean[i + name.chars().count()..stop].iter().collect();
        let mut toks = tokens(&before);
        toks.retain(|t| !matches!(t.as_str(), "volatile" | "const" | "extern" | "static"));
        let after_toks = tokens(&after);
        let ty = match (toks.as_slice(), after_toks.as_slice()) {
            ([t, star], []) if star == "*" => t.clone(),
            ([t], [open, _, shut]) if open == "[" && shut == "]" => t.clone(),
            ([t], [open, shut]) if open == "[" && shut == "]" => t.clone(),
            _ => continue,
        };
        let (size, _) = types.get(&ty)?;
        return Some((ty, size));
    }
    None
}

struct Site {
    start: usize,
    end: usize,
    ty: String,
    base: String,
    index: String,
    step: Option<(char, String)>,
    size: u64,
}

/// An index with no side effect and no call.
fn simple_index(idx: &str) -> bool {
    !idx.trim().is_empty()
        && !idx.contains("++")
        && !idx.contains("--")
        && idx.chars().all(|c| is_ident(c) || c.is_whitespace() || matches!(c, '+' | '-' | '*' | '.' | '>'))
}

/// Split `X + K` / `X - K` (K a literal) into X and the step.
fn split_step(idx: &str) -> (String, Option<(char, String)>) {
    let t = idx.trim();
    if let Some(p) = t.rfind(['+', '-']) {
        let (x, k) = (t[..p].trim(), t[p + 1..].trim());
        if !x.is_empty() && number(k).is_some() && !x.ends_with(['+', '-', '*', '>']) && x.chars().any(is_ident_start) {
            return (x.to_string(), Some((t.as_bytes()[p] as char, k.to_string())));
        }
    }
    (t.to_string(), None)
}

fn sites(source: &[char], clean: &[char], context: &[char], open: usize, end: usize, types: &Types) -> Vec<Site> {
    let mut out = vec![];
    let mut i = open;
    while i < end {
        if clean[i] != '&' || clean.get(i + 1) == Some(&'&') || clean[i - 1] == '&' {
            i += 1;
            continue;
        }
        let prev = (open..i).rev().find(|&j| !clean[j].is_whitespace()).map(|j| clean[j]);
        if !matches!(prev, Some('(' | ',' | '=' | '?' | ':' | ';' | '{' | '}')) {
            i += 1;
            continue;
        }
        let j = (i + 1..end).find(|&j| !clean[j].is_whitespace()).unwrap_or(end);
        let k = (j..end).find(|&k| !is_ident(clean[k])).unwrap_or(end);
        if k == j || !is_ident_start(clean[j]) {
            i += 1;
            continue;
        }
        let base: String = clean[j..k].iter().collect();
        let b = (k..end).find(|&b| !clean[b].is_whitespace()).unwrap_or(end);
        if b >= end || clean[b] != '[' {
            i = k;
            continue;
        }
        let Some(rb) = close(clean, b, '[', ']').map(|e| e - 1) else { break };
        let after = (rb + 1..end).find(|&q| !clean[q].is_whitespace()).map(|q| clean[q]);
        if matches!(after, Some('.' | '[' | '-' | '+')) {
            i = rb + 1;
            continue;
        }
        let idx: String = source[b + 1..rb].iter().collect();
        let (x, step) = split_step(&idx);
        if simple_index(&idx) && number(&x).is_none() {
            if let Some((ty, size)) = element(context, &base, types) {
                if size >= 2 {
                    out.push(Site { start: i, end: rb + 1, ty, base, index: x, step, size });
                }
            }
        }
        i = rb + 1;
    }
    out
}

fn spell(site: &Site, base_first: bool, shift: bool) -> Option<String> {
    let x = if site.index.chars().all(is_ident) { site.index.clone() } else { format!("({})", site.index) };
    let scaled = if shift {
        if !site.size.is_power_of_two() {
            return None;
        }
        format!("({x} << {})", site.size.trailing_zeros())
    } else {
        format!("{x} * {}", site.size)
    };
    let sum = if base_first { format!("(s32){} + {scaled}", site.base) } else { format!("{scaled} + (s32){}", site.base) };
    let cast = format!("({} *)({sum})", site.ty);
    Some(match &site.step {
        Some((op, k)) => format!("({cast} {op} {k})"),
        None => cast,
    })
}

fn apply(source: &[char], edits: &[(usize, usize, String)]) -> Text {
    let mut out = source.to_vec();
    let mut sorted: Vec<&(usize, usize, String)> = edits.iter().collect();
    sorted.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (a, b, t) in sorted {
        out.splice(*a..*b, t.chars());
    }
    out
}

/// `variants(source, name, header)`: (family, child) pairs.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(open) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, open, '{', '}') else { return vec![] };
    let mut context: Vec<char> = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean);
    let types = Types::new(&context);
    let found: Vec<Site> = sites(source, &clean, &context, open, end, &types).into_iter().take(LIMIT).collect();
    let forms = [(false, true), (true, true), (false, false), (true, false)];
    let mut kids: Vec<Text> = vec![];
    for &(base_first, shift) in &forms {
        let edits: Vec<_> = found.iter().filter_map(|s| spell(s, base_first, shift).map(|t| (s.start, s.end, t))).collect();
        if !edits.is_empty() {
            kids.push(apply(source, &edits));
        }
    }
    if found.len() > 1 {
        for s in &found {
            for &(base_first, shift) in &forms {
                if let Some(t) = spell(s, base_first, shift) {
                    kids.push(apply(source, &[(s.start, s.end, t)]));
                }
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    let mut res = vec![];
    for t in kids {
        if t != source && !seen.contains(&t) {
            seen.push(t.clone());
            res.push((cs(FAMILY), t));
        }
    }
    res
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_address_int_sum.variants" => {
            let header = a.get(2).map(|h| text(h)).unwrap_or_default();
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(header)).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn loop_record_address_gets_the_index_first_shift() {
        let header = "typedef struct { u8 unk0; u8 pad1[0x1B]; void *unk1C; } Rec;\nextern Rec *D_80275A44;\n";
        let src = "void f(void) {\n    s32 i;\n    Rec *p;\n    for (i = 0; i < n;) {\n        p = &D_80275A44[i]; i++;\n        if (p->unk0 != 0) { g(p->unk1C); }\n    }\n}\n";
        let out = kids(src, header);
        assert!(out.iter().any(|t| t.contains("p = (Rec *)((i << 5) + (s32)D_80275A44); i++;")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("p = (Rec *)((s32)D_80275A44 + i * 32); i++;")), "{out:?}");
    }

    #[test]
    fn constant_step_stays_pointer_arithmetic_after_the_sum() {
        let src = "typedef f32 MtxF[4][4];\nextern MtxF *D_80275E60;\nextern s32 D_802508C0;\nvoid f(MtxF *m) {\n    if (D_802508C0 == 0) {\n        copy_matrix(&D_80275E60[D_802508C0], m);\n    } else {\n        mul(&D_80275E60[D_802508C0], &D_80275E60[D_802508C0 - 1], m);\n    }\n}\n";
        let out = kids(src, "");
        let want = "copy_matrix((MtxF *)((s32)D_80275E60 + (D_802508C0 << 6)), m);\n    } else {\n        mul((MtxF *)((s32)D_80275E60 + (D_802508C0 << 6)), ((MtxF *)((s32)D_80275E60 + (D_802508C0 << 6)) - 1), m);";
        assert!(out.iter().any(|t| t.contains(want)), "{out:?}");
    }

    #[test]
    fn leaves_fields_constants_side_effects_and_unknown_types() {
        let header = "typedef struct { s32 a; s32 b; } R;\nextern R *G;\nextern Unknown *H;\n";
        let src = "void f(void) {\n    x = &G[i].b;\n    y = &G[3];\n    z = &H[i];\n    w = &G[i++];\n    v = a & G[i];\n}\n";
        assert!(kids(src, header).is_empty(), "{:?}", kids(src, header));
    }
}
