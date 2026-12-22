//! Rust-only repair: a struct assignment of an all-float record (`seg[0] = eye;`, `cam->at = at;`) written as one
//! float copy per member (`seg[0].x = eye.x; seg[0].y = eye.y; seg[0].z = eye.z;`).
//! Also a record of two to four scalar members (a callback and its context): see `small_scalars`.
//!
//! GCC copies a small record with integer moves (`lw`/`sw` pairs), but member copies of `f32` fields go through the
//! float unit (`lwc1`/`swc1`), and their stores interleave with the float arithmetic around them. A 281-instruction
//! N64 camera-collision function (KMC GCC 2.7.2 `-O2 -g`) had its two `Vec3` copies into a segment pair as `lw`/`sw`
//! runs until they were written member by member (2891 -> 0 with the rest of the match), and its final
//! `cam->at = at; cam->eye = eye;` likewise (4425 -> 0). `float_triple_struct_copy` goes the other way (three member
//! copies into one record assignment); nothing split a record assignment. Families:
//! * `float_struct_assign_fields`: every such assignment split at once, then each one alone, then all but one.
//!
//! Same program: both sides are plain lvalue paths (names, `.member`, `->member`, `[index]`) whose types resolve,
//! through the source's own `typedef struct { ... } Name;` declarations, to one record type whose members are all
//! scalar `f32`/`float`; the copy is the same values member by member (no member aliases another).
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_struct_assign_fields",
    families: &["float_struct_assign_fields"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_struct_assign_fields";
const LIMIT: usize = 8;

/// A declared name's type: base type name, pointer depth, array dimensions.
#[derive(Clone, Debug, PartialEq)]
struct Ty {
    base: String,
    stars: usize,
    dims: usize,
}

struct Record {
    members: Vec<(String, Ty)>,
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(f) if f.is_ascii_alphabetic() || f == '_') && s.chars().all(is_word)
}

/// `T a, *b, c[3]` (no initialisers): each declarator's name and type; `None` when it isn't that shape.
fn declarators(text: &str) -> Option<Vec<(String, Ty)>> {
    let text = text.trim();
    let mut words = text.splitn(2, |c: char| c.is_whitespace() || c == '*');
    let mut base = words.next()?.to_string();
    let mut rest = text[base.len()..].to_string();
    for q in ["const", "volatile", "unsigned", "signed", "struct"] {
        if base == q {
            let r = rest.trim_start();
            let n: String = r.chars().take_while(|&c| is_word(c)).collect();
            if n.is_empty() {
                return None;
            }
            base = if q == "unsigned" || q == "signed" { format!("{q} {n}") } else { n.clone() };
            rest = r[n.len()..].to_string();
        }
    }
    if !ident(base.split(' ').last()?) || ["return", "goto", "case", "else", "do"].contains(&base.as_str()) {
        return None;
    }
    let mut out = vec![];
    // a lone function pointer's parameter commas are not declarators
    let parts: Vec<&str> = if rest.trim_start().starts_with("(*") { vec![rest.as_str()] } else { rest.split(',').collect() };
    for part in parts {
        let p = part.trim();
        if p.contains('=') {
            return None;
        }
        // `R (*name)(args)`: a function pointer is a scalar member
        if let Some(inner) = p.strip_prefix("(*") {
            let named: String = inner.trim_start().chars().take_while(|&c| is_word(c)).collect();
            if !ident(&named) || !p.ends_with(')') || !rest.trim_end().ends_with(p) {
                return None;
            }
            out.push((named, Ty { base: base.clone(), stars: 1, dims: 0 }));
            continue;
        }
        if p.contains('(') {
            return None;
        }
        let stars = p.chars().take_while(|&c| c == '*' || c.is_whitespace()).filter(|&c| c == '*').count();
        let p = p.trim_start_matches(|c: char| c == '*' || c.is_whitespace());
        let name: String = p.chars().take_while(|&c| is_word(c)).collect();
        if !ident(&name) {
            return None;
        }
        let tail = p[name.len()..].trim();
        // array dimensions: `[N]` each, with any constant expression inside (`[0x44 - 0x20]`)
        let mut dims = 0;
        let mut rest = tail;
        while !rest.is_empty() {
            let Some(r) = rest.strip_prefix('[') else { return None };
            let close = r.find(']')?;
            if r[..close].contains('[') {
                return None;
            }
            dims += 1;
            rest = r[close + 1..].trim_start();
        }
        out.push((name, Ty { base: base.clone(), stars, dims }));
    }
    Some(out)
}

/// The source's `typedef struct [Tag] { ... } Name;` records with plain member declarations.
fn records(clean: &str) -> Vec<(String, Record)> {
    let mut out = vec![];
    let mut at = 0;
    while let Some(k) = clean[at..].find("typedef struct") {
        let start = at + k;
        at = start + 14;
        let Some(open) = clean[at..].find('{').map(|o| o + at) else { break };
        if clean[at..open].trim().chars().any(|c| !is_word(c)) {
            continue;
        }
        let Some(close) = clean[open..].find('}').map(|c| c + open) else { break };
        let body = &clean[open + 1..close];
        if body.contains('{') {
            continue;
        }
        let Some(semi) = clean[close..].find(';').map(|s| s + close) else { break };
        let name = clean[close + 1..semi].trim();
        if !ident(name) {
            continue;
        }
        let mut members = vec![];
        let mut ok = true;
        for decl in body.split(';') {
            if decl.trim().is_empty() {
                continue;
            }
            match declarators(decl) {
                Some(d) => members.extend(d),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && !members.is_empty() {
            out.push((name.to_string(), Record { members }));
        }
        at = semi;
    }
    out
}

fn all_float(r: &Record) -> bool {
    r.members.iter().all(|(_, t)| (t.base == "f32" || t.base == "float") && t.stars == 0 && t.dims == 0)
}

/// Two to four scalar members: IDO copies such a record through an address temporary, member copies without one.
fn small_scalars(r: &Record) -> bool {
    (2..=4).contains(&r.members.len())
        && r.members.iter().all(|(_, t)| t.dims == 0 && (t.stars > 0 || ["s32", "u32", "int", "f32", "float"].contains(&t.base.as_str())))
}

/// The type of a path `a`, `a.b`, `a->b`, `a[i]` (indexes: names and numbers).
fn path_type(path: &str, names: &[(String, Ty)], recs: &[(String, Record)]) -> Option<Ty> {
    let p: Vec<char> = path.chars().filter(|c| !c.is_whitespace()).collect();
    let mut i = 0;
    let root: String = p.iter().take_while(|&&c| is_word(c)).collect();
    if !ident(&root) {
        return None;
    }
    i += root.chars().count();
    let mut ty = names.iter().rev().find(|(n, _)| *n == root)?.1.clone();
    let member = |ty: &Ty, m: &str| -> Option<Ty> {
        recs.iter().find(|(n, _)| *n == ty.base)?.1.members.iter().find(|(n, _)| n == m).map(|(_, t)| t.clone())
    };
    while i < p.len() {
        if p[i] == '.' || (p[i] == '-' && p.get(i + 1) == Some(&'>')) {
            let arrow = p[i] == '-';
            i += if arrow { 2 } else { 1 };
            let m: String = p[i..].iter().take_while(|&&c| is_word(c)).collect();
            if !ident(&m) {
                return None;
            }
            i += m.len();
            if arrow {
                if ty.dims > 0 {
                    ty.dims -= 1;
                } else if ty.stars == 1 {
                    ty.stars = 0;
                } else {
                    return None;
                }
            }
            if ty.stars != 0 || ty.dims != 0 {
                return None;
            }
            ty = member(&ty, &m)?;
        } else if p[i] == '[' {
            let close = p[i..].iter().position(|&c| c == ']')? + i;
            let index: String = p[i + 1..close].iter().collect();
            if index.is_empty() || !index.chars().all(|c| is_word(c) || c == '+' || c == '-') || index.contains("++") || index.contains("--") {
                return None;
            }
            i = close + 1;
            if ty.dims > 0 {
                ty.dims -= 1;
            } else if ty.stars > 0 {
                ty.stars -= 1;
            } else {
                return None;
            }
        } else {
            return None;
        }
    }
    Some(ty)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean: String = part.clean.iter().collect();
    let src: String = source.iter().collect();
    // char offsets -> byte offsets of `clean` (blanking keeps the length in chars)
    let bytes: Vec<usize> = clean.char_indices().map(|(b, _)| b).chain(std::iter::once(clean.len())).collect();
    let (open, end) = (bytes[part.opening], bytes[part.end.min(bytes.len() - 1)]);
    let recs = records(&clean);
    if !recs.iter().any(|(_, r)| all_float(r) || small_scalars(r)) {
        return vec![];
    }
    // the parameters, then the body's declarations
    let mut names: Vec<(String, Ty)> = vec![];
    if let Some(lp) = clean[..open].rfind('(') {
        if let Some(rp) = clean[lp..open].find(')') {
            for p in clean[lp + 1..lp + rp].split(',') {
                if let Some(d) = declarators(p) {
                    names.extend(d);
                }
            }
        }
    }
    // statements: split the body at `;`, `{` and `}` keeping their spans
    let body = &clean[open + 1..end.saturating_sub(1).max(open + 1)];
    let base = open + 1;
    let mut stmts: Vec<(usize, usize)> = vec![];
    let mut s = 0;
    for (k, c) in body.char_indices() {
        if c == ';' {
            stmts.push((s, k));
            s = k + 1;
        } else if c == '{' || c == '}' {
            s = k + 1;
        }
    }
    let mut found: Vec<(usize, usize, String)> = vec![];
    for &(a, b) in &stmts {
        let text = &body[a..b];
        let trimmed = text.trim();
        if let Some(d) = declarators(trimmed) {
            names.extend(d);
            continue;
        }
        let Some(eq) = trimmed.find('=') else { continue };
        if trimmed[eq + 1..].contains('=') || eq == 0 || "!<>+-*/%&|^".contains(trimmed.as_bytes()[eq - 1] as char) {
            continue;
        }
        let (lhs, rhs) = (trimmed[..eq].trim(), trimmed[eq + 1..].trim());
        let (Some(lt), Some(rt)) = (path_type(lhs, &names, &recs), path_type(rhs, &names, &recs)) else { continue };
        if lt != rt || lt.stars != 0 || lt.dims != 0 || lhs == rhs {
            continue;
        }
        let Some((_, rec)) = recs.iter().find(|(n, _)| *n == lt.base) else { continue };
        if !all_float(rec) && !small_scalars(rec) {
            continue;
        }
        // the statement's own line: indent from its line start
        let lead = text.len() - text.trim_start().len();
        let at = base + a + lead;
        let line_start = clean[..at].rfind('\n').map_or(0, |n| n + 1);
        let indent = &clean[line_start..at];
        if !indent.chars().all(|c| c == ' ' || c == '\t') {
            continue;
        }
        let copies: Vec<String> = rec.members.iter().map(|(m, _)| format!("{lhs}.{m} = {rhs}.{m};")).collect();
        found.push((at, base + b + 1, copies.join(&format!("\n{indent}"))));
    }
    let apply = |pick: &[&(usize, usize, String)]| -> Text {
        let mut out = src.clone();
        let mut sorted: Vec<&&(usize, usize, String)> = pick.iter().collect();
        sorted.sort_by(|x, y| y.0.cmp(&x.0));
        for (a, b, t) in sorted.into_iter().map(|x| (x.0, x.1, &x.2)) {
            out.replace_range(a..b, t);
        }
        out.chars().collect()
    };
    let mut out: Vec<(Text, Text)> = vec![];
    if found.is_empty() {
        return out;
    }
    let all: Vec<&(usize, usize, String)> = found.iter().collect();
    out.push((cs(FAMILY), apply(&all)));
    if found.len() > 1 {
        for f in found.iter().take(LIMIT) {
            out.push((cs(FAMILY), apply(&[f])));
        }
    }
    // all but one: the copies that are member copies beside one that stays a record copy (the hit point the target
    // copies word by word)
    if found.len() > 2 {
        for k in 0..found.len().min(LIMIT) {
            let rest: Vec<&(usize, usize, String)> = found.iter().enumerate().filter(|(i, _)| *i != k).map(|(_, f)| f).collect();
            out.push((cs(FAMILY), apply(&rest)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_struct_assign_fields.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const TYPES: &str = "typedef struct {\n    f32 x, y, z;\n} Vec3;\n\ntypedef struct {\n    u8 pad[0x10 - 8];\n    Vec3 eye;\n    Vec3 at;\n} Cam;\n\n";

    // the camera-collision function's segment copies and final stores
    #[test]
    fn record_copies_become_member_copies() {
        let src = format!("{TYPES}void f(Cam *cam) {{\n    Vec3 at;\n    Vec3 seg[2];\n    g(&at);\n    seg[0] = at;\n    cam->at = at;\n}}\n");
        let out = run(&src);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("    seg[0].x = at.x;\n    seg[0].y = at.y;\n    seg[0].z = at.z;\n    cam->at.x = at.x;\n    cam->at.y = at.y;\n    cam->at.z = at.z;\n"));
        assert!(out[1].contains("seg[0].z = at.z;\n    cam->at = at;\n"));
        assert!(out[2].contains("seg[0] = at;\n    cam->at.x = at.x;"));
    }

    #[test]
    fn all_but_one_keeps_a_record_copy() {
        let src = format!("{TYPES}void f(Cam *cam) {{\n    Vec3 at;\n    Vec3 best;\n    Vec3 seg[2];\n    g(&at);\n    seg[0] = at;\n    seg[1] = at;\n    best = at;\n    cam->at = best;\n}}\n");
        let out = run(&src);
        assert_eq!(out.len(), 1 + 4 + 4);
        assert!(out[1 + 4 + 2].contains("seg[1].z = at.z;\n    best = at;\n    cam->at.x = best.x;"));
    }

    #[test]
    fn a_record_with_other_members_is_left() {
        let src = format!("{TYPES}void f(Cam *cam, Cam *b) {{\n    *cam = *b;\n    cam[0] = b[0];\n}}\n");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_callback_entry_is_copied_member_by_member() {
        let src = "typedef struct {\n    void (*fn)(s32, s32);\n    void *ctx;\n} Entry;\n\ntypedef struct {\n    Entry entries[4];\n} List;\n\nvoid f(List *list, s32 j) {\n    list->entries[j] = list->entries[j + 1];\n}\n";
        let out = run(src);
        assert!(out[0].contains("list->entries[j].fn = list->entries[j + 1].fn;\n    list->entries[j].ctx = list->entries[j + 1].ctx;"), "{out:?}");
    }

    #[test]
    fn scalars_and_calls_are_left() {
        let src = format!("{TYPES}void f(Cam *cam) {{\n    Vec3 at;\n    f32 y;\n    y = at.x;\n    at = h();\n    at.y += y;\n}}\n");
        assert!(run(&src).is_empty());
    }
}
