//! spill_shape_repairs.py: the shapes that let GCC 2.x spill ordinary locals the way an original function did. Complete:
//! `variants` and the seven builders it runs (the Python `except (AttributeError, IndexError, TypeError)` never fires on
//! any path, so a builder's result is never dropped).
use super::integer_repair_support::{edit, view, View, IDENT};
use super::line_scan::declaration_end;
use super::pattern_repairs::{group, re, slice, slice_from, span, Edit};
use super::wave3_m_util::{finditer, sub};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::HashMap;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const TYPE: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int)|[su](?:8|16|32|64)|f32|f64|char|short|int|float|double|long)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1);
    let t = &t[..b];
    let a = t.iter().take_while(|&&c| py_isspace(c)).count();
    &t[a..]
}

fn fm(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

fn mre(p: &str) -> crate::pyre::Regex {
    super::pattern_repairs::re_m(p)
}

/// `str.rfind('\n', 0, end)` with Python's signed `end`.
fn rfind_nl(t: &[char], end: isize) -> Option<usize> {
    let mut e = end;
    if e < 0 {
        e += t.len() as isize;
    }
    let e = e.clamp(0, t.len() as isize) as usize;
    t[..e].iter().rposition(|&c| c == '\n')
}

fn parameters(part: &View) -> Vec<Text> {
    let head = &part.clean[..part.opening];
    let open = head.iter().rposition(|&c| c == '(').map_or(-1, |p| p as isize);
    let close = head.iter().rposition(|&c| c == ')').map_or(-1, |p| p as isize);
    let n = head.len() as isize;
    let a = (open + 1).clamp(0, n) as usize;
    let b = if close < 0 { n - 1 } else { close }.clamp(0, n) as usize;
    let inner: &[char] = if a < b { &head[a..b] } else { &[] };
    let ident = re(IDENT);
    let mut names = vec![];
    for argument in inner.split(|&c| c == ',') {
        let found = ident.find_all(argument);
        if let Some(last) = found.last() {
            let w = argument[last[0].unwrap()..last[1].unwrap()].to_vec();
            if w != cs("void") {
                names.push(w);
            }
        }
    }
    names
}

fn written(text: &[char], name: &[char]) -> bool {
    let n = esc(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?&)\s*{n}\b|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
    ))
    .search(text, 0)
    .is_some()
}

fn count(text: &[char], name: &[char]) -> usize {
    re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(text).len()
}

fn fresh(part: &View, base: &[char]) -> Text {
    let mut name = base.to_vec();
    let mut n = 1;
    while re(&format!(r"\b{}\b", esc(&name))).search(&part.clean, 0).is_some() {
        n += 1;
        name = base.to_vec();
        name.extend(cs(&n.to_string()));
    }
    name
}

type Out = Vec<(String, Text)>;

fn volatile_read(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let pattern = re(&format!(r"\*\s*\(\s*volatile\s+{TYPE}\s*\*\s*\)\s*&\s*({IDENT})\b"));
    let hits = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if hits.is_empty() {
        return vec![];
    }
    let edits: Vec<Edit> = hits.iter().map(|h| (h[0].unwrap(), h[1].unwrap(), group(&part.clean, h, 1).to_vec())).collect();
    vec![("volatile_read_drop".into(), edit(source, &edits))]
}

struct Field {
    ty: Text,
    name: Text,
    array: bool,
}

struct Struct {
    start: usize,
    end: usize,
    fields: Vec<Field>,
    var: Text,
}

fn structs(part: &View) -> Vec<Struct> {
    let mut out = vec![];
    let clean = &part.clean;
    let field_pat = format!(r"((?:volatile\s+)?)({TYPE}|{IDENT}\s*\*+)\s*((?:volatile\s+)?)({IDENT})(\[[^\]]*\])?");
    for hit in re(r"(?:\bvolatile\s+)?\bstruct\s*\{").find_all(clean) {
        let (hs, he) = span(&hit, 0);
        if hs < part.opening {
            continue;
        }
        let (mut depth, mut pos) = (0i64, he - 1);
        while pos < part.end {
            if clean[pos] == '{' {
                depth += 1;
            }
            if clean[pos] == '}' {
                depth -= 1;
            }
            if depth == 0 {
                break;
            }
            pos += 1;
        }
        let rest = slice(clean, pos + 1, part.end);
        let Some(tail) = re(&format!(r"\s*(?:volatile\s+)?({IDENT})\s*;")).match_at(rest, 0) else { continue };
        let mut fields: Option<Vec<Field>> = Some(vec![]);
        for field in slice(clean, he, pos).split(|&c| c == ';') {
            let field = strip(field);
            if field.is_empty() {
                continue;
            }
            match fm(&field_pat, field) {
                None => {
                    fields = None;
                    break;
                }
                Some(d) => fields.as_mut().unwrap().push(Field {
                    ty: group(field, &d, 2).to_vec(),
                    name: group(field, &d, 4).to_vec(),
                    array: d[10].is_some(),
                }),
            }
        }
        if let Some(f) = fields.filter(|f| !f.is_empty()) {
            out.push(Struct { start: hs, end: pos + 1 + tail[1].unwrap(), fields: f, var: group(rest, &tail, 1).to_vec() });
        }
    }
    out
}

fn contains_edit(removed: &[(usize, usize)], at: usize) -> bool {
    removed.iter().any(|&(a, b)| a <= at && at < b)
}

fn unwrap_state(source: &[char], part: &View, found: &Struct) -> Out {
    let (start, end, var) = (found.start, found.end, &found.var);
    let body = slice(&part.clean, end, part.end);
    let v = esc(var);
    if re(&format!(r"(?<![\w.>])&?\s*{v}\b(?!\s*\.)")).search(body, 0).is_some() {
        return vec![];
    }
    let uses = |f: &Field| re(&format!(r"\b{v}\s*\.\s*{}\b", esc(&f.name))).search(body, 0).is_some();
    let used: Vec<&Field> = found.fields.iter().filter(|f| !f.array && uses(f)).collect();
    if used.is_empty() || found.fields.iter().any(|f| f.array && uses(f)) {
        return vec![];
    }
    let params = parameters(part);
    let (mut edits, mut declarations): (Vec<Edit>, Vec<Text>) = (vec![], vec![]);
    let mut replaced: HashMap<Text, Text> = HashMap::new();
    let mut removed: Vec<(usize, usize)> = vec![];
    for field in &used {
        let member = esc(&field.name);
        let first = re(&format!(r"\b{v}\s*\.\s*{member}\s*=\s*({IDENT})\s*;")).search(body, 0);
        let writes = re(&format!(r"\b{v}\s*\.\s*{member}\s*=(?!=)")).find_all(body).len();
        if let Some(first) = &first {
            let value = group(body, first, 1);
            if params.iter().any(|p| p == value) && writes == 1 && !written(body, value) {
                replaced.insert(field.name.clone(), value.to_vec());
                let fs = first[0].unwrap();
                let line = rfind_nl(body, fs as isize).map_or(0, |p| p + 1);
                let after = body[first[1].unwrap()..].iter().position(|&c| c == '\n').map_or(0, |p| first[1].unwrap() + p + 1);
                removed.push((end + line, end + after));
                continue;
            }
        }
        let mut base = var.clone();
        base.push('_');
        base.extend_from_slice(&field.name);
        let local = fresh(part, &base);
        replaced.insert(field.name.clone(), local.clone());
        let mut d = field.ty.clone();
        d.push(' ');
        d.extend(local);
        d.push(';');
        declarations.push(d);
    }
    for hit in re(&format!(r"\b{v}\s*\.\s*({IDENT})\b")).find_all(body) {
        let (hs, he) = span(&hit, 0);
        if let Some(r) = replaced.get(group(body, &hit, 1)) {
            if !contains_edit(&removed, end + hs) {
                edits.push((end + hs, end + he, r.clone()));
            }
        }
    }
    edits.extend(removed.iter().map(|&(a, b)| (a, b, vec![])));
    let ls = rfind_nl(source, start as isize).map_or(0, |p| p + 1);
    let rest = slice_from(source, ls);
    let n = rest.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    let mut sep = vec!['\n'];
    sep.extend_from_slice(&rest[..n]);
    let mut joined: Text = vec![];
    for (k, d) in declarations.iter().enumerate() {
        if k > 0 {
            joined.extend_from_slice(&sep);
        }
        joined.extend_from_slice(d);
    }
    edits.push((start, end, joined));
    let revised = edit(source, &edits);
    let cleaned = sub(&re(r"\n[ \t]*\n(?=[ \t]*\n)"), &['\n'], &revised, 0);
    vec![("volatile_state_unwrap".into(), cleaned)]
}

fn state_unwrap(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out = vec![];
    for found in structs(&part) {
        out.extend(unwrap_state(source, &part, &found));
    }
    out
}

fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !from.is_empty() && t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn narrow_copy(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let params = parameters(&part);
    let clean = &part.clean;
    let function = slice(clean, part.opening, part.end);
    let first_re = mre(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\s*;[ \t]*\n"));
    for first in finditer(&first_re, clean, part.opening + 1, clean.len()) {
        let (fs, fe) = span(&first, 0);
        let (tmp, src) = (group(clean, &first, 1), group(clean, &first, 2));
        if !params.iter().any(|p| p == src) || written(function, src) || !matches!(count(function, tmp), 2 | 3) {
            continue;
        }
        let t = esc(tmp);
        let Some(u) = mre(&format!(r"^([ \t]*(?:{IDENT}\s*=\s*)?)\(\s*(?:s8|u8|s16|u16|char|short)\s*\)\s*{t}\s*;")).search(slice(clean, fe, part.end), 0)
        else {
            continue;
        };
        let us = fe + u[0].unwrap();
        let Some(cast) = re(&format!(r"\(\s*(?:s8|u8|s16|u16|char|short)\s*\)\s*{t}")).search(slice_from(clean, us), 0) else { continue };
        let (a, b) = (us + cast[0].unwrap(), us + cast[1].unwrap());
        let mut revised = edit(source, &[(fs, fe, vec![]), (a, b, replace_all(slice(source, a, b), tmp, src))]);
        if let Some(d) = mre(&format!(r"^[ \t]*(?:register\s+)?{TYPE}\s+{t}\s*;[ \t]*\n")).search(&revised, 0) {
            let mut r = revised[..d[0].unwrap()].to_vec();
            r.extend_from_slice(&revised[d[1].unwrap()..]);
            revised = r;
        }
        return vec![("narrow_copy_merge".into(), revised)];
    }
    vec![]
}

fn squash(t: &[char]) -> Text {
    let s = sub(&re(r"\s+"), &[' '], t, 0);
    strip(&s).to_vec()
}

fn arm_collapse(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let pattern = mre(
        r"^([ \t]*)else\s*\n\1[ \t]*if\s*\(([^\n]*)\)\s*\n([ \t]*\{[^{}]*\}[ \t]*)\n\1[ \t]*else\s*\n([ \t]*\{[^{}]*\}[ \t]*)\n",
    );
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let c = &part.clean;
        if squash(group(c, &hit, 3)) == squash(group(c, &hit, 4)) {
            let (bs, be) = span(&hit, 4);
            let mut r: Text = group(c, &hit, 1).to_vec();
            r.extend(cs("else\n"));
            r.extend_from_slice(slice(source, bs, be));
            r.push('\n');
            return vec![("identical_arm_collapse".into(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), r)]))];
        }
    }
    vec![]
}

fn flag_test(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let function = slice(clean, part.opening, part.end);
    for m in re(&format!(r"\b(?:u8|unsigned\s+char)\s+({IDENT})\s*;")).find_all(function) {
        let flag = group(function, &m, 1);
        let f = esc(flag);
        if re(&format!(r"(?<![\w.>]){f}\s*=\s*0\s*;")).search(clean, 0).is_none() || re(&format!(r"(?<![\w.>]){f}\s*=\s*1\s*;")).search(clean, 0).is_none() {
            continue;
        }
        if re(&format!(r"(?<![\w.>]){f}\s*=(?!=)(?!\s*[01]\s*;)")).search(clean, 0).is_some() || re(&format!(r"(?&)\s*{f}\b")).search(clean, 0).is_some() {
            continue;
        }
        if let Some(hit) = re(&format!(r"\bwhile\s*\(\s*(?:!\s*{f}|{f}\s*==\s*0)\s*\)\s*;")).find_all(function).first() {
            let a = part.opening + hit[0].unwrap();
            let mut r = cs("while ((");
            r.extend_from_slice(flag);
            r.extend(cs(" & 1) == 0);"));
            return vec![("flag_exit_mask_test".into(), edit(source, &[(a, part.opening + hit[1].unwrap(), r)]))];
        }
    }
    vec![]
}

fn do_loops(part: &View) -> Vec<Caps> {
    finditer(&mre(r"^[ \t]*do[ \t]*\n[ \t]*\{"), &part.clean, part.opening, part.end)
}

fn stage(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let end = declaration_end(&part).filter(|&e| e != 0);
    let clean = &part.clean;
    for lp in do_loops(&part) {
        let (ls, le) = span(&lp, 0);
        let (mut depth, mut pos) = (0i64, le - 1);
        while pos < part.end {
            if clean[pos] == '{' {
                depth += 1;
            }
            if clean[pos] == '}' {
                depth -= 1;
            }
            if depth == 0 {
                break;
            }
            pos += 1;
        }
        if re(r"\s*while\s*\(").match_at(slice(clean, pos + 1, part.end), 0).is_none() {
            continue;
        }
        let body = slice(clean, le, pos);
        let mut by: Vec<(Text, Vec<Caps>)> = vec![];
        for m in re(r"(?<![\w.])\d+\.\d+f\b").find_all(body) {
            let t = group(body, &m, 0).to_vec();
            if t == cs("0.0f") {
                continue;
            }
            match by.iter_mut().find(|(k, _)| *k == t) {
                Some((_, v)) => v.push(m),
                None => by.push((t, vec![m])),
            }
        }
        let repeated: Vec<&(Text, Vec<Caps>)> = by.iter().filter(|(_, v)| v.len() >= 2).collect();
        let Some(end) = end else { continue };
        if repeated.len() != 1 {
            continue;
        }
        let (literal, hits) = repeated[0];
        let mut run = ls;
        loop {
            let prev = rfind_nl(clean, run as isize - 1);
            let line = strip(slice(clean, prev.map_or(0, |p| p + 1), run));
            if fm(&format!(r"{IDENT}\s*=\s*[^;{{}}]*;"), line).is_some() {
                run = prev.map_or(0, |p| p + 1);
            } else {
                break;
            }
        }
        if run == ls {
            continue;
        }
        let local = fresh(&part, &cs("repair_loop_scale"));
        let rest = slice_from(source, run);
        let n = rest.iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let mut edits: Vec<Edit> = hits.iter().map(|m| (le + m[0].unwrap(), le + m[1].unwrap(), local.clone())).collect();
        let mut ins: Text = rest[..n].to_vec();
        ins.extend_from_slice(&local);
        ins.extend(cs(" = "));
        ins.extend_from_slice(literal);
        ins.extend(cs(";\n"));
        edits.push((run, run, ins));
        let mut decl = cs("\n  f32 ");
        decl.extend_from_slice(&local);
        decl.push(';');
        edits.push((end, end, decl));
        return vec![("loop_constant_stage".into(), edit(source, &edits))];
    }
    vec![]
}

fn preloop_swap(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let line_pat = format!(r"[ \t]*({IDENT})\s*=\s*([^;{{}}]*);[ \t]*\n?");
    for lp in do_loops(&part) {
        let mut lines: Vec<(usize, usize, Text, Text)> = vec![];
        let mut run = lp[0].unwrap();
        loop {
            let prev = rfind_nl(clean, run as isize - 1);
            let line = slice(clean, prev.map_or(0, |p| p + 1), run);
            let hit = fm(&line_pat, line);
            let Some(hit) = hit else { break };
            if prev.map_or(-1, |p| p as isize) < part.opening as isize {
                break;
            }
            let p1 = prev.map_or(0, |p| p + 1);
            lines.push((p1, run, group(line, &hit, 1).to_vec(), group(line, &hit, 2).to_vec()));
            run = p1;
        }
        lines.reverse();
        for k in 0..lines.len().saturating_sub(1) {
            let ((a1, b1, w1, r1), (a2, b2, w2, r2)) = (&lines[k], &lines[k + 1]);
            let dep = |w: &Text, r: &Text| re(&format!(r"(?<![\w.>]){}\b", esc(w))).search(r, 0).is_some();
            if b1 != a2 || dep(w1, r2) || dep(w2, r1) || w1 == w2 {
                continue;
            }
            let call = re(r"[A-Za-z_]\w*\s*\(");
            if call.search(r1, 0).is_some() || call.search(r2, 0).is_some() {
                continue;
            }
            let mut r: Text = slice(source, *a2, *b2).to_vec();
            r.extend_from_slice(slice(source, *a1, *b1));
            out.push(("preloop_assignment_swap".to_string(), edit(source, &[(*a1, *b2, r)])));
        }
    }
    out
}

fn constant_stage(source: &[char], name: &[char]) -> Out {
    let mut out = stage(source, name);
    for (_, swapped) in preloop_swap(source, name) {
        out.extend(stage(&swapped, name));
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Out {
    let mut out = vec![];
    for build in [volatile_read, state_unwrap, narrow_copy, arm_collapse, flag_test, preloop_swap, constant_stage] {
        out.extend(build(source, name));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let wrap = |r: Out| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "spill_shape_repairs.variants" => Some(wrap(variants(&text(a[0]), &text(a[1])))),
        "spill_shape_repairs.volatile_read_variants" => Some(wrap(volatile_read(&text(a[0]), &text(a[1])))),
        "spill_shape_repairs.state_unwrap_variants" => Some(wrap(state_unwrap(&text(a[0]), &text(a[1])))),
        "spill_shape_repairs.narrow_copy_variants" => Some(wrap(narrow_copy(&text(a[0]), &text(a[1])))),
        "spill_shape_repairs.arm_collapse_variants" => Some(wrap(arm_collapse(&text(a[0]), &text(a[1])))),
        "spill_shape_repairs.flag_test_variants" => Some(wrap(flag_test(&text(a[0]), &text(a[1])))),
        "spill_shape_repairs.preloop_swap_variants" => Some(wrap(preloop_swap(&text(a[0]), &text(a[1])))),
        "spill_shape_repairs.constant_stage_variants" => Some(wrap(constant_stage(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
