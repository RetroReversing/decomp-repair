//! search_loop_field_reload.py: a table search written the way the compiler's loop passes reload it (a counted `for`
//! that re-reads the table field). Complete.
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, lstrip, py_int, re, slice, span, Edit};
use super::wave3_m_util::strip;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "record_search_for_loop";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// A pattern written with `ID` standing for the identifier pattern.
fn rid(p: &str) -> Regex {
    re(&p.replace("ID", IDENT))
}

fn guard_re() -> Regex {
    rid(r"if\s*\(\s*([^;{}]+?)\s*!=\s*0\s*\)\s*\{\s*(ID)\s*=\s*0\s*;\s*for\s*\(\s*;\s*;\s*\)\s*\{")
}
fn record_re() -> Regex {
    rid(r"(ID)\s*=\s*\(\s*(ID)\s*\*\s*\)\s*\(\s*\(\s*(ID)\s*\*\s*(\d+)\s*\)\s*\+\s*(ID)\s*\)\s*;")
}
fn pointer_re() -> Regex {
    rid(concat!(
        r"(ID)\s*=\s*\(\s*(?:u8|unsigned\s+char)\s*\*\s*\)\s*\(\s*(?:",
        r"\(\s*\*\s*\(\s*\(\s*(?:u8|unsigned\s+char)\s*\*\s*volatile\s*\*\s*\)\s*\(\s*&\s*(ID)\s*->\s*(ID)\s*\)\s*\)\s*\)",
        r"|(ID)\s*->\s*(ID))\s*\+\s*\(\s*(ID)\s*\*\s*(\d+)\s*\)\s*\)\s*;"
    ))
}
fn test_re() -> Regex {
    rid(concat!(
        r"if\s*\(\s*(ID)\s*\[\s*0\s*\]\s*==\s*(ID)\s*\)\s*\{([^{}]*)\}\s*else\s*if\s*\(\s*(ID)\s*<\s*(ID)\s*->\s*(ID)\s*\)\s*\{\s*continue\s*;\s*\}\s*break\s*;\Z"
    ))
}
fn arms_re() -> Regex {
    re(r"if\s*\([^{}]*\)\s*\{([^{}]*)\}\s*else\s*\{([^{}]*)\}")
}

/// `_norm`: whitespace runs collapsed to one space, stripped.
fn norm(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut in_space = false;
    for c in t {
        if py_isspace(*c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(*c);
            in_space = false;
        }
    }
    strip(&out).to_vec()
}

struct Loop {
    end: usize,
    k: Text,
    ty: Text,
    idx: Text,
    base: Text,
    field: Text,
    count: Text,
    step: String,
    p: Text,
    cmp: Text,
    act: Text,
}

fn opt_group(t: &[char], m: &[Option<usize>], k: usize) -> Option<Text> {
    m[2 * k].map(|a| t[a..m[2 * k + 1].unwrap()].to_vec())
}

fn search_loop(clean: &[char], hit: &[Option<usize>]) -> Option<Loop> {
    let body_open = hit[1].unwrap() - 1;
    let body_end = close(clean, body_open, '{', '}').filter(|e| *e != 0)?;
    let guard_end = re(r"\s*\}").match_at(slice(clean, body_end, clean.len()), 0)?;
    let body = slice(clean, body_open + 1, body_end - 1);
    let k = group(clean, hit, 2).to_vec();
    let ks = st(&escape(&k));
    let step_re = re(&format!(r"\s*{ks}\s*\+\+\s*;"));
    let body_l = lstrip(body);
    let (triple, rest): (Text, Text);
    let arms = arms_re().match_at(body_l, 0);
    match arms.filter(|a| norm(group(body_l, a, 1)) == norm(group(body_l, a, 2))) {
        Some(a) => {
            rest = body_l[a[1].unwrap()..].to_vec();
            triple = group(body_l, &a, 1).to_vec();
        }
        None => {
            let record_at = record_re().search(body, 0);
            let pointer_at = match &record_at {
                Some(r) => pointer_re().search(body, r[1].unwrap()),
                None => None,
            }?;
            let record_at = record_at.unwrap();
            let step_at = step_re.match_at(body, pointer_at[1].unwrap())?;
            if !strip(&body[..record_at[0].unwrap()]).is_empty() {
                return None;
            }
            triple = body[..step_at[1].unwrap()].to_vec();
            rest = body[step_at[1].unwrap()..].to_vec();
        }
    }
    let record = record_re().search(&triple, 0)?;
    let pointer = pointer_re().search(&triple, record[1].unwrap())?;
    re(&format!(r"\s*{ks}\s*\+\+\s*;\s*\Z")).match_at(&triple[pointer[1].unwrap()..], 0)?;
    let kt = group(&triple, &record, 5 - 4).to_vec();
    let field = opt_group(&triple, &pointer, 3).or_else(|| opt_group(&triple, &pointer, 5)).unwrap();
    let pkt = opt_group(&triple, &pointer, 2).or_else(|| opt_group(&triple, &pointer, 4)).unwrap();
    if pkt != kt || group(&triple, &pointer, 6) != k.as_slice() {
        return None;
    }
    let rest_s = strip(&rest);
    let test = test_re().match_at(rest_s, 0)?;
    let p = group(&triple, &pointer, 1).to_vec();
    if group(rest_s, &test, 1) != p.as_slice() || group(rest_s, &test, 5) != kt.as_slice() || group(rest_s, &test, 4) != k.as_slice() {
        return None;
    }
    let act = group(rest_s, &test, 3).to_vec();
    if re(r"\b(?:break|continue|goto|return|case)\b").search(&act, 0).is_some() {
        return None;
    }
    let step = py_int(group(&triple, &pointer, 7), 10)?;
    Some(Loop {
        end: body_end + guard_end[1].unwrap(),
        k,
        ty: group(&triple, &record, 2).to_vec(),
        idx: group(&triple, &record, 3).to_vec(),
        base: group(&triple, &record, 5).to_vec(),
        field,
        count: group(rest_s, &test, 6).to_vec(),
        step: step.to_string(),
        p,
        cmp: group(rest_s, &test, 2).to_vec(),
        act,
    })
}

fn rewrite_action(l: &Loop, record: &[char]) -> Text {
    let rx = re(&format!(r"\b{}\s*\[\s*(\d+)\s*\]", st(&escape(&l.p))));
    let mut out: Text = vec![];
    let mut last = 0;
    for m in rx.find_all(&l.act) {
        out.extend(&l.act[last..m[0].unwrap()]);
        let n = group(&l.act, &m, 1);
        let mut index = cs(&format!("{} * {}", st(&l.k), l.step));
        if n != ['0'] {
            index.extend(cs(" + "));
            index.extend(n);
        }
        out.extend(record);
        out.push('.');
        out.extend(&l.field);
        out.push('[');
        out.extend(index);
        out.push(']');
        last = m[1].unwrap();
    }
    out.extend(&l.act[last..]);
    strip(&out).to_vec()
}

/// `(start, end, expr without spaces)` of `name = base->field;` when it is the only assignment of `name`.
fn field_local(part: &View, name: &[char]) -> Option<(usize, usize, Text)> {
    let text = slice(&part.clean, part.opening, part.end);
    let ns = st(&escape(name));
    let found = rid(&format!(r"(?<![\w.>])({ns})\s*=\s*(ID\s*->\s*ID)\s*;")).find_all(text);
    if found.len() != 1 || re(&format!(r"(?<![\w.>]){ns}\s*=(?!=)")).find_all(text).len() != 1 {
        return None;
    }
    let f = &found[0];
    let expr = group(text, f, 2);
    let base_m = re(IDENT).match_at(expr, 0).unwrap();
    let base = expr[..base_m[1].unwrap()].to_vec();
    let later = re(&format!(r"(?<![\w.>]){}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)", st(&escape(&base)))).search(&text[f[1].unwrap()..], 0);
    if later.is_some() || base == name {
        return None;
    }
    let compact: Text = expr.iter().filter(|c| !py_isspace(**c)).copied().collect();
    Some((f[0].unwrap() + part.opening, f[1].unwrap() + part.opening, compact))
}

fn narrow_source(part: &View, name: &[char]) -> Option<Text> {
    let text = slice(&part.clean, part.opening, part.end);
    let ns = st(&escape(name));
    let found = rid(&format!(r"(?<![\w.>]){ns}\s*=\s*(ID)\s*;")).find_all(text);
    if found.len() != 1 || re(&format!(r"(?<![\w.>]){ns}\s*=(?!=)")).find_all(text).len() != 1 {
        return None;
    }
    let source = group(text, &found[0], 1).to_vec();
    re(&format!(r"(?:\bu8|unsigned\s+char)\s+{}\s*;", st(&escape(&source)))).search(text, 0)?;
    Some(source)
}

fn dead_arm_assignments(part: &View, keep_before: usize, keep_after: usize) -> Vec<(usize, usize)> {
    let text = &part.clean;
    let mut spans = vec![];
    let assign_re = rid(r"(ID) = [^;=]+;\Z");
    for arms in finditer(&arms_re(), text, part.opening, part.end) {
        let (s, e) = (arms[0].unwrap(), arms[1].unwrap());
        if !(keep_before <= s && s < keep_after) {
            continue;
        }
        let one = norm(group(text, &arms, 1));
        let Some(assign) = assign_re.match_at(&one, 0) else { continue };
        if norm(group(text, &arms, 2)) != one {
            continue;
        }
        let v = st(&escape(group(&one, &assign, 1)));
        let mut outside = text[part.opening..s].to_vec();
        outside.extend(&text[e..part.end]);
        let uses = re(&format!(r"(?<![\w.>]){v}\b")).find_all(&outside).len();
        if uses <= 1 && (uses == 0 || re(&format!(r"\b{v}\s*;")).search(&outside, 0).is_some()) {
            spans.push((s, e));
        }
    }
    spans
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if re(r"\b(?:asm|__asm__|goto)\b").search(slice(clean, part.opening, part.end), 0).is_some() {
        return vec![];
    }
    let mut out = vec![];
    for hit in finditer(&guard_re(), clean, part.opening, part.end) {
        let Some(l) = search_loop(clean, &hit) else { continue };
        let guards = re(&format!(r"if\s*\(\s*{}\s*!=\s*0\s*\)\s*\{{", st(&escape(&l.base)))).find_all(&clean[..hit[0].unwrap()]);
        let guard_open = guards.last().filter(|g| g[0].unwrap() > part.opening);
        let outer_start = guard_open.map_or(hit[0].unwrap(), |g| g[1].unwrap());
        for (inline, narrow) in [(false, false), (true, true), (true, false), (false, true)] {
            let mut base = l.base.clone();
            let mut compare = l.cmp.clone();
            let mut edits: Vec<Edit> = vec![];
            if inline {
                let Some(local) = field_local(&part, &base) else { continue };
                let Some(g) = guard_open else { continue };
                base = local.2.clone();
                edits.push((local.0, local.1, vec![]));
                let mut r = cs("if (");
                r.extend(&base);
                r.extend(cs(" != 0) "));
                edits.push((g[0].unwrap(), g[1].unwrap() - 1, r));
            }
            if narrow {
                let Some(byte) = narrow_source(&part, &compare) else { continue };
                compare = byte;
            }
            let record = cs(&format!("(({} *) {})[{}]", st(&l.ty), st(&base), st(&l.idx)));
            let rec = st(&record);
            let action = st(&rewrite_action(&l, &record));
            let (k, step, field) = (st(&l.k), &l.step, st(&l.field));
            let body = format!(
                "for ({k} = 0; {k} < {rec}.{}; {k}++) {{\n    if ({rec}.{field}[{k} * {step}] == {}) {{ {action} break; }}\n}}",
                st(&l.count),
                st(&compare)
            );
            edits.push((hit[0].unwrap(), l.end, cs(&body)));
            if inline && narrow {
                for (a, b) in dead_arm_assignments(&part, outer_start, hit[0].unwrap()) {
                    edits.push((a, b, vec![]));
                }
            }
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    let _ = span;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "search_loop_field_reload.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
