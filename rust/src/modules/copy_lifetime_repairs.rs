//! copy_lifetime_repairs.py: bounded scalar copy/flag hypotheses (dead copy source, divisor flag/value splits, normalization
//! copy, regional load reuse), checked by the ordinary judge.
//!
//! Public API (Python names): [`variants`]`(source, name, header) -> Result<Vec<(family, text)>, Bail>`, [`hint`]`(source, name)`,
//! [`context`] (the scalar declarations and flow it works on) and [`Declaration`]. `Err(Bail)` is a flow nested beyond
//! `local_flow::MAX_DEPTH` (the Python may still answer there), a literal beyond `i128`; the dispatch answers `ni` for it.
use super::constant_store_scope;
use super::integer_repair_support::{edit, locals_for, view, Decl, View, IDENT, INTEGER};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close, find_text, finditer, group, py_int, re, re_m, rstrip};
use super::scalar_normalization_scope;
use super::wave21a_util::{dedup, encode, esc, Bail, Text};
use super::wave24a_util::fullmatch;
use super::cs;

pub const LIMIT: usize = 16;

/// `Declaration`: a plain `type name;` (or one name of a comma list) with the end of its scope.
#[derive(Clone, Debug)]
pub struct Declaration {
    pub type_: Text,
    pub name: Text,
    pub begin: usize,
    pub stop: usize,
    pub scope_stop: usize,
    decl: Decl,
}

/// `FAMILIES`.
pub fn families() -> Vec<&'static str> {
    vec![
        constant_store_scope::FAMILY,
        constant_store_scope::DIRECT_FAMILY,
        scalar_normalization_scope::FAMILY,
        "dead_copy_source",
        "divisor_flag_split",
        "regional_load_reuse",
        "divisor_value_scope",
        "divisor_normalization_copy",
    ]
}

fn ends_in(t: &[char], set: &[char]) -> bool {
    // `t.rstrip()[-1:] in set` (the set has '' when the caller says so).
    match rstrip(t).last() {
        None => set.contains(&'\0'),
        Some(c) => set.contains(c),
    }
}

/// `context(source, name)`: `(part, flow, declarations)` or `None`. `Err(Bail)`: nesting too deep to follow.
pub fn context(source: &[char], name: &[char]) -> Result<Option<(View, Flow, Vec<Declaration>)>, Bail> {
    let directives: Vec<(usize, usize)> =
        finditer(&re_m(r"^[ \t]*#.*$"), source, 0, source.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
    if directives.iter().any(|&(a, b)| rstrip(&source[a..b]).last() == Some(&'\\')) {
        return Ok(None);
    }
    let bad = re(r"\b(?:if|else|for|while|do|goto|return|break|continue|setjmp|longjmp|asm|__asm__|volatile)\b");
    let define = re(r"\s*#\s*define\b");
    if directives.iter().any(|&(a, b)| define.match_at(&source[a..b], 0).is_some() && bad.search(&source[a..b], 0).is_some()) {
        return Ok(None);
    }
    let mut masked = source.to_vec();
    for &(a, b) in directives.iter().rev() {
        for c in masked.iter_mut().take(b).skip(a) {
            *c = ' ';
        }
    }
    let Some(part) = view(&masked, name) else { return Ok(None) };
    let alias = format!(r"\s*#define\s+{IDENT}\s+{IDENT}(?:\.{IDENT})*\s*");
    for &(a, b) in &directives {
        if part.opening < a && a < part.end && fullmatch(&alias, &source[a..b]).is_none() {
            return Ok(None);
        }
    }
    let mut scopes: Vec<(usize, usize)> = vec![];
    for hit in re(r"\{").find_all(&part.clean[part.opening..part.end]) {
        let start = part.opening + hit[0].unwrap();
        if let Some(stop) = close(&part.clean, start, '{', '}').filter(|&e| e != 0) {
            scopes.push((start, stop));
        }
    }
    let pattern = re(&format!(r"\b({INTEGER})\s+({IDENT}(?:\s*=\s*{IDENT})?(?:\s*,\s*{IDENT})*)\s*;"));
    let body = part.body();
    let is_type = format!("(?:{INTEGER}|void|float|double)");
    let mut declarations: Vec<Declaration> = vec![];
    let struct_tail = re(&format!(r"\b(?:struct|union)(?:\s+{IDENT})?\s*$"));
    for decl in pattern.find_all(&part.clean) {
        let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
        if !(part.opening < ds && ds < part.end) {
            continue;
        }
        if !ends_in(&part.clean[part.opening + 1..ds.max(part.opening + 1)], &['\0', ';', '{', '}']) {
            continue;
        }
        let Some(scope) = scopes.iter().rev().find(|s| s.0 < ds && ds < s.1).copied() else { continue };
        if struct_tail.search(&part.clean[..scope.0], 0).is_some() {
            continue;
        }
        let items = group(&part.clean, &decl, 2);
        let items_start = decl[4].unwrap();
        let before_eq: &[char] = match items.iter().position(|&c| c == '=') {
            Some(p) => &items[..p],
            None => items,
        };
        for m in re(IDENT).find_all(before_eq) {
            let variable = before_eq[m[0].unwrap()..m[1].unwrap()].to_vec();
            let v = esc(&variable);
            if directives.iter().any(|&(a, b)| re(&format!(r"\b{v}\b")).search(&source[a..b], 0).is_some()) {
                continue;
            }
            if re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{v}\b")).search(body, 0).is_some() {
                continue;
            }
            let shadows = re(&format!(r"\b{is_type}\s*\**\s*{v}\b")).find_all(body).len();
            if shadows > 1
                || re(&format!(r"\b{is_type}\s*\*+\s*{v}\b")).search(body, 0).is_some()
                || re(&format!(r"\b(?:const|volatile)\s+(?:{INTEGER})\s+{v}\b")).search(body, 0).is_some()
            {
                continue;
            }
            let name_span = (items_start + m[0].unwrap(), items_start + m[1].unwrap());
            let d = Decl { start: ds, end: de, type_span: (decl[2].unwrap(), decl[3].unwrap()), name_span };
            declarations.push(Declaration {
                type_: group(&part.clean, &decl, 1).to_vec(),
                name: variable,
                begin: ds,
                stop: de,
                scope_stop: scope.1,
                decl: d,
            });
        }
    }
    let counts: Vec<usize> = declarations.iter().map(|d| declarations.iter().filter(|o| o.name == d.name).count()).collect();
    let declarations: Vec<Declaration> = declarations.into_iter().zip(counts).filter(|(_, c)| *c == 1).map(|(d, _)| d).collect();
    let plain: Vec<Decl> = declarations.iter().map(|d| d.decl.clone()).collect();
    let _ = locals_for;
    let flow = analyze_checked(&masked, name, Some(&plain), false)?;
    Ok(flow.map(|f| (part, f, declarations)))
}

fn lookup<'a>(ds: &'a [Declaration], n: &[char]) -> Option<&'a Declaration> {
    ds.iter().find(|d| d.name == n)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let ctx = context(source, name)?;
    let mut scoped = constant_store_scope::variants(source, name, header)?;
    scoped.extend(scalar_normalization_scope::variants(source, name, header));
    let Some((part, flow, declarations)) = ctx else { return Ok(scoped) };
    let mut result = scoped;
    let mut nodes: Vec<&super::local_flow::Node> = flow.nodes.iter().collect();
    nodes.sort_by_key(|n| n.start);
    let copy_pat = format!(r"\s*(?:{INTEGER}\s+)?({IDENT})\s*=\s*({IDENT})\s*;\s*");
    for node in &nodes {
        let text = &part.clean[node.start..node.end];
        let Some(m) = fullmatch(&copy_pat, text) else { continue };
        let (destination, origin) = (group(text, &m, 1).to_vec(), group(text, &m, 2).to_vec());
        let (Some(o), Some(d)) = (lookup(&declarations, &origin), lookup(&declarations, &destination)) else { continue };
        if destination == origin {
            continue;
        }
        if !(o.stop <= node.start && node.start < o.scope_stop && d.stop <= node.end && node.end <= d.scope_stop) {
            continue;
        }
        if o.type_ != d.type_ {
            continue;
        }
        if !ends_in(&part.clean[part.opening + 1..node.start.max(part.opening + 1)], &['\0', ';', '{', '}']) {
            continue;
        }
        if node.successors.iter().any(|&n| flow.nodes[n].live.contains(&origin)) {
            continue;
        }
        let mut add = origin.clone();
        add.extend(cs("=0;"));
        result.push(("dead_copy_source", edit(source, &[(node.end, node.end, add)])));
        if result.len() == LIMIT {
            break;
        }
    }
    let body = part.body();
    let base = part.opening + 1;
    let prefix_ok = |start: usize, with_empty: bool| {
        let set: &[char] = if with_empty { &['\0', ';', '{', '}'] } else { &[';', '{', '}'] };
        ends_in(&part.clean[base.min(start)..start], set)
    };
    for hit in re(&format!(r"\b({IDENT})\s*\+=\s*\(?\s*\1\s*==\s*0\s*\)?\s*;")).find_all(body) {
        let variable = group(body, &hit, 1).to_vec();
        let Some(d) = lookup(&declarations, &variable) else { continue };
        let (start, stop) = (base + hit[0].unwrap(), base + hit[1].unwrap());
        if !prefix_ok(start, false) {
            continue;
        }
        if !(d.stop <= start && start < d.scope_stop) {
            continue;
        }
        let fresh = "__repair_divisor_zero";
        if re(&format!(r"\b{fresh}\b")).search(&part.clean, 0).is_some() {
            continue;
        }
        let v: String = variable.iter().collect();
        result.push(("divisor_flag_split", edit(source, &[(start, stop, cs(&format!("{{int {fresh}=({v}==0);{v}+={fresh};}}")))])));
    }
    let pattern = format!(
        r"\b({IDENT})\s*=\s*({IDENT})\s*/\s*(2|4|8|16|32|64|128|256)\s*;\s*\1\s*\+=\s*\(?\s*\1\s*==\s*0\s*\)?\s*;\s*({IDENT})\s*/=\s*\1\s*;"
    );
    for hit in re(&pattern).find_all(body) {
        let (divisor, origin, scale, quotient) =
            (group(body, &hit, 1).to_vec(), group(body, &hit, 2), group(body, &hit, 3), group(body, &hit, 4));
        let Some(d) = lookup(&declarations, &divisor) else { continue };
        let t: String = d.type_.iter().collect();
        if divisor == quotient || !["int", "s32", "signed int"].contains(&t.as_str()) {
            continue;
        }
        let (start, stop) = (base + hit[0].unwrap(), base + hit[1].unwrap());
        let Some(node) = flow.at(stop - 1) else { continue };
        if node.successors.iter().any(|&n| flow.nodes[n].live.contains(&divisor)) || !prefix_ok(start, false) {
            continue;
        }
        if !(d.stop <= start && start < stop && stop <= d.scope_stop) {
            continue;
        }
        let fresh = "__repair_divisor_value";
        if re(&format!(r"\b{fresh}\b")).search(&part.clean, 0).is_some() {
            continue;
        }
        let (o, s, q): (String, String, String) = (origin.iter().collect(), scale.iter().collect(), quotient.iter().collect());
        let text = format!("{{int {fresh}={o}/{s};{fresh}+=({fresh}==0);{q}/={fresh};}}");
        result.push(("divisor_value_scope", edit(source, &[(start, stop, cs(&text))])));
    }
    let pattern = format!(
        r"\b(?P<scratch>{IDENT})\s*=\s*(?P<origin>{IDENT})\s*;\s*if\s*\(\s*(?P=scratch)\s*<\s*0\s*\)\s*(?P=scratch)\s*\+=\s*(?P<bias>[0-9]+)\s*;\s*(?P=scratch)\s*>>=\s*(?P<shift>[1-9])\s*;\s*(?P=scratch)\s*\+=\s*\(\s*(?P=scratch)\s*==\s*0\s*\)\s*;\s*{{\s*int\s+(?P<saved>{IDENT})\s*=\s*(?P=scratch)\s*;(?=\s*(?P=scratch)\s*=(?!=))"
    );
    for hit in re(&pattern).find_all(body) {
        let g = |k: usize| group(body, &hit, k).to_vec();
        let (scratch, origin, bias, shift, saved) = (g(1), g(2), g(3), g(4), g(5));
        let (Some(ds), Some(dsv), Some(dor)) = (lookup(&declarations, &scratch), lookup(&declarations, &saved), lookup(&declarations, &origin))
        else {
            continue;
        };
        let _ = dsv;
        let int_ = |d: &Declaration| d.type_ == cs("int");
        let sh = py_int(&shift, 10).ok_or(Bail)?;
        let good = py_int(&bias, 10).map_or(false, |b| b == (1i128 << sh) - 1);
        if !int_(ds) || !int_(dor) || !good || [&scratch, &origin, &saved].iter().collect::<std::collections::BTreeSet<_>>().len() != 3 {
            continue;
        }
        let (start, stop) = (base + hit[0].unwrap(), base + hit[1].unwrap());
        if !prefix_ok(start, false) {
            continue;
        }
        if [ds, dor].iter().any(|d| !(d.stop <= start && start < stop && stop <= d.scope_stop)) {
            continue;
        }
        let sc = esc(&scratch);
        let Some(redefine) = re(&format!(r"\s*{sc}\s*=(?!=)([^;{{}}]+);")).match_at(&part.clean[stop..], 0) else { continue };
        let rest = &part.clean[stop..];
        if re(&format!(r"\b{sc}\b")).search(group(rest, &redefine, 1), 0).is_some() {
            continue;
        }
        let (sv, o, sc_, b, s) = (
            saved.iter().collect::<String>(),
            origin.iter().collect::<String>(),
            scratch.iter().collect::<String>(),
            bias.iter().collect::<String>(),
            shift.iter().collect::<String>(),
        );
        let text = format!("{{int {sv}={o};if({sv}<0){sv}+={b};{sv}>>={s};{sc_}=({sv}==0);{sv}+={sc_};");
        result.push(("divisor_normalization_copy", edit(source, &[(start, stop, cs(&text))])));
    }
    for hit in re(&format!(r"\b({IDENT})\s*=\s*({IDENT}\s*\[\s*{IDENT}\s*\])\s*;")).find_all(body) {
        let (variable, expression) = (group(body, &hit, 1).to_vec(), group(body, &hit, 2).to_vec());
        let array = {
            let m = re(IDENT).match_at(&expression, 0).unwrap();
            expression[m[0].unwrap()..m[1].unwrap()].to_vec()
        };
        if lookup(&declarations, &variable).is_none()
            || re(&format!(r"\bint\s+{}\s*\[\s*[1-9][0-9]*\s*\]", esc(&array))).search(body, 0).is_none()
        {
            continue;
        }
        let start = base + hit[1].unwrap();
        let rest = &part.clean[start.min(part.end - 1)..part.end - 1];
        let use_ = re(&format!(r"\s*if\s*\(\s*({})\s*(?:<|>|==|!=)", esc(&expression))).match_at(rest, 0);
        if let Some(u) = use_ {
            let (a, b) = (start + u[2].unwrap(), start + u[3].unwrap());
            result.push(("regional_load_reuse", edit(source, &[(a, b, variable.clone())])));
        }
    }
    let _ = find_text;
    let mut out = dedup(result);
    out.truncate(LIMIT);
    Ok(out)
}

/// `hint(source, name)`.
pub fn hint(source: &[char], name: &[char]) -> Result<Text, Bail> {
    let choices = variants(source, name, &[])?;
    if choices.iter().any(|(f, _)| *f == scalar_normalization_scope::FAMILY) {
        return Ok(cs("A signed scalar normalization has an unused compatible scratch. Test scalar_normalization_scope to preserve a copied value while ending its original CSE lifetime inside one statement replacement. The original is restored before the next statement; only the ordinary judge establishes a match."));
    }
    if choices.iter().any(|(f, _)| *f == "dead_copy_source") {
        return Ok(cs("A scalar copy has a copied-from local dead on every outgoing CFG edge. If ordered operations agree but registers differ, test dead_copy_source through local variants: ending the original lifetime may stop copy propagation. Keep the saved value, compiler and header fixed; only the ordinary judge establishes a match."));
    }
    Ok(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{s, text};
    match name {
        "copy_lifetime_repairs.variants" => {
            if a.len() < 2 || a.len() > 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        "copy_lifetime_repairs.hint" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(match hint(&text(a[0]), &text(a[1])) {
                Ok(r) => s(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
