//! measured_branch_byte_stores.py: three byte stores in each arm of a branch, reordered and the shared store moved into both arms,
//! when the measured target and candidate assembly (`rows`) show that order.
//! `variants` returns `None` where Python raises: `int(x, 0)` of a decimal literal with a leading zero, or a value over 128 bits.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

fn store_pattern() -> String {
    format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*([su]8)\s*\*\s*,\s*({NUM})\s*\)\s*=\s*({NUM})\s*;")
}

/// `int(text, 0)` of a `NUM`; `Err`: Python raises or the value is too large to compare here.
fn num(t: &[char]) -> Result<u128, ()> {
    int0(t)?.ok_or(())
}

fn normalize(rows: &[(Text, Text)], right: bool) -> Text {
    let mut lines: Vec<Text> = vec![];
    for (l, r) in rows {
        let t = if right { r } else { l };
        if t.is_empty() {
            continue;
        }
        let words: Vec<&[char]> = t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
        lines.push(words.join(&' '));
    }
    lines.join(&'\n')
}

/// `variants(source, name, header, rows)`: `rows` are `(index, left, right)` triples, the index dropped.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text)]) -> Result<Vec<(Text, Text)>, ()> {
    let target = normalize(rows, false);
    let candidate = normalize(rows, true);
    let t_re = re(&format!(
        r"addiu \$v0, \$zero, (?P<same>{NUM})\naddiu \$v1, \$zero, (?P<middle>{NUM})\nsb \$v0, (?P<first>{NUM})\(\$a0\)\nsb \$v0, (?P<third>{NUM})\(\$a0\)\naddiu \$v0, \$zero, (?P<last>{NUM})\nj [^\n]+\nsb \$v1, (?P<second>{NUM})\(\$a0\)"
    ));
    let c_re = re(&format!(
        r"addiu \$v0, \$zero, (?P<same>{NUM})\nsb \$v0, (?P<first>{NUM})\(\$a0\)\nsb \$v0, (?P<third>{NUM})\(\$a0\)\naddiu \$v0, \$zero, (?P<middle>{NUM})\nj [^\n]+\nsb \$v0, (?P<second>{NUM})\(\$a0\)"
    ));
    let (Some(t), Some(c)) = (t_re.search(&target, 0), c_re.search(&candidate, 0)) else { return Ok(vec![]) };
    // group numbers: target same 1, middle 2, first 3, third 4, last 5, second 6; candidate same 1, first 2, third 3, middle 4, second 5
    let (tg, cg) = (|k: usize| group(&target, &t, k), |k: usize| group(&candidate, &c, k));
    for (tk, ck) in [(1, 1), (2, 4), (3, 2), (6, 5), (4, 3)] {
        if num(tg(tk))? != num(cg(ck))? {
            return Ok(vec![]);
        }
    }
    let offsets = [num(tg(3))?, num(tg(6))?, num(tg(4))?];
    if offsets[1] != offsets[0] + 1 || offsets[2] != offsets[0] + 2 {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Ok(vec![]);
    }
    let store = re(&store_pattern());
    let branch_re = re(r"if\s*\([^{};]+\)\s*\{(?P<yes>[^{}]*)\}\s*else\s*\{(?P<no>[^{}]*)\}\s*(?P<after>M2C_FIELD\([^;]+\)\s*=\s*[^;]+;)");
    let body = part.body();
    let base_off = part.opening + 1;
    let mut results: Vec<(Text, Text)> = vec![];
    for branch in branch_re.find_all(body) {
        let mut arms: Vec<Vec<Vec<Option<usize>>>> = vec![];
        for key in [1usize, 2] {
            let text = group(body, &branch, key);
            let stores = store.find_all(text);
            let mut rest: Text = vec![];
            let mut last = 0;
            for m in &stores {
                rest.extend_from_slice(&text[last..m[0].unwrap()]);
                last = m[1].unwrap();
            }
            rest.extend_from_slice(&text[last..]);
            if stores.len() != 3 || !super::csource::strip(&rest).is_empty() {
                break;
            }
            arms.push(stores);
        }
        if arms.len() != 2 {
            continue;
        }
        let after_text = group(body, &branch, 3);
        let Some(after) = fullmatch(&[&cs(&store_pattern())], 0, after_text) else { continue };
        let (yes_text, no_text) = (group(body, &branch, 1), group(body, &branch, 2));
        let base = group(after_text, &after, 1);
        if arms.iter().enumerate().any(|(k, arm)| arm.iter().any(|m| group(if k == 0 { yes_text } else { no_text }, m, 1) != base)) {
            continue;
        }
        let (yes, no) = (&arms[0], &arms[1]);
        let offs = |text: &[char], arm: &Vec<Vec<Option<usize>>>| -> Result<Vec<u128>, ()> { arm.iter().map(|m| num(group(text, m, 3))).collect() };
        let vals = |text: &[char], arm: &Vec<Vec<Option<usize>>>| -> Result<Vec<u128>, ()> { arm.iter().map(|m| num(group(text, m, 4))).collect() };
        let same = num(tg(1))?;
        if offs(yes_text, yes)? != vec![offsets[0], offsets[2], offsets[1]]
            || offs(no_text, no)? != offsets.to_vec()
            || num(group(after_text, &after, 3))? != offsets[0] + 3
            || num(group(after_text, &after, 4))? != num(tg(5))?
            || vals(yes_text, yes)? != vec![same, same, num(tg(2))?]
        {
            continue;
        }
        let mut hay = source.to_vec();
        hay.push('\n');
        hay.extend_from_slice(header);
        let esc: String = escape(base).iter().collect();
        if re_m(&format!(r"^\s*#\s*define\s+{esc}\b")).search(&hay, 0).is_some() {
            continue;
        }
        let original = &source[base_off + branch[0].unwrap()..base_off + branch[1].unwrap()];
        let has = |needle: &str| {
            let n = cs(needle);
            original.windows(n.len()).any(|w| w == n.as_slice())
        };
        if has("/*") || has("//") || original.contains(&'#') {
            continue;
        }
        let ordered: Text = [0usize, 2, 1]
            .iter()
            .map(|&i| group(yes_text, &yes[i], 0).to_vec())
            .collect::<Vec<_>>()
            .join(&cs("\n                ")[..]);
        let mut replacement_yes = cs("\n                ");
        replacement_yes.extend(ordered);
        replacement_yes.extend(cs("\n                "));
        replacement_yes.extend_from_slice(after_text);
        replacement_yes.extend(cs("\n            "));
        let mut replacement_no = super::pattern_repairs::rstrip(no_text).to_vec();
        replacement_no.extend(cs("\n                "));
        replacement_no.extend_from_slice(after_text);
        replacement_no.extend(cs("\n            "));
        let (ys, ye) = span(&branch, 1);
        let (ns, ne) = span(&branch, 2);
        let (as_, ae) = span(&branch, 3);
        let edits: Vec<Edit> = vec![
            (base_off + ys, base_off + ye, replacement_yes),
            (base_off + ns, base_off + ne, replacement_no),
            (base_off + as_, base_off + ae, vec![]),
        ];
        // Python collects every branch's child (and may raise on a later one) and keeps the first
        results.push((cs("measured_branch_byte_stores"), edit(source, &edits)));
    }
    results.truncate(1);
    Ok(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, list, s, text, tuple};
    match name {
        "measured_branch_byte_stores.variants" => {
            let rows: Vec<(Text, Text)> = items(a[3]).iter().map(|r| {
                let p = items(r);
                (text(p[1]), text(p[2]))
            }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
