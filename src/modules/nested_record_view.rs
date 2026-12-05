//! nested_record_view.py: a byte-arithmetic address `base + I * S1 + c1 + J * S2 + c2` written as nested arrays of records
//! through a view type. Complete (Python raising on `int('010', 0)` or a zero stride answers `ni`).
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::wave13_c_util::*;
use super::wave3_m_util::{rfind_ch, strip, sub};
use super::cs;

const FAMILY: &str = "nested_record_view";
const LIMIT: usize = 4;
const SCALAR: &str = r"(?:(?:un)?signed\s+)?(?:char|short|int|long)|[su](?:8|16|32)|void|M2C_UNK\w*";

#[derive(Clone)]
enum Term { Base(Text), Const(i128), Product(Text, i128), Other }

fn number(t: &[char]) -> R<i128> {
    let end = t.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1);
    num(&t[..end])
}

fn is_ident(t: &[char]) -> bool { full(IDENT, t).is_some() }
fn is_number(t: &[char]) -> bool { full(NUMBER, t).is_some() }

/// `_strip`: without whitespace, outer brackets and scalar casts around the whole of it.
fn strip_text(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    let cast = re(&format!(r"\(\s*(?:{SCALAR})\s*\**\s*\)\s*"));
    loop {
        text = strip(&text).to_vec();
        if let Some(c) = cast.match_at(&text, 0) {
            let rest = text[c[1].unwrap()..].to_vec();
            if is_ident(&rest) || (rest.first() == Some(&'(') && close(&rest, 0, '(', ')') == Some(rest.len())) {
                text = rest;
                continue;
            }
        }
        if text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
            text = text[1..text.len() - 1].to_vec();
            continue;
        }
        return text;
    }
}

/// `_split(text, operator)`.
fn split_op(text: &[char], operator: char) -> Option<Vec<Text>> {
    let (mut pieces, mut depth, mut start): (Vec<Text>, i64, usize) = (vec![], 0, 0);
    for (index, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' { depth += 1; }
        else if c == ')' || c == ']' { depth -= 1; }
        else if depth == 0 {
            if c == operator { pieces.push(text[start..index].to_vec()); start = index + 1; }
            else if "-<>?:=&|^!/%".contains(c) {
                if c == '-' && text.get(index + 1) == Some(&'>') { continue; }
                return None;
            }
        }
    }
    pieces.push(text[start..].to_vec());
    Some(pieces.iter().map(|p| strip(p).to_vec()).collect())
}

fn terms(text: &[char]) -> R<Option<Vec<Term>>> {
    let Some(parts) = split_op(&strip_text(text), '+') else { return Ok(None) };
    if parts.len() == 1 { return Ok(term(&parts[0])?.map(|t| vec![t])); }
    let mut out = vec![];
    for p in &parts {
        match terms(p)? { Some(mut inner) => out.append(&mut inner), None => return Ok(None) }
    }
    Ok(Some(out))
}

fn term(text: &[char]) -> R<Option<Term>> {
    let text = strip_text(text);
    if is_number(&text) { return Ok(Some(Term::Const(number(&text)?))); }
    if is_ident(&text) { return Ok(Some(Term::Base(text))); }
    let factors = split_op(&text, '*');
    if let Some(f) = &factors {
        if f.len() == 2 {
            for (a, b) in [(&f[0], &f[1]), (&f[1], &f[0])] {
                if is_number(&strip_text(b)) && !is_number(&strip_text(a)) { return Ok(Some(Term::Product(strip_text(a), number(&strip_text(b))?))); }
            }
        }
        if f.len() > 2 { return Ok(None); }
    }
    if let Some(s) = split_op(&text, '+') { if s.len() > 1 { return Ok(None); } }
    Ok(Some(Term::Other))
}

fn count_bases(ts: &[Term]) -> usize { ts.iter().filter(|t| matches!(t, Term::Base(_))).count() }
fn base_of(ts: &[Term]) -> Option<&Text> { ts.iter().find_map(|t| if let Term::Base(b) = t { Some(b) } else { None }) }

/// `_inline`: the expression with each once-used local written in, and the declarations to delete.
fn inline(clean: &[char], opening: usize, end: usize, source: &[char], mut expression: Text, start: usize) -> (Text, Vec<(usize, usize)>) {
    let mut removed = vec![];
    let init = re(&format!(r"(?<=[;{{}}])\s*(?:{SCALAR})\s*\**\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    let region = slice(clean, opening + 1, end);
    for _ in 0..3 {
        let mut changed = false;
        for hit in finditer(&init, clean, opening + 1, start) {
            let name = txt(g(clean, &hit, 1));
            let pat = re(&format!(r"(?<![\w.>]){name}\b"));
            if pat.find_all(region).len() != 2 || pat.search(&expression, 0).is_none() { continue; }
            let mut value = cs("(");
            value.extend_from_slice(&source[hit[4].unwrap()..hit[5].unwrap()]);
            value.push(')');
            expression = sub(&pat, &value, &expression, 1);
            removed.push((hit[0].unwrap(), hit[1].unwrap()));
            changed = true;
        }
        if !changed { break; }
    }
    (expression, removed)
}

/// `_layout(levels, base, view_name)`: (typedefs, access) or None.
fn layout(levels: &[(Text, i128, i128)], base: &[char], view_name: &str) -> R<Option<(Vec<Text>, Text)>> {
    let mut element = format!("struct {{ u8 b[{}]; }}", hex_py(levels[levels.len() - 1].1));
    for depth in (1..levels.len()).rev() {
        let stride = levels[depth - 1].1;
        let (_i, inner_stride, inner_offset) = &levels[depth];
        if inner_offset + inner_stride > stride { return Ok(None); }
        if *inner_stride == 0 { return Err(()); }
        let count = (stride - inner_offset).div_euclid(*inner_stride);
        let tail = stride - inner_offset - count * inner_stride;
        let members = format!("{}{} r[{}];{}", if *inner_offset != 0 { format!("u8 pad[{}]; ", hex_py(*inner_offset)) } else { String::new() },
            element, count, if tail != 0 { format!(" u8 tail[{}];", hex_py(tail)) } else { String::new() });
        element = format!("struct {{ {members} }}");
    }
    let top = levels[0].2;
    let def = format!("typedef struct {{ {}{element} r[1]; }} {view_name};", if top != 0 { format!("u8 pad[{}]; ", hex_py(top)) } else { String::new() });
    let mut access = format!("((({view_name} *) {})->r", txt(base));
    for (i, (index, _s, _o)) in levels.iter().enumerate() {
        access.push_str(&format!("[{}]{}", txt(index), if i < levels.len() - 1 { ".r" } else { "" }));
    }
    access.push(')');
    Ok(Some((vec![cs(&def)], cs(&access))))
}

fn width(kind: &str) -> i128 {
    match kind { "u8" | "s8" | "char" | "unsigned char" | "signed char" => 1, _ => 2 }
}

/// `_slot_reads(index, base, name, used)`: (text, typedefs).
fn slot_reads(index: &[char], base: &[char], name: &[char], used: &mut i128) -> R<(Text, Vec<Text>)> {
    let field_re = format!(r"M2C_FIELD\(\s*(.+?)\s*,\s*((?:(?:un)?signed\s+)?(?:char|short)|[su](?:8|16))\s*\*\s*,\s*({NUMBER})\s*\)$");
    let mut defs = vec![];
    let mut out: Text = vec![];
    let mut position = 0;
    for hit in re(r"M2C_FIELD\(").find_all(index) {
        let hs = hit[0].unwrap();
        let end = match close(index, hit[1].unwrap() - 1, '(', ')') { Some(e) if e != 0 => e, _ => continue };
        if hs < position { continue; }
        let seg = &index[hs..end];
        let Some(field) = full(&field_re, seg) else { continue };
        let Some(ts) = terms(g(seg, &field, 1))? else { continue };
        if ts.is_empty() || count_bases(&ts) != 1 || base_of(&ts).unwrap() != base { continue; }
        let products: Vec<(&Text, i128)> = ts.iter().filter_map(|t| if let Term::Product(k, s) = t { Some((k, *s)) } else { None }).collect();
        let consts: i128 = ts.iter().filter_map(|t| if let Term::Const(v) = t { Some(*v) } else { None }).sum();
        if products.len() != 1 || ts.iter().any(|t| matches!(t, Term::Other)) { continue; }
        let (key, stride) = products[0];
        let offset = consts + number(g(seg, &field, 3))?;
        let kind = txt(&squash(g(seg, &field, 2)));
        let w = width(&kind);
        if stride == 0 { return Err(()); }
        let at = offset.rem_euclid(stride);
        if at + w > stride { continue; }
        *used += 1;
        let view_name = format!("{}_view{}", txt(name), used);
        let members = format!("{}{} f;{}", if at != 0 { format!("u8 pad[{}]; ", hex_py(at)) } else { String::new() }, kind,
            if stride - at - w != 0 { format!(" u8 tail[{}];", hex_py(stride - at - w)) } else { String::new() });
        let row_at = offset - at;
        defs.push(cs(&format!("typedef struct {{ {}struct {{ {members} }} r[1]; }} {view_name};", if row_at != 0 { format!("u8 pad[{}]; ", hex_py(row_at)) } else { String::new() })));
        out.extend_from_slice(&index[position..hs]);
        out.extend(cs(&format!("(({view_name} *) {})->r[{}].f", txt(base), txt(key))));
        position = end;
    }
    out.extend_from_slice(&index[position.min(index.len())..]);
    Ok((out, defs))
}

/// `_base_global(child, base, access)`.
fn base_global(child: &[char], base: &[char], access: &[char]) -> Option<Text> {
    let b = txt(base);
    let decl = re_m(&format!(r"^[ \t]*(?:{SCALAR})\s*\**\s*{b}\s*=\s*({IDENT})\s*;[ \t]*\n")).search(child, 0)?;
    if count_of(child, access) != 1 { return None; }
    let mut rest = child[..decl[0].unwrap()].to_vec();
    rest.extend_from_slice(&child[decl[1].unwrap()..]);
    let pat = re(&format!(r"(?<![\w.>]){b}\b"));
    if !pat.find_all(&replace_all(&rest, access, &[])).is_empty() { return None; }
    let fixed = sub(&pat, g(child, &decl, 1), access, 0);
    Some(replace_all(&rest, access, &fixed))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() { return Ok(vec![]); }
    let mut out: Vec<Text> = vec![];
    let name_at = (0..part.opening.min(source.len())).rev().find(|&i| i + name.len() <= part.opening && source[i..].starts_with(name)).ok_or(())?;
    let head = rfind_ch(source, '\n', 0, name_at).map_or(0, |p| p + 1);
    let clean = &part.clean;
    let assign = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    for hit in finditer(&assign, clean, part.opening + 1, part.end) {
        let (e_start, e_end) = (hit[4].unwrap(), hit[5].unwrap());
        let (expression, removed) = inline(clean, part.opening, part.end, source, source[e_start..e_end].to_vec(), hit[0].unwrap());
        let Some(ts) = terms(&expression)? else { continue };
        if ts.is_empty() || count_bases(&ts) != 1 || ts.iter().any(|t| matches!(t, Term::Other)) { continue; }
        let base = base_of(&ts).unwrap().clone();
        let products: Vec<(usize, &Text, i128)> = ts.iter().enumerate().filter_map(|(i, t)| if let Term::Product(k, s) = t { Some((i, k, *s)) } else { None }).collect();
        let mut strides: Vec<i128> = products.iter().map(|p| p.2).collect();
        strides.sort();
        strides.dedup();
        if !(1 <= products.len() && products.len() <= 3) || strides.len() != products.len()
            || (products.len() == 1 && !ts.iter().any(|t| matches!(t, Term::Const(_)))) { continue; }
        let mut paired: Vec<(usize, i128)> = vec![];
        let (mut pending, mut consts): (Option<usize>, Vec<i128>) = (None, vec![]);
        for (i, t) in ts.iter().enumerate() {
            match t {
                Term::Product(..) => { pending = Some(i); if !paired.iter().any(|p| p.0 == i) { paired.push((i, 0)); } }
                Term::Const(v) => {
                    consts.push(*v);
                    if let Some(p) = pending { paired.iter_mut().find(|x| x.0 == p).unwrap().1 += v; pending = None; }
                }
                _ => {}
            }
        }
        let mut ordered = products.clone();
        ordered.sort_by_key(|p| -p.2);
        let pv = |i: usize| paired.iter().find(|p| p.0 == i).unwrap().1;
        let mut plans: Vec<Vec<i128>> = vec![];
        if consts.len() == products.len() && products.iter().all(|p| pv(p.0) != 0 || consts.is_empty())
            && paired.iter().map(|p| p.1).sum::<i128>() == consts.iter().sum::<i128>() {
            plans.push(ordered.iter().map(|p| pv(p.0)).collect());
        }
        let total: i128 = consts.iter().sum();
        let mut first = vec![total];
        first.extend(vec![0; ordered.len() - 1]);
        plans.push(first);
        if ordered.len() > 1 {
            let mut last = vec![0; ordered.len() - 1];
            last.push(total);
            plans.push(last);
        }
        let mut used: i128 = 0;
        for plan in plans {
            if out.len() >= LIMIT { break; }
            let (mut defs, mut levels): (Vec<Text>, Vec<(Text, i128, i128)>) = (vec![], vec![]);
            for ((_i, index, stride), offset) in ordered.iter().zip(plan) {
                let (text, slot_defs) = slot_reads(index, &base, name, &mut used)?;
                defs.extend(slot_defs);
                levels.push((text, *stride, offset));
            }
            used += 1;
            let Some((ldefs, access)) = layout(&levels, &base, &format!("{}_view{}", txt(name), used))? else { continue };
            defs.extend(ldefs);
            let mut acc = cs("&");
            acc.extend(access);
            let x = g(clean, &hit, 1);
            let declared = re(&format!(r"(?<![\w.>])[\w ]*\*\s*{}\s*;", txt(x))).search(slice(clean, part.opening, part.end), 0).is_some();
            let value = if declared { acc.clone() } else { let mut v = cs("(s32) "); v.extend_from_slice(&acc); v };
            let mut head_text: Text = defs.join(&'\n');
            head_text.push('\n');
            let mut edits = vec![(head, head, head_text), (e_start, e_end, value)];
            edits.extend(removed.iter().map(|&(a, b)| (a, b, vec![])));
            let child = edit(source, &edits);
            out.push(match base_global(&child, &base, &acc) { Some(t) if !t.is_empty() => t, _ => child.clone() });
            out.push(child);
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for c in out { if !uniq.contains(&c) { uniq.push(c); } }
    Ok(uniq.into_iter().filter(|c| c != source).take(LIMIT).map(|c| (cs(FAMILY), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_record_view.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
