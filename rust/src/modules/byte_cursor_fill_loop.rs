//! byte_cursor_fill_loop.py: a guarded do-while that stores through byte cursors beside a counter, as a `for` loop.
//! `variants` answers `None` (`"ni"`) where Python raises: `_number` on a literal that is not valid octal (`09`) or
//! does not fit 128 bits where an offset or step needs the value.
use super::cs;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, finditer, re, slice, slice_from};
use super::wave10_p_util::{fm, gn, gno, st};
use super::wave3_m_util::{strip, lstrip};
use crate::pyre::{Regex, DOTALL};

type Text = Vec<char>;
const FAMILY: &str = "byte_cursor_fill_loop";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

fn p(s: &str) -> String {
    s.replace("$ID", IDENT).replace("$NUM", NUM).replace("$BYTE", r"(?:void|s8|u8|char)")
}
fn rg(s: &str) -> Regex {
    re(&p(s))
}
fn full(s: &str, flags: u32) -> Regex {
    fm(&p(s), flags)
}

/// `_number(text)`: `Err` where Python raises, `Ok(None)` when the value does not fit 128 bits.
fn number(text: &[char]) -> Result<Option<u128>, ()> {
    let mut t = text;
    while let Some(&c) = t.last() {
        if "uUlL".contains(c) {
            t = &t[..t.len() - 1];
        } else {
            break;
        }
    }
    let s = st(t);
    let (digits, radix) = if s.len() >= 2 && s[..2].eq_ignore_ascii_case("0x") {
        (&s[2..], 16)
    } else if s.len() > 1 && s.starts_with('0') {
        (&s[..], 8)
    } else {
        (&s[..], 10)
    };
    match u128::from_str_radix(digits, radix) {
        Ok(v) => Ok(Some(v)),
        Err(e) if *e.kind() == std::num::IntErrorKind::PosOverflow => Ok(None),
        Err(_) => Err(()),
    }
}
fn num(text: &[char]) -> Result<u128, ()> {
    number(text)?.ok_or(())
}

fn size(kind: &[char]) -> Option<u128> {
    Some(match st(kind).as_str() {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" => 4,
        _ => return None,
    })
}

struct Decl {
    start: usize,
    end: usize,
    ty: Text,
    star: bool,
}

/// `_declaration(body, name)`: the one local `name` declared on its own line, or `None`.
fn declaration(body: &[char], name: &[char]) -> Option<Decl> {
    let r = re(&p(&format!(r"(?m)^[ \t]*(?P<type>$ID)[ \t]*(?P<star>\*?)[ \t]*\b{}\b[ \t]*;[ \t]*\n", st(name))));
    let found: Vec<Decl> = r
        .find_all(body)
        .iter()
        .filter_map(|c| {
            let ty = gn(body, c, &r, "type");
            if st(&ty) == "return" || st(&ty) == "goto" {
                return None;
            }
            Some(Decl { start: c[0].unwrap(), end: c[1].unwrap(), ty, star: !gn(body, c, &r, "star").is_empty() })
        })
        .collect();
    if found.len() == 1 { found.into_iter().next() } else { None }
}

fn counter_step(statement: &[char], counter: &str) -> bool {
    full(&format!(r"{c}\s*\+\+|\+\+\s*{c}|{c}\s*\+=\s*1|{c}\s*=\s*{c}\s*\+\s*1", c = counter), 0).match_at(statement, 0).is_some()
}

struct Store {
    base: Text,
    offset: u128,
    stepped: bool,
    kind: Text,
    value: Text,
}
type Walked = (Vec<(Text, Text)>, Vec<(Text, u128, Text, Text)>, Vec<(Text, u128)>);

fn has(list: &[Text], x: &[char]) -> bool {
    list.iter().any(|t| t == x)
}

/// `_walk(statements, counter, bases, body)`.
fn walk(statements: &[Text], counter: &[char], bases: &[Text], body: &[char]) -> Result<Option<Walked>, ()> {
    let cs_ = st(counter);
    let (mut steps, mut temps): (Vec<(Text, u128)>, Vec<(Text, (Text, u128, bool))>) = (vec![], vec![]);
    let mut stores: Vec<Store> = vec![];
    let mut counted = 0;
    let step_re = full(r"(?P<p>$ID)\s*(?:\+=|=\s*(?P=p)\s*\+)\s*(?P<step>$NUM)", 0);
    let stage_re = full(
        r"(?P<temp>$ID)\s*=\s*(?:\(\s*$ID\s*\*\s*\)\s*)?(?:\(\s*(?:\(\s*$BYTE\s*\*\s*\)\s*)?(?P<inner>$ID)\s*\+\s*(?P<inner_offset>$NUM)\s*\)|(?:\(\s*$BYTE\s*\*\s*\)\s*)?(?P<base>$ID)\s*\+\s*(?P<offset>$NUM))",
        0,
    );
    let through_re = full(r"(?:\(\s*\*\s*(?P<a>$ID)\s*\)|\*\s*(?P<b>$ID))\s*=\s*(?P<value>[^=]+)", 0);
    let direct_res = [
        full(r"M2C_FIELD\(\s*(?P<base>$ID)\s*,\s*(?P<type>$ID)\s*\*\s*,\s*(?P<offset>$NUM)\s*\)\s*=\s*(?P<value>[^=]+)", 0),
        full(
            r"\*\s*\(\s*(?P<type>$ID)\s*\*\s*\)\s*\(\s*(?:\(\s*$BYTE\s*\*\s*\)\s*)?(?P<base>$ID)\s*\+\s*(?P<offset>$NUM)\s*\)\s*=\s*(?P<value>[^=]+)",
            0,
        ),
    ];
    let byte_re = full(r"$BYTE", 0);
    for statement in statements {
        if counter_step(statement, &cs_) {
            counted += 1;
            continue;
        }
        if let Some(c) = step_re.match_at(statement, 0) {
            let pn = gn(statement, &c, &step_re, "p");
            if has(bases, &pn) {
                if steps.iter().any(|(k, _)| *k == pn) {
                    return Ok(None);
                }
                steps.push((pn, num(&gn(statement, &c, &step_re, "step"))?));
                continue;
            }
        }
        if let Some(c) = stage_re.match_at(statement, 0) {
            let inner = gno(statement, &c, &stage_re, "inner").filter(|x| !x.is_empty());
            let b = gno(statement, &c, &stage_re, "base");
            let pick = inner.clone().or(b);
            if let Some(base) = pick.filter(|x| has(bases, x)) {
                let temp = gn(statement, &c, &stage_re, "temp");
                let kind = declaration(body, &base);
                let ok = match &kind {
                    Some(k) => k.star && byte_re.match_at(&k.ty, 0).is_some() && !has(bases, &temp),
                    None => false,
                };
                if !ok {
                    return Ok(None);
                }
                let off = match inner.as_ref() {
                    Some(_) => gno(statement, &c, &stage_re, "inner_offset"),
                    None => None,
                }
                .filter(|x| !x.is_empty())
                .or_else(|| gno(statement, &c, &stage_re, "offset"))
                .unwrap_or_default();
                let value = (base.clone(), num(&off)?, steps.iter().any(|(k, _)| *k == base));
                match temps.iter_mut().find(|(k, _)| *k == temp) {
                    Some(slot) => slot.1 = value,
                    None => temps.push((temp, value)),
                }
                continue;
            }
        }
        if let Some(c) = through_re.match_at(statement, 0) {
            let a = gno(statement, &c, &through_re, "a").filter(|x| !x.is_empty());
            let b = gno(statement, &c, &through_re, "b");
            let temp = a.or(b);
            if let Some((temp, (base, offset, stepped))) =
                temp.and_then(|t| temps.iter().find(|(k, _)| *k == t).map(|(k, v)| (k.clone(), v.clone())))
            {
                let kind = declaration(body, &temp);
                let Some(k) = kind.filter(|k| k.star) else { return Ok(None) };
                stores.push(Store { base, offset, stepped, kind: k.ty, value: strip(&gn(statement, &c, &through_re, "value")).to_vec() });
                continue;
            }
        }
        let mut direct = None;
        for r in &direct_res {
            if let Some(c) = r.match_at(statement, 0) {
                direct = Some((c, r));
                break;
            }
        }
        let Some((c, r)) = direct else { return Ok(None) };
        let base = gn(statement, &c, r, "base");
        if !has(bases, &base) {
            return Ok(None);
        }
        let offset = num(&gn(statement, &c, r, "offset"))?;
        let stepped = steps.iter().any(|(k, _)| *k == base);
        stores.push(Store { base, offset, stepped, kind: gn(statement, &c, r, "type"), value: strip(&gn(statement, &c, r, "value")).to_vec() });
    }
    let mut step_names: Vec<&Text> = steps.iter().map(|(k, _)| k).collect();
    step_names.sort();
    let mut base_names: Vec<&Text> = bases.iter().collect();
    base_names.sort();
    base_names.dedup();
    if counted != 1 || stores.is_empty() || step_names != base_names {
        return Ok(None);
    }
    let out = stores
        .into_iter()
        .map(|s| {
            let extra = if s.stepped { steps.iter().find(|(k, _)| *k == s.base).unwrap().1 } else { 0 };
            (s.base, s.offset + extra, s.kind, s.value)
        })
        .collect();
    Ok(Some((temps.into_iter().map(|(k, v)| (k, v.0)).collect(), out, steps)))
}

/// `_bounds(guard, bound, counter, body)`.
fn bounds(guard: &[char], bound: &[char], counter: &[char], body: &[char]) -> Vec<Text> {
    let declared = declaration(body, counter);
    let cast_unsigned = rg(r"\(\s*u(?:32|16|8)\s*\)").match_at(bound, 0).is_some();
    let unsigned = cast_unsigned || declared.map_or(false, |d| ["u32", "u16", "u8"].contains(&st(&d.ty).as_str()));
    let positive = full(r"(?P<x>.+?)\s*>\s*0|0\s*<\s*(?P<y>.+)", DOTALL);
    let nonzero = full(r"(?P<x>.+?)\s*!=\s*0|0\s*!=\s*(?P<y>.+)", DOTALL);
    let pick = |r: &Regex, c: &[Option<usize>]| -> Text {
        let x = gno(guard, c, r, "x");
        strip(&x.or_else(|| gno(guard, c, r, "y")).unwrap_or_default()).to_vec()
    };
    let tested: Text = if let Some(c) = positive.match_at(guard, 0) {
        pick(&positive, &c)
    } else if unsigned {
        match nonzero.match_at(guard, 0) {
            Some(c) => pick(&nonzero, &c),
            None => guard.to_vec(),
        }
    } else {
        return vec![];
    };
    let cast_re = rg(r"\(\s*[su](?:32|16|8)\s*\)\s*");
    let lead = rg(r"^\(\s*[su](?:32|16|8)\s*\)\s*");
    let limit = match lead.search(bound, 0) {
        Some(c) => bound[c[1].unwrap()..].to_vec(),
        None => bound.to_vec(),
    };
    let ident = rg(r"[A-Za-z_]\w*");
    let names: Vec<Text> = ident.find_all(&limit).iter().map(|c| limit[c[0].unwrap()..c[1].unwrap()].to_vec()).collect();
    let tested_names: Vec<Text> = ident.find_all(&tested).iter().map(|c| tested[c[0].unwrap()..c[1].unwrap()].to_vec()).collect();
    if names.is_empty()
        || !has(&tested_names, names.last().unwrap())
        || (limit.contains(&'(') && !limit.contains(&'*'))
    {
        return vec![];
    }
    let mut found = vec![bound.to_vec()];
    let ws = rg(r"\s+");
    let squash = |t: &[char]| super::csource::sub(&ws, t, &[]);
    if squash(&tested) != squash(&limit) {
        let mut head: Text = match cast_re.match_at(bound, 0) {
            Some(c) => bound[..c[1].unwrap()].to_vec(),
            None => vec![],
        };
        head.extend(&tested);
        found.insert(0, head);
    }
    found
}

/// `_element(base, offset, step, kind, value)`: `(kind, stride, first)`.
fn element(offset: u128, step: u128, kind: &[char], value: &[char]) -> Result<Option<(Text, u128, u128)>, ()> {
    let Some(sz) = size(kind) else { return Ok(None) };
    if offset % sz != 0 || step % sz != 0 || step < sz {
        return Ok(None);
    }
    let mut kind = kind.to_vec();
    if full(NUM, 0).match_at(value, 0).is_some() {
        let k = st(&kind);
        let limit = match k.as_str() {
            "s8" => Some((0x7Fu128, "u8")),
            "s16" => Some((0x7FFF, "u16")),
            "s32" => Some((0x7FFFFFFF, "u32")),
            _ => None,
        };
        if let Some((lim, un)) = limit {
            let big = match number(value)? {
                Some(v) => v > lim,
                None => true,
            };
            if big {
                kind = cs(un);
            }
        }
    }
    Ok(Some((kind, step / sz, offset / sz)))
}

fn j(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|x| x.iter().copied()).collect()
}

fn run(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    if rg(r"\b(?:volatile|asm|__asm__)\b").search(slice(clean, part.opening, part.end), 0).is_some() {
        return Ok(vec![]);
    }
    let body = slice(clean, part.opening, part.end);
    let zero = rg(r"(?<=[;{}])\s*(?P<counter>$ID)\s*=\s*0\s*;\s*if\s*(?=\()");
    let loop_re = rg(r"\s*(?P<starts>(?:[A-Za-z_]\w*\s*=\s*[A-Za-z_]\w*\s*;\s*)+)do\s*(?=\{)");
    let while_re = rg(r"\s*while\s*(?=\()");
    let brace_re = rg(r"\s*\{");
    let else_re = rg(r"\s*else\b");
    let shut_re = full(r"\s*;\s*\}", 0);
    let starts_re = rg(r"($ID)\s*=\s*($ID)\s*;");
    let ident_full = full(r"$ID", 0);
    let value_re = full(r"-?$NUM|$ID", 0);
    for head in finditer(&zero, clean, part.opening, part.end) {
        let counter = gn(clean, &head, &zero, "counter");
        let cstr = st(&counter);
        let (head_start, opened) = (head[0].unwrap(), head[1].unwrap());
        let closed = close(clean, opened, '(', ')');
        let brace = closed.and_then(|c| brace_re.match_at(clean, c));
        let end = brace.as_ref().and_then(|b| close(clean, b[1].unwrap() - 1, '{', '}'));
        let (Some(closed), Some(brace), Some(end)) = (closed, brace, end) else { continue };
        if else_re.match_at(slice_from(clean, end), 0).is_some() {
            continue;
        }
        let Some(guarded) = loop_re.match_at(clean, brace[1].unwrap()) else { continue };
        let g_end = guarded[1].unwrap();
        let loop_end = close(clean, g_end, '{', '}');
        let tail = loop_end.and_then(|l| while_re.match_at(clean, l));
        let test_end = tail.as_ref().and_then(|t| close(clean, t[1].unwrap(), '(', ')'));
        let (Some(loop_end), Some(tail), Some(test_end)) = (loop_end, tail, test_end) else { continue };
        if shut_re.match_at(slice(clean, test_end, end), 0).is_none() {
            continue;
        }
        let inner = slice(clean, g_end + 1, loop_end - 1);
        if inner.contains(&'{') {
            continue;
        }
        let starts_text = gn(clean, &guarded, &loop_re, "starts");
        let starts: Vec<(Text, Text)> =
            starts_re.find_all(&starts_text).iter().map(|c| (starts_text[c[2].unwrap()..c[3].unwrap()].to_vec(), starts_text[c[4].unwrap()..c[5].unwrap()].to_vec())).collect();
        let mut bases: Vec<(Text, Text)> = vec![];
        for (k, v) in &starts {
            match bases.iter_mut().find(|(x, _)| x == k) {
                Some(slot) => slot.1 = v.clone(),
                None => bases.push((k.clone(), v.clone())),
            }
        }
        let base_names: Vec<Text> = bases.iter().map(|b| b.0.clone()).collect();
        if bases.len() != starts.len() || has(&base_names, &counter) {
            continue;
        }
        let statements: Vec<Text> = inner.split(|&c| c == ';').filter(|s| !strip(s).is_empty()).map(|s| strip(s).to_vec()).collect();
        let Some((temps, stores, steps)) = walk(&statements, &counter, &base_names, body)? else { continue };
        let span = slice(clean, head_start, end);
        let mut locals: Vec<Text> = base_names.clone();
        locals.extend(temps.iter().map(|t| t.0.clone()));
        let mut good = true;
        for local in &locals {
            let w = rg(&format!(r"\b{}\b", st(local)));
            if declaration(body, local).is_none() || w.find_all(body).len() != w.find_all(span).len() + 1 {
                good = false;
                break;
            }
        }
        if !good {
            continue;
        }
        let guard = strip(slice(source, opened + 1, closed - 1)).to_vec();
        let test_text = strip(slice(source, tail[1].unwrap() + 1, test_end - 1)).to_vec();
        let test_re = full(&format!(r"{cstr}\s*<\s*(?P<bound>.+)"), DOTALL);
        let Some(test) = test_re.match_at(&test_text, 0) else { continue };
        let mut forbidden = locals.clone();
        forbidden.push(counter.clone());
        if bases.iter().any(|(_, v)| has(&forbidden, v)) {
            continue;
        }
        let (mut lvalues, mut values): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
        for (base, offset, kind, value) in &stores {
            let step = steps.iter().find(|(k, _)| k == base).unwrap().1;
            let Some((kind, stride, first)) = element(*offset, step, kind, value)? else { break };
            if value_re.match_at(value, 0).is_none() || has(&forbidden, value) {
                break;
            }
            let mut index = if stride == 1 { cstr.clone() } else { format!("{cstr} * {stride}") };
            if first != 0 {
                index += &format!(" + {}", if first > 9 { format!("{first:#x}") } else { first.to_string() });
            }
            let basename = &bases.iter().find(|(k, _)| k == base).unwrap().1;
            lvalues.push(cs(&format!("(({} *) {})[{}]", st(&kind), st(basename), index)));
            values.push(value.clone());
        }
        if lvalues.len() != stores.len() {
            continue;
        }
        let indent_re = rg(r"(?m)^[ \t]*(?=if\b)");
        let indent: Text = match indent_re.search(slice(source, head_start, opened), 0) {
            Some(c) => slice(source, head_start, opened)[c[0].unwrap()..c[1].unwrap()].to_vec(),
            None => cs("    "),
        };
        let unit = j(&[&indent, &cs("    ")]);
        let one = |l: &Text, v: &Text| j(&[&unit, l, &cs(" = "), v, &cs(";\n")]);
        let mut bodies: Vec<Text> = vec![lvalues.iter().zip(&values).flat_map(|(l, v)| one(l, v)).collect()];
        let mut distinct: Vec<&Text> = vec![];
        for v in &values {
            if !distinct.contains(&v) {
                distinct.push(v);
            }
        }
        if lvalues.len() > 1 && distinct.len() == 1 {
            let chain = |order: Vec<&Text>| -> Text {
                let joined: Text = order.iter().enumerate().flat_map(|(i, l)| if i == 0 { l.to_vec() } else { j(&[&cs(" = "), l]) }).collect();
                j(&[&unit, &joined, &cs(" = "), &values[0], &cs(";\n")])
            };
            bodies.insert(0, chain(lvalues.iter().rev().collect()));
            bodies.push(chain(lvalues.iter().collect()));
        }
        let mut children: Vec<(String, Text)> = vec![];
        let test_bound = strip(&gn(&test_text, &test, &test_re, "bound")).to_vec();
        for bound in bounds(&guard, &test_bound, &counter, body) {
            for text in &bodies {
                let lp = cs(&format!(
                    "\n{ind}for ({c} = 0; {c} < {b}; {c}++) {{\n{t}{ind}}}",
                    ind = st(&indent),
                    c = cstr,
                    b = st(&bound),
                    t = st(text)
                ));
                let mut child = j(&[slice(source, 0, head_start), &lp, slice_from(source, end)]);
                for local in &locals {
                    if let Some(hit) = declaration(slice_from(&child, part.opening), local) {
                        let at = part.opening + hit.start;
                        child = j(&[slice(&child, 0, at), slice_from(&child, part.opening + hit.end)]);
                    }
                }
                children.push((FAMILY.to_string(), child));
            }
        }
        let _ = &ident_full;
        if !children.is_empty() {
            return Ok(children);
        }
    }
    Ok(vec![])
}

/// `variants(source, name)`; `None` where Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_cursor_fill_loop.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
