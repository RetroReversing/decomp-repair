//! const_read_repairs.py: read-only pointers written `const`, so the compiler may move their loads into the prologue.
//! Complete for every argument. The typed kernel's `close_every` and the Python loop give one answer.
//!
//! A parameter whose member's address goes into a pointer local (`p = &emitter->points[i];`) counts as written, so alone
//! it stays as it is. One more child takes such parameters together with those locals: every pointer parameter that is
//! only read through once the locals' assignments are set aside, and the locals themselves (`const Point *p;`), when
//! nothing writes through them either. KMC GCC 2.7.2 -O2 -g marks a load through a const pointee unchanging and sched2
//! lifts it above the prologue's register saves; on a 393-instruction N64 spray spawner the one parameter the family
//! could const alone scored worse (3705 -> 3810) and the parameters with the locals better (-> 1465).
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice, slice_from};
use super::wave3_m_util::find_ch;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "const_read";

fn txt(t: &[char]) -> String { t.iter().collect() }

const SAVE_P: &str = r"^(?:\s*/\*.*?\*/)?\s*(?:sw|sd|swc1|sdc1)\s+\$\w+\s*,\s*-?(?:0x[0-9a-fA-F]+|\d+)\(\$sp\)";
const LOAD_P: &str = r"^(?:\s*/\*.*?\*/)?\s*(?:lw|ld|lh|lhu|lb|lbu|lwc1|ldc1)\s+\$\w+\s*,\s*-?(?:0x[0-9a-fA-F]+|\d+)\(\$a[0-3]\)";
const FIELD_P: &str = r"M2C_FIELD\(\s*(\w+)\s*,\s*((?!const\b)[\w ]+?\*)\s*,";
const PARAM_P: &str = r"^\s*((?!const\b)[A-Za-z_][\w ]*?)\s*\*\s*(\w+)\s*$";

/// `early_load(asm)`: the target loads through an argument register before its last register save.
pub fn early_load(asm: &[char]) -> bool {
    let stop = re_m(r"^(?:\s*/\*.*?\*/)?\s*(?:jal|jalr|jr|j|b\w*)\s").search(asm, 0);
    let asm = match stop { Some(s) => &asm[..s[0].unwrap()], None => asm };
    let saves: Vec<usize> = re_m(SAVE_P).find_all(asm).iter().map(|m| m[0].unwrap()).collect();
    let Some(&last) = saves.last() else { return false };
    re_m(LOAD_P).find_all(asm).iter().any(|m| m[0].unwrap() < last)
}

/// `_written(body, var)`.
pub fn written(body: &[char], var: &[char]) -> bool {
    let v = txt(&escape(var));
    let s = |p: String| re(&p).search(body, 0).is_some();
    if s(format!(r"M2C_FIELD\(\s*{v}\s*,[^;]*?\)\s*(?:[-+*/|&^]|<<|>>)?=(?!=)")) { return true; }
    if s(format!(r"(?:\*\s*\(?\s*{v}\b[^;=]*|\b{v}\s*\[[^\]]*\]\s*)(?:[-+*/|&^]|<<|>>)?=(?!=)")) { return true; }
    let chain = r"(?:\s*->\s*\w+|\s*\.\s*\w+|\s*\[[^\]]*\])+";
    if s(format!(r"(?<![\w.>]){v}{chain}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)")) { return true; }
    if s(format!(r"(?:\+\+|--)\s*{v}{chain}|(?<![\w.>]){v}{chain}\s*(?:\+\+|--)")) || s(format!(r"(?&)\s*\(?\s*{v}\b")) { return true; }
    if s(format!(r"(?:\+\+|--)\s*{v}\b|\b{v}\s*(?:\+\+|--)|\b{v}\s*[-+]?=(?!=)")) { return true; }
    let calls = super::csource::sub(&re(r"M2C_FIELD\("), body, &cs("("));
    re(&format!(r"\w\s*\([^;()]*?(?<![\w.]){v}(?![\w\[])\s*[,)]")).search(&calls, 0).is_some()
}

/// The body with the pointer locals that only hold a member's address of a pointer parameter written `const`, and the
/// parameters that are read-only once those locals' assignments are set aside; `None` when there is no such local.
fn with_locals(body: &[char], pointers: &[Text]) -> Option<(Text, Vec<Text>)> {
    let clean = blank(body);
    let declared = re_m(r"^[ \t]*((?!const\b|return\b|goto\b)[A-Za-z_][\w ]*?)[ \t]*\*[ \t]*(\w+)[ \t]*;");
    // each candidate: its name, where its declaration's type starts, the parameters it reads, its assignments
    let mut locals: Vec<(Text, usize, Vec<Text>, Vec<(usize, usize)>)> = vec![];
    for hit in declared.find_all(&clean) {
        let local = group(&clean, &hit, 2).to_vec();
        let v = txt(&escape(&local));
        let set = re_m(&format!(r"^[ \t]*{v}[ \t]*=[ \t]*&[ \t]*(\w+)[ \t]*(?:->|\[)[^;{{}}]*;"));
        let (mut from, mut spans) = (vec![], vec![]);
        for m in set.find_all(&clean) {
            from.push(group(&clean, &m, 1).to_vec());
            spans.push((m[0].unwrap(), m[1].unwrap()));
        }
        if !spans.is_empty() && from.iter().all(|f| pointers.contains(f)) {
            locals.push((local, hit[2].unwrap(), from, spans));
        }
    }
    loop {
        if locals.is_empty() {
            return None;
        }
        let mut aside = clean.clone();
        for (_, _, _, spans) in &locals {
            for &(a, b) in spans {
                aside[a..b].iter_mut().filter(|c| **c != '\n').for_each(|c| *c = ' ');
            }
        }
        let fine: Vec<Text> = pointers.iter().filter(|p| !written(&aside, p)).cloned().collect();
        let before = locals.len();
        locals.retain(|(local, _, from, _)| !written(&aside, local) && from.iter().all(|f| fine.contains(f)));
        if locals.len() == before {
            let mut at: Vec<usize> = locals.iter().map(|l| l.1).collect();
            at.sort();
            let mut out = body.to_vec();
            for &i in at.iter().rev() {
                out.splice(i..i, cs("const "));
            }
            return Some((out, fine));
        }
    }
}

/// `_reads(body)`: M2C_FIELD reads made const (those that are not the target of an assignment).
fn reads(body: &[char]) -> Text {
    let assign = re(r"\s*(?:[-+*/|&^]|<<|>>)?=(?!=)");
    let (mut out, mut last, mut any): (Text, usize, bool) = (vec![], 0, false);
    for m in re(FIELD_P).find_all(body) {
        let (mut depth, mut i) = (0i64, m[0].unwrap() + "M2C_FIELD".len());
        while i < body.len() {
            depth += (body[i] == '(') as i64;
            depth -= (body[i] == ')') as i64;
            if depth == 0 { break; }
            i += 1;
        }
        if assign.match_at(slice_from(body, i + 1), 0).is_some() { continue; }
        any = true;
        let (s2, e2) = (m[4].unwrap(), m[5].unwrap());
        out.extend_from_slice(&body[last..s2]);
        out.extend(cs("const "));
        out.extend_from_slice(&body[s2..e2]);
        last = e2;
    }
    if any { out.extend_from_slice(&body[last..]); out } else { body.to_vec() }
}

/// `variants(source, name, asm='')`: the const-qualified proposals as texts (the family is always `const_read`).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let (Some(paren), Some(opening)) = (find_ch(&clean, '(', span.0, span.1), find_ch(&clean, '{', span.0, span.1)) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let Some(shut) = close(&clean, paren, '(', ')') else { return vec![] };
    if shut > opening { return vec![]; }
    let shut = shut - 1;
    let (params, body) = (slice(source, paren + 1, shut), slice(source, opening, end));
    let pieces: Vec<&[char]> = params.split(|&c| c == ',').collect();
    let mut made: Vec<Text> = pieces.iter().map(|p| p.to_vec()).collect();
    let pre = re(PARAM_P);
    for (k, piece) in pieces.iter().enumerate() {
        if let Some(hit) = pre.match_at(piece, 0) {
            if !written(body, group(piece, &hit, 2)) {
                let at = hit[2].unwrap();
                let mut t = piece[..at].to_vec();
                t.extend(cs("const "));
                t.extend_from_slice(&piece[at..]);
                made[k] = t;
            }
        }
    }
    let same = made.iter().zip(&pieces).all(|(a, b)| a.as_slice() == *b);
    let new_params: Option<Text> = if same { None } else { Some(made.join(&',')) };
    let rb = reads(body);
    let new_body = if rb.as_slice() != body { Some(rb) } else { None };
    let build = |p: &Option<Text>, b: &Option<Text>| -> Text {
        let mut t = source[..paren + 1].to_vec();
        t.extend_from_slice(p.as_deref().unwrap_or(params));
        t.extend_from_slice(&source[shut..opening]);
        t.extend_from_slice(b.as_deref().unwrap_or(body));
        t.extend_from_slice(&source[end..]);
        t
    };
    let mut found: Vec<Text> = vec![];
    for (p, b) in [(&new_params, &new_body), (&None, &new_body), (&new_params, &None)] {
        if p.is_none() && b.is_none() { continue; }
        let text = build(p, b);
        if text.as_slice() != source && !found.contains(&text) { found.push(text); }
    }
    // the parameters and the pointer locals that hold their members' addresses, together
    let pointers: Vec<Text> = pieces.iter().filter_map(|piece| pre.match_at(piece, 0).map(|hit| group(piece, &hit, 2).to_vec())).collect();
    if let Some((locals_body, fine)) = with_locals(body, &pointers) {
        let together: Vec<Text> = pieces
            .iter()
            .map(|piece| match pre.match_at(piece, 0) {
                Some(hit) if fine.iter().any(|f| f.as_slice() == group(piece, &hit, 2)) => {
                    let at = hit[2].unwrap();
                    let mut t = piece[..at].to_vec();
                    t.extend(cs("const "));
                    t.extend_from_slice(&piece[at..]);
                    t
                }
                _ => piece.to_vec(),
            })
            .collect();
        let text = build(&Some(together.join(&',')), &Some(reads(&locals_body)));
        if text.as_slice() != source && !found.contains(&text) { found.push(text); }
    }
    let _ = rstrip;
    found.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "const_read_repairs.early_load" => Some(b(early_load(&text(a[0])))),
        "const_read_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| txt(&t)).collect()
    }

    #[test]
    fn consts_the_parameters_with_the_locals_that_hold_their_member_addresses() {
        let out = run("void f(Emitter *e, Craft *c, Vec2f *at, u32 i) {\n    Vec2f *prev;\n    Point *p;\n    f32 x;\n\n    prev = &e->hist[i];\n    p = &e->points[i];\n    x = c->m[0] * p->dir.x + at->x - prev->x;\n    g(at);\n    h(x);\n}\n");
        // alone, only the parameter with no address taken
        assert!(out[0].contains("void f(Emitter *e, const Craft *c, Vec2f *at, u32 i) {\n    Vec2f *prev;"), "{out:?}");
        let last = out.last().unwrap();
        assert!(last.contains("void f(const Emitter *e, const Craft *c, Vec2f *at, u32 i) {\n    const Vec2f *prev;\n    const Point *p;\n    f32 x;"), "{out:?}");
        assert_eq!(out.len(), 2, "{out:?}");
    }

    #[test]
    fn leaves_a_local_that_is_written_through_or_set_otherwise() {
        let head = "void f(Emitter *e, u32 i) {\n    Point *p;\n\n    p = &e->points[i];\n";
        for rest in ["    p->x = 1;\n}\n", "    g(p);\n}\n", "    h(p->x);\n    p = q;\n}\n", "    p++;\n}\n"] {
            assert!(run(&format!("{head}{rest}")).is_empty(), "{rest}");
        }
        assert_eq!(run(&format!("{head}    h(p->x);\n}}\n")).len(), 1);
    }
}
