//! A raw-offset store through a local copy of a global record pointer, written as a member store through the global:
//! `T *p = G; .. *(U *)((char *)p + K) = E;` as `G->fK = E;`, with `U fK;` cut out of the padding of `T`'s typedef
//! that covers offset `K` (a second child keeps the local, `p->fK = E;`).
//!
//! Why (an N64 SN GCC 2.8.1 `-O2 -mfp64` 702-instruction state function, matched by hand from 2090): an arm stored a
//! float-to-`u32` conversion into a halfword of the player record right before a call that reloads another global as its
//! argument. Through the raw offset the store is not a structure member, so sched.c's `true_dependence` keeps it ahead
//! of the argument's load (`sh v1, 0x2c(a0); lw a0, G2; jal`), and the record pointer shares `$a0` with the argument.
//! The game wrote the member through the global: expand_assignment evaluates the destination's address first, so the
//! reload of `G` happens before the conversion's branches, cse turns it into a copy of the pointer it already holds, and
//! a member store (`MEM_IN_STRUCT_P`) does not depend on a scalar global's load, so the scheduler puts the argument's
//! load first and the copy gets `$a1`: `move a1, a0` in the conversion's first delay slot, `lw a0, G2; jal; sh v1,
//! 0x2c(a1)` as in the target (10 -> 4 differing rows). Either edit alone changed nothing or made it worse
//! (`G` through the raw offset: same rows; `p->fK`: 13 rows), so both come as one child.
//!
//! Only a typedef whose members this module can size (the usual fixed-width names, pointers, arrays of them) is cut,
//! only inside a `u8`/`s8`/`char` padding array, and only when the local is still `G` (assigned once, from `G`, and
//! `G` not written in between), so the store goes to the same address.
use super::csource::{blank, find, strip};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_member_store",
    families: &["global_member_store"],
    needs: &["source", "name"],
    order: 1002,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "global_member_store";
const LIMIT: usize = 8;
type S = Vec<char>;

fn ident_char(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }

fn st(t: &[char]) -> String { t.iter().collect() }

fn word_hits(t: &[char], name: &str) -> Vec<usize> {
    let n: S = name.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i + n.len() <= t.len() {
        if t[i..i + n.len()] == n[..] && (i == 0 || !ident_char(t[i - 1])) && (i + n.len() == t.len() || !ident_char(t[i + n.len()])) {
            out.push(i);
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

fn scalar_size(ty: &str) -> Option<usize> {
    let ty: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    if ty.ends_with('*') { return Some(4); }
    Some(match ty.as_str() {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => 1,
        "u16" | "s16" | "short" | "unsigned short" => 2,
        "u32" | "s32" | "int" | "unsigned int" | "unsigned" | "f32" | "float" | "long" | "unsigned long" => 4,
        "f64" | "double" | "s64" | "u64" | "long long" | "unsigned long long" => 8,
        _ => return None,
    })
}

struct Member { ty: String, name: String, count: usize, start: usize, end: usize, offset: usize }

/// The members of `typedef struct [tag] { .. } NAME;`, with their offsets, and the span of the whole typedef body.
fn record(clean: &[char], name: &str) -> Option<Vec<Member>> {
    for at in word_hits(clean, name) {
        // `} NAME;` closing a typedef'd struct body.
        let mut j = at;
        while j > 0 && clean[j - 1].is_whitespace() { j -= 1; }
        if j == 0 || clean[j - 1] != '}' { continue; }
        let mut k = at + name.chars().count();
        while k < clean.len() && clean[k].is_whitespace() { k += 1; }
        if clean.get(k) != Some(&';') { continue; }
        let shut = j - 1;
        let mut depth = 0i32;
        let open = (0..shut).rev().find(|&i| {
            if clean[i] == '}' { depth += 1; }
            if clean[i] == '{' { if depth == 0 { return true; } depth -= 1; }
            false
        })?;
        let head = st(&clean[open.saturating_sub(64)..open]);
        if !head.contains("struct") || head.trim_end().ends_with("union") { return None; }
        let mut members = vec![];
        let mut offset = 0usize;
        let mut at = open + 1;
        while let Some(semi) = (at..shut).find(|&i| clean[i] == ';') {
            let decl = strip(&clean[at..semi]);
            if decl.is_empty() { at = semi + 1; continue; }
            let text = st(decl);
            if text.contains(['{', '}', ':', ',', '(']) { return None; }
            let (base, count) = match text.find('[') {
                Some(b) => {
                    let n = text[b + 1..].trim_end_matches(']').trim();
                    let n = if let Some(h) = n.strip_prefix("0x").or_else(|| n.strip_prefix("0X")) { usize::from_str_radix(h, 16).ok()? } else { n.parse().ok()? };
                    if text[b..].matches('[').count() != 1 { return None; }
                    (text[..b].trim().to_string(), n)
                }
                None => (text.clone(), 1),
            };
            let split = base.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
            let (ty, mname) = (base[..=split].trim().to_string(), base[split + 1..].to_string());
            let size = scalar_size(&ty)?;
            offset = offset.div_ceil(size.min(8)) * size.min(8);
            let lead = clean[at..semi].iter().position(|c| !c.is_whitespace()).unwrap_or(0);
            members.push(Member { ty, name: mname, count, start: at + lead, end: semi + 1, offset });
            offset += size * count;
            at = semi + 1;
        }
        return Some(members);
    }
    None
}

struct Site { stmt: (usize, usize), local: String, global: String, ty: String, off: usize, value: S, record: String }

/// `*(U *)((char *)P + K) = E;` statements in the function whose `P` is a local `T *P = G;` / `P = G;` copy.
fn sites(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<Site> {
    let mut out = vec![];
    let body = &clean[lo..hi];
    let mut i = 0;
    while let Some(rel) = body[i..].iter().position(|&c| c == '*') {
        let at = lo + i + rel;
        i += rel + 1;
        let Some(semi) = (at..hi).find(|&k| clean[k] == ';') else { break };
        let stmt = st(&clean[at..semi]);
        // Statement start: only whitespace back to `;`, `{`, `}` or `:`.
        let mut b = at;
        while b > lo && clean[b - 1].is_whitespace() { b -= 1; }
        if b > lo && !matches!(clean[b - 1], ';' | '{' | '}' | ':' | ')') { continue; }
        let compact: String = stmt.chars().filter(|c| !c.is_whitespace()).collect();
        let Some(rest) = compact.strip_prefix("*(") else { continue };
        let Some(star) = rest.find("*)((") else { continue };
        let ty = rest[..star].to_string();
        let rest = &rest[star + 4..];
        let Some(cast_end) = rest.find(')') else { continue };
        let cast = &rest[..cast_end];
        if !matches!(cast, "char*" | "u8*" | "s8*") { continue; }
        let rest = &rest[cast_end + 1..];
        let Some(plus) = rest.find('+') else { continue };
        let local = rest[..plus].to_string();
        let Some(close) = rest.find(")=") else { continue };
        // No offset (`*(T *)((char *)p) = a + b;`): the first `+` is in the value, past the `)=`.
        let Some(k) = rest.get(plus + 1..close) else { continue };
        let off = if let Some(h) = k.strip_prefix("0x").or_else(|| k.strip_prefix("0X")) { usize::from_str_radix(h, 16).ok() } else { k.parse().ok() };
        let Some(off) = off else { continue };
        if !local.chars().all(ident_char) || rest[close + 2..].starts_with('=') { continue; }
        // The value: source text after the statement's `=` at top level.
        let mut depth = 0i32;
        let eq = (at..semi).find(|&k| {
            match clean[k] { '(' => depth += 1, ')' => depth -= 1, '=' if depth == 0 => return true, _ => {} }
            false
        });
        let Some(eq) = eq else { continue };
        let value = strip(&source[eq + 1..semi]).to_vec();
        // The local's one assignment from a global, before the store, in this function.
        let assigns: Vec<usize> = word_hits(&clean[lo..at], &local).into_iter().map(|h| lo + h).filter(|&h| {
            let mut k = h + local.len();
            while k < clean.len() && clean[k].is_whitespace() { k += 1; }
            clean.get(k) == Some(&'=') && clean.get(k + 1) != Some(&'=')
        }).collect();
        let Some(&def) = assigns.last() else { continue };
        // The block the copy is made in (a function often reuses one name in several blocks): it must hold the store.
        let mut depth = 0i32;
        let Some(bopen) = (lo..def).rev().find(|&k| {
            if clean[k] == '}' { depth += 1; }
            if clean[k] == '{' { if depth == 0 { return true; } depth -= 1; }
            false
        }) else { continue };
        let mut depth = 0i32;
        let Some(bshut) = (bopen..hi).find(|&k| {
            if clean[k] == '{' { depth += 1; }
            if clean[k] == '}' { depth -= 1; return depth == 0; }
            false
        }) else { continue };
        if bshut < semi { continue; }
        let all: Vec<usize> = word_hits(&clean[bopen..bshut], &local).into_iter().map(|h| bopen + h).filter(|&h| {
            let mut k = h + local.len();
            while k < clean.len() && clean[k].is_whitespace() { k += 1; }
            clean.get(k) == Some(&'=') && clean.get(k + 1) != Some(&'=')
        }).collect();
        if all.len() != 1 { continue; }
        let Some(dsemi) = (def..at).find(|&k| clean[k] == ';') else { continue };
        let eqp = (def..dsemi).find(|&k| clean[k] == '=').unwrap();
        let global = st(strip(&clean[eqp + 1..dsemi]));
        if global.is_empty() || !global.chars().all(ident_char) { continue; }
        // `G` not written between the copy and the store.
        let between = &clean[dsemi..at];
        if word_hits(between, &global).iter().any(|&h| {
            let mut k = h + global.len();
            while k < between.len() && between[k].is_whitespace() { k += 1; }
            between.get(k) == Some(&'=') && between.get(k + 1) != Some(&'=')
        }) { continue; }
        // The local's record type: `T *local` in its declaration.
        let decl_line = (0..def).rev().find(|&k| clean[k] == ';' || clean[k] == '{' || clean[k] == '}').map_or(lo, |k| k + 1);
        let decl_text = st(&clean[decl_line..def]);
        let record = if decl_text.trim().ends_with('*') {
            decl_text.trim().trim_end_matches('*').trim().rsplit(|c: char| c.is_whitespace()).next().unwrap_or("").to_string()
        } else {
            // A separate `T *local;` declaration.
            let mut found = String::new();
            for h in word_hits(&clean[lo..def], &local) {
                let h = lo + h;
                let s0 = (lo..h).rev().find(|&k| matches!(clean[k], ';' | '{' | '}')).map_or(lo, |k| k + 1);
                let d = st(&clean[s0..h]);
                let d = d.trim();
                if d.ends_with('*') && clean[h + local.len()..].iter().find(|c| !c.is_whitespace()) == Some(&';') {
                    found = d.trim_end_matches('*').trim().rsplit(|c: char| c.is_whitespace()).next().unwrap_or("").to_string();
                }
            }
            found
        };
        if record.is_empty() || !record.chars().all(ident_char) { continue; }
        out.push(Site { stmt: (at, semi + 1), local, global, ty, off, value, record });
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    if !source.contains(&'+') { return vec![]; }
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = hi.min(clean.len());
    let Some(open) = (lo..hi).find(|&i| clean[i] == '{') else { return vec![] };
    let mut out: Vec<(S, S)> = vec![];
    for site in sites(source, &clean, open, hi) {
        let Some(size) = scalar_size(&site.ty) else { continue };
        if site.off % size.min(8) != 0 { continue; }
        let Some(members) = record(&clean, &site.record) else { continue };
        // The padding member that covers the stored bytes.
        let Some(pad) = members.iter().find(|m| {
            matches!(m.ty.as_str(), "u8" | "s8" | "char" | "unsigned char") && m.offset <= site.off && site.off + size <= m.offset + m.count
        }) else { continue };
        let mut field = format!("f{:X}", site.off);
        while members.iter().any(|m| m.name == field) { field.push('_'); }
        let before = site.off - pad.offset;
        let after = pad.offset + pad.count - site.off - size;
        let indent: S = {
            let ls = (0..pad.start).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
            source[ls..pad.start].to_vec()
        };
        let mut cut = String::new();
        if before > 0 { cut += &format!("{} {}[0x{:X}];\n{}", pad.ty, pad.name, before, st(&indent)); }
        cut += &format!("{} {};", site.ty, field);
        if after > 0 { cut += &format!("\n{}{} {}_{:X}[0x{:X}];", st(&indent), pad.ty, pad.name, site.off + size, after); }
        for base in [&site.global, &site.local] {
            let store: S = cs(&format!("{}->{} = {};", base, field, st(&site.value)));
            // The store comes after the typedef, so edit it first.
            let mut text = [&source[..site.stmt.0], &store[..], &source[site.stmt.1..]].concat();
            text = [&text[..pad.start], &cs(&cut)[..], &text[pad.end..]].concat();
            if !out.iter().any(|(_, t)| *t == text) && out.len() < LIMIT { out.push((cs(FAMILY), text)); }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_member_store.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "typedef struct Obj {\n    u8 pad0[0x20];\n    s16 f20;\n    u8 pad22[0x19];\n    u8 f3B;\n    f32 f3C;\n} Obj;\nextern Obj *G;\nextern void *H;\nvoid f(f32 g) {\n    if (g > 0.0f) {\n        Obj *p = G;\n        p->f3C = g;\n        *(s16 *)((char *)p + 0x2C) = (u32)g;\n        h(H);\n    }\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn cuts_the_member_out_of_the_padding_and_stores_through_the_global() {
        let out = texts(SRC);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("    u8 pad22[0xA];\n    s16 f2C;\n    u8 pad22_2E[0xD];\n    u8 f3B;"), "{}", out[0]);
        assert!(out[0].contains("        G->f2C = (u32)g;\n        h(H);"), "{}", out[0]);
        assert!(out[1].contains("        p->f2C = (u32)g;"), "{}", out[1]);
    }

    #[test]
    fn leaves_a_local_assigned_twice_or_a_global_written_between() {
        let twice = SRC.replace("        p->f3C = g;\n", "        p->f3C = g;\n        p = 0;\n");
        assert!(texts(&twice).is_empty());
        let written = SRC.replace("        p->f3C = g;\n", "        G = 0;\n");
        assert!(texts(&written).is_empty());
        let no_pad = SRC.replace("0x2C", "0x20");
        assert!(texts(&no_pad).is_empty());
    }
}

#[cfg(test)]
mod no_offset_tests {
    use super::*;

    #[test]
    fn a_store_with_no_offset_and_a_sum_for_value_does_not_panic() {
        let source = cs("void f(void) {\n    T *p = G;\n    *(s32 *)((char *)p) = a + b;\n}\n");
        assert!(variants(&source, &cs("f")).is_empty());
    }
}
