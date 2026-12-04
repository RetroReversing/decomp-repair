//! measured_control_repairs.py: bounded C control-flow and lifetime edits selected by measured MIPS differences.
//! Public: `automatic_integers`, `selector_after_call`, `field_first`, `loop_tail_bound`. A literal Python cannot read as
//! an integer (or one beyond an `i128`) makes the three repairs answer `None` ("keep the Python").
use super::call_lifetime_repairs::block_path;
use super::csource::find;
use super::integer_repair_support::{edit, integer, locals_for, plain_repair_view, refs, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close, close_paren, re, Edit};
use super::register_repairs::unwrap;
use super::wave3_m_util::{finditer, fullmatch, grp, rstrip, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const SELECTOR: &str = "post_call_selector_initializer";
const FIELD_GUARD: &str = "field_first_short_circuit";
const TAIL_BOUND: &str = "loop_tail_bound";

fn int_type() -> String {
    format!("(?:{INTEGER}|unsigned|signed)")
}
fn literal_pat() -> String {
    format!("-?{NUMBER}")
}

fn t(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn sl(x: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(x.len());
    if a >= b { &[] } else { &x[a..b] }
}

fn s_of(x: &[char]) -> String {
    x.iter().collect()
}

fn esc(x: &[char]) -> String {
    s_of(&escape(x))
}

/// `_prefix(part, index)`.
fn prefix(part: &View, index: usize) -> bool {
    matches!(rstrip(sl(&part.clean, part.opening + 1, index)).last(), None | Some(';') | Some('{') | Some('}'))
}

/// `automatic_integers(part, name)`.
pub fn automatic_integers(part: &View, name: &[char]) -> BTreeSet<Text> {
    let body = part.body();
    let mut result: BTreeSet<Text> = BTreeSet::new();
    for d in locals_for(part) {
        let n = esc(d.name(part));
        if re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{n}\b")).search(body, 0).is_none() {
            result.insert(d.name(part).to_vec());
        }
    }
    let Some(span) = find(&part.source, name) else { return result };
    let signature = sl(&part.clean, span.0, part.opening);
    let it = int_type();
    for m in re(&format!(r"\b{it}\s+({IDENT})\s*(?=[,)])")).find_all(signature) {
        let token = grp(signature, &m, 1).unwrap();
        let k = s_of(token);
        if re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{k}\b|\b{it}\s+{k}\b")).search(body, 0).is_none() {
            result.insert(token.to_vec());
        }
    }
    result
}

/// `_literal(text)`: `Ok(None)` is Python's `None`; `Err` when Python raises or the value is huge.
fn literal(text: &[char]) -> Result<Option<i128>, ()> {
    let token: Vec<char> = text.iter().skip_while(|&&c| c == '-').copied().collect();
    if !token.is_empty() && token.iter().all(|c| c.is_ascii_digit()) && token.len() > 1 && token[0] == '0' {
        return Ok(None);
    }
    let v = integer(&token).ok_or(())?;
    Ok(Some(if text.first() == Some(&'-') { -v } else { v }))
}

/// `selector_after_call(source, name, header, sites)`; `sites` are `(callee, literal)` pairs.
pub fn selector_after_call(source: &[char], name: &[char], header: &[char], sites: &[(Text, i128)]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = plain_repair_view(source, name, header) else { return Some(vec![]) };
    if sites.is_empty() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let available = locals_for(&part);
    let it = int_type();
    let pattern = re(&format!(r"(?:({it})\s+)?({IDENT})\s*=(?!=)\s*({})\s*;", literal_pat()));
    let mut result = vec![];
    for init in finditer(&pattern, clean, part.opening + 1, part.end.saturating_sub(1)) {
        let istart = init[0].unwrap();
        let iend = init[1].unwrap();
        if !prefix(&part, istart) {
            continue;
        }
        let value = literal(grp(clean, &init, 3).unwrap()).ok()?;
        let var = grp(clean, &init, 2).unwrap().to_vec();
        let v = esc(&var);
        let mut calls: Vec<Text> = sites.iter().filter(|(_, l)| Some(*l) == value).map(|(c, _)| c.clone()).collect();
        calls.sort();
        calls.dedup();
        if calls.is_empty() || re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{v}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let path = block_path(&part, istart);
        let ty = grp(clean, &init, 1);
        if ty.is_some() {
            if re(&format!(r"\b{it}\s+{v}\b")).find_all(part.body()).len() != 1 {
                continue;
            }
        } else {
            let Some(decl) = available.iter().rev().find(|d| d.name(&part) == &var[..]) else { continue };
            if decl.end > istart {
                continue;
            }
            let decl_path = block_path(&part, decl.start);
            if path.len() < decl_path.len() || path[..decl_path.len()] != decl_path[..] {
                continue;
            }
        }
        let mut segment = sl(clean, iend, (part.end - 1).min(iend + 500)).to_vec();
        if let Some(cut) =
            re(&format!(r"\b{v}\b|[{{}}:]|\b(?:if|while|for|do|switch|return|break|continue)\b")).search(&segment, 0)
        {
            segment.truncate(cut[0].unwrap());
        }
        let choices = calls.iter().map(|c| esc(c)).collect::<Vec<_>>().join("|");
        let call = re(&format!(r"(?:^|;)\s*(?:{IDENT}\s*=\s*)?(?:{choices})\s*\(")).search(&segment, 0);
        let end = call.and_then(|c| close_paren(clean, iend + c[1].unwrap() - 1));
        let tail = end.and_then(|e| re(r"\s*;").match_at(sl(clean, e, clean.len()), 0));
        let (Some(end), Some(tail)) = (end, tail) else { continue };
        if end + tail[1].unwrap() > iend + segment.len() {
            continue;
        }
        let stop = end + tail[1].unwrap();
        if re(&format!(r"(?<![.>\w]){v}\b")).search(sl(clean, stop, part.end - 1), 0).is_none() {
            continue;
        }
        let initial = sl(source, init[4].unwrap(), iend);
        let declaration = match ty {
            Some(ty) => t(&[ty, &cs(" "), &var, &cs(";")]),
            None => vec![],
        };
        let edits: Vec<Edit> = vec![(istart, iend, declaration), (stop, stop, t(&[&cs(" "), initial]))];
        result.push((cs(SELECTOR), edit(source, &edits)));
        if result.len() == 2 {
            break;
        }
    }
    Some(result)
}

/// `_conjunction(text)`: the `(start, end)` of each top-level `&&` operand, or nothing.
fn conjunction(text: &[char]) -> Vec<(usize, usize)> {
    let (mut depth, mut start) = (0i64, 0usize);
    let mut result = vec![];
    for (i, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 {
            let pair = |a: char, b: char| c == a && text.get(i + 1) == Some(&b);
            if pair('|', '|') {
                return vec![];
            }
            if c == '?' || c == ',' || c == '=' {
                let ok = c == '='
                    && (text.get(i + 1) == Some(&'=') || (i > 0 && matches!(text[i - 1], '=' | '!' | '<' | '>')));
                if !ok {
                    return vec![];
                }
            }
            if pair('&', '&') {
                result.push((start, i));
                start = i + 2;
            }
        }
    }
    if result.is_empty() {
        return vec![];
    }
    result.push((start, text.len()));
    result
}

/// `_field_base(text, offsets)`; `Err`: `integer` has no value.
fn field_base(x: &[char], offsets: &[i128]) -> Result<Option<Text>, ()> {
    let x = unwrap(strip(x));
    let lit = literal_pat();
    if let Some(m) = fullmatch(&[&cs(&format!(r"({IDENT})\s*->\s*{IDENT}\s*(?:==|!=)\s*{lit}"))], 0, &x) {
        return Ok(Some(grp(&x, &m, 1).unwrap().to_vec()));
    }
    let raw = format!(
        r"\*\(\s*{}\s*\*\s*\)\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*({IDENT})\s*\+\s*({NUMBER})\s*\)\s*(?:==|!=)\s*{lit}",
        int_type()
    );
    if let Some(m) = fullmatch(&[&cs(&raw)], 0, &x) {
        let v = integer(grp(&x, &m, 2).unwrap()).ok_or(())?;
        if offsets.contains(&v) {
            return Ok(Some(grp(&x, &m, 1).unwrap().to_vec()));
        }
    }
    Ok(None)
}

fn nonnull_entry(part: &View, base: &[char], position: usize) -> bool {
    let b = s_of(base);
    let clean = &part.clean;
    let pattern = re(&format!(r"\b(?:if|while)\s*\(\s*{b}\s*!=\s*(?:NULL|0)\s*\)\s*(?:do\s*)?\{{"));
    let write = re(&format!(r"\b{b}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{b}\b"));
    for g in finditer(&pattern, clean, part.opening + 1, position) {
        let gend = g[1].unwrap();
        let Some(end) = close(clean, gend - 1, '{', '}') else { continue };
        if !(gend <= position && position < end) {
            continue;
        }
        if write.search(sl(clean, gend, position), 0).is_some() {
            continue;
        }
        let text = &clean[g[0].unwrap()..gend];
        if re(r"\bdo\s*\{$").search(text, 0).is_some()
            && re(&format!(r"\s*while\s*\(\s*{b}\s*!=\s*(?:NULL|0)\s*\)")).match_at(sl(clean, end, clean.len()), 0).is_none()
        {
            continue;
        }
        return true;
    }
    false
}

/// `field_first(source, name, header, offsets)`.
pub fn field_first(source: &[char], name: &[char], header: &[char], offsets: &[i128]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = plain_repair_view(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut result = vec![];
    for guard in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end.saturating_sub(1)) {
        let start = guard[1].unwrap();
        let end = close_paren(clean, start - 1);
        let block = end.and_then(|e| re(r"\s*\{").match_at(sl(clean, e, clean.len()), 0));
        let stop = match (end, &block) {
            (Some(e), Some(b)) => close(clean, e + b[1].unwrap() - 1, '{', '}'),
            _ => None,
        };
        let Some(stop) = stop else { continue };
        if re(r"\s*else\b").match_at(sl(clean, stop, clean.len()), 0).is_some() {
            continue;
        }
        let end = end.unwrap();
        let condition = sl(clean, start, end - 1);
        let terms = conjunction(condition);
        if !(2..=8).contains(&terms.len()) {
            continue;
        }
        let mut field: Option<(usize, Text)> = None;
        for (i, &(a, b)) in terms.iter().take(2).enumerate() {
            if let Some(base) = field_base(&condition[a..b], offsets).ok()? {
                if !base.is_empty() {
                    field = Some((i, base));
                    break;
                }
            }
        }
        let Some((offset, base)) = field else { continue };
        if offset != 0 {
            let (a, b) = terms[0];
            let u = unwrap(strip(&condition[a..b]));
            let compare = fullmatch(&[&cs(&format!(r"({IDENT})\s*!=\s*({IDENT})"))], 0, &u);
            let ok = compare.as_ref().is_some_and(|c| grp(&u, c, 1).unwrap() == &base[..] || grp(&u, c, 2).unwrap() == &base[..]);
            if !ok || !nonnull_entry(&part, &base, guard[0].unwrap()) {
                continue;
            }
        }
        let (a, b) = terms[offset];
        let first = strip(sl(source, start + a, start + b));
        let remaining: Vec<&[char]> =
            terms.iter().enumerate().filter(|(i, _)| *i != offset).map(|(_, &(l, r))| strip(sl(source, start + l, start + r))).collect();
        let joined = remaining.join(&cs(" && ")[..]);
        let edits: Vec<Edit> = vec![
            (start, end - 1, t(&[first, &cs(") { if ("), &joined])),
            (stop, stop, cs(" }")),
        ];
        result.push((cs(FIELD_GUARD), edit(source, &edits)));
        if result.len() == 2 {
            break;
        }
    }
    Some(result)
}

/// `loop_tail_bound(source, name, header, immediates)`.
pub fn loop_tail_bound(source: &[char], name: &[char], header: &[char], immediates: &[i128]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = plain_repair_view(source, name, header) else { return Some(vec![]) };
    let clean = &part.clean;
    let declarations = locals_for(&part);
    let stable = automatic_integers(&part, name);
    let shape = re(&format!(r"({IDENT})\s*=(?!=)\s*([^;{{}}]+);\s*do\s*\{{"));
    let it = int_type();
    let mut result = vec![];
    for lp in finditer(&shape, clean, part.opening + 1, part.end.saturating_sub(1)) {
        let (lstart, lend) = (lp[0].unwrap(), lp[1].unwrap());
        let bound = grp(clean, &lp, 1).unwrap();
        let expr = grp(clean, &lp, 2).unwrap();
        let Some(decl) = declarations.iter().rev().find(|d| d.name(&part) == bound) else { continue };
        if !prefix(&part, lstart) {
            continue;
        }
        let decl_scope = block_path(&part, decl.start);
        let here = block_path(&part, lstart);
        if decl.end > lstart || decl_scope[..] != here[..decl_scope.len().min(here.len())] {
            continue;
        }
        let adjust = fullmatch(&[&cs(&format!(r"\s*(?:\(\s*{it}\s*\)\s*)*({IDENT})\s*([+-])\s*({NUMBER})\s*"))], 0, expr);
        let Some(adjust) = adjust else { continue };
        let a1 = grp(expr, &adjust, 1).unwrap();
        if !stable.contains(a1) || a1 == bound {
            continue;
        }
        let Some(value) = literal(grp(expr, &adjust, 3).unwrap()).ok()? else { continue };
        let signed = if grp(expr, &adjust, 2).unwrap() == ['+'] { value } else { -value };
        if !immediates.contains(&signed) {
            continue;
        }
        let end = close(clean, lend - 1, '{', '}');
        let condition = end.and_then(|e| re(r"\s*while\s*\(").match_at(sl(clean, e, clean.len()), 0));
        let (Some(end), Some(condition)) = (end, condition) else { continue };
        let Some(tail) = close_paren(clean, end + condition[1].unwrap() - 1) else { continue };
        let b = s_of(bound);
        if re(&format!(r"\b{b}\b")).search(sl(clean, end + condition[1].unwrap(), tail), 0).is_none() {
            continue;
        }
        let body = sl(clean, lend, end - 1);
        if re(&format!(r"\b(?:{b}|continue)\b|\w\s*:")).search(body, 0).is_some() {
            continue;
        }
        let a = esc(a1);
        if re(&format!(r"\b{a}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{a}\b")).search(body, 0).is_some() {
            continue;
        }
        if refs(&part, decl).iter().any(|r| r.0 >= tail) {
            continue;
        }
        let assignment_end = (lstart..lend).find(|&i| clean[i] == ';').unwrap() + 1;
        let edits: Vec<Edit> = vec![
            (end - 1, end - 1, t(&[&cs(" "), sl(source, lstart, assignment_end), &cs(" ")])),
            (lstart, assignment_end, vec![]),
        ];
        result.push((cs(TAIL_BOUND), edit(source, &edits)));
        if result.len() == 2 {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let ints = |x: &str| -> Vec<i128> { items(x).iter().map(|v| v.parse::<i128>().unwrap()).collect() };
    let out = |r: Option<Vec<(Text, Text)>>| r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])));
    match name {
        "measured_control_repairs.automatic_integers" => {
            let Some(part) = super::integer_repair_support::view(&text(a[0]), &text(a[1])) else { return Some("[]".into()) };
            let r: Vec<Text> = automatic_integers(&part, &text(a[1])).into_iter().collect();
            Some(list(&r, |x| s(x)))
        }
        "measured_control_repairs.selector_after_call" => {
            let sites: Vec<(Text, i128)> = items(a[3])
                .iter()
                .map(|p| {
                    let q = items(p);
                    (text(q[0]), q[1].parse::<i128>().unwrap())
                })
                .collect();
            Some(out(selector_after_call(&text(a[0]), &text(a[1]), &text(a[2]), &sites)))
        }
        "measured_control_repairs.field_first" => Some(out(field_first(&text(a[0]), &text(a[1]), &text(a[2]), &ints(a[3])))),
        "measured_control_repairs.loop_tail_bound" => Some(out(loop_tail_bound(&text(a[0]), &text(a[1]), &text(a[2]), &ints(a[3])))),
        _ => None,
    }
}
