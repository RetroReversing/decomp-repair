//! callee_narrow_return.py: a callee declared to return a word whose results are only ever kept in one narrow local.
//! A result stored straight into a struct field (`s.f = f();`, `p->f = f();`) counts too when every declaration of
//! that member name in the source is the same narrow type: a 204-instruction SN64 2.7.2 HUD placer stored one call's
//! result into a `u16` field and kept another in a `u16` local, and only the callee's narrow return removed the
//! `move` pair the word return left between `$v0` and the saved register (255 -> 0).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, rstrip, slice, span};
use super::wave5_l_util::*;

const NARROW: &str = r"(?:u16|s16|u8|s8)";

/// The one narrow type every `T member;` declaration in `source` gives `member`, or None when any is wider or they differ.
fn narrow_member(source: &[char], member: &[char]) -> Option<Text> {
    let decl = re(&format!(r"(?<![\w.])({IDENT})[ \t]+{}[ \t]*(?:;|\[|:)", esc(member)));
    let narrow = re(&format!(r"^{NARROW}$"));
    let mut kind: Option<Text> = None;
    for m in decl.find_all(source) {
        let t = group(source, &m, 1).to_vec();
        narrow.search(&t, 0)?;
        match &kind {
            Some(k) if *k != t => return None,
            _ => kind = Some(t),
        }
    }
    kind
}

fn narrow_local(body: &[char], var: &[char]) -> Option<Text> {
    let m = re(&format!(r"(?<![\w.])({NARROW})[ \t]+{}[ \t]*(?:;|=|,)", esc(var))).search(body, 0)?;
    Some(group(body, &m, 1).to_vec())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let proto = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?(s32|u32|int|unsigned(?:[ \t]+int)?)[ \t]+({IDENT})[ \t]*\(([^;{{}}]*)\)[ \t]*;"
    ));
    let assign_re = re(&format!(r"(?:^|[;{{}}\s])({IDENT})\s*=\s*$"));
    let field_re = re(&format!(r"(?:^|[;{{}}\s]){IDENT}(?:\s*(?:\.|->)\s*{IDENT})*\s*(?:\.|->)\s*({IDENT})\s*=\s*$"));
    let mut out = vec![];
    for p in proto.find_all(&clean[..part.opening]) {
        let f = group(clean, &p, 2);
        if f == name {
            continue;
        }
        let mut kinds: Vec<Text> = vec![];
        let mut ok = true;
        let call_re = re(&format!(r"(?<![\w.>]){}\s*(\()?", esc(f)));
        for call in call_re.find_all(body) {
            if call[2].is_none() {
                ok = false;
                break;
            }
            let before = rstrip(slice(body, 0, call[0].unwrap()));
            if matches!(before.last(), Some(';' | '{' | '}')) {
                continue;
            }
            let kind = match field_re.search(before, 0) {
                Some(a) => narrow_member(clean, group(before, &a, 1)),
                None => assign_re.search(before, 0).and_then(|a| narrow_local(body, group(before, &a, 1))),
            };
            let Some(kind) = kind else {
                ok = false;
                break;
            };
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        if ok && kinds.len() == 1 {
            let ts = span(&p, 1);
            out.push(("callee_narrow_return".to_string(), edit(source, &[(ts.0, ts.1, kinds.pop().unwrap())])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_narrow_return.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::cs;
    fn to_string(t: &[char]) -> String { t.iter().collect() }

    #[test]
    fn field_store_and_narrow_local_narrow_the_return() {
        let src = cs("typedef struct { u16 slot; u8 idx; } S;\nextern S g;\ns32 get(u8);\nvoid f(void) {\n    u16 v;\n    g.slot = get(g.idx);\n    v = get(g.idx);\n    use(v);\n}\n");
        let res = variants(&src, &cs("f"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("u16 get(u8);")));
    }

    #[test]
    fn wide_or_conflicting_field_is_left_alone() {
        let src = cs("typedef struct { s32 slot; } S;\nextern S g;\ns32 get(u8);\nvoid f(void) {\n    g.slot = get(1);\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
        let src = cs("typedef struct { u16 slot; } S;\ntypedef struct { s16 slot; } T;\nextern S g;\ns32 get(u8);\nvoid f(void) {\n    g.slot = get(1);\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
