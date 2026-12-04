//! second_field_read.py: a field read once into a local and used twice, read again (a second local) after an
//! intervening store. Complete; `variants` answers `ni` where Python raises (a huge offset, a refused statement range, or
//! a declaration edit that cannot be built).
use super::arm_block_support::statements;
use super::hand_found_support::{
    blocks, calls_in, copy_source, declare, declaring, fields, fresh, instructions, local_type, memory, mentions_of, simple,
    store_target, writes, Field, LOADS,
};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{group, re};
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape};
use crate::pyre::DOTALL;

type Text = Vec<char>;

const FAMILY: &str = "second_field_read";
const LATE_FAMILY: &str = "second_field_read_late";
const LIMIT: usize = 6;
const MAX_USES: usize = 3;
const WINDOW: usize = 3;

fn esc(n: &[char]) -> String {
    escape(n).iter().collect()
}

/// `evidence(asm)`: offsets of the fields the target loads and copies at once; `Err` where Python raises.
pub fn evidence(asm: &[char]) -> Result<Vec<i128>, ()> {
    let ops = instructions(asm);
    let mut found: Vec<i128> = vec![];
    for (index, (op, args)) in ops.iter().enumerate() {
        let o: String = op.iter().collect();
        if !LOADS.contains(&o.as_str()) || args.len() != 2 { continue; }
        let Some((offset, _)) = memory(&args[1])? else { continue };
        for (later, later_args) in ops.iter().skip(index + 1).take(WINDOW) {
            if let Some((d, s)) = copy_source(later, later_args) {
                if s == args[0] && d != args[0] {
                    if !found.contains(&offset) { found.push(offset); }
                    break;
                }
            }
            if later_args.first().is_some_and(|a| *a == args[0]) { break; }
        }
    }
    Ok(found)
}

enum StoreLv {
    No,
    Name,
    Field(Field),
}

fn store_lvalue(text: &[char]) -> Option<StoreLv> {
    if !simple(text) || !calls_in(text, &[cs("M2C_FIELD"), cs("sizeof")]).is_empty() { return Some(StoreLv::No); }
    let Some(stored) = store_target(text) else { return Some(StoreLv::No) };
    let lvalue = stored.0;
    if fullmatch(&[&cs(IDENT)], 0, &lvalue).is_some() { return Some(StoreLv::Name); }
    let written = fields(&lvalue, 0, None).ok()?;
    let mut n = lvalue.len();
    while n > 0 && crate::scan::py_isspace(lvalue[n - 1]) { n -= 1; }
    Some(match written.into_iter().next() {
        Some(f) if f.start == 0 && f.end == n => StoreLv::Field(f),
        _ => StoreLv::No,
    })
}

fn passes(text: &[char], base: &[char], field: &Field) -> Option<bool> {
    Some(match store_lvalue(text)? {
        StoreLv::Name => true,
        StoreLv::No => false,
        StoreLv::Field(f) => f.base == base && !f.overlaps(field),
    })
}

fn line_indent(source: &[char], at: usize) -> Text {
    let start = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, header='', arch='mips', asm='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    if arch != cs("mips").as_slice() { return Some(vec![]); }
    let wanted = evidence(asm).ok()?;
    let part = if !wanted.is_empty() { view(source, name) } else { None };
    let Some(part) = part else { return Some(vec![]) };
    if part.body().iter().all(|&c| crate::scan::py_isspace(c)) { return Some(vec![]); }
    let clean = &part.clean;
    let mut taken: Vec<Text> = vec![];
    for t in [source, header] {
        for m in re(IDENT).find_all(t) { taken.push(group(t, &m, 0).to_vec()); }
    }
    let mut children: Vec<(String, Text)> = vec![];
    for (lo, hi) in blocks(&part)? {
        let spans = statements(clean, lo as isize, hi as isize)?;
        for (index, &(start, end)) in spans.iter().enumerate() {
            let piece = &clean[start..end];
            let Some(read) = fullmatch(&[&cs(&format!(r"({IDENT})\s*=\s*(M2C_FIELD\(.*\))\s*;"))], DOTALL, piece) else { continue };
            let local = group(piece, &read, 1).to_vec();
            let found = fields(clean, start, Some(end)).ok()?;
            if found.len() != 1 || found[0].end != start + read[5].unwrap() || !wanted.contains(&found[0].offset) { continue; }
            let field = &found[0];
            let Some(kind) = local_type(&part, &local) else { continue };
            if kind.is_empty() || kind.iter().any(|&c| c == '[' || c == ']') { continue; }
            if mentions_of(&clean[part.opening + 1..start], &local).len() != 1 { continue; }
            let everywhere = mentions_of(&clean[start..part.end - 1], &local);
            children.extend(make_children(source, &part, &spans, index, &local, field, piece, &kind, everywhere.len(), &taken)?);
        }
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for c in children {
        if !uniq.contains(&c) { uniq.push(c); }
    }
    uniq.truncate(LIMIT);
    Some(uniq)
}

#[allow(clippy::too_many_arguments)]
fn make_children(
    source: &[char], part: &View, spans: &[(usize, usize)], index: usize, local: &[char], field: &Field, read_text: &[char],
    kind: &[char], everywhere: usize, taken: &[Text],
) -> Option<Vec<(String, Text)>> {
    let clean = &part.clean;
    let text_of = |at: usize| &clean[spans[at].0..spans[at].1];
    let mut store: Option<usize> = None;
    for at in (index + 1)..spans.len() {
        if !mentions_of(text_of(at), local).is_empty() || !passes(text_of(at), &field.base, field)? { return Some(vec![]); }
        if matches!(store_lvalue(text_of(at))?, StoreLv::Field(_)) {
            store = Some(at);
            break;
        }
    }
    let Some(store) = store else { return Some(vec![]) };
    let uses: Vec<usize> = ((store + 1)..spans.len()).filter(|&at| !mentions_of(text_of(at), local).is_empty()).collect();
    if !(2..=4).contains(&uses.len()) { return Some(vec![]); }
    if everywhere != 1 + uses.iter().map(|&at| mentions_of(text_of(at), local).len()).sum::<usize>() { return Some(vec![]); }
    if uses.iter().any(|&at| !simple(text_of(at)) || writes(text_of(at), local)) { return Some(vec![]); }
    let new = fresh(local, taken, &cs("2"));
    let declaration = declare(source, part, &[declaring(kind, &new)])?;
    let trimmed = super::wave3_m_util::strip(read_text);
    let reread: Text = if trimmed.starts_with(local) && trimmed.get(local.len()).is_none_or(|&c| !(c.is_alphanumeric() || c == '_')) {
        let mut t = new.clone();
        t.extend_from_slice(&trimmed[local.len()..]);
        t
    } else {
        trimmed.to_vec()
    };
    let local_re = re(&format!(r"(?<![\w.>]){}\b", esc(local)));
    let mut out = vec![];
    let mut late = false;
    for &at in uses.iter().take(MAX_USES) {
        for b in (store + 1)..at {
            if !passes(text_of(b), &field.base, field)? { return Some(out); }
        }
        let (a, b) = spans[at];
        let replaced = sub(&local_re, &new, &source[a..b], 0);
        let after = spans[store].1;
        let indent = line_indent(source, spans[store].0);
        out.push((FAMILY.to_string(), edit(source, &[declaration.clone(), (after, after, join(&[&cs("\n"), &indent, &reread])), (a, b, replaced.clone())])));
        if at > store + 1 && !late {
            late = true;
            let indent_use = line_indent(source, a);
            out.push((LATE_FAMILY.to_string(), edit(source, &[declaration.clone(), (a, b, join(&[&reread, &cs("\n"), &indent_use, &replaced]))])));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "second_field_read.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
