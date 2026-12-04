//! indexed_record_paired_reads.py: direct indexed field reads offered when the target shares their address.
use super::csource::{find, splitlines, strip, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;

fn count(pattern: &str, t: &[char]) -> usize {
    re(pattern).find_all(t).len()
}

/// `variants(source, name, asm, flags=())`: `[(family, new_source)]`; `flags` is the list of compiler flags.
pub fn variants(source: &[char], name: &[char], asm: &[char], flags: &[Text]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !flags.iter().any(|f| f.as_slice() == cs("-mgp32").as_slice())
        || re(r"\b(?:volatile|goto|asm|__asm__)\b").search(slice(&part.clean, part.opening, part.end), 0).is_some()
    {
        return vec![];
    }
    // Require the target to load both fields through the same computed address.
    let (comment, spaces) = (re(r"/\*.*?\*/"), re(r"\s+"));
    let rows: Vec<Text> = splitlines(asm).iter().map(|row| sub(&spaces, strip(&sub(&comment, row, &[])), &[' '])).collect();
    let lwc1 = rx(&[&cs(r"\blwc1\s+\$\w+,\s*(?:0xc|12)\((\$\w+)\)")], IGNORECASE);
    let mut witnessed = false;
    for (i, row) in rows.iter().enumerate() {
        if let Some(found) = lwc1.search(row, 0) {
            let reg: String = escape(group(row, &found, 1)).iter().collect();
            let lbu = rx(&[&cs(&format!(r"\blbu\s+\$\w+,\s*(?:0xa|10)\({reg}\)"))], IGNORECASE);
            if rows.iter().skip(i + 1).take(7).any(|x| lbu.search(x, 0).is_some()) {
                witnessed = true;
                break;
            }
        }
    }
    if !witnessed {
        return vec![];
    }
    let pattern = re(&format!(
        r"(?m)^(?P<indent>[ \t]*)(?P<addr>{IDENT})\s*=\s*\*\(u8\s*\*\*?\)\s*\(\(u8\s*\*\)\s*(?P<root>{IDENT})\s*\+\s*(?P<offset>0x[0-9a-fA-F]+|\d+)\)\s*\+\s*(?P<index>{IDENT})\s*\*\s*(?:0x10|16)\s*;\s*(?P<byte>{IDENT})\s*=\s*\(u8\)\s*\(\(\(u8\s*\*\)\s*(?P=addr)\)\[(?:0x[Aa]|10)\]\)\s*;\s*(?P<float>{IDENT})\s*=\s*(?P<before>[^;]*?)M2C_FIELD\(\s*(?P=addr)\s*,\s*f32\s*\*\s*,\s*(?:0x[Cc]|12)\s*\)(?P<after>[^;]*);"
    ));
    let g = |m: &[Option<usize>], n: &str| group(&part.clean, m, pattern.names[n]).to_vec();
    let (pure_bad, call) = (re(r"\b(?:volatile|sizeof)\b|\+\+|--|(?<![=!<>])=(?!=)"), re(r"\b([A-Za-z_]\w*)\s*\("));
    let mut result = vec![];
    for m in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let address: String = g(&m, "addr").iter().collect();
        if count(&format!(r"\b{address}\b"), slice(&part.clean, part.opening, part.end)) != 4 {
            continue;
        }
        // No calls or writes between repeated root reads; the arithmetic must be pure.
        let (before, after) = (g(&m, "before"), g(&m, "after"));
        let both: Text = [before.as_slice(), after.as_slice()].concat();
        if pure_bad.search(&both, 0).is_some()
            || call.find_all(&both).iter().any(|c| group(&both, c, 1) != cs("M2C_FIELD").as_slice())
        {
            continue;
        }
        let mut typename = cs("__repair_indexed_pair");
        loop {
            let t: String = typename.iter().collect();
            if re(&format!(r"\b{t}\b")).search(source, 0).is_none() {
                break;
            }
            typename.push('_');
        }
        let t: String = typename.iter().collect();
        let sv = |n: &str| -> String { g(&m, n).iter().collect() };
        let (root, offset, index) = (sv("root"), sv("offset"), sv("index"));
        let record = format!("(({t} *) *(u8 **)((u8 *) {root} + {offset}))[{index}]");
        let layout = format!("typedef struct {{ u8 pad[10]; u8 byte; u8 pad2; f32 real; }} {t};\n");
        let (indent, byte, float) = (sv("indent"), sv("byte"), sv("float"));
        let (before, after): (String, String) = (before.iter().collect(), after.iter().collect());
        let replacement = format!("{indent}{byte} = {record}.byte;\n{indent}{float} = {before}{record}.real{after};");
        let start = find(source, name).unwrap().0;
        let (ms, me) = span(&m, 0);
        result.push((cs("indexed_record_paired_reads"), edit(source, &[(start, start, cs(&layout)), (ms, me, cs(&replacement))])));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indexed_record_paired_reads.variants" => {
            let flags: Vec<Text> = if a.len() > 3 { items(a[3]).iter().map(|f| text(f)).collect() } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
