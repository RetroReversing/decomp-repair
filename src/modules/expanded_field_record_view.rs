//! expanded_field_record_view.py: byte-offset field casts (`(*(T *)((char *)p + K))`) written as record members.
//!
//! `variants` returns `None` (`"ni"`) when `int(..., 0)` raises `ValueError` on a decimal literal with leading zeros
//! (e.g. `+ 010`), when an offset overflows `i128`, when `_parse` recursion exceeds depth 200, or when a non-ASCII
//! `\w` plain base identifier hits Python's `str.isidentifier()` difference.
use super::c_scan::close;
use super::pattern_repairs::{digit_value, py_int, re};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use crate::scan::{py_isalnum, py_isspace};
use std::collections::BTreeMap;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "expanded_field_record_view";
const POINTER: i128 = 4;
const MAX_BASES: usize = 8;

fn size_of(t: &str) -> Option<i128> {
    Some(match t {
        "s8" | "u8" | "M2C_UNK8" => 1,
        "s16" | "u16" | "M2C_UNK16" => 2,
        "s32" | "u32" | "f32" | "M2C_UNK" | "M2C_UNK32" => 4,
        "s64" | "u64" | "f64" => 8,
        _ => return None,
    })
}

fn definition(source: &[char], name: &[char]) -> Option<usize> {
    let r = rx(
        &[&cs(r"^[^\n#;]*\b"), &escape(name), &cs(r"\s*\([^;{}]*\)\s*\{")],
        MULTILINE,
    );
    r.search(source, 0).map(|c| c[0].unwrap())
}

fn record(tag: &str, fields: &[(i128, (String, i128))]) -> String {
    let mut lines = vec![];
    let mut at = 0i128;
    for (offset, (member, size)) in fields {
        if *offset > at {
            lines.push(format!("    char pad{:X}[0x{:X}];", at, offset - at));
        }
        let space = if member.ends_with('*') { "" } else { " " };
        lines.push(format!("    {member}{space}m{:X};", offset));
        at = offset + size;
    }
    format!("typedef struct {{\n{}\n}} {tag};\n", lines.join("\n"))
}

fn re_head() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\*\s*\(\s*([A-Za-z_]\w*)\s*(\*+)\s*\)\s*\("))
}

fn re_sum_full() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        rx(
            &[&cs(r"(?:\s*\(\s*(?:char|u8|s8)\s*\*\s*\)\s*(.+?)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*)\Z")],
            DOTALL,
        )
    })
}

fn re_plain() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:[A-Za-z_]\w*)\Z"))
}

fn int0_nonneg(t: &[char]) -> Result<i128, ()> {
    if t.len() >= 2 && t[0] == '0' && t[1] == 'x' {
        return py_int(t, 16).ok_or(());
    }
    if t.len() > 1
        && digit_value(t[0]) == Some(0)
        && t.iter().any(|&c| digit_value(c) != Some(0))
    {
        return Err(());
    }
    py_int(t, 10).ok_or(())
}

fn unwrapped(text: &[char]) -> (usize, usize) {
    let (mut start, mut end) = (0usize, text.len());
    while end - start > 1
        && text[start] == '('
        && close(text, start as isize, &['('], &[')']) == Some((end - 1) as isize)
    {
        start += 1;
        end -= 1;
    }
    (start, end)
}

#[derive(Clone)]
struct Access {
    key: String,
    typ: String,
    stars: usize,
    offset: i128,
    before: Text,
    base: Vec<Part>,
    after: Text,
}

#[derive(Clone)]
enum Part {
    Plain(Text),
    Access(Access),
}

fn parse(text: &[char], found: &mut Vec<Access>, depth: usize) -> Result<Vec<Part>, ()> {
    if depth > 200 {
        return Err(());
    }
    let mut parts: Vec<Part> = vec![];
    let mut done = 0usize;
    let mut at = 0usize;
    loop {
        let Some(head) = re_head().search(text, at) else {
            break;
        };
        let head_start = head[0].unwrap();
        let opening = head[1].unwrap() - 1;
        let closing = close(text, opening as isize, &['('], &[')']).unwrap_or(-1);
        let total = if closing > 0 {
            re_sum_full().match_at(&text[..closing as usize], opening + 1)
        } else {
            None
        };
        let Some(total) = total else {
            at = head_start + 1;
            continue;
        };
        let g1_s = total[2].unwrap();
        let g1_e = total[3].unwrap();
        let (u_s, u_e) = unwrapped(&text[g1_s..g1_e]);
        let start = g1_s + u_s;
        let end = g1_s + u_e;
        let base = &text[start..end];
        let inner = parse(base, found, depth + 1)?;
        let plain = re_plain().match_at(base, 0).is_some();
        let nested = inner.len() == 1 && matches!(inner[0], Part::Access(_));
        if !(plain || nested) {
            at = head_start + 1;
            continue;
        }
        let offset = int0_nonneg(&text[total[4].unwrap()..total[5].unwrap()])?;
        let key: String = base.iter().copied().filter(|&c| !py_isspace(c)).collect();
        let typ: String = text[head[2].unwrap()..head[3].unwrap()].iter().collect();
        let stars = head[5].unwrap() - head[4].unwrap();
        let access = Access {
            key,
            typ,
            stars,
            offset,
            before: text[head_start..start].to_vec(),
            base: inner,
            after: text[end..(closing as usize) + 1].to_vec(),
        };
        found.push(access.clone());
        if done < head_start {
            parts.push(Part::Plain(text[done..head_start].to_vec()));
        }
        parts.push(Part::Access(access));
        done = (closing as usize) + 1;
        at = done;
    }
    if done < text.len() {
        parts.push(Part::Plain(text[done..].to_vec()));
    }
    Ok(parts)
}

fn render(parts: &[Part], tags: &BTreeMap<String, String>) -> Text {
    let mut out = Text::new();
    for part in parts {
        match part {
            Part::Plain(t) => out.extend_from_slice(t),
            Part::Access(acc) => {
                if let Some(tag) = tags.get(&acc.key) {
                    let base_rendered = render(&acc.base, tags);
                    out.extend(format!("(({tag} *) ").chars());
                    out.extend_from_slice(&base_rendered);
                    out.extend(format!(")->m{:X}", acc.offset).chars());
                } else {
                    out.extend_from_slice(&acc.before);
                    out.extend_from_slice(&render(&acc.base, tags));
                    out.extend_from_slice(&acc.after);
                }
            }
        }
    }
    out
}

fn layout(accesses: &[&Access]) -> Option<Vec<(i128, (String, i128))>> {
    let mut fields: BTreeMap<i128, (String, i128)> = BTreeMap::new();
    for access in accesses {
        let offset = access.offset;
        let (member, size) = if access.stars > 1 {
            ("void *".to_string(), Some(POINTER))
        } else {
            (access.typ.clone(), size_of(&access.typ))
        };
        let size = size?;
        if offset % size != 0 {
            return None;
        }
        let val = (member, size);
        let entry = fields.entry(offset).or_insert_with(|| val.clone());
        if *entry != val {
            return None;
        }
    }
    let ordered: Vec<(i128, (String, i128))> = fields.into_iter().collect();
    if ordered
        .windows(2)
        .any(|w| w[0].0 + w[0].1 .1 > w[1].0)
    {
        return None;
    }
    Some(ordered)
}

fn is_ascii_identifier(key: &str) -> Result<bool, ()> {
    if !key.is_ascii() {
        let chars: Vec<char> = key.chars().collect();
        if !chars.is_empty()
            && chars.iter().all(|&c| py_isalnum(c) || c == '_')
        {
            return Err(());
        }
        return Ok(false);
    }
    let bytes = key.as_bytes();
    Ok(!bytes.is_empty()
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_'))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(start) = definition(source, name) else {
        return Some(vec![]);
    };
    let mut found = vec![];
    let Ok(parts) = parse(&source[start..], &mut found, 0) else {
        return None;
    };

    let mut base_keys: Vec<String> = vec![];
    let mut bases: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, access) in found.iter().enumerate() {
        if !bases.contains_key(&access.key) {
            base_keys.push(access.key.clone());
        }
        bases.entry(access.key.clone()).or_default().push(idx);
    }

    let mut layouts: Vec<(String, Vec<(i128, (String, i128))>)> = vec![];
    for key in &base_keys {
        let accs: Vec<&Access> = bases[key].iter().map(|&i| &found[i]).collect();
        if let Some(lay) = layout(&accs) {
            layouts.push((key.clone(), lay));
        }
    }
    if layouts.is_empty() {
        return Some(vec![]);
    }

    let name_str: String = name.iter().collect();
    let mut tags: BTreeMap<String, String> = BTreeMap::new();
    for (index, (key, _)) in layouts.iter().enumerate() {
        let Ok(is_id) = is_ascii_identifier(key) else {
            return None;
        };
        let tag = if is_id {
            format!("Rec_{name_str}_{key}")
        } else {
            format!("Rec_{name_str}_field{index}")
        };
        tags.insert(key.clone(), tag);
    }

    if tags.values().any(|tag| {
        rx(&[&cs(r"\b"), &escape(&cs(tag)), &cs(r"\b")], 0)
            .search(source, 0)
            .is_some()
    }) {
        return Some(vec![]);
    }

    type Choice = (BTreeMap<String, String>, Vec<(String, Vec<(i128, (String, i128))>)>);
    let mut choices: Vec<Choice> = vec![];
    let all_accesses: Vec<&Access> = layouts
        .iter()
        .flat_map(|(key, _)| bases[key].iter().map(|&i| &found[i]))
        .collect();
    let shared = layout(&all_accesses);
    if layouts.len() > 1 {
        if let Some(shared_lay) = shared {
            let tag = format!("Rec_{name_str}");
            if rx(&[&cs(r"\b"), &escape(&cs(&tag)), &cs(r"\b")], 0)
                .search(source, 0)
                .is_none()
            {
                let chosen = layouts.iter().map(|(k, _)| (k.clone(), tag.clone())).collect();
                choices.push((chosen, vec![(tag, shared_lay)]));
            }
        }
    }
    let all_records: Vec<(String, Vec<(i128, (String, i128))>)> = layouts
        .iter()
        .map(|(k, lay)| (tags[k].clone(), lay.clone()))
        .collect();
    choices.push((tags.clone(), all_records));
    if layouts.len() > 1 {
        for (key, lay) in layouts.iter().take(MAX_BASES) {
            let mut chosen = BTreeMap::new();
            chosen.insert(key.clone(), tags[key].clone());
            choices.push((chosen, vec![(tags[key].clone(), lay.clone())]));
        }
    }

    let head = &source[..start];
    let mut out = Vec::with_capacity(choices.len());
    for (chosen, records) in choices {
        let mut child = head.to_vec();
        for (tag, fields) in &records {
            child.extend(record(tag, fields).chars());
        }
        child.push('\n');
        child.extend_from_slice(&render(&parts, &chosen));
        out.push((FAMILY.to_string(), child));
    }
    Some(out)
}

fn is_valid_wire_str(s: &str) -> bool {
    if super::fmt::s(&[]) == "u:" {
        return s.starts_with("u:");
    }
    if s == "-" || s.starts_with("u:") {
        return true;
    }
    if s == "none" || s.starts_with('[') || s.starts_with('(') {
        return false;
    }
    s.split('.')
        .all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "expanded_field_record_view.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let Some(res) = variants(&text(a[0]), &text(a[1])) else {
                return Some("ni".to_string());
            };
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
