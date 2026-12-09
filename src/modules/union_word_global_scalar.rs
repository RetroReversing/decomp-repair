//! A global declared as a union of a whole word and a record of its halves, which the function stores as the whole word,
//! written as the plain word with its halves read through a cast of its address:
//! `extern union { s32 index; struct { u16 hi, lo; } half; } G;` .. `G.index = -1;` .. `x = G.half.lo;` as
//! `extern s32 G;` .. `G = -1;` .. `x = ((u16 *)&G)[1];` (the same addresses, whatever the byte order).
//!
//! Why (an N64 SN GCC 2.8.1 `-O2 -mfp64` 559-instruction collision sweep, 1365 -> 1245, and 6889 -> 6659 on its older
//! saved best): a store through a union member is a structure reference (`MEM_IN_STRUCT_P`), so sched.c's
//! `true_dependence` keeps it ahead of every later load through a pointer, and the loop head stored the global before
//! loading `sweep->count`. A plain scalar global at a fixed address does not conflict with a structure member read
//! through a varying address (alias.c, the fixed-scalar / varying-struct rule), so the game's store sank below the
//! count's load (`lw v1, 0x28(s5); ..; sw t3, G`) and the constant was built first. The half read through the cast
//! address also takes the target's own address register pair (`lui t1; addiu t1, %lo(G); lhu v0, 2(t1)`). A
//! hypothesis about the compiler confirmed by that function's assembly, not by reading alias.c line by line.
//!
//! Only an `extern` union declared inline is rewritten, only when one member is a scalar exactly as large as the union
//! and every other member is a record of scalars inside it, every use of the global is a member access, and the function
//! stores the whole word (`G.word = ..`).
use super::csource::{blank, find};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "union_word_global_scalar",
    families: &["union_word_global_scalar"],
    needs: &["source", "name"],
    order: 1003,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "union_word_global_scalar";
type S = Vec<char>;

fn ident_char(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }

fn scalar_size(ty: &str) -> Option<usize> {
    let ty: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    if ty.ends_with('*') { return Some(4); }
    Some(match ty.as_str() {
        "u8" | "s8" | "char" | "unsigned char" | "signed char" => 1,
        "u16" | "s16" | "short" | "unsigned short" | "signed short" => 2,
        "u32" | "s32" | "int" | "unsigned int" | "unsigned" | "signed int" | "f32" | "float" | "long" | "unsigned long" => 4,
        "f64" | "double" | "s64" | "u64" | "long long" | "unsigned long long" => 8,
        _ => return None,
    })
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(ident_char)
}

/// `T a, b` as the type and the names (no arrays, no initialisers).
fn scalar_decl(d: &str) -> Option<(String, Vec<String>)> {
    let d = d.trim();
    let mut parts = d.splitn(2, ',');
    let first = parts.next()?.trim();
    let rest = parts.next();
    let cut = first.rfind(|c: char| !ident_char(c))?;
    let (ty, name) = (first[..=cut].trim().to_string(), first[cut + 1..].trim().to_string());
    if !is_ident(&name) || ty.is_empty() { return None; }
    let mut names = vec![name];
    if let Some(rest) = rest {
        for n in rest.split(',') {
            let n = n.trim();
            if !is_ident(n) { return None; }
            names.push(n.to_string());
        }
    }
    Some((ty, names))
}

/// Split at `;` outside braces.
fn members(body: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth) = (vec![], String::new(), 0i32);
    for c in body.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if c == ';' && depth == 0 {
            if !cur.trim().is_empty() { out.push(cur.trim().to_string()); }
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() { out.push(cur.trim().to_string()); }
    out
}

struct Union {
    start: usize,
    end: usize,
    global: String,
    word_ty: String,
    word: String,
    /// (record member, field) -> (field type, byte offset)
    fields: Vec<(String, String, String, usize)>,
}

fn parse_union(clean: &[char], at: usize) -> Option<Union> {
    // `extern union {` at `at`.
    let open = (at..clean.len()).find(|&i| clean[i] == '{')?;
    let mut depth = 0i32;
    let mut close = None;
    for (i, &c) in clean.iter().enumerate().skip(open) {
        if c == '{' { depth += 1; }
        if c == '}' { depth -= 1; if depth == 0 { close = Some(i); break; } }
    }
    let close = close?;
    let semi = (close..clean.len()).find(|&i| clean[i] == ';')?;
    let global: String = clean[close + 1..semi].iter().collect::<String>().trim().to_string();
    if !is_ident(&global) { return None; }
    let body: String = clean[open + 1..close].iter().collect();
    let mut word: Option<(String, String, usize)> = None;
    let mut fields = vec![];
    let mut largest = 0;
    for m in members(&body) {
        if let Some(rest) = m.strip_prefix("struct") {
            let rest = rest.trim_start();
            let o = rest.find('{')?;
            if !rest[..o].trim().is_empty() && !is_ident(rest[..o].trim()) { return None; }
            let c = rest.rfind('}')?;
            let rec = rest[c + 1..].trim().to_string();
            if !is_ident(&rec) { return None; }
            let mut off = 0usize;
            for f in members(&rest[o + 1..c]) {
                let (ty, names) = scalar_decl(&f)?;
                let size = scalar_size(&ty)?;
                for n in names {
                    off = off.div_ceil(size) * size;
                    fields.push((rec.clone(), n, ty.clone(), off));
                    off += size;
                }
            }
            largest = largest.max(off);
        } else {
            let (ty, names) = scalar_decl(&m)?;
            let size = scalar_size(&ty)?;
            if names.len() != 1 { return None; }
            if word.as_ref().is_some_and(|w| w.2 >= size) { largest = largest.max(size); continue; }
            if let Some(w) = word.take() { largest = largest.max(w.2); }
            word = Some((ty, names[0].clone(), size));
        }
    }
    let (word_ty, word, size) = word?;
    if fields.is_empty() || largest > size { return None; }
    Some(Union { start: at, end: semi + 1, global, word_ty, word, fields })
}

fn hits(t: &[char], name: &str) -> Vec<usize> {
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

/// `.ident` at `i` (spaces allowed), as the name and the end.
fn member_at(t: &[char], mut i: usize) -> Option<(String, usize)> {
    while i < t.len() && t[i].is_whitespace() { i += 1; }
    if t.get(i) != Some(&'.') { return None; }
    i += 1;
    while i < t.len() && t[i].is_whitespace() { i += 1; }
    let s = i;
    while i < t.len() && ident_char(t[i]) { i += 1; }
    if i == s { return None; }
    Some((t[s..i].iter().collect(), i))
}

fn rewrite(source: &[char], clean: &[char], u: &Union, body: (usize, usize)) -> Option<S> {
    let mut edits: Vec<(usize, usize, String)> = vec![(u.start, u.end, format!("extern {} {};", u.word_ty, u.global))];
    let mut stores_word = false;
    for at in hits(clean, &u.global) {
        if at >= u.start && at < u.end { continue; }
        let (m, e) = member_at(clean, at + u.global.chars().count())?;
        if m == u.word {
            let mut k = e;
            while k < clean.len() && clean[k].is_whitespace() { k += 1; }
            if at >= body.0 && at < body.1 && clean.get(k) == Some(&'=') && clean.get(k + 1) != Some(&'=') { stores_word = true; }
            edits.push((at, e, u.global.clone()));
            continue;
        }
        let (f, e2) = member_at(clean, e)?;
        let (_, _, ty, off) = u.fields.iter().find(|x| x.0 == m && x.1 == f)?;
        let size = scalar_size(ty)?;
        edits.push((at, e2, format!("(({ty} *)&{})[{}]", u.global, off / size)));
    }
    if !stores_word { return None; }
    edits.sort_by_key(|e| e.0);
    let mut out: S = vec![];
    let mut last = 0;
    for (a, b, t) in edits {
        if a < last { return None; }
        out.extend_from_slice(&source[last..a]);
        out.extend(t.chars());
        last = b;
    }
    out.extend_from_slice(&source[last..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let clean = blank(source);
    let Some(body) = find(source, name) else { return vec![] };
    let mut out = vec![];
    for at in hits(&clean, "extern") {
        let mut k = at + 6;
        while k < clean.len() && clean[k].is_whitespace() { k += 1; }
        if hits(&clean[k..(k + 5).min(clean.len())], "union").first() != Some(&0) { continue; }
        let Some(u) = parse_union(&clean, at) else { continue };
        if let Some(t) = rewrite(source, &clean, &u, body) {
            if t != source { out.push((FAMILY.chars().collect(), t)); }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "union_word_global_scalar.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::cs;

    const SRC: &str = "extern union { s32 index; struct { u16 hi, lo; } half; } G;\ntypedef struct { s32 count; u16 surface; } Probe;\nvoid f(Probe *p) {\n    s32 i;\n    G.index = -1;\n    for (i = 0; i < p->count; i++) {\n        if (G.index != -1) {\n            p->surface = G.half.lo;\n        }\n    }\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn writes_the_word_global_plainly_and_reads_its_half_through_its_address() {
        let out = texts(SRC);
        assert_eq!(out.len(), 1);
        let t = &out[0];
        assert!(t.starts_with("extern s32 G;\n"), "{t}");
        assert!(t.contains("    G = -1;\n"), "{t}");
        assert!(t.contains("if (G != -1)"), "{t}");
        assert!(t.contains("p->surface = ((u16 *)&G)[1];"), "{t}");
        assert!(!t.contains(".index") && !t.contains(".half"), "{t}");
    }

    #[test]
    fn leaves_a_union_the_function_only_reads() {
        assert!(texts(&SRC.replace("    G.index = -1;\n", "")).is_empty());
    }

    #[test]
    fn leaves_other_uses_of_the_global_alone() {
        assert!(texts(&SRC.replace("p->surface = G.half.lo;", "p->surface = sizeof(G);")).is_empty());
        assert!(texts(&SRC.replace("G.half.lo", "G.half.mid")).is_empty());
    }

    #[test]
    fn needs_the_word_to_cover_the_record() {
        assert!(texts(&SRC.replace("s32 index;", "s16 index;")).is_empty());
    }
}
