//! target_stack_event_record.py: recover a target-proved stack event record from separately named draft fields.
//! `target_bases`/`variants` answer `None` (keep the Python) where `int(text, 0)` of an assembly literal would raise
//! (a decimal literal with a leading zero) or the literal does not fit an `i128`.
use super::csource::{splitlines, strip, sub};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape, rx};
use crate::pyre::{IGNORECASE, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "target_stack_event_record";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";

/// `int(text, 0)` for the literals `_NUM` admits.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return super::pattern_repairs::py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    super::pattern_repairs::py_int(t, 10)
}

fn starts(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.len() >= p.len() && t[..p.len()] == p[..]
}

/// `target_bases(asm)`; `None`: Python's `int` raises on a literal.
pub fn target_bases(asm: &[char]) -> Option<Vec<i128>> {
    let comment = re(r"/\*.*?\*/");
    let spaces = re(r"\s+");
    let lines: Vec<Text> = splitlines(asm)
        .into_iter()
        .map(|l| {
            let c = sub(&comment, l, &[]);
            sub(&spaces, strip(&c), &[' '])
        })
        .filter(|l| !l.is_empty() && l.last() != Some(&':') && !starts(l, "glabel ") && !starts(l, "endlabel ") && !starts(l, "nonmatching "))
        .collect();
    let addr = re(&format!(r"addiu \$a1,\s*\$sp,\s*({NUM})\Z"));
    let store = re(&format!(r"(sh|sw|sb) \$\w+,\s*({NUM})\(\$sp\)\Z"));
    let jal = re(r"jal \w+\Z");
    let mut values = vec![];
    for line in &lines {
        if let Some(h) = addr.match_at(line, 0) {
            values.push(int0(group(line, &h, 1))?);
        }
    }
    let mut sorted = values.clone();
    sorted.sort();
    sorted.dedup();
    let mut found = vec![];
    let store_of = |line: &Text| -> Option<Option<(Text, i128)>> {
        match store.match_at(line, 0) {
            Some(h) => Some(Some((group(line, &h, 1).to_vec(), int0(group(line, &h, 2))?))),
            None => Some(None),
        }
    };
    for base in sorted {
        if values.iter().filter(|&&v| v == base).count() < 2 || base < 16 || base > 128 || base % 4 != 0 {
            continue;
        }
        let mut stores: Vec<(Text, i128)> = vec![];
        for line in &lines {
            if let Some(s) = store_of(line)? {
                stores.push(s);
            }
        }
        let need = |k: &str, o: i128| stores.contains(&(cs(k), o));
        if !(need("sh", base) && need("sw", base + 4) && need("sw", base + 8) && need("sb", base + 12)) {
            continue;
        }
        let mut calls: Vec<Text> = vec![];
        for (index, line) in lines.iter().enumerate() {
            let Some(a) = addr.match_at(line, 0) else { continue };
            if int0(group(line, &a, 1))? != base {
                continue;
            }
            let nearby = &lines[(index + 1).min(lines.len())..(index + 9).min(lines.len())];
            let Some(call) = nearby.iter().position(|t| jal.match_at(t, 0).is_some()) else { continue };
            let prefix = &nearby[..(call + 2).min(nearby.len())];
            let mut observed: Vec<(Text, i128)> = vec![];
            for text in prefix {
                if let Some(s) = store_of(text)? {
                    observed.push(s);
                }
            }
            let has = |k: &str, o: i128| observed.contains(&(cs(k), o));
            if has("sh", base) && has("sw", base + 4) && has("sw", base + 8) {
                calls.push(nearby[call].clone());
            }
        }
        if calls.iter().any(|c| calls.iter().filter(|d| *d == c).count() >= 2) {
            found.push(base);
        }
    }
    Some(found)
}

fn re_flags(p: &str, f: u32) -> crate::pyre::Regex {
    rx(&[&cs(p)], f)
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let body = part.body();
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return Some(vec![]);
    }
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s16|s32|u8)\s*;").search(&macros, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+(?:s16|s32|u8)\b").search(&macros, 0).is_some()
    {
        return Some(vec![]);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for base in target_bases(asm)? {
        let names: Vec<String> = [base, base + 4, base + 8, base + 12].iter().map(|v| format!("sp{v:X}")).collect();
        let mut declarations: Vec<Vec<Option<usize>>> = vec![];
        for (i, local) in names.iter().enumerate() {
            let kind = ["s32", r"void\s*\*", "s32", "u8"][i];
            let pattern = re_flags(&format!(r"^[ \t]*{kind}\s*{}\s*;[ \t]*\n", esc(&cs(local))), MULTILINE | IGNORECASE);
            let matches = finditer(&pattern, &part.clean, part.opening + 1, part.end);
            let in_macros = re_flags(&format!(r"^\s*#\s*(?:define|undef)\s+[^\n]*\b{}\b", esc(&cs(local))), MULTILINE | IGNORECASE)
                .search(&macros, 0)
                .is_some();
            if matches.len() != 1 || in_macros {
                break;
            }
            declarations.push(matches.into_iter().next().unwrap());
        }
        if declarations.len() != 4 {
            continue;
        }
        let locals: Vec<Text> = declarations
            .iter()
            .map(|d| {
                let g = slice(&part.clean, d[0].unwrap(), d[1].unwrap());
                let g = strip(g);
                let mut g = g.to_vec();
                while g.last() == Some(&';') { g.pop(); }
                let last = g.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).last().unwrap_or(&[]);
                let k = last.iter().position(|&c| c != '*').unwrap_or(last.len());
                last[k..].to_vec()
            })
            .collect();
        let bad = locals.iter().any(|local| {
            let l = esc(local);
            let declared = re_flags(&format!(r"(?:^|[;{{}}])\s*[A-Za-z_]\w*(?:[ \t]+[A-Za-z_]\w*)?[ \t]+\**\s*{l}\s*(?=[;=,\[])"), MULTILINE);
            declared.find_all(body).len() != 1 || re(&format!(r"(?:\.|->)\s*{l}\b")).search(body, 0).is_some()
        });
        if bad {
            continue;
        }
        let (base_name, pointer, value, channel) = (&locals[0], &locals[1], &locals[2], &locals[3]);
        let field_names = [pointer, value, channel];
        let alt = field_names.iter().map(|n| esc(n)).collect::<Vec<_>>().join("|");
        let bn = esc(base_name);
        let pattern = re_m(&format!(
            r"^[ \t]*{bn}\s*=\s*{NUM}\s*;(?:(?:\s*(?:{alt})\s*=\s*[^;{{}}]+;){{2,3}})\s*[A-Za-z_]\w*\s*\([^;{{}}]*&\s*{bn}\b[^;{{}}]*\)\s*;"
        ));
        let matches = finditer(&pattern, &part.clean, part.opening + 1, part.end);
        if matches.len() < 2 {
            continue;
        }
        let mut safe = true;
        for (index, local) in field_names.iter().enumerate() {
            let refs = finditer(&re(&format!(r"\b{}\b", esc(local))), &part.clean, part.opening, part.end);
            let d = &declarations[index + 1];
            if refs.iter().any(|r| {
                let rs = r[0].unwrap();
                !((d[0].unwrap() <= rs && rs < d[1].unwrap()) || matches.iter().any(|h| h[0].unwrap() <= rs && rs < h[1].unwrap()))
            }) {
                safe = false;
                break;
            }
        }
        let addresses = re(&format!(r"(?&)\s*{bn}\b")).find_all(slice(&part.clean, part.opening, part.end)).len();
        if !safe || addresses != matches.len() {
            continue;
        }
        let mut fresh = String::from("repair_stack_event");
        while re(&format!(r"\b{fresh}\b")).search(&macros, 0).is_some() {
            fresh.push('_');
        }
        let mut changes: Vec<Edit> = declarations[1..].iter().map(|d| (d[0].unwrap(), d[1].unwrap(), vec![])).collect();
        changes.push((
            part.opening + 1,
            part.opening + 1,
            cs(&format!("\n    struct {{ s16 type; s16 pad; void *ptr; s32 value; u8 chan; u8 tail[3]; }} {fresh};")),
        ));
        for hit in &matches {
            let (hs, he) = span(hit, 0);
            let mut text = slice(source, hs, he).to_vec();
            for (old, field) in [(base_name, "type"), (pointer, "ptr"), (value, "value"), (channel, "chan")] {
                text = sub(&re(&format!(r"\b{}\b", esc(old))), &text, &cs(&format!("{fresh}.{field}")));
            }
            changes.push((hs, he, text));
        }
        out.push((cs(FAMILY), edit(source, &changes)));
    }
    out.truncate(4);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_stack_event_record.target_bases" => {
            let asm = if a[0] == "none" { vec![] } else { text(a[0]) };
            Some(match target_bases(&asm) {
                Some(v) => list(&v, |x| x.to_string()),
                None => "ni".into(),
            })
        }
        "target_stack_event_record.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let header = a.get(3).map_or(vec![], |h| text(h));
            Some(match variants(&text(a[0]), &text(a[1]), &asm, &header) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => Some("ni".into()),
    }
}
