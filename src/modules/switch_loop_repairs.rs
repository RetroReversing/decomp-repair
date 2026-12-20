//! switch_loop_repairs.py: typed source hypotheses for switch arms, counted record loops and byte counters.
//! Public: [`variants`]`(source, name, header, include_exact_only)`; the Python generators are collected into lists in the order
//! they yield. `combine` (which replays two children through `difflib.SequenceMatcher`) stays in Python and is not exposed here.
//! `None` (`ni`) only where the Python raises (a model access that indexes a missing size, an `int` beyond `i128`, a comma-declared
//! scalar whose declaration span is read).
use super::pattern_repairs::blank_tail;
use super::call_lifetime_repairs::block_path;
use super::csource::{blank, sub};
use super::indexed_record_support::{Records, Value, IDENT, INDEX};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, refs, Decl, View};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Out = Vec<(String, Text)>;
type R<T> = Option<T>;

const CASE: &str = "signed_byte_carrier";
const LOOP: &str = "halfword_loop_snapshot";
const INDEX_F: &str = "record_index_snapshot";
const STORES: &str = "record_flag_store_order";
const COUNTER: &str = "narrow_counter_carrier";
const EXACT: &str = "explicit_volatile_counter_store";
const INDENT: &str = r"[ \t]*";
const LABEL: &str = r"(?:case\b[^:\n]*|default)\s*:";
const UNSAFE: &str = r"\b(?:goto|continue|break|return|switch|for|while|do|if|else)\b|[{}]";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn has_m(p: &str, t: &[char]) -> bool {
    re_m(p).search(t, 0).is_some()
}
fn access_re() -> String {
    let index = INDEX.replace("@I", IDENT);
    format!(r"{IDENT}(?:(?:->|\.){IDENT}|\[\s*{index}\s*\])*")
}
fn mips_scalar(spelling: &[char], context: &[char]) -> Option<(u32, bool)> {
    scalar(spelling, context, Some(&cs("mips")), &[])
}
fn is_word(s: Option<(u32, bool)>) -> bool {
    s == Some((32, false))
}
/// `text.rstrip()[-1:] not in chars`: an empty tail is a substring of anything, so it is never "not in".
fn tail_not_in(text: &[char], chars: &str) -> bool {
    match rstrip(text).last() {
        None => false,
        Some(c) => !chars.contains(*c),
    }
}
fn tail_is(text: &[char], c: char) -> bool {
    rstrip(text).last() == Some(&c)
}
fn root_local(part: &View, position: usize) -> bool {
    block_path(part, position) == vec![part.opening]
}
fn block_entry(t: &[char]) -> bool {
    has_m(&format!(r"^\s*{IDENT}\s*:"), t) || has(r"\b(?:case|default|goto)\b", t)
}
fn words(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}
fn line_insertion(source: &[char], position: usize, declaration: &str) -> Edit {
    let before = slice(source, 0, position);
    let m = blank_tail(before);
    let indent = st(&before[m[0].unwrap()..]);
    (position, position, cs(&format!("{declaration}\n{indent}")))
}
fn fresh(context: &[char], stem: &str) -> String {
    let names = words(context);
    (0..=names.len())
        .map(|n| if n == 0 { stem.to_string() } else { format!("{stem}{n}") })
        .find(|c| !names.contains(&cs(c)))
        .unwrap()
}
fn dim_big(s: &str, limit: i128) -> bool {
    s.parse::<i128>().map_or(true, |v| v >= limit)
}

type Macros = Vec<(Text, Vec<(BTreeSet<Text>, Text)>)>;

fn macros_of(context: &[char]) -> Macros {
    let b = blank(context);
    let joined = sub(&re(r"\\\r?\n"), &b, &cs(" "));
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\([^\n)]*\))?[ \t]*([^\n]*)"));
    let mut items: Macros = vec![];
    for hit in define.find_all(&joined) {
        let name = group(&joined, &hit, 1).to_vec();
        let params = match (hit[4], hit[5]) {
            (Some(a), Some(b)) => words(&joined[a..b]),
            _ => BTreeSet::new(),
        };
        let body = group(&joined, &hit, 3).to_vec();
        match items.iter_mut().find(|(k, _)| *k == name) {
            Some(e) => e.1.push((params, body)),
            None => items.push((name, vec![(params, body)])),
        }
    }
    items
}
fn macro_get<'a>(m: &'a Macros, name: &[char]) -> Option<&'a Vec<(BTreeSet<Text>, Text)>> {
    m.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn macro_safe(text: &[char], macros: &Macros, locals: &BTreeSet<Text>) -> bool {
    for name in words(text) {
        let Some(versions) = macro_get(macros, &name) else { continue };
        if versions.len() != 1 {
            return false;
        }
        let (params, body) = &versions[0];
        let mentions: BTreeSet<Text> = words(body).difference(params).cloned().collect();
        let hit = mentions.iter().any(|w| locals.contains(w) || macro_get(macros, w).is_some());
        if hit || has(r"[;#{}=&]|\+\+|--", body) {
            return false;
        }
    }
    true
}

fn hidden_local(text: &[char], macros: &Macros, locals: &BTreeSet<Text>) -> bool {
    words(text).iter().any(|name| {
        macro_get(macros, name).map_or(false, |versions| {
            versions.iter().any(|(params, body)| words(body).difference(params).any(|w| locals.contains(w)))
        })
    })
}

fn word_result(expr: &[char], model: &Records, context: &[char], macros: &Macros) -> R<bool> {
    let mut expr = expr.to_vec();
    if let Some(call) = re(&format!(r"^({IDENT})\s*\(")).search(&expr, 0).filter(|m| m[0] == Some(0)) {
        let callee = group(&expr, &call, 1).to_vec();
        let Some(v) = macro_get(macros, &callee) else { return Some(false) };
        if v.len() != 1 || close_paren(&expr, call[1].unwrap() - 1) != Some(expr.len()) {
            return Some(false);
        }
        expr = strip(&v[0].1).to_vec();
    }
    while expr.first() == Some(&'(') && close_paren(&expr, 0) == Some(expr.len()) {
        expr = strip(&expr[1..expr.len() - 1]).to_vec();
    }
    if let Some(cast) = re(r"^\(([^()]*)\)\s*\(").search(&expr, 0).filter(|m| m[0] == Some(0)) {
        if close_paren(&expr, cast[1].unwrap() - 1) == Some(expr.len()) {
            return Some(is_word(mips_scalar(group(&expr, &cast, 1), context)));
        }
    }
    let field = model.access(&expr).ok()?;
    Some(match field {
        Some(f) => !f.pointer && f.dims.is_empty() && is_word(mips_scalar(&cs(&f.typ), context)),
        None => false,
    })
}

type Decls = Vec<(Text, Decl)>;
fn decl_get<'a>(d: &'a Decls, name: &[char]) -> Option<&'a Decl> {
    d.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}
fn root<'a>(m: &'a Records, k: &[char]) -> Option<&'a Value> {
    let k = st(k);
    m.roots.iter().find(|(n, _)| *n == k).map(|(_, v)| v)
}
fn array_pattern(array: &[char]) -> String {
    format!(r"\b(?:char|s8|u8)\s+{}\s*\[\s*(\d+)\s*\]\s*;", st(&escape(array)))
}

fn case_arm(model: &Records, context: &[char], declarations: &Decls) -> R<Out> {
    let p = model.part.as_ref().unwrap();
    let pattern = re_m(&format!(
        r"^({INDENT})({IDENT})\s*=\s*\(\s*(s8|signed\s+char)\s*\)({IDENT})\[\s*(\d+)\s*\]\s*-\s*('[^'\n]'|[0-9]+)\s*;\n\1({IDENT})\s*=\s*\(\s*\3\s*\)\4\[\s*(\d+)\s*\]\s*-\s*('[^'\n]'|[0-9]+)\s*;"
    ));
    let mut out: Out = vec![];
    for hit in finditer(&pattern, &p.source, p.opening + 1, p.end) {
        let g = |k: usize| group(&p.source, &hit, k).to_vec();
        let (indent, first, kind, array, i, a, second, j, b) = (g(1), g(2), g(3), g(4), g(5), g(6), g(7), g(8), g(9));
        let Some(value) = root(model, &array) else { continue };
        let (is, js) = (st(&i), st(&j));
        let (hs, he) = span(&hit, 0);
        let imax = match (is.parse::<i128>(), js.parse::<i128>()) {
            (Ok(x), Ok(y)) => Some(x.max(y)),
            _ => None,
        };
        if value.volatile || value.dims.is_empty() || imax.map_or(true, |m| value.dims[0] <= m) || i == j || first == second {
            continue;
        }
        if decl_get(declarations, &first).is_none() || decl_get(declarations, &second).is_none() {
            continue;
        }
        let ap = array_pattern(&array);
        if !has(&ap, p.body())
            || [&first, &second].iter().any(|n| !root_local(p, decl_get(declarations, n).unwrap().start))
            || !strip(slice(&p.clean, hs, he)).starts_with(&first)
            || mips_scalar(&kind, context) != Some((8, true))
        {
            continue;
        }
        let prefix = slice(&p.clean, p.opening, hs);
        let labels = re_m(&format!(r"^\s*{LABEL}")).find_all(prefix);
        let Some(lastl) = labels.last() else { continue };
        if tail_not_in(prefix, ":;") || !has(r"\bswitch\s*\(", slice(prefix, 0, lastl[0].unwrap())) {
            continue;
        }
        if has(r"[{}:]", slice(prefix, lastl[1].unwrap(), prefix.len())) {
            continue;
        }
        let decls: Vec<&Decl> = declarations.iter().map(|(_, d)| d).filter(|d| root_local(p, d.start)).collect();
        let Some(array_decl) = re(&ap).search(&p.clean, 0) else { continue };
        if !root_local(p, array_decl[0].unwrap()) {
            continue;
        }
        let anchor = decls.iter().map(|d| d.start).min().unwrap_or(array_decl[1].unwrap());
        let temp = fresh(context, "raw");
        let (ind, k, ar) = (st(&indent), st(&kind), st(&array));
        let replacement = format!(
            "{ind}{temp} = {ar}[{is}];\n{ind}{} = {temp} - {};\n{ind}{temp} = {ar}[{js}];\n{ind}{} = {temp} - {};",
            st(&first),
            st(&a),
            st(&second),
            st(&b)
        );
        out.push((CASE.to_string(), edit(&p.source, &[line_insertion(&p.source, anchor, &format!("{k} {temp};")), (hs, he, cs(&replacement))])));
    }
    Some(out)
}

struct LoopSite {
    loop_span: (usize, usize),
    bound: Text,
    start: usize,
    stop: usize,
    indent: Text,
    first: Text,
    second: Text,
    third: Text,
    expr: Text,
    staged: Text,
    zero: Text,
    flag: Text,
}

fn loop_step(model: &Records, context: &[char], declarations: &Decls) -> R<Out> {
    let p = model.part.as_ref().unwrap();
    let c = &p.clean;
    let acc = access_re();
    let head = re(&format!(r"\bfor\s*\(\s*({IDENT})\s*=\s*0\s*;\s*\1\s*<\s*(\d+)\s*;\s*\)\s*{{"));
    let tail = re_m(&format!(
        r"^({INDENT})({IDENT})\s*=\s*({IDENT})\+\+\s*;\n\1({IDENT})\s*=\s*([^;\n]+);\n\1({acc})\s*=\s*\4\s*;\n\1({IDENT}\s*=\s*[^;\n]+;)\n\1({acc})\s*=\s*(0)\s*;\n\1({acc})\s*=\s*({IDENT})\s*;\s*\Z"
    ));
    let mut groups: Vec<((Text, Text, Text), Vec<LoopSite>)> = vec![];
    let macros = macros_of(context);
    for lp in finditer(&head, c, p.opening + 1, p.end) {
        let (index, bound) = (group(c, &lp, 1).to_vec(), group(c, &lp, 2).to_vec());
        let Some(loc) = decl_get(declarations, &index) else { continue };
        let in_range = st(&bound).parse::<i128>().map_or(false, |v| (1..=65535).contains(&v));
        if mips_scalar(loc.type_(p), context) != Some((16, false)) || !in_range {
            continue;
        }
        let le = lp[1].unwrap();
        let Some(end) = close(c, le - 1, '{', '}').filter(|e| *e != 0) else { continue };
        let body = slice(c, le, end - 1);
        let Some(hit) = tail.search(body, 0) else { continue };
        let g = |k: usize| group(body, &hit, k).to_vec();
        let (indent, old, step, value, expr, first, staged, second, zero, third, flag) =
            (g(1), g(2), g(3), g(4), g(5), g(6), g(7), g(8), g(9), g(10), g(11));
        let (is, os, vs, fs) = (st(&index), st(&old), st(&value), st(&flag));
        let distinct: BTreeSet<&Text> = [&index, &old, &value, &flag].into_iter().collect();
        if index != step
            || decl_get(declarations, &old).is_none()
            || decl_get(declarations, &value).is_none()
            || decl_get(declarations, &flag).is_none()
            || distinct.len() != 4
            || has(&format!(r"(?&)\s*\(*\s*{is}\b(?!\s*(?:->|\.|\[))"), p.body())
        {
            continue;
        }
        let ot = mips_scalar(decl_get(declarations, &old).unwrap().type_(p), context);
        let mut es = expr.clone();
        es.push(' ');
        es.extend_from_slice(&staged);
        let before = slice(body, 0, hit[0].unwrap());
        if ![Some((16, false)), Some((32, false)), Some((32, true))].contains(&ot)
            || has(UNSAFE, body)
            || has(&format!(r"(?<!\?)\b{IDENT}\s*:"), body)
            || has(
                &format!(r"\b{is}\b\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^-])?=(?!=))|(?:\+\+|--|(?&))\s*\(*\s*{is}\b"),
                before,
            )
            || expr.contains(&'=')
            || has(&format!(r"\b{is}\b|\+\+|--"), &es)
            || has(&format!(r"(?<![.>])\b(?:{os}|{vs})\b"), &es)
        {
            continue;
        }
        if !staged.starts_with(&flag) || !re(&format!(r"{fs}\s*=")).match_at(&staged, 0).is_some() {
            continue;
        }
        let addresses: Vec<Vec<Text>> = [&first, &second, &third]
            .iter()
            .map(|a| {
                let squashed: Text = a.iter().copied().filter(|ch| !crate::scan::py_isspace(*ch)).collect();
                match squashed.iter().rposition(|ch| *ch == '.') {
                    Some(p) => vec![squashed[..p].to_vec(), squashed[p + 1..].to_vec()],
                    None => vec![squashed],
                }
            })
            .collect();
        if addresses.iter().any(|a| a.len() != 2) {
            continue;
        }
        let rootp = addresses[0][0].clone();
        let tails: BTreeSet<&Text> = addresses.iter().map(|a| &a[1]).collect();
        let marker = cs(&format!("[{os}]"));
        let marker_count = (0..rootp.len()).filter(|i| rootp[*i..].starts_with(&marker)).count();
        if addresses.iter().any(|a| a[0] != rootp)
            || marker_count != 1
            || super::wave3_m_util::fullmatch(&[&cs(&format!(r"{IDENT}(?:\[(?:[0-9]+|0[xX][0-9a-fA-F]+|{os})\])+"))], 0, &rootp).is_none()
            || tails.len() != 3
        {
            continue;
        }
        let mut types: Vec<Option<Value>> = vec![];
        for a in [&first, &second, &third] {
            types.push(model.access(a).ok()?);
        }
        let first_ident = re(IDENT).match_at(&rootp, 0).unwrap();
        let array = root(model, &rootp[..first_ident[1].unwrap()]);
        let vt = mips_scalar(decl_get(declarations, &value).unwrap().type_(p), context);
        let Some(array) = array else { continue };
        if array.pointer || array.dims.is_empty() || !types.iter().all(|t| t.is_some()) || !is_word(vt) {
            continue;
        }
        let locals: BTreeSet<Text> = [index.clone(), old.clone(), value.clone()].into_iter().collect();
        if !macro_safe(body, &macros, &locals) || !word_result(&expr, model, context, &macros)? {
            continue;
        }
        let types: Vec<Value> = types.into_iter().map(|t| t.unwrap()).collect();
        if types.iter().any(|t| t.pointer || !t.dims.is_empty() || mips_scalar(&cs(&t.typ), context).is_none()) {
            continue;
        }
        let fw = mips_scalar(&cs(&types[0].typ), context).unwrap();
        if fw.1 || fw.0 > 32 {
            continue;
        }
        if has(&format!(r"(?<![.>])\b(?:{os}|{vs})\b"), before) {
            continue;
        }
        let start = le + hit[0].unwrap();
        let stop = start + rstrip(group(body, &hit, 0)).len();
        let expr_text = slice(&p.source, le + span(&hit, 5).0, le + span(&hit, 5).1).to_vec();
        let staged_text = slice(&p.source, le + span(&hit, 7).0, le + span(&hit, 7).1).to_vec();
        let key = (index.clone(), old.clone(), value.clone());
        let site = LoopSite { loop_span: span(&lp, 0), bound: bound.clone(), start, stop, indent, first, second, third, expr: expr_text, staged: staged_text, zero, flag };
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some(gr) => gr.1.push(site),
            None => groups.push((key, vec![site])),
        }
    }
    let mut out: Out = vec![];
    for ((index, old, value), loops) in &groups {
        let locals: BTreeSet<Text> = [index.clone(), old.clone(), value.clone()].into_iter().collect();
        let (di, d_old, d_value) = (decl_get(declarations, index).unwrap(), decl_get(declarations, old).unwrap(), decl_get(declarations, value).unwrap());
        if [di, d_old, d_value].iter().any(|d| !root_local(p, d.start)) || hidden_local(p.body(), &macros, &locals) {
            continue;
        }
        let uncovered = [d_old, d_value].iter().any(|d| refs(p, d).iter().any(|r| !loops.iter().any(|l| l.start <= r.0 && r.0 < l.stop)));
        if uncovered {
            continue;
        }
        let temp = fresh(context, "offset");
        let typ = st(di.type_(p));
        let word = if is_word(mips_scalar(&cs("u32"), context)) { "u32" } else { "unsigned int" };
        let mut changes: Vec<Edit> = vec![(d_old.start, d_old.end, cs(&format!("{word} {temp};")))];
        let old_line = c_rfind(&p.clean, d_value.start);
        if strip(slice(&p.clean, old_line, d_value.start)).is_empty() && p.source.get(d_value.end) == Some(&'\n') {
            changes.push((old_line, d_value.end + 1, vec![]));
        } else {
            changes.push((d_value.start, d_value.end, vec![]));
        }
        let (is, ol) = (st(index), st(old));
        let index_with = |access: &[char], replacement: &str| -> Text {
            sub(&re(&format!(r"\[\s*{ol}\s*\]")), access, &cs(&format!("[{replacement}]")))
        };
        for l in loops {
            changes.push((l.loop_span.0, l.loop_span.1, cs(&format!("for ({is} = 0; ({typ}){is} < {}; {is}++) {{", st(&l.bound)))));
            let lines = [
                format!("{} = {};", st(&index_with(&l.first, &is)), st(&l.expr)),
                format!("{temp} = {is};"),
                st(&l.staged),
                format!("{} = {};", st(&index_with(&l.second, &temp)), st(&l.zero)),
                format!("{} = {};", st(&index_with(&l.third, &temp)), st(&l.flag)),
            ];
            let ind = st(&l.indent);
            changes.push((l.start, l.stop, cs(&lines.iter().map(|x| format!("{ind}{x}")).collect::<Vec<_>>().join("\n"))));
        }
        out.push((LOOP.to_string(), edit(&p.source, &changes)));
    }
    Some(out)
}

/// `clean.rfind('\n', 0, position) + 1`.
fn c_rfind(clean: &[char], position: usize) -> usize {
    clean[..position.min(clean.len())].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1)
}

fn index_step(model: &Records, context: &[char], declarations: &Decls) -> R<Out> {
    let p = model.part.as_ref().unwrap();
    let c = &p.clean;
    let pat = re_m(&format!(r"^({INDENT})({IDENT})\s*=\s*&({IDENT}->{IDENT})\[\s*({IDENT})\s*\]\s*;"));
    let macros = macros_of(context);
    let mut out: Out = vec![];
    'hits: for hit in finditer(&pat, c, p.opening + 1, p.end) {
        let (pointer, field, index) = (group(c, &hit, 2).to_vec(), group(c, &hit, 3).to_vec(), group(c, &hit, 4).to_vec());
        let arrow = field.windows(2).position(|w| w == ['-', '>']).unwrap();
        let base = field[..arrow].to_vec();
        let ptr = root(model, &pointer);
        let mut access = field.clone();
        access.push('[');
        access.extend_from_slice(&index);
        access.push(']');
        let val = model.access(&access).ok()?;
        let base_decl = root(model, &base);
        let (Some(ptr), Some(val), Some(base_decl)) = (ptr, val, base_decl) else { continue };
        if !ptr.pointer || ptr.volatile || val.volatile || val.typ != ptr.typ || mips_scalar(&cs(&ptr.typ), context).is_none() || !base_decl.pointer || base_decl.volatile {
            continue;
        }
        let bd = base_decl.declaration?;
        if bd.0 <= p.opening || !root_local(p, bd.0) {
            continue;
        }
        let Some(idx_decl) = decl_get(declarations, &index) else { continue };
        let it = mips_scalar(idx_decl.type_(p), context);
        if ![Some((8, false)), Some((16, false)), Some((32, false))].contains(&it) {
            continue;
        }
        let pd = ptr.declaration?;
        let semicolon = re(r"\s*;").match_at(slice(c, pd.1, c.len()), 0);
        if semicolon.is_none() || !root_local(p, pd.0) || has(r"\bgoto\b", p.body()) || tail_not_in(slice(c, 0, hit[0].unwrap()), ";{") {
            continue;
        }
        let (hs, he) = span(&hit, 0);
        let ptr_name = st(&pointer);
        let pointer_refs: Vec<(usize, usize)> = finditer(&re(&format!(r"\b{ptr_name}\b")), c, p.opening + 1, p.end)
            .into_iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|(s, _)| !(pd.0 <= *s && *s < pd.1) && !(hs <= *s && *s < he) && !has(r"(?:->|\.)\s*$", slice(c, 0, *s)))
            .collect();
        let mut writes: Vec<(usize, usize)> = vec![];
        let mut reads: Vec<(usize, usize)> = vec![];
        let path = block_path(p, hs);
        for (rs, re_) in &pointer_refs {
            let star = re(r"\*\s*$").search(slice(c, 0, *rs), 0);
            let ref_path = block_path(p, *rs);
            let Some(star) = star else { continue 'hits };
            if *rs < he || ref_path.is_empty() || ref_path[..path.len().min(ref_path.len())] != path[..] {
                continue 'hits;
            }
            let access = (star[0].unwrap(), *re_);
            let (before, after) = (slice(c, 0, access.0), slice(c, *re_, c.len()));
            let line_start = before.iter().rposition(|ch| *ch == '\n').map_or(0, |i| i + 1);
            if re(r"\s*=(?!=)").match_at(after, 0).is_some() && strip(&before[line_start..]).is_empty() && ref_path == path {
                writes.push(access);
            } else if has(r"[,(]\s*$", before) && re(r"\s*[,)]").match_at(after, 0).is_some() {
                reads.push(access);
            } else {
                continue 'hits;
            }
        }
        if writes.len() != 1 || reads.is_empty() || writes[0].0 > reads[0].0 {
            continue;
        }
        let stop = reads.iter().map(|r| r.1).max().unwrap();
        let spn = slice(c, he, stop);
        let (bs, xs) = (st(&base), st(&index));
        let locals: BTreeSet<Text> = [base.clone(), index.clone(), pointer.clone()].into_iter().collect();
        if block_entry(spn)
            || has(&format!(r"(?&)\s*\(*\s*(?:{bs}|{xs})\b(?!\s*(?:->|\.|\[))"), p.body())
            || has(&format!(r"(?<![.>])\b{bs}\b(?!\s*->)"), spn)
            || has(&format!(r"\b{xs}\b"), slice(c, he, writes[0].0))
            || !macro_safe(spn, &macros, &locals)
        {
            continue;
        }
        let temp = fresh(context, "stored");
        let kind = if is_word(mips_scalar(&cs("u32"), context)) { "u32" } else { "unsigned int" };
        let mut edits: Vec<Edit> = vec![(pd.0, pd.1, cs(&format!("{kind} {temp}"))), (span(&hit, 2).0, he, cs(&format!("{temp} = {xs};")))];
        let f = st(&field);
        edits.extend(writes.iter().map(|(a, b)| (*a, *b, cs(&format!("{f}[{xs}]")))));
        edits.extend(reads.iter().map(|(a, b)| (*a, *b, cs(&format!("{f}[{temp}]")))));
        out.push((INDEX_F.to_string(), edit(&p.source, &edits)));
        continue 'hits;
    }
    Some(out)
}

fn reassigned(part: &View, declaration: &Decl, after: usize) -> bool {
    let c = &part.clean;
    let mut writes: Vec<(Vec<usize>, usize)> = vec![];
    for (rs, re_) in refs(part, declaration) {
        if rs < after {
            continue;
        }
        let path = block_path(part, rs);
        if re(r"\s*=(?!=)").match_at(slice(c, re_, c.len()), 0).is_some() {
            if tail_not_in(slice(c, 0, rs), "{;") {
                return false;
            }
            match writes.iter_mut().find(|(k, _)| *k == path) {
                Some(w) => w.1 = re_,
                None => writes.push((path, re_)),
            }
        } else {
            match writes.iter().find(|(k, _)| *k == path) {
                None => return false,
                Some((_, w)) => {
                    let region = slice(c, *w, rs);
                    if has(UNSAFE, region) || block_entry(region) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

fn stores_step(model: &Records, context: &[char], declarations: &Decls) -> R<Out> {
    let p = model.part.as_ref().unwrap();
    let c = &p.clean;
    let acc = access_re();
    let pat = re_m(&format!(
        r"^({INDENT})({IDENT})\s*=\s*(\*\s*\(\s*volatile\s+({IDENT})\s*\*\s*\)\s*&({acc}))\s*;\n\1({acc})\s*=\s*0\s*;\n\1({acc})\s*=\s*\2\s*;"
    ));
    let macros = macros_of(context);
    let mut out: Out = vec![];
    for hit in finditer(&pat, c, p.opening + 1, p.end) {
        let g = |k: usize| group(c, &hit, k).to_vec();
        let (indent, temp, kind, load, zero, dest) = (g(1), g(2), g(4), g(5), g(6), g(7));
        let z = model.access(&zero).ok()?;
        let d = model.access(&dest).ok()?;
        let src = model.access(&load).ok()?;
        let (Some(z), Some(d), Some(src)) = (z, d, src) else { continue };
        let rsplit0 = |t: &[char]| -> Text { match t.iter().rposition(|ch| *ch == '.') { Some(i) => t[..i].to_vec(), None => t.to_vec() } };
        let Some(temp_decl) = decl_get(declarations, &temp) else { continue };
        if st(&kind) != src.typ
            || src.volatile
            || !z.volatile
            || d.volatile
            || z.pointer
            || d.pointer
            || src.pointer
            || !z.dims.is_empty()
            || !d.dims.is_empty()
            || !src.dims.is_empty()
            || rsplit0(&zero) != rsplit0(&dest)
            || zero == dest
            || !re(&format!(r"{IDENT}->{IDENT}\[\s*{IDENT}\s*\]\[\s*{IDENT}\s*\]\.")).match_at(&dest, 0).is_some()
            || mips_scalar(&cs(&d.typ), context) != Some((8, false))
            || mips_scalar(temp_decl.type_(p), context) != Some((8, false))
        {
            continue;
        }
        let (hs, he) = span(&hit, 0);
        let following = super::pattern_repairs::lstrip(slice(c, he, p.end));
        if !following.starts_with(&['}']) || tail_not_in(slice(c, 0, hs), "{;") {
            continue;
        }
        let locals: BTreeSet<Text> = [temp.clone()].into_iter().collect();
        if has(r"\bgoto\b", p.body()) || hidden_local(p.body(), &macros, &locals) || !reassigned(p, temp_decl, he) {
            continue;
        }
        let expression = st(slice(&p.source, span(&hit, 3).0, span(&hit, 3).1));
        let (ind, dst, zr) = (st(&indent), st(&dest), st(&zero));
        out.push((STORES.to_string(), edit(&p.source, &[(hs, he, cs(&format!("{ind}{dst} = {expression};\n{ind}{zr} = 0;")))])));
    }
    Some(out)
}

fn ordinary_stores(model: &Records) -> R<Vec<Edit>> {
    let p = model.part.as_ref().unwrap();
    let c = &p.clean;
    let acc = access_re();
    let pat = re_m(&format!(r"^({INDENT})\(\s*\*\(\s*volatile\s+({IDENT})\s*\*\s*\)\s*&({acc})\s*\)(?=\s*=\s*{acc}\s*;)"));
    let mut out: Vec<Edit> = vec![];
    for hit in finditer(&pat, c, p.opening + 1, p.end) {
        let (indent, kind, field) = (group(c, &hit, 1).to_vec(), st(group(c, &hit, 2)), group(c, &hit, 3).to_vec());
        let Some(value) = model.access(&field).ok()? else { continue };
        if !value.volatile
            && !value.pointer
            && value.dims.is_empty()
            && value.typ == kind
            && value.size == 4
            && super::wave3_m_util::fullmatch(&[&cs(&format!(r"{IDENT}->{IDENT}\[\s*{IDENT}\s*\]"))], 0, &field).is_some()
        {
            let mut rep = indent;
            rep.extend_from_slice(&field);
            out.push((hit[0].unwrap(), hit[1].unwrap(), rep));
        }
    }
    Some(out)
}

fn counter_step(model: &Records, context: &[char], declarations: &Decls, ordinary: &[Edit]) -> R<Out> {
    let p = model.part.as_ref().unwrap();
    let c = &p.clean;
    let pat = re_m(&format!(r"^({INDENT})({IDENT})\s*=\s*({IDENT})\s*\+\s*1\s*;"));
    let mut out: Out = vec![];
    for hit in finditer(&pat, c, p.opening + 1, p.end) {
        let (indent, dest, snap) = (group(c, &hit, 1).to_vec(), group(c, &hit, 2).to_vec(), group(c, &hit, 3).to_vec());
        let decl = decl_get(declarations, &snap);
        let value = root(model, &dest);
        let (Some(decl), Some(value)) = (decl, value) else { continue };
        if !root_local(p, decl.start) || value.pointer || !value.dims.is_empty() {
            continue;
        }
        let vd = value.declaration?;
        if vd.1 >= p.opening || mips_scalar(&cs(&value.typ), context) != Some((8, false)) || mips_scalar(decl.type_(p), context) != Some((8, false)) {
            continue;
        }
        let (hs, he) = span(&hit, 0);
        let before = slice(c, p.opening + 1, hs);
        let (ss, ds) = (st(&snap), st(&dest));
        let captured = re_m(&format!(r"^({INDENT}){ss}\s*=\s*{ds}\s*;")).find_all(before);
        if captured.len() != 1 {
            continue;
        }
        let start = p.opening + 1 + captured[0][1].unwrap();
        let region = slice(c, start, hs);
        if block_path(p, start) != block_path(p, hs)
            || has(r"\bgoto\b", p.body())
            || !tail_is(slice(c, 0, hs), ';')
            || has(UNSAFE, region)
            || block_entry(region)
            || has(&format!(r"\b{}\b", st(&escape(&snap))), region)
        {
            continue;
        }
        let (ind, dst) = (st(&indent), st(&dest));
        for (width, kind0) in [(16u32, "u16"), (8, "u8")] {
            let kind = if mips_scalar(&cs(kind0), context) != Some((width, false)) {
                if width == 16 { "unsigned short" } else { "unsigned char" }
            } else {
                kind0
            };
            let temp = fresh(context, "newIndex");
            let changes: Vec<Edit> = vec![
                line_insertion(&p.source, decl.start, &format!("{kind} {temp};")),
                (hs, he, cs(&format!("{ind}{temp} = {ss} + 1;\n{ind}{dst} = {temp};"))),
            ];
            out.push((COUNTER.to_string(), edit(&p.source, &changes)));
            for (a, b, replacement) in ordinary {
                if start < *a && *a < hs {
                    let mut more = changes.clone();
                    more.push((*a, *b, replacement.clone()));
                    out.push((EXACT.to_string(), edit(&p.source, &more)));
                }
            }
        }
    }
    Some(out)
}

/// `variants(source, name, header='', *, include_exact_only=False)`.
pub fn variants(source: &[char], name: &[char], header: &[char], include_exact_only: bool) -> R<Out> {
    if source.len() + header.len() > 128000 {
        return Some(vec![]);
    }
    let model = Records::new(source, name, header).ok()?;
    let Some(part) = model.part.as_ref() else { return Some(vec![]) };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let mut decls: Decls = vec![];
    for d in locals_for(part) {
        let n = d.name(part).to_vec();
        match decls.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = d,
            None => decls.push((n, d)),
        }
    }
    let ordinary = if include_exact_only { ordinary_stores(&model)? } else { vec![] };
    let mut out: Out = vec![];
    out.extend(case_arm(&model, &context, &decls)?);
    out.extend(loop_step(&model, &context, &decls)?);
    out.extend(index_step(&model, &context, &decls)?);
    out.extend(stores_step(&model, &context, &decls)?);
    out.extend(counter_step(&model, &context, &decls, &ordinary)?);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_loop_repairs.variants" => {
            if a.len() != 4 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), boolean(a[3])) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn unused(_: BTreeMap<u8, u8>) {}
