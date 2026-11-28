//! measured_control_flow.py: diff-gated KMC hypotheses for a flag merged at a shared exit and a counted list result.
//! `variants(source, name, rows)` agrees with the Python for every argument (no `None`).
use super::csource::grp;
use super::integer_repair_support::{edit, locals_for, refs, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, span};
use super::wave3_m_util::fullmatch;
use super::wave5_l_util::{answer, rows as parse_rows, Text};
use super::cs;

type Row = (Text, Text, Text);

fn starts(t: &[char], p: &str) -> bool {
    super::csource::starts_at(t, 0, p)
}

fn counted_list_result(source: &[char], name: &[char], rows: &[Row], index: usize) -> Vec<(String, Text)> {
    if index + 1 >= rows.len() || rows[index].1 != cs("move $v0, $a1") || rows[index].2 != cs("move $v0, $zero") {
        return vec![];
    }
    // `index >= 1` here: the caller rejects a change on the first row.
    if rows[index - 1].1 != rows[index - 1].2 || !starts(&rows[index - 1].1, "beqz $v1, ") {
        return vec![];
    }
    if !starts(&rows[index + 1].1, "lhu $v0, ") || rows[index + 1].1 != rows[index + 1].2 {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(body, 0).is_some() {
        return vec![];
    }
    let pattern = re_m(&format!(
        r"^([ \t]*({IDENT}) = 0;\n)[ \t]*if \(({IDENT}) != NULL\) \{{\s*do \{{([^{{}}]+)\}} while \(\3 != NULL\);\n([ \t]*\2 = ({IDENT});\n)[ \t]*\}}\s*return (\2);\s*\}}\s*$"
    ));
    let clean = &part.clean;
    let truncated = &clean[..part.end.min(clean.len())];
    let Some(hit) = pattern.search(truncated, part.opening + 1) else { return vec![] };
    let (count, result, lp) = (grp(clean, &hit, 6).unwrap(), grp(clean, &hit, 2).unwrap(), grp(clean, &hit, 4).unwrap());
    let c: String = count.iter().collect();
    let r: String = result.iter().collect();
    let Some(declaration) = re_m(&format!(r"^[ \t]*s32 {r};\n")).search(body, 0) else { return vec![] };
    if re(&format!(r"\b{r}\b")).find_all(body).len() != 4 {
        return vec![];
    }
    let earlier = &clean[part.opening + 1..hit[0].unwrap()];
    let word = re(&format!(r"\b{c}\b"));
    if word.find_all(earlier).len() != 2
        || re(&format!(r"\bs32 {c};")).search(earlier, 0).is_none()
        || re(&format!(r"\b{c} = 0;")).search(earlier, 0).is_none()
        || word.find_all(lp).len() != 1
        || re(&format!(r"\b{c} \+= {IDENT} == {IDENT};")).search(lp, 0).is_none()
    {
        return vec![];
    }
    let shift = part.opening + 1;
    let edits = vec![
        (shift + declaration[0].unwrap(), shift + declaration[1].unwrap(), vec![]),
        (span(&hit, 1).0, span(&hit, 1).1, vec![]),
        (span(&hit, 5).0, span(&hit, 5).1, vec![]),
        (span(&hit, 7).0, span(&hit, 7).1, count.to_vec()),
    ];
    vec![("measured_counted_list_result".to_string(), edit(source, &edits))]
}

/// `variants(source, name, rows)`.
pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> Vec<(String, Text)> {
    let changed: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.0 != [' ']).map(|(i, _)| i).collect();
    if changed.len() != 1 || changed[0] == 0 {
        return vec![];
    }
    let index = changed[0];
    let candidate = counted_list_result(source, name, rows, index);
    if !candidate.is_empty() {
        return candidate;
    }
    let Some(mv) = fullmatch(&[&cs(r"move\s+(\$v[01]),\s*\$a[0-3]")], 0, &rows[index].1) else { return vec![] };
    let mut want = cs("move ");
    want.extend_from_slice(grp(&rows[index].1, &mv, 1).unwrap());
    want.extend(cs(", $zero"));
    if rows[index].2 != want || rows[index - 1].0 != [' '] || !starts(&rows[index - 1].1, "bne ") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut candidates = vec![];
    for decl in locals_for(&part) {
        let ty = decl.type_(&part);
        if ![cs("s32"), cs("u32"), cs("int")].iter().any(|t| t.as_slice() == ty) || clean[decl.end - 1] != ';' {
            continue;
        }
        let uses = refs(&part, &decl);
        if uses.len() != 3 {
            continue;
        }
        let (zero, merge, test) = (uses[0], uses[1], uses[2]);
        let gap = |a: usize, b: usize| -> Text { if a >= b { vec![] } else { clean[a..b].to_vec() } };
        let zero_gap = gap(zero.1, merge.0);
        let Some(label) = re(&format!(r"\s*=\s*0\s*;\s*goto\s+({IDENT})\s*;")).match_at(&zero_gap, 0) else { continue };
        let l: String = grp(&zero_gap, &label, 1).unwrap().iter().collect();
        let mid = gap(merge.1, test.0);
        let pat = format!(r"\s*=\s*{IDENT}\s*;\s*{l}\s*:\s*if\s*\(\s*");
        if fullmatch(&[&cs(&pat)], 0, &mid).is_none() {
            continue;
        }
        if re(r"\s*==\s*0\s*\)").match_at(&clean[test.1..], 0).is_none() {
            continue;
        }
        let f: String = decl.name(&part).iter().collect();
        if re_m(&format!(r"^\s*#\s*define\s+{f}\b")).search(clean, 0).is_some() {
            continue;
        }
        let at = decl.end - 1;
        candidates.push(("measured_shared_exit_flag".to_string(), edit(source, &[(at, at, cs(" = 0"))])));
    }
    if candidates.len() == 1 { candidates } else { vec![] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_control_flow.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]), &parse_rows(a[2]))))),
        _ => None,
    }
}
