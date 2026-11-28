//! measured_masked_halfword_read.py: a halfword comparison following a masked word test on MIPS.
//!
//! `None` (keep the Python): `normalized_integer_lines` hands over (a non-ASCII hexadecimal digit), or one of the
//! offsets is not a plain integer that fits `i128` (Python's `int`/`integer` raise or the value is huge).
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, py_int, re, span};

type Text = Vec<char>;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn join_lines(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// `variants(source, name, header, rows)`; `rows` are `(marker, target, candidate)`.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    if !(20..=80).contains(&rows.len()) {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = join_lines(&normalized_integer_lines(&lefts)?);
    let candidate = normalized_integer_lines(&rights)?;
    let target_re = re(concat!(
        r"lw \$(\w+), (\d+)\(\$(\w+)\)\n",
        r"and \$\w+, \$\1, \$\w+\nbeq \$\w+, \$\w+, [^\n]+\n",
        r"addiu \$a0, \$\3, \d+\nlhu \$\w+, \2\(\$\3\)\n",
        r"beq \$\w+, \$\w+, [^\n]+\nnop\n"
    ));
    let observed = target_re.search(&target, 0);
    let andi = re(r"andi \$\w+, \$\w+, 65535\Z");
    let Some(observed) = observed else { return Some(vec![]) };
    if !candidate.iter().any(|l| andi.match_at(l, 0).is_some()) {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|e| *e != 0) else { return Some(vec![]) };
    if re(r"\bvolatile\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    part.end = end;
    let body = part.body().to_vec();
    let draft = re(&format!(
        r"\(\s*\(\s*M2C_FIELD\(\s*({IDENT})\s*,\s*s32\s*\*\s*,\s*({NUMBER})\s*\)\s*&\s*{NUMBER}\s*\)\s*==\s*{NUMBER}\s*\)\s*\|\|\s*\(\s*(\(\s*u16\s*\)\s*M2C_FIELD\(\s*\1\s*,\s*s32\s*\*\s*,\s*({NUMBER})\s*\))\s*!=\s*{NUMBER}\s*\)"
    ));
    let matches = draft.find_all(&body);
    if matches.len() != 1 {
        return Some(vec![]);
    }
    let hit = &matches[0];
    let offset = integer(group(&body, hit, 2))?;
    let again = integer(group(&body, hit, 4))?;
    let seen = py_int(group(&target, &observed, 2), 10)?;
    if offset != again || offset != seen {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let (h0, h1) = span(hit, 0);
    let original = &source[(start + h0).min(source.len())..(start + h1).min(source.len())];
    let has = |p: &str| {
        let p = chars(p);
        original.windows(p.len()).any(|w| w == &p[..])
    };
    if has("/*") || has("//") || original.contains(&'#') {
        return Some(vec![]);
    }
    let mut replacement = chars("M2C_FIELD(");
    replacement.extend_from_slice(group(&body, hit, 1));
    replacement.extend_from_slice(&chars(", u16 *, "));
    replacement.extend_from_slice(group(&body, hit, 4));
    replacement.push(')');
    let (c0, c1) = span(hit, 3);
    let fixed = edit(source, &[(start + c0, start + c1, replacement)]);
    Some(vec![("measured_masked_halfword_read".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_masked_halfword_read.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
