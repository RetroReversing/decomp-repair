//! word_table_pointer_sum.py: a byte offset added to a pointer to an unknown (word) table symbol, read at the width the
//! target loads. Complete; `None` (`ni`) where Python raises (an integer literal `int(x, 0)` rejects or over 128 bits).
use super::asm_symbol_read_width::register_widths;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, re_m, slice_from, Edit};
use super::wave3_m_util::{grp, int0, lstrip, rstrip, strip};
use super::{cs, escape};
use crate::pyre::DOTALL;

type Text = Vec<char>;

const FAMILY: &str = "word_table_pointer_sum";
const LIMIT: usize = 6;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn full(p: &str) -> crate::pyre::Regex {
    re(&format!(r"(?:{p})\Z"))
}

fn size_of(width: &[char]) -> Option<u128> {
    match st(width).as_str() {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        _ => None,
    }
}

/// `int(text.rstrip('uUlL'), 0)`; `Err` where Python raises (or the value passes 128 bits).
fn number(text: &[char]) -> Result<u128, ()> {
    let end = text.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1);
    int0(&text[..end])?.ok_or(())
}

/// `_outer(text)`: `text` without the parentheses around all of it.
fn outer(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

/// `_split(text, operator)`: the two sides of the only top-level `operator`, or `None`.
fn split(text: &[char], operator: char) -> Option<(Text, Text)> {
    let (mut depth, mut found) = (0i64, vec![]);
    for (at, &c) in text.iter().enumerate() {
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        let prev = if at == 0 { None } else { Some(text[at - 1]) };
        let next = text.get(at + 1).copied();
        if depth == 0 && c == operator && prev != Some(operator) && next != Some(operator) && next != Some('=') && next != Some('>') {
            found.push(at);
        }
    }
    if found.len() == 1 {
        Some((strip(&text[..found[0]]).to_vec(), strip(&text[found[0] + 1..]).to_vec()))
    } else {
        None
    }
}

/// `_scaled(offset)`: `(index, stride, add)`; the outer `Err` is a Python raise.
fn scaled(offset: &[char]) -> Result<Option<(Text, u128, u128)>, ()> {
    let mut offset = outer(offset);
    let mut add = 0u128;
    let number_full = full(NUMBER);
    for operator in ['|', '+'] {
        if let Some((left, right)) = split(&offset, operator) {
            if number_full.match_at(&right, 0).is_some() {
                add = number(&right)?;
                offset = outer(&left);
                break;
            }
        }
    }
    for (operator, spelled) in [('*', r"\*"), ('<', "<<")] {
        let pat = super::rx(&[&cs(&format!(r"(?:({IDENT}|\(.*\))\s*{spelled}\s*({NUMBER}))\Z"))], DOTALL);
        let Some(hit) = pat.match_at(&offset, 0) else { continue };
        let index = grp(&offset, &hit, 1).unwrap().to_vec();
        if index[0] == '(' && close(&index, 0, '(', ')') != Some(index.len()) {
            continue;
        }
        let by = number(grp(&offset, &hit, 2).unwrap())?;
        if operator == '<' && by > 29 {
            return Ok(None);
        }
        let stride = if operator == '*' { by } else { 1u128 << by };
        if stride == 0 || add >= stride {
            return Ok(None);
        }
        return Ok(Some((index, stride, add)));
    }
    Ok(None)
}

type Span = (usize, usize);

fn holders(part: &View, symbol: &[char]) -> Vec<(Text, Span)> {
    let mut found: Vec<(Text, Span)> = vec![];
    let sym = esc(symbol);
    let pat = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*&\s*{sym}\s*;[ \t]*\n"));
    let body_start = part.opening + 1;
    for hit in finditer(&pat, &part.clean, 0, part.end) {
        if hit[0].unwrap() < body_start {
            continue;
        }
        let local = grp(&part.clean, &hit, 1).unwrap().to_vec();
        let l = esc(&local);
        let assigned = re(&format!(r"(?<![\w.>*]){l}\s*(?:=(?!=)|\+=|-=|\+\+|--)|(?&)\s*{l}\b")).find_all(part.body()).len();
        if assigned == 1 {
            let span = (hit[0].unwrap(), hit[1].unwrap());
            match found.iter_mut().find(|(k, _)| *k == local) {
                Some(slot) => slot.1 = span,
                None => found.push((local, span)),
            }
        }
    }
    found
}

type Read = (usize, usize, Text, Text);

fn reads(part: &View, symbol: &[char], holders: &[(Text, Span)]) -> Option<Vec<Read>> {
    let clean = &part.clean;
    let mut names = vec![format!(r"(?&)\s*{}\b", esc(symbol))];
    names.extend(holders.iter().map(|(l, _)| format!(r"{}\b", st(l))));
    let names = full(&names.join("|"));
    let tail_re = re(r"\s*(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--|\[|\.|->)");
    let mut found = vec![];
    for star in finditer(&re(r"\*\s*(?=\()"), clean, 0, part.end) {
        let (s0, s1) = (star[0].unwrap(), star[1].unwrap());
        if s0 <= part.opening {
            continue;
        }
        let before = rstrip(&clean[part.opening..s0]);
        let ok = match before.last() {
            None => true,
            Some(c) => "=(,;{}+-*/&|^<>!?:".contains(*c),
        };
        if !ok && !before.ends_with(&cs("return")) {
            continue;
        }
        let stop = match close(clean, s1, '(', ')') {
            Some(p) if p != 0 => p,
            _ => continue,
        };
        if tail_re.match_at(slice_from(clean, stop), 0).is_some() {
            continue;
        }
        let inner = &clean[s1 + 1..stop - 1];
        let Some(sides) = split(&outer(inner), '+') else { continue };
        for (held, offset) in [(&sides.0, &sides.1), (&sides.1, &sides.0)] {
            let spelled = outer(held);
            if names.match_at(&spelled, 0).is_some() {
                let holder = if spelled.first() == Some(&'&') {
                    let mut t = cs("&");
                    t.extend_from_slice(symbol);
                    t
                } else {
                    spelled
                };
                found.push((s0, stop, holder, outer(offset)));
                break;
            }
        }
    }
    Some(found)
}

fn bytes_group(width: &[char], reads: &[Read]) -> Vec<Edit> {
    reads
        .iter()
        .map(|(a, b, holder, offset)| {
            let mut t = cs("*(");
            t.extend_from_slice(width);
            t.extend(cs(" *) ((u8 *) "));
            t.extend_from_slice(holder);
            t.extend(cs(" + ("));
            t.extend_from_slice(offset);
            t.extend(cs("))"));
            (*a, *b, t)
        })
        .collect()
}

fn elements(part: &View, symbol: &[char], width: &[char], declaration: Span, holders: &[(Text, Span)], reads: &[Read]) -> Result<Option<Vec<Edit>>, ()> {
    let size = size_of(width).unwrap();
    let mut edits: Vec<Edit> = vec![];
    for (start, stop, _holder, offset) in reads {
        let Some((index, stride, add)) = scaled(offset)? else { return Ok(None) };
        if stride % size != 0 || add % size != 0 {
            return Ok(None);
        }
        let (by, plus) = (stride / size, add / size);
        let mut element = index.clone();
        if by != 1 {
            element.extend(cs(&format!(" * {by}")));
        }
        if plus != 0 {
            element = if by != 1 {
                let mut t = cs("(");
                t.extend(element);
                t.extend(cs(&format!(") + {plus}")));
                t
            } else {
                let mut t = element;
                t.extend(cs(&format!(" + {plus}")));
                t
            };
        }
        let mut t = symbol.to_vec();
        t.push('[');
        t.extend(element);
        t.push(']');
        edits.push((*start, *stop, t));
    }
    let mut inside: Vec<Span> = reads.iter().map(|r| (r.0, r.1)).collect();
    inside.extend(holders.iter().map(|h| h.1));
    let mut alt = vec![esc(symbol)];
    alt.extend(holders.iter().map(|(l, _)| st(l)));
    let clean = &part.clean;
    for m in finditer(&re(&format!(r"\b(?:{})\b", alt.join("|"))), clean, 0, part.end) {
        let (at, mend) = (m[0].unwrap(), m[1].unwrap());
        if (declaration.0 <= at && at < declaration.1) || inside.iter().any(|&(a, b)| a <= at && at < b) {
            continue;
        }
        let local = &clean[at..mend];
        if holders.iter().any(|(l, _)| l == local) && rstrip(&clean[..at]).last() == Some(&'*') && lstrip(&clean[mend..]).first() == Some(&';') {
            continue;
        }
        return Ok(None);
    }
    let mut decl = cs("extern ");
    decl.extend_from_slice(width);
    decl.push(' ');
    decl.extend_from_slice(symbol);
    decl.extend(cs("[];"));
    edits.push((declaration.0, declaration.1, decl));
    for (local, span) in holders {
        edits.push((span.0, span.1, vec![]));
        let line = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*\*\s*{}\s*;[ \t]*\n", esc(local))).search(&clean[..part.end.min(clean.len())], 0);
        if let Some(l) = line {
            if l[0].unwrap() > part.opening {
                edits.push((l[0].unwrap(), l[1].unwrap(), vec![]));
            }
        }
    }
    Ok(Some(edits))
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let widths = register_widths(asm, false);
    let (mut byte_groups, mut element_groups): (Vec<Vec<Edit>>, Vec<Vec<Edit>>) = (vec![], vec![]);
    let declaration = re_m(r"^[ \t]*extern\s+(?:s32|u32|int|M2C_UNK)\s+([A-Za-z_]\w*)\s*;");
    for d in declaration.find_all(&part.clean) {
        let symbol = grp(&part.clean, &d, 1).unwrap().to_vec();
        let Some(width) = widths.get(&symbol) else { continue };
        if size_of(width).is_none() {
            continue;
        }
        let hs = holders(&part, &symbol);
        let mut rs = vec![];
        for r in reads(&part, &symbol, &hs)? {
            if scaled(&r.3).ok()?.is_some() {
                rs.push(r);
            }
        }
        if rs.is_empty() {
            continue;
        }
        byte_groups.push(bytes_group(width, &rs));
        if let Some(edits) = elements(&part, &symbol, width, (d[0].unwrap(), d[1].unwrap()), &hs, &rs).ok()? {
            element_groups.push(edits);
        }
    }
    let mut children: Vec<Text> = vec![];
    for groups in [&element_groups, &byte_groups] {
        if groups.len() > 1 {
            let mut all: Vec<Edit> = groups.iter().flatten().cloned().collect();
            all.sort();
            children.push(edit(source, &all));
        }
        for g in groups.iter() {
            let mut e = g.clone();
            e.sort();
            children.push(edit(source, &e));
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for c in children {
        if !uniq.contains(&c) {
            uniq.push(c);
        }
    }
    let mut out: Vec<(String, Text)> = uniq.into_iter().filter(|c| c != source).map(|c| (FAMILY.to_string(), c)).collect();
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_table_pointer_sum.variants" => {
            let asm = a.get(2).map_or(vec![], |h| text(h));
            let r = variants(&text(a[0]), &text(a[1]), &asm)?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
