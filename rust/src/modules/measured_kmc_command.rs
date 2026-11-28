//! measured_kmc_command.py: stage a command word when an unprototyped allocator was given a stale argument.
//!
//! `None` (keep the Python): `normalized_integer_lines` hands over, or a matched number is one Python's `integer` / `int`
//! rejects or one that does not fit an `i128`.
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::csource::blank;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, contains, group, py_int, re, span};
use super::wave6m_util::*;

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &Rows) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(40..=90).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = join_lines(&normalized_integer_lines(&lefts)?);
    let t_re = re(&format!(
        r"jal ({IDENT})\nmove \$s1, \$v0\nmove \$s2, \$v0\njal ({IDENT})\nmove \$a0, \$s2\nlw \$v1, (\d+)\(\$s1\)\nlui \$a0, (\d+)\nori \$a0, \$a0, (\d+)\naddiu \$v0, \$v1, 8\nsw \$v0, \3\(\$s1\)\nsw \$a0, \(\$v1\)\njal \1\nsw \$s2, 4\(\$v1\)"
    ));
    let hit = t_re.search(&target, 0);
    let mut changes: Vec<Vec<Text>> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        changes.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
    }
    let Some(hit) = hit else { return none };
    let (h_alloc, h_init, h_field, h_hi, h_lo) =
        (group(&target, &hit, 1), group(&target, &hit, 2), group(&target, &hit, 3), group(&target, &hit, 4), group(&target, &hit, 5));
    let pair = |a: &str, b: Text| changes.contains(&vec![chars(a), b]);
    if changes.len() != 3
        || !pair("sw $a0, ($v1)", chars("sw $a1, ($v1)"))
        || !pair("", cat(&[&chars("lui $a1, "), h_hi]))
        || !pair("", cat(&[&chars("ori $a1, $a1, "), h_lo]))
    {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return none };
    part.end = end;
    let temporary = chars("__repair_command_word");
    let body = part.body().to_vec();
    let draft_re = re(&format!(
        r"({IDENT}) = ({IDENT})\(\);\s*({IDENT}) = ({IDENT})\(\);\s*({IDENT})\(\3\);\s*({IDENT}) = M2C_FIELD\(\1, void \*\*, ({NUMBER})\);\s*M2C_FIELD\(\1, void \*\*, \7\) = \(void \*\) \(\6 \+ 8\);\s*(M2C_FIELD\(\6, s32 \*, 0\) = ({NUMBER});)\s*M2C_FIELD\(\6, s32 \*, 4\) = \3;\s*\3 = \4\(\9\);"
    ));
    let Some(draft) = draft_re.search(&body, 0) else { return none };
    let mut cl = part.clean.clone();
    cl.extend(blank(header));
    if contains(&cl, "__repair_command_word") {
        return none;
    }
    let g = |k: usize| group(&body, &draft, k);
    let (value, alloc, init, field, store, word) = (g(3), g(4), g(5), g(7), g(8), g(9));
    if alloc != h_alloc || init != h_init || integer(field)? != py_int(h_field, 10)? {
        return none;
    }
    let want = py_int(h_hi, 10)?.checked_shl(16).and_then(|v| Some(v | py_int(h_lo, 10)?))?;
    if integer(word)? != want {
        return none;
    }
    let an: String = super::escape(alloc).iter().collect();
    let _ = an;
    let decl = cat(&[&chars(r"s32 "), alloc, &chars("();")]);
    // `\bs32 alloc\(\);` (alloc is an identifier: no escaping needed)
    let decl_re = re(&format!(r"\bs32 {}\(\);", alloc.iter().collect::<String>()));
    let _ = decl;
    if decl_re.search(&part.clean[..part.opening], 0).is_none() {
        return none;
    }
    let local_re = re(&format!(r"\bs32\s+({})\s*;", value.iter().collect::<String>()));
    let Some(local) = local_re.search(&body, 0) else { return none };
    let start = part.opening + 1;
    let replacement = cat(&[&temporary, &chars(" = "), word, &chars(";\n    "), &replace_all(store, word, &temporary)]);
    let call = cat(&[alloc, &chars("("), word, &chars(")")]);
    let (d0, d1) = span(&draft, 0);
    let Some(position) = find_in(&body, &call, d0, d1) else { return none };
    let (l0, l1) = span(&local, 0);
    let (s0, s1) = span(&draft, 8);
    let fixed = edit(
        source,
        &[
            (start + l0, start + l1, cat(&[&chars("u32 "), value, &chars(";\n    s32 "), &temporary, &chars(";")])),
            (start + s0, start + s1, replacement),
            (start + position, start + position + call.len(), cat(&[alloc, &chars("()")])),
        ],
    );
    Some(vec![("measured_staged_command_word".to_string(), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "measured_kmc_command.variants" => Some(encode_variants(variants(&text(a[0]), &text(a[1]), &text(a[2]), &decode_rows(a[3])))),
        _ => None,
    }
}
