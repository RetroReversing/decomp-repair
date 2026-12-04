//! byte_table_record_locals.py: a byte table's records reached through address locals and an index loaded afresh, written as
//! the record array. `variants` answers `Err(())` (`ni`) where `cast_offset_records.variants` does (its hand-backs).
use super::cast_offset_records;
use super::csource::{blank, find, strip, sub};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{find_text, finditer, group, re, re_m, slice, slice_from};
use super::wave3_m_util::{sub as sub_lit};
use super::cs;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "byte_table_record_locals";
const TAG: &str = "CastRow";
const KIND: &str = r"(?:u8|s8|u16|s16|u32|s32|f32)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn has_word(text: &[char], word: &[char]) -> bool {
    re(&format!(r"\b{}\b", st(word))).search(text, 0).is_some()
}

fn any_table(text: &[char], tables: &[Text]) -> bool {
    tables.iter().any(|t| has_word(text, t))
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_closing(text, start)`: the first index from `start` where the parenthesis depth is zero (so `start` itself when it is not `(`).
fn closing(text: &[char], start: usize) -> Option<usize> {
    let mut depth: i64 = 0;
    for at in start..text.len() {
        match text[at] {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(at);
        }
    }
    None
}

fn drop_local(body: &[char], local: &[char]) -> Text {
    let p = re_m(&format!(r"^[ \t]*(?:[\w]+[ \t]+)?[\w]+[ \t]*\**[ \t]*\b{}[ \t]*;[ \t]*\n", st(local)));
    sub_lit(&p, &[], body, 1)
}

fn assign_re() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>\]*])({IDENT})[ \t]*=(?!=)[ \t]*([^;{{}}=\n]+);"))
}

fn inline_pointer_locals(body: &[char], tables: &[Text]) -> Text {
    let mut body = body.to_vec();
    'again: loop {
        for found in finditer(&assign_re(), &body, 0, body.len()) {
            let local = group(&body, &found, 1).to_vec();
            let value = strip(group(&body, &found, 2)).to_vec();
            let Some(cast) = re(&format!(r"\(\s*({KIND})\s*\*\s*\)\s*(?=\()")).match_at(&value, 0) else { continue };
            if closing(&value, cast[1].unwrap()) != Some(value.len() - 1) {
                continue;
            }
            if !any_table(&value, tables) {
                continue;
            }
            let l = st(&local);
            let uses = finditer(&re(&format!(r"\(\s*\*\s*{l}\s*\)|\*\s*{l}\b(?=\s*=(?!=))")), &body, 0, body.len());
            if uses.len() != 1 || re(&format!(r"\b{l}\b")).find_all(&body).len() != 3 {
                continue;
            }
            let use_ = &uses[0];
            let mut inserted = cs("*(");
            inserted.extend(group(&value, &cast, 1));
            inserted.extend(cs(" *)"));
            inserted.extend(slice_from(&value, cast[1].unwrap()));
            let mut text = cat(&[slice(&body, 0, use_[0].unwrap()), &inserted, slice_from(&body, use_[1].unwrap())]);
            let whole = group(&body, &found, 0).to_vec();
            if let Some(at) = find_text(&text, &whole, 0) {
                text = cat(&[slice(&text, 0, at), slice_from(&text, at + whole.len())]);
            }
            body = drop_local(&text, &local);
            continue 'again;
        }
        return body;
    }
}

fn inline_address_locals(body: &[char], tables: &[Text]) -> Text {
    let mut body = body.to_vec();
    let mut values: Vec<(Text, Vec<Text>)> = vec![];
    for found in finditer(&assign_re(), &body, 0, body.len()) {
        let (local, value) = (group(&body, &found, 1).to_vec(), strip(group(&body, &found, 2)).to_vec());
        match values.iter_mut().find(|(k, _)| *k == local) {
            Some((_, v)) => v.push(value),
            None => values.push((local, vec![value])),
        }
    }
    let zero = cs("0");
    let bases: Vec<(Text, Text)> = values
        .iter()
        .filter_map(|(local, found)| {
            let kept: Vec<&Text> = found.iter().filter(|v| **v != zero).collect();
            (kept.len() == 1 && tables.contains(kept[0])).then(|| (local.clone(), kept[0].clone()))
        })
        .collect();
    for (local, table) in bases {
        let pair = re(&format!(r"\b{}[ \t]*\+[ \t]*({IDENT})\b", st(&local)));
        let mut partners: Vec<Text> = vec![];
        for m in pair.find_all(&body) {
            let g = group(&body, &m, 1).to_vec();
            if !partners.contains(&g) {
                partners.push(g);
            }
        }
        if partners.len() != 1 {
            continue;
        }
        let index = partners.pop().unwrap();
        let Some((_, vs)) = values.iter().find(|(k, _)| *k == index) else { continue };
        if vs.len() != 1 {
            continue;
        }
        let mut summed = cs("(");
        summed.extend(&vs[0]);
        summed.extend(cs(") + "));
        summed.extend(&table);
        let mut text = sub_lit(&pair, &summed, &body, 0);
        let mut broke = false;
        for gone in [&local, &index] {
            let removal = re(&format!(r"(?<![\w.>\]*]){}[ \t]*=(?!=)[^;{{}}\n]*;[ \t]*\n?", st(gone)));
            text = sub_lit(&removal, &[], &text, 0);
            text = drop_local(&text, gone);
            if has_word(&text, gone) {
                broke = true;
                break;
            }
        }
        if !broke {
            body = text;
        }
    }
    body
}

fn bare_widths(body: &[char], tables: &[Text]) -> Text {
    let mut edits: Vec<(usize, Text)> = vec![];
    let head_re = re(&format!(r"\(\s*{KIND}\s*\*"));
    let value_re = re(&format!(r"[ \t]*=[ \t]*\(*[ \t]*(?:\([ \t]*{KIND}[ \t]*\)[ \t]*)?\(*\*\s*\(\s*(u16|s16|u32|s32)\s*\*"));
    for found in finditer(&re_m(r"^[ \t]*\*(?=\()"), body, 0, body.len()) {
        let opening = found[1].unwrap();
        let Some(close) = closing(body, opening) else { continue };
        let address = slice(body, opening, close + 1);
        if head_re.match_at(address, 0).is_some() || !any_table(address, tables) {
            continue;
        }
        if let Some(value) = value_re.match_at(slice_from(body, close + 1), 0) {
            let mut cast = cs("(");
            cast.extend(group(slice_from(body, close + 1), &value, 1));
            cast.extend(cs(" *)"));
            edits.push((opening, cast));
        }
    }
    let mut body = body.to_vec();
    for (at, cast) in edits.into_iter().rev() {
        body = cat(&[slice(&body, 0, at), &cast, slice_from(&body, at)]);
    }
    body
}

fn hold_loads(body: &[char]) -> (Text, Vec<(Text, Text)>) {
    let mut body = body.to_vec();
    let mut held: Vec<(Text, Text)> = vec![];
    let mut at = 0;
    let head = re(&format!(r"\*\s*\(\s*({KIND})\s*\*\s*\)\s*\("));
    let after = re(r"[ \t]*\)?[ \t]*(?:\*|<<)[ \t]*(?:0x[0-9A-Fa-f]+|\d+)");
    loop {
        let Some(found) = head.search(&body, at) else { return (body, held) };
        let Some(close) = closing(&body, found[1].unwrap() - 1) else { return (body, held) };
        let (mut start, mut stop) = (found[0].unwrap(), close + 1);
        while start > 0 && body[start - 1] == '(' && stop < body.len() && body[stop] == ')' {
            start -= 1;
            stop += 1;
        }
        if after.match_at(slice_from(&body, stop), 0).is_some() {
            let text = slice(&body, found[0].unwrap(), close + 1).to_vec();
            let label = match held.iter().find(|(_, load)| *load == text) {
                Some((n, _)) => n.clone(),
                None => cs(&format!("__load{}", held.len())),
            };
            if !held.iter().any(|(n, _)| *n == label) {
                held.push((label.clone(), text));
            }
            body = cat(&[slice(&body, 0, start), &label, slice_from(&body, stop)]);
            at = start + label.len();
        } else {
            at = found[1].unwrap();
        }
    }
}

fn plain_addresses(body: &[char], tables: &[Text]) -> Text {
    let mut pieces: Text = vec![];
    let mut at = 0;
    let byte_cast = re(r"\(\s*(?:char|s8|u8)\s*\*\s*\)\s*");
    for found in finditer(&re(&format!(r"\*\s*\(\s*{KIND}\s*\*\s*\)\s*(?=\()")), body, 0, body.len()) {
        if found[0].unwrap() < at {
            continue;
        }
        let Some(close) = closing(body, found[1].unwrap()) else { continue };
        let address = slice(body, found[1].unwrap(), close + 1);
        if any_table(address, tables) {
            pieces.extend(slice(body, at, found[1].unwrap()));
            pieces.extend(sub(&byte_cast, address, &[]));
            at = close + 1;
        }
    }
    pieces.extend(slice_from(body, at));
    pieces
}

fn replace_all(text: &[char], from: &[char], to: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(from) {
            out.extend(to);
            i += from.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

fn contains(text: &[char], needle: &str) -> bool {
    find_text(text, &cs(needle), 0).is_some()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let head = slice(source, 0, sp.0);
    let hb = blank(header);
    let table_re = re_m(&format!(r"^[ \t]*extern[ \t]+(?:signed[ \t]+|unsigned[ \t]+)?(?:char|s8|u8)[ \t]+({IDENT})[ \t]*\[[ \t]*\][ \t]*;"));
    let blanked = blank(head);
    let tables: Vec<Text> = table_re
        .find_all(&blanked)
        .iter()
        .map(|m| group(&blanked, m, 1).to_vec())
        .filter(|t| !has_word(&hb, t))
        .collect();
    if tables.is_empty() {
        return Ok(vec![]);
    }
    let body = slice(source, sp.0, sp.1);
    if contains(body, "__load") {
        return Ok(vec![]);
    }
    let body = inline_pointer_locals(body, &tables);
    let body = inline_address_locals(&body, &tables);
    let body = bare_widths(&body, &tables);
    let (body, held) = hold_loads(&body);
    let body = plain_addresses(&body, &tables);
    if held.is_empty() {
        return Ok(vec![]);
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut made = cast_offset_records::variants(&cat(&[head, &body, slice_from(source, sp.1)]), name, header)?;
    made.truncate(2);
    for (family, text) in made {
        let used: Vec<&Text> = tables
            .iter()
            .filter(|t| contains(&text, &format!("extern {TAG}_{}Table {};", st(t), st(t))) || contains(&text, &format!("{TAG}_{} ", st(t))))
            .collect();
        if family != "cast_offset_records" || used.is_empty() {
            continue;
        }
        let mut text = text;
        for table in used {
            let tag = format!("{TAG}_{}", st(table));
            let whole = re(&format!("typedef struct {{\n    {tag} rows\\[1\\];\n}} {tag}Table;\nextern {tag}Table {};\n", st(table)));
            if whole.search(&text, 0).is_some() {
                text = sub_lit(&whole, &cs(&format!("extern {tag} {}[];\n", st(table))), &text, 0);
                text = sub_lit(&re(&format!(r"\b{}\.rows\[", st(table))), &cs(&format!("{}[", st(table))), &text, 0);
            }
        }
        for (label, load) in &held {
            let mut wrapped = cs("(");
            wrapped.extend(load);
            wrapped.push(')');
            text = replace_all(&text, label, &wrapped);
        }
        text = sub(&re_m(r"^[ \t]+\n(?=[ \t]*\n)"), &text, &[]);
        let item = (FAMILY.to_string(), text);
        if !out.contains(&item) {
            out.push(item);
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_table_record_locals.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Err(()) => "ni".to_string(),
                Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
