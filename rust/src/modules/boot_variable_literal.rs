//! boot_variable_literal.py: a read of an N64 boot variable (`extern u32 osMemSize;`) written as a read of its fixed address.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "boot_variable_literal";
const TYPE: &str = r"(?:[su](?:32|16|8)|unsigned\s+int|signed\s+int|int|unsigned\s+long|long)";
const NAMES: [(&str, u32); 7] = [
    ("osTvType", 0x80000300), ("osRomType", 0x80000304), ("osRomBase", 0x80000308), ("osResetType", 0x8000030C),
    ("osCicId", 0x80000310), ("osVersion", 0x80000314), ("osMemSize", 0x80000318),
];

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut context = part.clean[..part.opening].to_vec();
    context.push('\n');
    context.extend(blank(header));
    let body = &part.clean[part.opening..part.end];
    let mut addresses: Vec<(String, u32)> = NAMES.iter().map(|(n, a)| (n.to_string(), *a)).collect();
    addresses.extend(NAMES.iter().map(|(_, a)| (format!("D_{a:08X}"), *a)));
    let mut rewrites: Vec<Vec<(usize, usize, Text)>> = vec![];
    for (symbol, address) in &addresses {
        if re(&format!(r"\b{symbol}\b")).search(body, 0).is_none() {
            continue;
        }
        let declared = re(&format!(r"\bextern\s+(?:volatile\s+)?({TYPE})\s+{symbol}\s*;")).search(&context, 0);
        let word: Text = match &declared {
            Some(d) => group(&context, d, 1).split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '),
            None => cs("u32"),
        };
        let (mut edits, mut taken): (Vec<(usize, usize, Text)>, bool) = (vec![], false);
        // `*(T *)&symbol`: the cast names the width and signedness of this read
        let cast = re(&format!(r"\*\s*\(\s*((?:volatile\s+)?{TYPE})\s*\*\s*\)\s*&\s*{symbol}\b"));
        for hit in finditer(&cast, body, 0, body.len()) {
            let mut t = cs("*(");
            t.extend_from_slice(group(body, &hit, 1));
            t.extend(cs(&format!(" *) 0x{address:08X}")));
            edits.push((hit[0].unwrap(), hit[1].unwrap(), t));
        }
        let plain = re(&format!(r"(?<![\w.>])\b{symbol}\b"));
        let write = re(r"(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--|\[|\.|->");
        for hit in finditer(&plain, body, 0, body.len()) {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            if edits.iter().any(|(s, e, _)| *s <= hs && hs < *e) {
                continue;
            }
            let before = rstrip(&body[..hs]);
            let after = lstrip(&body[he..]);
            let address_of = before.ends_with(&['&']) && !before.ends_with(&['&', '&']);
            let written = write.match_at(after, 0).is_some() || before.ends_with(&['+', '+']) || before.ends_with(&['-', '-']);
            if address_of || written || declared.is_none() {
                taken = true;
                break;
            }
            let mut t = cs("(*(");
            t.extend_from_slice(&word);
            t.extend(cs(&format!(" *) 0x{address:08X})")));
            edits.push((hs, he, t));
        }
        if !edits.is_empty() && !taken {
            rewrites.push(edits.into_iter().map(|(s, e, t)| (part.opening + s, part.opening + e, t)).collect());
        }
    }
    let mut out: Vec<Text> = rewrites.iter().map(|c| edit(source, c)).collect();
    if rewrites.len() > 1 {
        let all: Vec<_> = rewrites.iter().flatten().cloned().collect();
        out.insert(0, edit(source, &all));
    }
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "boot_variable_literal.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
