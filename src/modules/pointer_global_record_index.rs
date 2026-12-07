//! Rust-only repair: a pointer global m2c declared as a word and reached as `*(T *)((char *)(G + idx * S) + K)`,
//! written as the record array the game indexed: `G[idx].unkK`, with `extern Record_G *G;`.
//!
//! IDO 5.3 (-O2, an N64 audio emitter setter, 6 -> 0): the byte-offset form computes `idx * S` once into a temporary
//! that it spills across a call, and reads the index from a register; the record form makes each access an indexed
//! element, re-reads the u8 index from its parameter home and lays the frame out as the target does. Neither
//! spelling of the offset local (a shared `sp1C`, a block local, none) reached the target: only the record did.
//!
//! The offset may be written inline (`G + i * 0xB4`) or through a local assigned `v = i * 0xB4;` once before the
//! accesses; that local is removed when nothing else reads it (its other assignments are then dead stores). The
//! record is built only from the accesses (one member per offset, typed as it is read; a width conflict gives up), and
//! only when every other use of `G` in the source is `&G`, so no pointer arithmetic changes meaning.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_global_record_index",
    families: &["pointer_global_record_index"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_global_record_index";
const WORD_TYPES: [&str; 10] = ["s32", "u32", "int", "unsigned int", "unsigned", "u8 *", "s8 *", "char *", "void *", "unsigned char *"];

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The index of the bracket closing the one at `open`.
fn close(t: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in t.iter().enumerate().skip(open) {
        if c == b'(' {
            depth += 1;
        } else if c == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Without surrounding whitespace, the brackets around the whole of it, and m2c's `0, ` comma operand.
///
/// m2c sometimes writes the byte base as `(0, (char *) (G + i * S))` (an IDO audio emitter setter, 30 -> 2 with the
/// record): a literal left of a top-level comma has no effect, so the value is the right operand.
fn strip(s: &str) -> &str {
    let mut s = s.trim();
    loop {
        if s.starts_with('(') && close(s.as_bytes(), 0) == Some(s.len() - 1) {
            s = s[1..s.len() - 1].trim();
            continue;
        }
        let parts = split_top(s, b',');
        if parts.len() == 2 && number(parts[0]).is_some() && !parts[1].is_empty() {
            s = parts[1];
            continue;
        }
        return s;
    }
}

/// Split at a top-level operator character; `None` when another binary operator sits at the top level.
fn split_top(s: &str, op: u8) -> Vec<&str> {
    let b = s.as_bytes();
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0);
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 && c == op => {
                out.push(s[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[start..].trim());
    out
}

fn number(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) && (s == "0" || !s.starts_with('0')) {
        s.parse().ok()
    } else {
        None
    }
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.as_bytes()[0].is_ascii_digit() && s.bytes().all(is_ident_char)
}

fn width(kind: &str) -> Option<i64> {
    let k = kind.split_whitespace().collect::<Vec<_>>().join(" ");
    if k.ends_with('*') {
        return Some(4);
    }
    Some(match k.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" | "signed short" => 2,
        "s32" | "u32" | "int" | "unsigned" | "unsigned int" | "signed int" | "f32" | "float" => 4,
        _ => return None,
    })
}

/// `(T *) rest` -> (T, rest), for a pointer cast at the start.
fn cast(s: &str) -> Option<(String, &str)> {
    let s = s.trim();
    if !s.starts_with('(') {
        return None;
    }
    let end = close(s.as_bytes(), 0)?;
    let inner = s[1..end].trim();
    let kind = inner.strip_suffix('*')?.trim();
    if kind.is_empty() || !kind.split_whitespace().all(|w| is_ident(w) || w.ends_with('*') && is_ident(w.trim_end_matches('*'))) {
        return None;
    }
    Some((kind.to_string(), &s[end + 1..]))
}

struct Access {
    start: usize,
    end: usize,
    kind: String,
    offset: i64,
    index: String,
    read: bool,
}

/// `*((T *) (((char *) (G + IDX)) + K))` in any bracketing, starting at the `*` at `at`.
fn access(b: &str, at: usize, global: &str) -> Option<Access> {
    let bytes = b.as_bytes();
    let mut open = at + 1;
    while open < bytes.len() && bytes[open].is_ascii_whitespace() {
        open += 1;
    }
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let end = close(bytes, open)?;
    let (kind, rest) = cast(strip(&b[open + 1..end]))?;
    width(&kind)?;
    let terms = split_top(strip(rest), b'+');
    let (head, tail) = terms.split_first()?;
    let offset = match tail {
        [] => 0,
        [k] => number(strip(k))?,
        _ => return None,
    };
    let (byte, base) = cast(strip(head))?;
    if !matches!(byte.as_str(), "char" | "u8" | "s8" | "unsigned char" | "signed char") {
        return None;
    }
    let sum = split_top(strip(base), b'+');
    if sum.len() != 2 || strip(sum[0]) != global {
        return None;
    }
    let after = b[end + 1..].trim_start();
    let read = !(after.starts_with('=') && !after.starts_with("=="));
    Some(Access { start: at, end: end + 1, kind, offset, index: strip(sum[1]).to_string(), read })
}

/// Every occurrence of the identifier `word` in `t[from..to]`.
fn words(t: &str, word: &str, from: usize, to: usize) -> Vec<usize> {
    let b = t.as_bytes();
    let mut out = vec![];
    let mut at = from;
    while let Some(p) = t[at..to].find(word) {
        let i = at + p;
        let before = i == 0 || !is_ident_char(b[i - 1]);
        let after = i + word.len() >= b.len() || !is_ident_char(b[i + word.len()]);
        if before && after {
            out.push(i);
        }
        at = i + word.len();
    }
    out
}

/// `A * S` -> (A, S).
fn product(s: &str) -> Option<(String, i64)> {
    let f = split_top(strip(s), b'*');
    if f.len() != 2 {
        return None;
    }
    if let Some(n) = number(strip(f[1])) {
        if number(strip(f[0])).is_none() && !f[0].is_empty() {
            return Some((strip(f[0]).to_string(), n));
        }
    }
    None
}

/// The statement `NAME = RHS;` around the identifier at `at`, as (statement start, end after `;`, RHS).
fn assignment(t: &str, at: usize, name: &str) -> Option<(usize, usize, String)> {
    let b = t.as_bytes();
    let mut s = at;
    while s > 0 && b[s - 1].is_ascii_whitespace() {
        s -= 1;
    }
    if s > 0 && !matches!(b[s - 1], b';' | b'{' | b'}') {
        return None;
    }
    let rest = &t[at + name.len()..];
    let r = rest.trim_start();
    if !r.starts_with('=') || r.starts_with("==") {
        return None;
    }
    let rhs_start = at + name.len() + (rest.len() - r.len()) + 1;
    let semi = rhs_start + t[rhs_start..].find(';')?;
    let rhs = t[rhs_start..semi].to_string();
    if rhs.contains(['{', '}', '=']) {
        return None;
    }
    let mut start = at;
    while start > 0 && matches!(b[start - 1], b' ' | b'\t') {
        start -= 1;
    }
    let mut end = semi + 1;
    while end < b.len() && matches!(b[end], b' ' | b'\t') {
        end += 1;
    }
    if start > 0 && b[start - 1] == b'\n' && b.get(end) == Some(&b'\n') {
        end += 1;
    }
    Some((start, end, rhs))
}

/// A call or an increment in an expression: it can't be dropped.
fn has_effect(s: &str) -> bool {
    let b = s.as_bytes();
    if s.contains("++") || s.contains("--") {
        return true;
    }
    for (i, &c) in b.iter().enumerate() {
        if c == b'(' {
            let mut j = i;
            while j > 0 && b[j - 1].is_ascii_whitespace() {
                j -= 1;
            }
            if j > 0 && is_ident_char(b[j - 1]) {
                return true;
            }
        }
    }
    false
}

/// Whether any identifier of `expr` is assigned or stepped in `body`.
fn index_changes(body: &str, expr: &str) -> bool {
    let b = expr.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if is_ident_char(b[i]) && !b[i].is_ascii_digit() && (i == 0 || !is_ident_char(b[i - 1])) {
            let mut j = i;
            while j < b.len() && is_ident_char(b[j]) {
                j += 1;
            }
            let word = &expr[i..j];
            for at in words(body, word, 0, body.len()) {
                let after = body[at + word.len()..].trim_start();
                let before = body[..at].trim_end();
                if (after.starts_with('=') && !after.starts_with("=="))
                    || after.starts_with("++")
                    || after.starts_with("--")
                    || before.ends_with("++")
                    || before.ends_with("--")
                    || (after.len() > 1 && "+-*/&|^%<>".contains(&after[..1]) && after[1..].starts_with('=') && !after.starts_with("<=") && !after.starts_with(">="))
                {
                    return true;
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

/// `extern T G;` at file level: (line start, line end, T).
fn declaration(t: &str, global: &str, opening: usize, end: usize) -> Option<(usize, usize)> {
    for at in words(t, global, 0, t.len()) {
        if at >= opening && at < end {
            continue;
        }
        let line_start = t[..at].rfind('\n').map_or(0, |p| p + 1);
        let line_end = t[at..].find('\n').map_or(t.len(), |p| at + p);
        let line = t[line_start..line_end].trim();
        let Some(rest) = line.strip_prefix("extern") else { continue };
        let Some(kind) = rest.trim().strip_suffix(';').and_then(|r| r.trim().strip_suffix(global)) else { continue };
        let kind = kind.split_whitespace().collect::<Vec<_>>().join(" ");
        let kind = kind.replace(" *", " *").replace("*", " *").split_whitespace().collect::<Vec<_>>().join(" ");
        if WORD_TYPES.contains(&kind.as_str()) {
            return Some((line_start, line_end));
        }
    }
    None
}

fn hex(n: i64) -> String {
    format!("0x{n:X}")
}

fn rewrite(t: &str, clean: &str, opening: usize, end: usize, global: &str, drop_local: bool) -> Option<String> {
    let (decl_start, decl_end) = declaration(clean, global, opening, end)?;
    // Every use of the global outside its declaration: an access in the function, or its address.
    let mut accesses = vec![];
    for at in words(clean, global, 0, clean.len()) {
        if at >= decl_start && at < decl_end {
            continue;
        }
        if clean[..at].trim_end().ends_with('&') && !clean[..at].trim_end().ends_with("&&") {
            continue;
        }
        if at < opening || at >= end {
            return None;
        }
        // The `*` that opens this access: the nearest one before it whose access spans it.
        let mut found = None;
        for (i, c) in clean[opening..at].char_indices().rev() {
            if c != '*' {
                continue;
            }
            let star = opening + i;
            let prev = clean[..star].trim_end();
            if !prev.ends_with(['(', ';', '{', '}', '=', ',', '!', '&', '|', '?', ':', '<', '>', '+', '-']) {
                continue;
            }
            if let Some(a) = access(clean, star, global) {
                if a.end > at {
                    found = Some(a);
                    break;
                }
            }
        }
        let a = found?;
        if !accesses.iter().any(|b: &Access| b.start == a.start) {
            accesses.push(a);
        }
    }
    if accesses.is_empty() {
        return None;
    }
    let body = &clean[opening..end];
    // The index each access names: inline `i * S` or a local assigned that product once before the accesses.
    let mut stride = None;
    let mut locals: BTreeMap<String, String> = BTreeMap::new();
    let mut indexes = vec![];
    for a in &accesses {
        let (index, s) = if let Some(p) = product(&a.index) {
            p
        } else if is_ident(&a.index) {
            if let Some(known) = locals.get(&a.index) {
                product(known)?
            } else {
                let name = a.index.clone();
                let mut product_at = None;
                for at in words(clean, &name, opening, end) {
                    if let Some((s, _e, rhs)) = assignment(clean, at, &name) {
                        if product(&rhs).is_some() {
                            if product_at.is_some() {
                                return None;
                            }
                            product_at = Some((s, rhs));
                        }
                    }
                }
                let (p_at, rhs) = product_at?;
                // No other assignment between the product and the last access.
                let last = accesses.iter().map(|b| b.start).max()?;
                if accesses.iter().any(|b| b.index == name && b.start < p_at) {
                    return None;
                }
                for at in words(clean, &name, p_at + 1, last) {
                    if let Some((s, _, _)) = assignment(clean, at, &name) {
                        if s != p_at {
                            return None;
                        }
                    }
                }
                locals.insert(name, rhs.clone());
                product(&rhs)?
            }
        } else {
            return None;
        };
        if index_changes(body, &index) {
            return None;
        }
        if *stride.get_or_insert(s) != s || s <= 0 {
            return None;
        }
        indexes.push(index);
    }
    let stride = stride?;
    // One member per offset, typed as read.
    let mut members: BTreeMap<i64, (String, bool)> = BTreeMap::new();
    for a in &accesses {
        let w = width(&a.kind)?;
        if a.offset < 0 || a.offset + w > stride {
            return None;
        }
        match members.get(&a.offset) {
            None => {
                members.insert(a.offset, (a.kind.clone(), a.read));
            }
            Some((k, r)) => {
                if width(k)? != w {
                    return None;
                }
                if k != &a.kind {
                    if *r && a.read {
                        return None;
                    }
                    if a.read {
                        members.insert(a.offset, (a.kind.clone(), true));
                    }
                }
            }
        }
    }
    let mut fields = String::new();
    let mut at = 0;
    for (off, (kind, _)) in &members {
        if *off < at {
            return None;
        }
        if *off > at {
            fields.push_str(&format!("u8 pad{:X}[{}]; ", at, hex(off - at)));
        }
        fields.push_str(&format!("{kind} unk{off:X}; "));
        at = off + width(kind)?;
    }
    if at < stride {
        fields.push_str(&format!("u8 pad{:X}[{}]; ", at, hex(stride - at)));
    }
    let record = format!("Record_{global}");
    let mut edits: Vec<(usize, usize, String)> = vec![];
    edits.push((decl_start, decl_end, format!("typedef struct {{ {fields}}} {record};\nextern {record} *{global};")));
    for (a, index) in accesses.iter().zip(&indexes) {
        edits.push((a.start, a.end, format!("{global}[{index}].unk{:X}", a.offset)));
    }
    if drop_local {
        for name in locals.keys() {
            // The rest of the local's uses must be plain assignments, now dead.
            let mut dead = vec![];
            for at in words(clean, name, opening, end) {
                if accesses.iter().any(|a| at >= a.start && at < a.end) {
                    continue;
                }
                if let Some((s, e, rhs)) = assignment(clean, at, name) {
                    if has_effect(&rhs) {
                        return None;
                    }
                    dead.push((s, e, String::new()));
                    continue;
                }
                // The declaration `T name;` on a line of its own.
                let ls = clean[..at].rfind('\n').map_or(0, |p| p + 1);
                let le = clean[at..].find('\n').map_or(clean.len(), |p| at + p);
                let line = clean[ls..le].trim();
                if line.ends_with(&format!("{name};")) && line.split_whitespace().count() >= 2 && !line.contains('=') {
                    dead.push((ls, (le + 1).min(clean.len()), String::new()));
                    continue;
                }
                return None;
            }
            edits.extend(dead);
        }
    }
    edits.sort_by_key(|e| e.0);
    for w in edits.windows(2) {
        if w[0].1 > w[1].0 {
            return None;
        }
    }
    let mut out = String::new();
    let mut pos = 0;
    for (s, e, text) in &edits {
        out.push_str(&t[pos..*s]);
        out.push_str(text);
        pos = *e;
    }
    out.push_str(&t[pos..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if !source.iter().all(|c| c.is_ascii()) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let t: String = source.iter().collect();
    let clean: String = part.clean.iter().collect();
    if clean.len() != t.len() {
        return vec![];
    }
    let (opening, end) = (part.opening, part.end.min(clean.len()));
    // Candidate globals: identifiers written `(G + ` inside a byte cast in the body.
    let mut globals: Vec<String> = vec![];
    let b = clean.as_bytes();
    for (i, _) in clean[opening..end].match_indices('+') {
        let at = opening + i;
        let before = clean[..at].trim_end();
        let bb = before.as_bytes();
        let mut j = bb.len();
        while j > 0 && is_ident_char(bb[j - 1]) {
            j -= 1;
        }
        let word = &before[j..];
        if !is_ident(word) || j == 0 || !clean[..j].trim_end().ends_with('(') {
            continue;
        }
        let _ = b;
        if !globals.iter().any(|g| g == word) {
            globals.push(word.to_string());
        }
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for global in &globals {
        for drop_local in [true, false] {
            if let Some(child) = rewrite(&t, &clean, opening, end, global, drop_local) {
                let child = cs(&child);
                if child != source && !out.iter().any(|(_, c)| *c == child) {
                    out.push((cs(FAMILY), child));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_global_record_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: &str = "s32 func_802011D0();
s32 func_80203654();
s32 fault_assert();
extern char D_80251CF0[];
extern s32 D_80256DE4;
extern u16 D_80280BFA;
void func_8020153C(u8 arg0, u8 arg1)
{
  s32 sp1C;
  sp1C = (s32) arg0;
  func_802011D0(D_80251CF0, arg1, arg0);
  if (((s32) arg0) >= ((s32) D_80280BFA)) { sp1C = (s32) arg0; fault_assert(\"x\", \"y\", 0x12C); }
  if (((s32) arg0) < ((s32) D_80280BFA)) {
    sp1C = ((unsigned) arg0) * 0xB4;
    if ((*((s32 *) (((char *) (D_80256DE4 + sp1C)) + 0xA0))) != 0x11) {
      func_80203654(*((u8 *) (((char *) (D_80256DE4 + sp1C)) + 0xAD)), &D_80256DE4);
      *((s32 *) (((char *) (D_80256DE4 + sp1C)) + 0xA0)) = 0;
      *((s8 *) (((char *) (D_80256DE4 + sp1C)) + 0xAD)) = 0x11;
      *((s8 *) (((char *) (D_80256DE4 + sp1C)) + 0xB0)) = 0;
    }
    *((u8 *) (((char *) (D_80256DE4 + sp1C)) + 0x8C)) = arg1;
  }
}
";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_8020153C")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn offset_local_becomes_record_index_and_goes() {
        let out = children(SEED);
        let first = &out[0];
        assert!(first.contains("typedef struct { u8 pad0[0x8C]; u8 unk8C; u8 pad8D[0x13]; s32 unkA0; u8 padA4[0x9]; u8 unkAD; u8 padAE[0x2]; s8 unkB0; u8 padB1[0x3]; } Record_D_80256DE4;\nextern Record_D_80256DE4 *D_80256DE4;"), "{first}");
        assert!(first.contains("if ((D_80256DE4[(unsigned) arg0].unkA0) != 0x11)"), "{first}");
        assert!(first.contains("func_80203654(D_80256DE4[(unsigned) arg0].unkAD, &D_80256DE4);"), "{first}");
        assert!(first.contains("D_80256DE4[(unsigned) arg0].unk8C = arg1;"), "{first}");
        assert!(!first.contains("sp1C"), "{first}");
        // The second child keeps the local.
        assert!(out.iter().any(|c| c.contains("sp1C = ((unsigned) arg0) * 0xB4;") && c.contains("].unkB0 = 0;")));
    }

    #[test]
    fn m2c_comma_base_is_an_access() {
        // m2c's `(0, (char *) (G + i * S))` byte base: the record still applies (IDO, an audio emitter setter).
        let src = "extern s32 G;\nvoid f(u8 i)\n{\n  *((s32 *) (((0, (char *) (G + ((((u32) i) & 0xFF) * 0xB4)))) + 0xA8)) = 0x10;\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("extern Record_G *G;"), "{}", out[0]);
        assert!(out[0].contains("G[((u32) i) & 0xFF].unkA8 = 0x10;"), "{}", out[0]);
        // A comma whose left operand is not a literal is not stripped.
        let call = "extern s32 G;\nvoid f(u8 i)\n{\n  *((s32 *) (((g(), (char *) (G + (i * 8)))) + 4)) = 1;\n}\n";
        assert!(variants(&cs(call), &cs("f")).is_empty());
    }

    #[test]
    fn inline_product_index() {
        let src = "extern s32 G;\nvoid f(u8 i)\n{\n  *((s16 *) (((char *) (G + (i * 8))) + 2)) = 1;\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("typedef struct { u8 pad0[0x2]; s16 unk2; u8 pad4[0x4]; } Record_G;"), "{}", out[0]);
        assert!(out[0].contains("G[i].unk2 = 1;"), "{}", out[0]);
    }

    #[test]
    fn bare_use_of_the_global_or_changing_index_gives_up() {
        let bare = "extern s32 G;\nvoid f(u8 i)\n{\n  s32 p;\n  p = G;\n  *((s16 *) (((char *) (G + (i * 8))) + 2)) = 1;\n}\n";
        assert!(variants(&cs(bare), &cs("f")).is_empty());
        let moving = "extern s32 G;\nvoid f(u8 i)\n{\n  *((s16 *) (((char *) (G + (i * 8))) + 2)) = 1;\n  i++;\n}\n";
        assert!(variants(&cs(moving), &cs("f")).is_empty());
        let width = "extern s32 G;\nvoid f(u8 i)\n{\n  *((s16 *) (((char *) (G + (i * 8))) + 2)) = 1;\n  *((s32 *) (((char *) (G + (i * 8))) + 2)) = 1;\n}\n";
        assert!(variants(&cs(width), &cs("f")).is_empty());
    }
}
