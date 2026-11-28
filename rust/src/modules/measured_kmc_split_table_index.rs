//! measured_kmc_split_table_index.py: a bounded table index placed in each branch when KMC needs its own register.
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, slice, span};
use super::{cs, escape};

type Text = Vec<char>;

/// One row of the diff: `(marker, left, right)`.
pub type Row = (Text, Text, Text);

fn contains(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == n.as_slice())
}

/// `variants(source, name, header, rows)`. `None`: `normalized_integer_lines` hands over (a non-ASCII hex digit).
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    if rows.len() != 28 {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let mut target: Text = vec![];
    for (i, l) in normalized_integer_lines(&lefts)?.iter().enumerate() {
        if i > 0 {
            target.push('\n');
        }
        target.extend_from_slice(l);
    }
    let mut changes: Vec<Vec<Text>> = vec![];
    for (marker, left, right) in rows {
        if marker.as_slice() != [' '] {
            changes.push(normalized_integer_lines(&[left.clone(), right.clone()])?);
        }
    }
    let has = |a: &str, b: &str| changes.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b));
    if !has("andi $v0, $a0, 255", "andi $a0, $a0, 255") || !has("addu $a1, $a1, $v0", "addu $a1, $a1, $a0") {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    part.end = end;
    let body = part.body();
    let draft_re = re(&format!(
        r"(?P<assign>(?P<index>{IDENT})\s*=\s*(?P<input>{IDENT})\s*&\s*0xFF\s*;)\s*if\s*\(\s*(?P<guard>{IDENT})\s*==\s*1\s*\)\s*{{\s*(?P<first>(?P<result>{IDENT})\s*=\s*\*\(\s*(?P<tableone>{IDENT})\s*\+\s*(?P=index)\s*\)\s*;)\s*}}\s*else\s*{{\s*(?P<second>(?P=result)\s*=\s*\*\(\s*(?P<tabletwo>{IDENT})\s*\+\s*(?P=index)\s*\)\s*;)\s*}}"
    ));
    let Some(draft) = draft_re.search(body, 0) else { return Some(vec![]) };
    if re(r"\bvolatile\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let g = |n: &str| group(body, &draft, draft_re.names[n]);
    let sp = |n: &str| span(&draft, draft_re.names[n]);
    let esc = |n: &str| -> String { escape(g(n)).iter().collect() };
    let (index, input) = (esc("index"), esc("input"));
    let draft_start = draft[0].unwrap();
    let before = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\bs32\s+{index}\s*;")).search(body, 0).is_none()
        || re(&format!(r"\bu8\s+{input}\s*;")).search(body, 0).is_none()
        || re(&format!(r"\b{input}\s*=\s*{IDENT}\s*&\s*7\s*;")).search(slice(body, 0, draft_start), 0).is_none()
        || re(&format!(r"\bextern\s+s16\s+{}\s*;", esc("guard"))).search(before, 0).is_none()
        || ["guard", "tableone", "tabletwo"].iter().any(|k| !contains(&target, &format!("%hi({})", g(k).iter().collect::<String>())))
    {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let assign = g("assign");
    let mut pad = assign.to_vec();
    pad.extend(cs("\n                "));
    let (a, f, s2) = (sp("assign"), sp("first"), sp("second"));
    let fixed = edit(
        source,
        &[(start + a.0, start + a.1, vec![]), (start + f.0, start + f.0, pad.clone()), (start + s2.0, start + s2.0, pad)],
    );
    Some(vec![(cs("measured_split_table_index"), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_split_table_index.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
