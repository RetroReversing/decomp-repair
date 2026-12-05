//! callback_call_through_field.py: a callback stored through `M2C_FIELD` and then called by name, called through the field.
use super::arm_block_support::IDENT;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "callback_call_through_field";
const MAX_ONE: usize = 6;

fn strip(t: &[char]) -> Text {
    super::csource::strip(t).to_vec()
}

/// `_evidence(asm, names)`: the callback names the target calls with `jalr` and never with `jal`.
fn evidence(asm: &[char], names: &[Text]) -> Vec<Text> {
    if re(r"\bjalr\b").search(asm, 0).is_none() {
        return vec![];
    }
    names
        .iter()
        .filter(|n| re(&format!(r"\bjal\s+{}\b", escape(n).iter().collect::<String>())).search(asm, 0).is_none())
        .cloned()
        .collect()
}

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let pair = re(&format!(
        r"(?P<store>(?P<lead>[ \t]*)M2C_FIELD\(\s*(?P<p>[^,;{{}}]+?)\s*,\s*(?P<t>[^,;{{}}]*?\(\s*\*\*\s*\)\s*\([^()]*\)|M2C_UNK\s*\*\*|void\s*\*\*)\s*,\s*(?P<off>0x[0-9A-Fa-f]+|\d+)\s*\)\s*=\s*&?\s*(?P<cb>{IDENT})\s*;[ \t]*\n)(?P<call>[ \t]*(?P=cb)\s*\((?P<args>[^;{{}}]*)\)\s*;)"
    ));
    let clean = &part.clean;
    let mut hits: Vec<Vec<Option<usize>>> = vec![];
    for h in finditer(&pair, clean, part.opening, part.end) {
        let p = group(clean, &h, 3);
        if !p.contains(&'(') || fullmatch(&[&cs(r"[\w\s>.\-\[\]*()]+")], 0, p).is_some() {
            hits.push(h);
        }
    }
    let mut names: Vec<Text> = vec![];
    for h in &hits {
        let n = group(clean, h, 6).to_vec();
        if !names.contains(&n) {
            names.push(n);
        }
    }
    let ok = evidence(asm, &names);
    hits.retain(|h| ok.iter().any(|n| n == group(clean, h, 6)));
    if hits.is_empty() {
        return vec![];
    }
    let spans: Vec<Edit> = hits
        .iter()
        .map(|h| {
            let kind = strip(group(clean, h, 4));
            let mut field = cs("M2C_FIELD(");
            field.extend(strip(group(clean, h, 3)));
            field.extend(cs(", "));
            field.extend_from_slice(&kind);
            field.extend(cs(", "));
            field.extend_from_slice(group(clean, h, 5));
            field.push(')');
            if !kind.contains(&'(') {
                let mut w = cs("((void (*)()) ");
                w.extend(field);
                w.push(')');
                field = w;
            }
            let mut t = group(clean, h, 2).to_vec();
            t.extend(field);
            t.push('(');
            t.extend(strip(group(clean, h, 8)));
            t.extend(cs(");"));
            let (a, b) = span(h, 7);
            (a, b, t)
        })
        .collect();
    let mut out = vec![(cs(FAMILY), edit(source, &spans))];
    if spans.len() > 1 {
        for sp in spans.iter().take(MAX_ONE) {
            out.push((cs(&format!("{FAMILY}_one")), edit(source, &[sp.clone()])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "callback_call_through_field.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
