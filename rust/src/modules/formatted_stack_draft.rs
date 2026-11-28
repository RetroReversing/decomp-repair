//! formatted_stack_draft.py: recover a contiguous byte buffer filled by a call after a signed clamp.
//! `target(lines)` answers the `re.Match` as a `Call` (the four named groups and the match end); outer `None` of `target`
//! and `rewrite`: an integer too large for an `i128` (keep the Python).
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, slice, span, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

/// The captures of `_CALL` that `rewrite` reads, and where the match ended in the joined text.
#[derive(Clone, Debug)]
pub struct Call {
    pub getter: Text,
    pub slot: Text,
    pub format: Text,
    pub writer: Text,
    pub start: usize,
    pub end: usize,
}

fn call_regex() -> crate::pyre::Regex {
    re(&format!(
        r"jal ({IDENT})\nnop\nnor \$v1, \$zero, \$v0\nsra \$v1, \$v1, (?:31|0x1[fF])\nand \$v0, \$v0, \$v1\naddiu \$a0, \$sp, ({NUMBER})\nlui \$a1, %hi\(({IDENT})\)\naddiu \$a1, \$a1, %lo\(\3\)\njal ({IDENT})\nandi \$a2, \$v0, (?:65535|0x[fF]{{4}})\n"
    ))
}

fn squash(line: &[char]) -> Text {
    let mut out = vec![];
    for w in line.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() { out.push(' '); }
        out.extend_from_slice(w);
    }
    out
}

/// `target(lines)`: the call when the stack slot is a contiguous byte buffer read only as `lbu`.
pub fn target(lines: &[Text]) -> Option<Option<Call>> {
    let mut joined: Text = vec![];
    for (k, l) in lines.iter().enumerate() {
        if k > 0 { joined.push('\n'); }
        joined.extend(squash(l));
    }
    let Some(c) = call_regex().search(&joined, 0) else { return Some(None) };
    let call = Call {
        getter: group(&joined, &c, 1).to_vec(),
        slot: group(&joined, &c, 2).to_vec(),
        format: group(&joined, &c, 3).to_vec(),
        writer: group(&joined, &c, 4).to_vec(),
        start: span(&c, 0).0,
        end: span(&c, 0).1,
    };
    let start = integer(&call.slot)?;
    if start % 4 != 0 || !(16..=60).contains(&start) { return Some(None); }
    let stack = re(&format!(r"(lbu|lb|lh|lhu|lw|sb|sh|sw) \$\w+, ({NUMBER})\(\$sp\)"));
    let mut accesses = std::collections::BTreeSet::new();
    for m in finditer(&stack, &joined, 0, joined.len()) {
        let offset = integer(group(&joined, &m, 2))?;
        if start <= offset && offset < start + 4 {
            if span(&m, 0).0 + 1 <= call.end || group(&joined, &m, 1) != &cs("lbu")[..] { return Some(None); }
            accesses.insert(offset);
        }
    }
    let want: std::collections::BTreeSet<i128> = (start..start + 3).collect();
    Some(if accesses == want { Some(call) } else { None })
}

fn hex(v: i128) -> String { format!("{:X}", v) }

fn e(t: &[char]) -> String { escape(t).iter().collect() }

/// `rewrite(source, name, header, call)`.
pub fn rewrite(source: &[char], name: &[char], header: &[char], call: &Call) -> Option<Option<Text>> {
    let local = "__repair_format_bytes";
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    let l = cs(local);
    if both.windows(l.len()).any(|w| w == &l[..]) { return Some(None); }
    let Some(part) = view(source, name) else { return Some(None) };
    let slot = integer(&call.slot)?;
    let (first, middle, last) = (format!("sp{}", hex(slot)), format!("sp{}", hex(slot + 1)), format!("sp{}", hex(slot + 2)));
    let body = part.body();
    let decl_re = super::pattern_repairs::re_m(&format!(r"^[ \t]*u8 ({first});[ \t]*$"));
    let (getter, writer, format) = (e(&call.getter), e(&call.writer), e(&call.format));
    let invoke_re = re(&format!(
        r"(?m)^([ \t]*)({IDENT}) = {getter}\([^;\n]+\);[ \t]*\n\1(({writer})\(&{first}, &{format}, \2 & \(\(s32\) ~\2 >> (?:0x1[fF]|31)\) & (?:0x[fF]{{4}}|65535)\);)"
    ));
    let (Some(decl), Some(invoke)) = (decl_re.search(body, 0), invoke_re.search(body, 0)) else { return Some(None) };
    if span(&decl, 0).1 >= span(&invoke, 0).0 { return Some(None); }
    let start = part.opening + 1;
    let (site_s, site_e) = span(&invoke, 3);
    let before = &body[..site_s];
    let after = &body[site_e..];
    let slots = re(&format!(r"\b(?:{first}|{middle}|{last})\b"));
    if slots.find_all(before).len() != 1 { return Some(None); }
    let occ = slots.find_all(after);
    let names: std::collections::BTreeSet<Text> = occ.iter().map(|m| group(after, m, 0).to_vec()).collect();
    let want: std::collections::BTreeSet<Text> = [&first, &middle, &last].iter().map(|x| cs(x)).collect();
    if names != want { return Some(None); }
    let tail = re(r"\s*(?:-\s*(?:48|0x30)\b|!=\s*0\b)");
    if occ.iter().any(|m| tail.match_at(slice(after, span(m, 0).1, after.len()), 0).is_none()) { return Some(None); }
    let base = start + site_e;
    let value = group(body, &invoke, 2).to_vec();
    let pad = group(body, &invoke, 1).to_vec();
    let fixed = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
    let (ds, de) = span(&decl, 1);
    let mut changes: Vec<Edit> = vec![(start + ds, start + de, cs(&format!("{local}[4]")))];
    let replacement = fixed(&[
        &value, &cs(" &= (s32)~"), &value, &cs(" >> 31;\n"), &pad, &call.writer, &cs(&format!("({local}, &")), &call.format,
        &cs(", "), &value, &cs(" & 0xFFFF);"),
    ]);
    changes.push((start + site_s, base, replacement));
    for m in &occ {
        let (a, b) = span(m, 0);
        let digits: String = after[a + 2..b].iter().collect();
        let off = i128::from_str_radix(&digits, 16).ok()? - slot;
        changes.push((base + a, base + b, cs(&format!("{local}[{off}]"))));
    }
    Some(Some(edit(source, &changes)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let call_s = |c: &Call| tuple(&[s(&c.getter), s(&c.slot), s(&c.format), s(&c.writer), c.start.to_string(), c.end.to_string()]);
    match name {
        "formatted_stack_draft.target" => {
            let lines: Vec<Text> = items(a[0]).iter().map(|x| text(x)).collect();
            Some(match target(&lines) { None => "ni".to_string(), Some(c) => opt(c, |c| call_s(&c)) })
        }
        "formatted_stack_draft.rewrite" => {
            let call = Call { getter: text(a[3]), slot: text(a[4]), format: text(a[5]), writer: text(a[6]), start: 0, end: 0 };
            Some(match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &call) { None => "ni".to_string(), Some(r) => opt(r, |t| s(&t)) })
        }
        _ => None,
    }
}
