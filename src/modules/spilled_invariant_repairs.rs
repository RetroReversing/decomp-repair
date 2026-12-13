//! spilled_invariant_repairs.py: loop invariants that GCC 2.7.2 spills, written the way the compiler makes them. `variants`
//! answers `Err(())` (`ni`) where the Python raises or reads negative slice indexes (an `if (` whose parenthesis never closes,
//! a number `int(.., 0)` rejects or beyond 128 bits, a frame union the rewrite loses).
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, int0, sub as sub_lit};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const VIEW: &str = "spilled_view_local";
const ZERO: &str = "late_constant_local";
const WALK: &str = "walk_index_form";
const NEST: &str = "nested_and_if";
const COMBINED: &str = "spilled_invariant_combined";
const LOADS: &str = "address_load_order";
const MASKS: &str = "mask_test_order";
const NEST_MASKS: &str = "nested_mask_tests";
const LIMIT: usize = 4;
const SCALARS: [&str; 4] = ["s32", "u32", "int", "long"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn size_of(kind: &[char]) -> Option<i128> {
    match st(kind).as_str() {
        "f32" | "s32" | "u32" | "int" | "float" => Some(4),
        "s16" | "u16" | "short" => Some(2),
        "s8" | "u8" | "char" => Some(1),
        _ => None,
    }
}
fn number(t: &[char]) -> R<i128> {
    match int0(t) {
        Ok(Some(v)) if v <= i128::MAX as u128 => Ok(v as i128),
        _ => Err(()),
    }
}
fn decimal(t: &[char]) -> R<i128> {
    py_int(t, 10).ok_or(())
}
fn rfind_nl(t: &[char], end: usize) -> usize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == '\n').map_or(0, |i| i + 1)
}

/// `_balanced(text, start, open_, close)`: the index just past the group opened at `start`, -1 when it never closes.
fn balanced(text: &[char], start: usize, open: char, shut: char) -> isize {
    let mut depth = 0i64;
    for i in start..text.len() {
        if text[i] == open {
            depth += 1;
        } else if text[i] == shut {
            depth -= 1;
            if depth == 0 {
                return i as isize + 1;
            }
        }
    }
    -1
}

fn body(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    view(source, name).map(|p| (p.opening + 1, p.end - 1))
}

#[derive(Clone, PartialEq)]
struct Member {
    name: Text,
    pad: i128,
    ty: Text,
    start: usize,
    end: usize,
}

struct Union {
    end: usize,
    var: Text,
    size: Option<(usize, usize)>,
    members: Vec<Member>,
    open: usize,
}

fn union_of(source: &[char], lo: usize, hi: usize) -> R<Option<Union>> {
    let region = slice(source, lo, hi);
    let Some(found) = re(r"\bunion\s*\{").search(region, 0) else { return Ok(None) };
    let open = lo + found[1].unwrap() - 1;
    let close = balanced(source, open, '{', '}');
    if close < 0 {
        return Ok(None);
    }
    let close = close as usize;
    let Some(tail) = re(r"\s*(\w+)\s*;").match_at(slice_from(source, close), 0) else { return Ok(None) };
    let tail_text = slice_from(source, close);
    let inner = slice(source, open, close);
    let size = re(r"u8\s+bytes\[(\d+)\]\s*;").search(inner, 0).map(|m| (m[0].unwrap(), m[1].unwrap()));
    let mut members = vec![];
    for m in re(r"struct\s*\{\s*(?:u8\s+pad\[(\d+)\]\s*;\s*)?(\w+)\s+value\s*;\s*\}\s*(\w+)\s*;").find_all(inner) {
        let pad = if m[2].is_some() { decimal(group(inner, &m, 1))? } else { 0 };
        members.push(Member { name: group(inner, &m, 3).to_vec(), pad, ty: group(inner, &m, 2).to_vec(), start: open + m[0].unwrap(), end: open + m[1].unwrap() });
    }
    Ok(Some(Union { end: close + tail[1].unwrap(), var: group(tail_text, &tail, 1).to_vec(), size, members, open }))
}

fn unwrap(text: &[char], names: &[Text]) -> Text {
    let pattern = re(r"\bdo\s*\{");
    let mut text = text.to_vec();
    let mut position = 0;
    loop {
        let Some(found) = pattern.search(&text, position) else { return text };
        let open = found[1].unwrap() - 1;
        let close = balanced(&text, open, '{', '}');
        let tail = if close > 0 { re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(slice_from(&text, close as usize), 0) } else { None };
        let inner: Text = if tail.is_some() { slice(&text, open + 1, (close - 1) as usize).to_vec() } else { vec![] };
        if let Some(tail) = tail.filter(|_| names.iter().any(|n| re(&format!(r"\b{}\s*=[^=]", esc(n))).search(&inner, 0).is_some())) {
            let mut next = slice(&text, 0, found[0].unwrap()).to_vec();
            next.extend(strip(&inner));
            next.extend(slice_from(&text, close as usize + tail[1].unwrap()));
            text = next;
            position = found[0].unwrap();
        } else {
            position = found[1].unwrap();
        }
    }
}

fn spilled_view_local(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some((lo, hi)) = body(source, name) else { return Ok(None) };
    let Some(union) = union_of(source, lo, hi)? else { return Ok(None) };
    let taken: Vec<&Member> = union.members.iter().filter(|m| re(&format!(r"(?&)\s*{}\s*\.\s*{}\b", esc(&union.var), esc(&m.name))).search(source, 0).is_some()).collect();
    if taken.is_empty() || union.size.is_none() {
        return Ok(None);
    }
    let reach = taken.iter().map(|m| m.pad + 4).max().unwrap();
    let chosen: Vec<&Member> = union
        .members
        .iter()
        .filter(|m| {
            !taken.contains(m)
                && m.pad >= reach
                && SCALARS.contains(&st(&m.ty).as_str())
                && re(&format!(r"\b{}\s*\.\s*{}\s*\.\s*value\b", esc(&union.var), esc(&m.name))).search(source, 0).is_some()
        })
        .collect();
    if chosen.is_empty() {
        return Ok(None);
    }
    let mut new: Vec<(Text, Text)> = vec![];
    for m in &chosen {
        let v = cs(&format!("spill_{:X}", m.pad + 16));
        match new.iter_mut().find(|(k, _)| *k == m.name) {
            Some(slot) => slot.1 = v,
            None => new.push((m.name.clone(), v)),
        }
    }
    let uses = re(&format!(r"\b{}\s*\.\s*(\w+)\s*\.\s*value\b", esc(&union.var)));
    let mut text = super::csource::sub_with(&uses, source, |t, m| {
        let key = group(t, m, 1);
        match new.iter().find(|(k, _)| k == key) {
            Some((_, v)) => v.clone(),
            None => group(t, m, 0).to_vec(),
        }
    });
    let again = |text: &[char]| -> R<Union> {
        let (l, h) = body(text, name).ok_or(())?;
        union_of(text, l, h)?.ok_or(())
    };
    let union = again(&text)?;
    let mut drops: Vec<Edit> = union.members.iter().filter(|m| new.iter().any(|(k, _)| *k == m.name)).map(|m| (m.start, m.end, vec![])).collect();
    let keep = chosen.iter().map(|m| m.pad).min().unwrap().div_euclid(8) * 8;
    if keep < reach {
        return Ok(None);
    }
    let size = union.size.ok_or(())?;
    drops.push((union.open + size.0, union.open + size.1, cs(&format!("u8 bytes[{keep}];"))));
    text = edit(&text, &drops);
    let union = again(&text)?;
    let mut sorted: Vec<&&Member> = chosen.iter().collect();
    sorted.sort_by_key(|m| m.pad);
    let mut declarations: Text = vec![];
    for m in sorted {
        let v = &new.iter().find(|(k, _)| *k == m.name).unwrap().1;
        declarations.extend(cs(&format!("\n  {} {};", st(&m.ty), st(v))));
    }
    let text = cat(&[slice(&text, 0, union.end), &declarations, slice_from(&text, union.end)]);
    let values: Vec<Text> = new.iter().map(|(_, v)| v.clone()).collect();
    Ok(Some(unwrap(&text, &values)))
}

fn rstrip_nl(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && t[e - 1] == '\n' {
        e -= 1;
    }
    &t[..e]
}

fn late_constant_local(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some((lo, hi)) = body(source, name) else { return Ok(vec![]) };
    let text = source;
    let mut out = vec![];
    let union = union_of(text, lo, hi)?;
    let scan = union.map_or(lo, |u| u.end);
    let declaration = re(r"^[ \t]*(?:register\s+)?(?:unsigned\s+|signed\s+)?(?:long\s+)?(?!return\b|goto\b|else\b)\w+[ \t*]+\w+(?:\[\d+\])?[ \t]*;[ \t]*$");
    let mut wh = scan;
    let region = slice(text, scan, hi);
    for line in re(r"[^\n]*\n|[^\n]+$").find_all(region) {
        let l = slice(region, line[0].unwrap(), line[1].unwrap());
        if strip(l).is_empty() || declaration.match_at(rstrip_nl(l), 0).is_some() {
            wh = scan + line[1].unwrap();
            continue;
        }
        break;
    }
    let sites = re(r"\bif\s*\(\s*([\w.\[\]>-]+)\s*>\s*0\s*\)").find_all(slice(text, wh, hi));
    for site in sites.iter().take(LIMIT) {
        let s = wh + site[0].unwrap();
        if re(r"\blate_zero\b").search(text, 0).is_some() {
            return Ok(vec![]);
        }
        let line_start = rfind_nl(text, s);
        let lead = re(r"[ \t]*").match_at(slice(text, line_start, s), 0).unwrap();
        let indent = slice(slice(text, line_start, s), 0, lead[1].unwrap()).to_vec();
        let compare = super::wave3_m_util::sub(&re(r"> 0"), &cs("> late_zero"), slice(text, s, wh + site[1].unwrap()), 0);
        let mut changed = slice(text, 0, line_start).to_vec();
        changed.extend(&indent);
        changed.extend(cs("late_zero = 0;\n"));
        changed.extend(&indent);
        changed.extend(compare);
        changed.extend(slice_from(text, wh + site[1].unwrap()));
        if wh == scan {
            changed = cat(&[slice(&changed, 0, wh), &cs("int late_zero;\n"), slice_from(&changed, wh)]);
        } else {
            changed = cat(&[slice(&changed, 0, wh), &cs("  int late_zero;\n"), slice_from(&changed, wh)]);
        }
        out.push(changed);
    }
    Ok(out)
}

fn walk_index_form(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some((lo, hi)) = body(source, name) else { return Ok(vec![]) };
    let text = slice(source, lo, hi);
    let store = re(
        r"(?P<counter>\w+)\s*\+=\s*1\s*;(?P<gap>\s*)\*\(\(\s*(?P<type>\w+)\s*\*\)\s*\(\(\(char\s*\*\)\s*(?P<ptr>\w+)\)\s*\+\s*(?P<off>0[xX][0-9a-fA-F]+|\d+)\)\)\s*=\s*(?P<value>[^;]+);\s*(?P=ptr)\s*=\s*(?P=ptr)\s*\+\s*(?P<step>\d+)\s*;",
    );
    let n = |k: &str, m: &[Option<usize>]| -> Text {
        let i = store.names[k];
        slice(text, m[2 * i].unwrap(), m[2 * i + 1].unwrap()).to_vec()
    };
    let mut out = vec![];
    for found in finditer(&store, text, 0, text.len()) {
        let size = size_of(&n("type", &found));
        let offset = number(&n("off", &found))?;
        let step = decimal(&n("step", &found))?;
        let Some(size) = size else { continue };
        if size == 0 || step != size || offset % size != 0 {
            continue;
        }
        let ptr = n("ptr", &found);
        let p = esc(&ptr);
        let Some(init) = re(&format!(r"\b{p}\s*=\s*(\w+)\s*;")).search(text, 0) else { continue };
        let all = re(&format!(r"\b{p}\b")).find_all(text).len();
        let decls = re(&format!(r"(?:void|char)\s*\*\s*{p}\b")).find_all(text).len();
        if all != 4 + decls {
            continue;
        }
        let base = group(text, &init, 1).to_vec();
        let value = n("value", &found);
        let counter = n("counter", &found);
        let replacement = format!("(({} *) {})[{} + {}] = {}; {} += 1;", st(&n("type", &found)), st(&base), st(&counter), offset / size, st(strip(&value)), st(&counter));
        let mut edits: Vec<Edit> = vec![(found[0].unwrap(), found[1].unwrap(), cs(&replacement)), (init[0].unwrap(), init[1].unwrap(), vec![])];
        if let Some(decl) = re_m(&format!(r"^[ \t]*(?:void|char)\s*\*\s*{p}\s*;[ \t]*\n")).search(text, 0) {
            edits.push((decl[0].unwrap(), decl[1].unwrap(), vec![]));
        }
        out.push(cat(&[slice(source, 0, lo), &edit(text, &edits), slice_from(source, hi)]));
    }
    Ok(out)
}

/// `_nested_and_if(source, name, masks)`: `(children, mask-pair edits)`.
fn nested_raw(source: &[char], name: &[char]) -> R<(Vec<Text>, Vec<(usize, usize, Text)>)> {
    let Some((lo, hi)) = body(source, name) else { return Ok((vec![], vec![])) };
    let mut out = vec![];
    let mut masks = vec![];
    let mask_test = re(r"^!\s*\(\s*(\w+)\s*&\s*(?:0x[0-9A-Fa-f]+|\d+)\s*\)$");
    for found in re(r"\bif\s*\(").find_all(slice(source, lo, hi)) {
        let start = lo + found[0].unwrap();
        let open = lo + found[1].unwrap() - 1;
        let close = balanced(source, open, '(', ')');
        if close < 0 {
            return Err(());
        }
        let close = close as usize;
        let condition = slice(source, open + 1, close - 1).to_vec();
        let (mut depth, mut cut): (i64, Option<i64>) = (0, None);
        for (index, &c) in condition.iter().enumerate() {
            depth += (c == '(') as i64;
            depth -= (c == ')') as i64;
            if depth == 0 && condition[index..].starts_with(&['&', '&']) {
                if cut.is_some() {
                    cut = Some(-1);
                    break;
                }
                cut = Some(index as i64);
            }
        }
        let cut = match cut {
            Some(c) if c > 0 => c as usize,
            _ => continue,
        };
        if condition.windows(2).any(|w| w == ['|', '|']) {
            continue;
        }
        let Some(block) = re(r"\s*\{").match_at(source, close) else { continue };
        let brace = block[1].unwrap() - 1;
        let end = balanced(source, brace, '{', '}');
        if end < 0 || re(r"\s*else\b").match_at(source, end as usize).is_some() {
            continue;
        }
        let end = end as usize;
        let (mut left, mut right) = (strip(&condition[..cut]).to_vec(), strip(&condition[cut + 2..]).to_vec());
        for which in 0..2 {
            let value = if which == 0 { left.clone() } else { right.clone() };
            if value.first() == Some(&'(') && balanced(&value, 0, '(', ')') == value.len() as isize {
                let inner = strip(&value[1..value.len() - 1]).to_vec();
                if which == 0 {
                    left = inner;
                } else {
                    right = inner;
                }
            }
        }
        let ls = rfind_nl(source, start);
        let lead = re(r"[ \t]*").match_at(slice(source, ls, start), 0).unwrap();
        let indent = st(slice(slice(source, ls, start), 0, lead[1].unwrap()));
        let inner = slice(source, brace, end);
        let new = cs(&format!("if ({})\n{indent}{{\n{indent}  if ({})\n{indent}  {}\n{indent}}}", st(&left), st(&right), st(inner)));
        let (a, b) = (mask_test.match_at(&left, 0), mask_test.match_at(&right, 0));
        if let (Some(a), Some(b)) = (a, b) {
            if group(&left, &a, 1) == group(&right, &b, 1) {
                masks.push((start, end, new.clone()));
            }
        }
        out.push(cat(&[slice(source, 0, start), &new, slice_from(source, end)]));
    }
    Ok((out, masks))
}

fn nested_and_if(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let (others, masks) = nested_raw(source, name)?;
    let firsts: Vec<Text> = masks.iter().map(|(s, e, n)| cat(&[slice(source, 0, *s), n, slice_from(source, *e)])).collect();
    let mut out = firsts.clone();
    out.extend(others.into_iter().filter(|t| !firsts.contains(t)).take(LIMIT));
    Ok(out)
}

fn nested_mask_tests(source: &[char], name: &[char]) -> R<Option<Text>> {
    let (_, masks) = nested_raw(source, name)?;
    if masks.len() < 2 {
        return Ok(None);
    }
    let mut text = source.to_vec();
    let mut ordered = masks.clone();
    ordered.sort();
    for (start, end, new) in ordered.into_iter().rev() {
        if masks.iter().any(|(s2, e2, _)| *s2 < start && end <= *e2) {
            continue;
        }
        text = cat(&[slice(&text, 0, start), &new, slice_from(&text, end)]);
    }
    Ok(Some(text))
}

fn address_load_order(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some((lo, hi)) = body(source, name) else { return Ok(vec![]) };
    let Some(union) = union_of(source, lo, hi)? else { return Ok(vec![]) };
    let mut offsets: Vec<(Text, i128)> = vec![];
    for m in &union.members {
        match offsets.iter_mut().find(|(k, _)| *k == m.name) {
            Some(s) => s.1 = m.pad,
            None => offsets.push((m.name.clone(), m.pad)),
        }
    }
    let line = re_m(&format!(r"^([ \t]*)(\w+)\s*=\s*{}\s*\.\s*(\w+)\s*\.\s*value\s*;[ \t]*\n", esc(&union.var)));
    let (mut out, mut position) = (vec![], 0);
    loop {
        let Some(found) = line.search(source, position) else { return Ok(out) };
        let mut run = vec![found];
        while let Some(next) = line.match_at(source, run.last().unwrap()[1].unwrap()) {
            run.push(next);
        }
        position = run.last().unwrap()[1].unwrap();
        let keys: Vec<Option<i128>> = run.iter().map(|m| offsets.iter().find(|(k, _)| k == group(source, m, 3)).map(|x| x.1)).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        if run.len() < 2 || keys.contains(&None) || keys == sorted {
            continue;
        }
        let mut ordered: Vec<(i128, &Vec<Option<usize>>)> = run.iter().zip(&keys).map(|(m, k)| (k.unwrap(), m)).collect();
        ordered.sort_by_key(|(k, _)| *k);
        let mut text = slice(source, 0, run[0][0].unwrap()).to_vec();
        for (_, m) in ordered {
            text.extend(group(source, m, 0));
        }
        text.extend(slice_from(source, position));
        out.push(text);
    }
}

fn mask_test_order(source: &[char], name: &[char]) -> R<Vec<Text>> {
    let Some((lo, hi)) = body(source, name) else { return Ok(vec![]) };
    let text = source;
    let region = slice(text, lo, hi);
    let mut masks: Vec<(Text, i128)> = vec![];
    for m in re(r"\b(\w+)\s*=\s*\w+\s*&\s*(0[xX][0-9a-fA-F]+|\d+)\s*;").find_all(region) {
        let (k, v) = (group(region, &m, 1).to_vec(), number(group(region, &m, 2))?);
        match masks.iter_mut().find(|(n, _)| *n == k) {
            Some(s) => s.1 = v,
            None => masks.push((k, v)),
        }
    }
    let head = re(r"[ \t]*if\s*\(");
    let literal_re = r"\(?\s*\w+\s*&\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)?";
    let mut out = vec![];
    let mut position = lo;
    loop {
        let Some(found) = (if position <= hi { head.search(slice(text, 0, hi), position) } else { None }) else { break };
        let mut run: Vec<(i128, usize, usize)> = vec![];
        let mut cursor = found[0].unwrap();
        while let Some(start) = head.match_at(text, cursor) {
            let close = balanced(text, start[1].unwrap() - 1, '(', ')');
            if close < 0 {
                return Err(());
            }
            let close = close as usize;
            let brace = re(r"\s*\{").match_at(text, close);
            let end = match &brace {
                Some(b) => balanced(text, b[1].unwrap() - 1, '{', '}'),
                None => -1,
            };
            if end < 0 || re(r"\s*else\b").match_at(text, end as usize).is_some() {
                break;
            }
            let end = end as usize;
            let condition = strip(slice(text, start[1].unwrap(), close - 1)).to_vec();
            let mask = match fullmatch(&[&cs(literal_re)], 0, &condition) {
                Some(l) => Some(number(group(&condition, &l, 1))?),
                None => {
                    let key: Text = {
                        let mut s = 0;
                        let mut e = condition.len();
                        while s < e && "() ".contains(condition[s]) {
                            s += 1;
                        }
                        while e > s && "() ".contains(condition[e - 1]) {
                            e -= 1;
                        }
                        condition[s..e].to_vec()
                    };
                    masks.iter().find(|(k, _)| *k == key).map(|x| x.1)
                }
            };
            let b = brace.unwrap();
            let Some(mask) = mask else { break };
            if slice(text, b[1].unwrap(), end - 1).iter().filter(|&&c| c == ';').count() != 1 {
                break;
            }
            run.push((mask, cursor, end));
            let gap = re(r"\s*").match_at(text, end).unwrap();
            let next = gap[1].unwrap();
            if head.match_at(text, next).is_none() {
                break;
            }
            cursor = next;
        }
        position = if let Some(l) = run.last() { l.2 } else { found[1].unwrap() };
        if run.len() >= 2 {
            let ms: Vec<i128> = run.iter().map(|r| r.0).collect();
            let mut sorted = ms.clone();
            sorted.sort();
            let mut uniq = ms.clone();
            uniq.sort();
            uniq.dedup();
            if ms != sorted && uniq.len() == run.len() {
                out.push(joined_masks(text, &run));
            }
        }
    }
    out.truncate(LIMIT);
    Ok(out)
}

fn joined_masks(text: &[char], run: &[(i128, usize, usize)]) -> Text {
    let pieces: Vec<&[char]> = run.iter().map(|r| slice(text, r.1, r.2)).collect();
    let mut gaps: Vec<&[char]> = (0..run.len() - 1).map(|i| slice(text, run[i].2, run[i + 1].1)).collect();
    gaps.push(&[]);
    let mut order: Vec<usize> = (0..run.len()).collect();
    order.sort_by_key(|&i| run[i].0);
    let mut joined: Text = vec![];
    for (k, &i) in order.iter().enumerate() {
        joined.extend(pieces[i]);
        joined.extend(gaps[k]);
    }
    cat(&[slice(text, 0, run[0].1), &joined, slice_from(text, run[run.len() - 1].2)])
}

fn combined(source: &[char], name: &[char]) -> R<Option<Text>> {
    let Some(mut text) = spilled_view_local(source, name)? else { return Ok(None) };
    type Step = fn(&[char], &[char]) -> R<Vec<Text>>;
    let steps: [Step; 5] = [late_constant_local, walk_index_form, nested_and_if, address_load_order, mask_test_order];
    for step in steps {
        for _ in 0..4 {
            let children = step(&text, name)?;
            if children.is_empty() {
                break;
            }
            text = children[0].clone();
        }
    }
    Ok(Some(text))
}

pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let mut out: Vec<(&str, Text)> = vec![];
    if let Some(one) = spilled_view_local(source, name)? {
        out.push((VIEW, one));
    }
    out.extend(late_constant_local(source, name)?.into_iter().map(|t| (ZERO, t)));
    out.extend(walk_index_form(source, name)?.into_iter().map(|t| (WALK, t)));
    if let Some(every) = nested_mask_tests(source, name)? {
        out.push((NEST_MASKS, every));
    }
    out.extend(nested_and_if(source, name)?.into_iter().map(|t| (NEST, t)));
    out.extend(address_load_order(source, name)?.into_iter().map(|t| (LOADS, t)));
    out.extend(mask_test_order(source, name)?.into_iter().map(|t| (MASKS, t)));
    if let Some(whole) = combined(source, name)? {
        if whole != source {
            out.push((COMBINED, whole));
        }
    }
    Ok(out.into_iter().filter(|(_, t)| t != source).map(|(f, t)| (f.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "spilled_invariant_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}

#[allow(dead_code)]
fn unused() {
    let _ = sub_lit;
}
