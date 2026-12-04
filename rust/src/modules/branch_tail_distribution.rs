//! branch_tail_distribution.py: duplicate a small unsigned arithmetic/store tail across exhaustive, braced selecting arms
//! (`variants`, `measured_state_store_arms`, plus the readers `chain`, `unsigned_local`, `store_type`).
//! Complete for every argument except a flow-free corner: a Python `int(x, 0)` on a decimal with leading zeros (`measured_state_store_arms`
//! rows) and a `fields` overflow are handed back (`ni`).
use super::call_lifetime_repairs::block_path;
use super::csource::blank;
use super::integer_abi;
use super::integer_repair_support::{edit, integer, locals_for, view, View};
use super::narrow_store_repairs::{self, IDENT};
use super::pattern_repairs::{close, close_paren, group, re, re_m, slice, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, int0, strip};
use super::cs;
use std::collections::BTreeSet;

pub const FAMILIES: [&str; 1] = ["branch_packing_tail"];
pub const LIMIT: usize = 4;

type Out = Vec<(&'static str, Text)>;

fn match_at(pattern: &str, text: &[char], pos: usize) -> Option<Vec<Option<usize>>> {
    re(pattern).match_at(slice(text, pos, text.len()), 0)
}

/// `chain(part, start)`: the `(arms, end)` of a complete if / else-if / else chain of braced arms (at most four), else `None`.
pub fn chain(part: &View, start: usize) -> Option<(Vec<(usize, usize)>, usize)> {
    let clean = &part.clean;
    let mut arms: Vec<(usize, usize)> = vec![];
    let mut pos = start;
    for _ in 0..4 {
        let hit = match_at(r"if\s*\(", clean, pos)?;
        let cond = close_paren(clean, pos + hit[1].unwrap() - 1)?;
        let arm = match_at(r"\s*\{", clean, cond)?;
        let a = cond + arm[1].unwrap() - 1;
        let b = close(clean, a, '{', '}')?;
        arms.push((a, b));
        let other = match_at(r"\s*else\s*", clean, b)?;
        pos = b + other[1].unwrap();
        if clean.get(pos) == Some(&'{') {
            let end = close(clean, pos, '{', '}')?;
            arms.push((pos, end));
            return Some((arms, end));
        }
        match_at(r"if\b", clean, pos)?;
    }
    None
}

/// `unsigned_local(part, var, pos, header, arch)`: an unsigned 32-bit local that no macro hides and nothing takes the address of.
pub fn unsigned_local(part: &View, var: &[char], pos: usize, header: &[char], arch: Option<&[char]>) -> bool {
    let mut kind = narrow_store_repairs::scalar_type(part, var, pos, header, arch);
    if kind.is_none() {
        let path = block_path(part, pos);
        let before = slice(&part.clean, part.opening + 1, pos);
        let mut choices: Vec<(usize, Option<(u32, bool)>)> = vec![];
        let context = joined(header, &part.source);
        for hit in re(&format!(r"\b({IDENT}(?:[ \t]+{IDENT})*?)[ \t]+({IDENT}(?:\s*,\s*{IDENT})+)\s*;")).find_all(before) {
            let at = part.opening + 1 + hit[0].unwrap();
            let scope = block_path(part, at);
            let names = group(before, &hit, 2);
            let listed = re(IDENT).find_all(names).iter().any(|m| &names[m[0].unwrap()..m[1].unwrap()] == var);
            if listed && narrow_store_repairs::starts_with_path(&path, &scope) {
                choices.push((scope.len(), integer_abi::scalar(group(before, &hit, 1), &context, arch, &[])));
            }
        }
        if let Some(depth) = choices.iter().map(|c| c.0).max() {
            let kinds: Vec<Option<(u32, bool)>> = choices.iter().filter(|c| c.0 == depth).map(|c| c.1).collect();
            if kinds.len() == 1 {
                kind = kinds[0];
            }
        }
    }
    kind == Some((32, false))
        && !narrow_store_repairs::opaque_use(part, var, header)
        && re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{}\b", esc(var))).search(part.body(), 0).is_none()
}

/// `store_type(part, obj, member, pos, header, arch)`: `(bits, signed)` of a scalar member of the typedef'd record `obj` is declared as;
/// `None` for anything unknown (also an array member, which Python answers `None` for).
pub fn store_type(part: &View, obj: &[char], member: &[char], pos: usize, header: &[char], arch: Option<&[char]>) -> Option<(u32, bool)> {
    let declared = narrow_store_repairs::declared(part, obj, pos, header)?;
    let context = joined(header, &part.source[..part.opening]);
    let records: Vec<Text> = re(&format!(r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}\s*{}\s*;", esc(&declared.0)))
        .find_all(&context)
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    if records.len() != 1 || re(r"\b(?:volatile|union|__attribute__)\b|[:#]").search(&records[0], 0).is_some() {
        return None;
    }
    let mut members: Vec<(Text, Option<(u32, bool)>)> = vec![];
    for declaration in records[0].split(|&c| c == ';').filter(|d| !strip(d).is_empty()) {
        let hit = fullmatch(&[&cs(&format!(r"\s*({IDENT}(?:[ \t]+{IDENT})*?)[ \t]+(.+)"))], 0, declaration)?;
        let kind = integer_abi::scalar(group(declaration, &hit, 1), &context, arch, &[]);
        kind?;
        let rest = group(declaration, &hit, 2);
        for item in rest.split(|&c| c == ',') {
            let field = fullmatch(&[&cs(&format!(r"\s*({IDENT})\s*(\[\s*\d+\s*\])?\s*"))], 0, item)?;
            let key = group(item, &field, 1).to_vec();
            if members.iter().any(|m| m.0 == key) {
                return None;
            }
            members.push((key, if field[4].is_some() { None } else { kind }));
        }
    }
    members.into_iter().find(|m| m.0 == member).and_then(|m| m.1)
}

fn macro_names(header: &[char], source: &[char]) -> BTreeSet<Text> {
    let all = joined(header, source);
    re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&all).iter().map(|m| group(&all, m, 1).to_vec()).collect()
}

fn idents_set(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Result<Out, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let forbidden = r"\b(?:volatile|asm|__asm__|setjmp|longjmp|__LINE__|__attribute__|__cleanup__)\b";
    if re(forbidden).search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    // `'__LINE__' in source + '\n' + header`
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re(r"__LINE__").search(&both, 0).is_some() {
        return Ok(vec![]);
    }
    let macros = macro_names(header, source);
    let mut result: Out = vec![];
    let clean = &part.clean;
    let hits = re(r"\bif\s*\(").find_all(part.body());
    for hit in hits.iter().rev() {
        let start = part.opening + 1 + hit[0].unwrap();
        if re(r"\belse\s*$").search(&clean[..start], 0).is_some() {
            continue;
        }
        let Some((arms, end)) = chain(&part, start) else { continue };
        let mut bodies: Text = vec![];
        for (k, (a, b)) in arms.iter().enumerate() {
            if k > 0 {
                bodies.push('\n');
            }
            bodies.extend_from_slice(slice(clean, a + 1, b.saturating_sub(1)));
        }
        if re(r"\b(?:goto|return|break|continue|case|default|for|while|do|switch)\b|(?<![?:]):(?!:)").search(&bodies, 0).is_some() {
            continue;
        }
        let mut cursor = end;
        let mut scalars: Vec<Text> = vec![];
        for _ in 0..4 {
            let Some(op) = match_at(&format!(r"\s*({IDENT})\s*(\+=|\|=|\^=|&=|=(?!=))\s*({IDENT})(?:\s*<<\s*(\d+))?\s*;"), clean, cursor) else { break };
            let text = slice(clean, cursor, clean.len());
            if op[8].is_some() {
                let digits: Text = group(text, &op, 4).iter().copied().skip_while(|&c| c == '0').collect();
                if digits.len() > 2 || digits.iter().collect::<String>().parse::<u32>().map_or(false, |v| v >= 32) {
                    break;
                }
            }
            let (x, y) = (group(text, &op, 1), group(text, &op, 3));
            if !(unsigned_local(&part, x, cursor, header, arch) && unsigned_local(&part, y, cursor, header, arch)) {
                break;
            }
            scalars.push(x.to_vec());
            scalars.push(y.to_vec());
            cursor += op[1].unwrap();
        }
        let Some(store) = match_at(&format!(r"\s*({IDENT})(->|\.)({IDENT})\s*=(?!=)\s*({IDENT})\s*;"), clean, cursor) else { continue };
        let stext = slice(clean, cursor, clean.len());
        let (obj, access, member, value) = (group(stext, &store, 1), group(stext, &store, 2), group(stext, &store, 3), group(stext, &store, 4));
        if !unsigned_local(&part, value, cursor, header, arch) {
            continue;
        }
        let Some(declared) = narrow_store_repairs::declared(&part, obj, cursor, header) else { continue };
        if declared.1.is_empty() == (access == ['-', '>']) {
            continue;
        }
        if macros.contains(&declared.0) || store_type(&part, obj, member, cursor, header, arch).is_none() {
            continue;
        }
        let stop = cursor + store[1].unwrap();
        let mut names: BTreeSet<Text> = scalars.iter().cloned().collect();
        names.insert(obj.to_vec());
        names.insert(member.to_vec());
        names.insert(value.to_vec());
        let mut touched = idents_set(slice(clean, start, stop));
        touched.extend(names.iter().cloned());
        if touched.iter().any(|w| macros.contains(w)) || narrow_store_repairs::opaque_use(&part, obj, header) {
            continue;
        }
        if re(&format!(r"(?:^|[;{{}}])\s*(?:struct\s+)?{IDENT}(?:\s+\**\s*|\s*\*+\s*){IDENT}\s*(?=[=;,\[])")).search(&bodies, 0).is_some() {
            continue;
        }
        let alternatives: Vec<String> = names.iter().map(|n| esc(n)).collect();
        let alt = alternatives.join("|");
        if re(&format!(r"\b(?:{alt})\s*:(?!:)")).search(&bodies, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{IDENT}\s*\**\s*\(\s*\**\s*(?:{alt})\s*\)\s*(?=[=;,])")).search(&bodies, 0).is_some() {
            continue;
        }
        let text = strip(slice(source, end, stop));
        let mut changes: Vec<Edit> = vec![];
        for (_, b) in &arms {
            let mut ins = cs("\n");
            ins.extend_from_slice(text);
            ins.push('\n');
            changes.push((b - 1, b - 1, ins));
        }
        changes.push((end, stop, vec![]));
        result.push((FAMILIES[0], edit(source, &changes)));
        if result.len() >= LIMIT {
            break;
        }
    }
    Ok(dedup(result))
}

/// `int(text, 0)` of a literal with an optional sign: `Err` where Python raises or the value is beyond 128 bits.
fn py_int0(t: &[char]) -> Result<i128, Bail> {
    let (neg, rest) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let v = int0(rest).map_err(|_| Bail)?.ok_or(Bail)?;
    let v = i128::try_from(v).map_err(|_| Bail)?;
    Ok(if neg { -v } else { v })
}

fn state_store_witness(rows: &[(Text, Text, Text)], offset: i128, values: &[i128]) -> Result<bool, Bail> {
    for (index, (_, target, candidate)) in rows.iter().enumerate() {
        let (Some(left), Some(right)) = (fullmatch(&[&cs(r"sh (\$\w+), (0x[0-9a-f]+|[0-9]+)\((\$\w+)\)")], 0, target), fullmatch(&[&cs(r"sh (\$\w+), (0x[0-9a-f]+|[0-9]+)\((\$\w+)\)")], 0, candidate))
        else {
            continue;
        };
        if group(target, &left, 1) == group(candidate, &right, 1)
            || group(target, &left, 2) != group(candidate, &right, 2)
            || group(target, &left, 3) != group(candidate, &right, 3)
        {
            continue;
        }
        if py_int0(group(target, &left, 2))? != offset {
            continue;
        }
        for (_, earlier, _) in &rows[index.saturating_sub(3)..index] {
            let pattern = format!(r"addiu {}, \$zero, (-?0x[0-9a-f]+|-?[0-9]+)", esc(group(target, &left, 1)));
            if let Some(setup) = fullmatch(&[&cs(&pattern)], 0, earlier) {
                if values.contains(&py_int0(group(earlier, &setup, 1))?) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// `measured_state_store_arms(source, name, rows, header='')`: store each branch's selected constant at the arm end.
pub fn measured_state_store_arms(source: &[char], name: &[char], rows: &[(Text, Text, Text)], header: &[char]) -> Result<Out2, Bail> {
    let pat = cs(r"sh (\$\w+), (0x[0-9a-f]+|[0-9]+)\((\$\w+)\)");
    let full = |t: &[char]| fullmatch(&[&pat], 0, t).is_some();
    if !rows.iter().any(|(_, a, b)| full(a) && full(b) && a != b) {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:asm|__asm|__asm__|__LINE__)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let context = replace_all(&context, &cs("\\\n"), &cs(" "));
    let macros: Vec<Text> = re_m(r"^[ \t]*#\s*(?:define|undef)\s+([^\n]+)").find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let local_names: BTreeSet<Text> = locals_for(&part).iter().filter(|d| d.type_(&part) == cs("s16")).map(|d| d.name(&part).to_vec()).collect();
    let state = re(&format!(
        r"\s*(\*\(\(s16\s*\*\)\s*\(\(\(char\s*\*\)\s*({IDENT})\)\s*\+\s*(0[xX][0-9a-fA-F]+|[0-9]+)\)\))\s*=\s*({IDENT})\s*;"
    ));
    let clean = &part.clean;
    let mut result: Out2 = vec![];
    for hit in re(r"\bif\s*\(").find_all(part.body()) {
        let start = part.opening + 1 + hit[0].unwrap();
        if !matches!(strip_end_last(slice(clean, part.opening + 1, start)), Some('{' | '}' | ';')) {
            continue;
        }
        let Some((arms, end)) = chain(&part, start) else { continue };
        if arms.len() != 2 {
            continue;
        }
        let Some(tail) = state.match_at(clean, end) else { continue };
        let value = group(clean, &tail, 4);
        if !local_names.contains(value) {
            continue;
        }
        let word = word_re(value);
        if word.find_all(part.body()).len() != 4 {
            continue;
        }
        let base = group(clean, &tail, 2);
        if macros.iter().any(|m| {
            idents_set(m).iter().any(|w| w == value || w == base || w == &cs("s16")[..])
        }) {
            continue;
        }
        let choice = format!(r"{}\s*=\s*(0[xX][0-9a-fA-F]+|[0-9]+)\s*;", esc(value));
        let store = r"\*\(\(s32\s*\*\)[^;{}]*=\s*[^;{}]*;";
        let whole = format!(r"\s*(?:{choice}\s*{store}|{store}\s*{choice})\s*");
        let mut edits: Vec<Edit> = vec![];
        let mut values: Vec<i128> = vec![];
        let dst = group(clean, &tail, 1).to_vec();
        for (a, b) in &arms {
            let body = slice(clean, a + 1, b.saturating_sub(1));
            if fullmatch(&[&cs(&whole)], 0, body).is_none() {
                break;
            }
            let Some(assignment) = re(&choice).search(body, 0) else { break };
            let (left, right) = (a + 1 + assignment[0].unwrap(), a + 1 + assignment[1].unwrap());
            if slice(source, left, right) != slice(clean, left, right) {
                break;
            }
            let constant = group(body, &assignment, 1).to_vec();
            values.push(integer(&constant).ok_or(Bail)?);
            let mut ins = cs("    ");
            ins.extend_from_slice(&dst);
            ins.extend(cs(" = "));
            ins.extend_from_slice(&constant);
            ins.extend(cs(";\n"));
            edits.push((left, right, vec![]));
            edits.push((b - 1, b - 1, ins));
        }
        let distinct: BTreeSet<i128> = values.iter().copied().collect();
        if edits.len() != 4 || distinct.len() != 2 || *distinct.iter().max().unwrap() > 0x7fff {
            continue;
        }
        let tail_end = tail[1].unwrap();
        if slice(source, end, tail_end) != slice(clean, end, tail_end) {
            continue;
        }
        let offset = integer(group(clean, &tail, 3)).ok_or(Bail)?;
        if !state_store_witness(rows, offset, &values)? {
            continue;
        }
        edits.push((end, tail_end, vec![]));
        result.push((cs("branch_state_store"), edit(source, &edits)));
    }
    result.truncate(3);
    Ok(result)
}

type Out2 = Vec<(Text, Text)>;

fn strip_end_last(t: &[char]) -> Option<char> {
    super::pattern_repairs::rstrip(t).last().copied()
}

fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, list, s, text, tuple};
    let header = |k: usize| a.get(k).map_or(vec![], |h| if *h == "none" { vec![] } else { text(h) });
    Some(match name {
        "branch_tail_distribution.variants" => {
            let arch = a.get(3).and_then(|x| arch_of(x));
            match variants(&text(a[0]), &text(a[1]), &header(2), arch.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".to_string(),
            }
        }
        "branch_tail_distribution.chain" => "ni".to_string(),
        "branch_tail_distribution.measured_state_store_arms" => {
            let rows: Vec<(Text, Text, Text)> = items(a[2])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            match measured_state_store_arms(&text(a[0]), &text(a[1]), &rows, &header(3)) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
                Err(_) => "ni".to_string(),
            }
        }
        _ => "ni".to_string(),
    })
}
