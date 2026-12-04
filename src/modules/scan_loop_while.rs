//! scan_loop_while.py: m2c's rotated two-test scan loop written back as `while (A || B) i++;` over a record view of the table.
//! `variants` answers `None` (ni) where Python raises: `int(text, 0)` of a number with a suffix or a leading zero (`0x10U`, `010`).
use super::csource::{sub_with, strip};
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, slice_from};
use super::wave3_m_util::{int0, join};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

const FAMILY: &str = "scan_loop_while";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
const TYPE: &str = "u8|s8|u16|s16|u32|s32";

type Text = Vec<char>;
/// `Err(())`: Python raises (ni).
type R<T> = Result<T, ()>;

fn size_of(kind: &str) -> i128 { match kind { "u8" | "s8" => 1, "u16" | "s16" => 2, _ => 4 } }
fn pat(p: &str) -> Regex {
    rx(&[&cs(&p.replace("@I", IDENT).replace("@N", NUMBER).replace("@T", TYPE))], 0)
}
fn st(x: &[char]) -> String { x.iter().collect() }
fn t(s: &str) -> Text { cs(s) }
fn cap<'a>(text: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (m.get(2 * n).copied().flatten(), m.get(2 * n + 1).copied().flatten()) { (Some(a), Some(b)) => Some(&text[a..b]), _ => None }
}
/// `int(text, 0)`.
fn int_0(s: &[char]) -> R<i128> {
    match int0(s) { Ok(Some(v)) if v <= i128::MAX as u128 => Ok(v as i128), _ => Err(()) }
}

/// `_plain`: the text without spaces, casts and parentheses; a dereference keeps its type as `*[type]`.
fn plain(text: &[char]) -> Text {
    let text = sub_with(&pat(r"\s+"), text, |_, _| vec![]);
    let text = sub_with(&pat(r"\*\(*\((@T)\*\)"), &text, |s, m| join(&[&t("*["), cap(s, m, 1).unwrap(), &t("]")]));
    let text = sub_with(&pat(r"\((?:(?:@T|char|void)\**)\)"), &text, |_, _| vec![]);
    text.into_iter().filter(|&c| c != '(' && c != ')').collect()
}

/// (other, type, offset, field is on the left)
type Test = (Text, String, i128, bool);

/// `_test(plain, base)`.
fn test(pl: &[char], base: &[char]) -> R<Option<Test>> {
    let b = st(&escape(base));
    let field = format!(r"\*\[(?P<type>@T)\]{b}(?:\+(?P<offset>@N))?");
    let other = r"(?P<other>@I|@N)";
    // first pattern: other < field (groups other 1, type 2, offset 3); second: field < other (type 1, offset 2, other 3)
    let p1 = pat(&format!(r"(?:{other}<{field})\Z"));
    if let Some(h) = p1.match_at(pl, 0) {
        let off = match cap(pl, &h, 3) { Some(o) => int_0(o)?, None => 0 };
        return Ok(Some((cap(pl, &h, 1).unwrap().to_vec(), st(cap(pl, &h, 2).unwrap()), off, false)));
    }
    let p2 = pat(&format!(r"(?:{field}<{other})\Z"));
    if let Some(h) = p2.match_at(pl, 0) {
        let off = match cap(pl, &h, 2) { Some(o) => int_0(o)?, None => 0 };
        return Ok(Some((cap(pl, &h, 3).unwrap().to_vec(), st(cap(pl, &h, 1).unwrap()), off, true)));
    }
    Ok(None)
}

/// `_block(clean, at)`: (opening, end) of the braces starting at or after `at`, only blanks before them.
fn block(clean: &[char], at: usize) -> Option<(usize, usize)> {
    let rest = slice_from(clean, at);
    let opening = at + rest.iter().position(|&c| !py_isspace(c)).unwrap_or(rest.len());
    if clean.get(opening) != Some(&'{') { return None; }
    close(clean, opening, '{', '}').map(|e| (opening, e))
}

/// `_condition(plain)`: (first test, second test, flag, bound).
fn condition(pl: &[char]) -> Option<(Text, Text, Option<Text>, Option<Text>)> {
    let h = pat(r"(?:(?P<a>[^|]+)\|\|(?:(?P<flag>@I)=0U?<(?P<n>@N)U?,(?P<b>[^|,]+?)!=0|(?P<c>[^|,=]+)))\Z").match_at(pl, 0)?;
    let second = cap(pl, &h, 4).or(cap(pl, &h, 5))?.to_vec();
    Some((cap(pl, &h, 1)?.to_vec(), second, cap(pl, &h, 2).map(|x| x.to_vec()), cap(pl, &h, 3).map(|x| x.to_vec())))
}

/// `_loop(clean, begin, end)`: (steps, skip test, repeat test, after).
fn loop_parts(clean: &[char], begin: usize, end: usize) -> Option<(Text, Text, Text, Text)> {
    let head = pat(r"\s*do\s*").match_at(slice(clean, begin, end), 0)?;
    let outer = block(clean, begin + head[1].unwrap())?;
    let ih = pat(r"\s*for\s*\(\s*;\s*;\s*\)").match_at(slice(clean, outer.0 + 1, outer.1 - 1), 0)?;
    let inner = block(clean, outer.0 + 1 + ih[1].unwrap())?;
    if !strip(slice(clean, inner.1, outer.1 - 1)).is_empty() { return None; }
    let body = slice(clean, inner.0 + 1, inner.1 - 1);
    let skip = pat(r"\bif\s*\(").search(body, 0)?;
    let paren = skip[1].unwrap() - 1;
    let paren_end = close_paren(body, paren)?;
    pat(r"(?:\s*\{\s*continue\s*;\s*\}\s*break\s*;\s*)\Z").match_at(slice_from(body, paren_end), 0)?;
    let tail = pat(r"\s*while\s*\(").match_at(slice(clean, outer.1, end), 0)?;
    let start = outer.1 + tail[1].unwrap() - 1;
    let stop = close_paren(clean, start)?;
    let rest = pat(r"\s*;").match_at(slice(clean, stop, end), 0)?;
    Some((body[..skip[0].unwrap()].to_vec(), slice(body, paren + 1, paren_end - 1).to_vec(), slice(clean, start + 1, stop - 1).to_vec(),
          slice(clean, stop + rest[1].unwrap(), end).to_vec()))
}

/// `_record(name, fields, stride)`.
fn record(name: &str, fields: &[(i128, String)], stride: i128) -> Option<Text> {
    let mut sorted = fields.to_vec();
    sorted.sort();
    let (mut members, mut at): (Vec<String>, i128) = (vec![], 0);
    for (offset, kind) in &sorted {
        if *offset < at || offset % size_of(kind) != 0 { return None; }
        if *offset > at { members.push(format!("u8 pad{at:X}[{}];", offset - at)); }
        members.push(format!("{kind} f{offset:X};"));
        at = offset + size_of(kind);
    }
    if at > stride { return None; }
    if stride > at { members.push(format!("u8 pad{at:X}[{}];", stride - at)); }
    Some(t(&format!("typedef struct {{ {} }} {name};\n", members.join(" "))))
}

fn site(source: &[char], part: &View, hit: &[Option<usize>]) -> R<Option<(Text, (usize, usize, Text))>> {
    let clean = &part.clean;
    let index = st(cap(clean, hit, 1).unwrap());
    let paren = hit[1].unwrap() - 1;
    let Some(paren_end) = close_paren(clean, paren) else { return Ok(None) };
    let Some(blk) = block(clean, paren_end) else { return Ok(None) };
    if pat(r"\s*else\b").match_at(slice_from(clean, blk.1), 0).is_some() { return Ok(None); }
    let Some((first, second, flag, bound)) = condition(&plain(slice(clean, paren + 1, paren_end - 1))) else { return Ok(None) };
    let Some((steps, skip, repeat, after)) = loop_parts(clean, blk.0 + 1, blk.1 - 1) else { return Ok(None) };
    let steps = plain(&steps);
    let Some(step) = pat(r"(?P<i>\w+)(?:\+=1|\+\+|=(?P=i)\+1);").match_at(&steps, 0) else { return Ok(None) };
    if cap(&steps, &step, 1).unwrap() != index.chars().collect::<Vec<_>>().as_slice() { return Ok(None); }
    let rest = &steps[step[1].unwrap()..];
    let (p1, p2) = (
        pat(&format!(r"(?:(?P<p>@I)={index}\*(?P<s>@N);(?P=p)=(?P=p)\+&(?P<base>@I);)\Z")),
        pat(&format!(r"(?:(?P<p>@I)=&(?P<base>@I)\+{index}\*(?P<s>@N);)\Z")));
    let (pname, base, sval) = if let Some(h) = p1.match_at(rest, 0) {
        (cap(rest, &h, 1).unwrap().to_vec(), cap(rest, &h, 3).unwrap().to_vec(), cap(rest, &h, 2).unwrap().to_vec())
    } else if let Some(h) = p2.match_at(rest, 0) {
        (cap(rest, &h, 1).unwrap().to_vec(), cap(rest, &h, 2).unwrap().to_vec(), cap(rest, &h, 3).unwrap().to_vec())
    } else { return Ok(None) };
    let _stride = int_0(&sval)?;
    let stride = _stride;
    let after = plain(&after);
    if let Some(fl) = &flag {
        let bnd = bound.as_ref().unwrap();
        let trimmed: Text = bnd[..bnd.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1)].to_vec();
        if int_0(&trimmed)? <= 0 { return Ok(None); }
        if pat(&format!(r"(?:{}={index}<{}U?;)\Z", st(fl), st(&escape(bnd)))).match_at(&after, 0).is_none() { return Ok(None); }
    } else if !after.is_empty() { return Ok(None); }
    let name_s = st(&pname);
    let base_s = st(&base);
    let at_zero = |text: &[char]| -> Text {
        let p = sub_with(&pat(&format!(r"(?<![\w.>]){name_s}(?!\w)")), &plain(text), |_, _| t(&format!("&{base_s}")));
        let re2 = pat(&format!(r"<=(\*\[(?:@T)\]&{base_s}(?:\+@N)?)-1\Z"));
        sub_with(&re2, &p, |s, m| join(&[&t("<"), cap(s, m, 1).unwrap()]))
    };
    let amp: Text = t(&format!("&{base_s}"));
    let tests = [test(&first, &amp)?, test(&second, &amp)?];
    if tests.iter().any(|x| x.is_none()) { return Ok(None); }
    if [test(&at_zero(&skip), &amp)?, test(&at_zero(&repeat), &amp)?] != tests { return Ok(None); }
    let tests: Vec<Test> = tests.into_iter().map(|x| x.unwrap()).collect();
    if let Some(later) = pat(&format!(r"(?<![\w.>]){name_s}(?!\w)")).search(slice(clean, blk.1, part.end), 0) {
        if pat(r"\s*=(?!=)").match_at(slice_from(clean, blk.1 + later[1].unwrap()), 0).is_none() { return Ok(None); }
    }
    let mut fields: Vec<(i128, String)> = vec![];
    for (_, kind, offset, _) in &tests {
        match fields.iter().find(|(o, _)| o == offset) { Some((_, k)) => { if k != kind { return Ok(None); } } None => fields.push((*offset, kind.clone())) }
    }
    let (mut rec, mut number) = ("ScanEntry".to_string(), 1);
    while re(&format!(r"\b{rec}\b")).search(source, 0).is_some() { number += 1; rec = format!("ScanEntry{number}"); }
    let Some(typedef) = record(&rec, &fields, stride) else { return Ok(None) };
    let mut spelled = vec![];
    for (other, _, offset, field_first) in &tests {
        let read = format!("(({rec} *) &{base_s})[{index}].f{offset:X}");
        spelled.push(if *field_first { format!("{read} < {}", st(other)) } else { format!("{} < {read}", st(other)) });
    }
    let start = hit[2 * 2].unwrap();
    let ls = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: String = source[ls..start].iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    let mut text = format!("while ({} || {})\n{indent}{{\n{indent}    {index}++;\n{indent}}}", spelled[0], spelled[1]);
    if let Some(fl) = &flag { text += &format!("\n{indent}{} = {index} < {};", st(fl), st(bound.as_ref().unwrap())); }
    Ok(Some((typedef, (start, blk.1, t(&text)))))
}

/// `variants(source, name)`; `None`: Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let head_rx2 = rx(&[&cs(&format!(r"^[^\n;{{}}()]*(?<![\w.>]){}\s*\(", st(&escape(name))))], crate::pyre::MULTILINE);
    let Some(head) = head_rx2.search(slice(&part.clean, 0, part.opening), 0) else { return Some(vec![]) };
    let hs = head[0].unwrap();
    let mut children = vec![];
    let if_rx = pat(r"(?<![\w.>])(?P<index>@I)\s*=\s*0\s*;\s*(?P<head>if)\s*\(");
    for hit in finditer(&if_rx, &part.clean, part.opening, part.end) {
        if let Some((typedef, change)) = site(source, &part, &hit).ok()? {
            children.push((t(FAMILY), edit(source, &[(hs, hs, typedef), change])));
        }
    }
    children.truncate(3);
    Some(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scan_loop_while.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, x)| tuple(&[s(f), s(x)])))),
        _ => None,
    }
}
