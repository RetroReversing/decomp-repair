//! measured_conditional_call_stage.py: stage a conditional global read and a later call's owner argument.
//!
//! Python's `variants(source, name, header, rows, *, resolve=None)` takes a symbol-address callback. `variants` here takes
//! it as `resolve: Option<&dyn Fn(&[char]) -> Option<i128>>` (`None` is the Python's `resolve=None`: nothing offered).
//! The differential test passes the callback as a symbol table (see `dispatch`).
use super::adjacent_halfword_fields::int_base0;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::wave7_i_util::*;
use super::{cs, escape};

type Text = Vec<char>;

const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

/// `variants(source, name, header, rows, *, resolve)`. Outer `None`: an `int(x, 0)` Python would reject (a leading zero).
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[(Text, Text, Text)],
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    let target = side_text(rows.iter().map(|r| &r.1[..]));
    let candidate = side_text(rows.iter().map(|r| &r.2[..]));
    // TARGET groups: 1 slot, 2 cond, 3 field, 4 test
    let t_re = re(&format!(
        r"lui \$v0, %hi\(({IDENT})\)\nlw \$v0, %lo\(\1\)\(\$v0\)\nlui \$v1, %hi\(({IDENT})\)\nlw \$v1, %lo\(\2\)\(\$v1\)\nsh \$zero, ({NUM})\(\$v0\)\nlh \$v1, ({NUM})\(\$v1\)"
    ));
    // CANDIDATE groups: 1 slot, 2 field, 3 cond, 4 test
    let c_re = re(&format!(
        r"lui \$v0, %hi\(({IDENT})\)\nlw \$v0, %lo\(\1\)\(\$v0\)\nsh \$zero, ({NUM})\(\$v0\)\nlui \$v0, %hi\(({IDENT})\)\nlw \$v0, %lo\(\3\)\(\$v0\)\nlh \$v1, ({NUM})\(\$v0\)"
    ));
    let ct_re = re(&format!(r"move \$a0, \$s0\naddiu \$a1, \$zero, ({NUM})\njal ({IDENT})\nnop"));
    let cc_re = re(&format!(r"addiu \$a1, \$zero, ({NUM})\njal ({IDENT})\nmove \$a0, \$s0"));
    let (Some(t), Some(c), Some(ct), Some(cc)) =
        (t_re.search(&target, 0), c_re.search(&candidate, 0), ct_re.search(&target, 0), cc_re.search(&candidate, 0))
    else {
        return none;
    };
    let tg = |k: usize| group(&target, &t, k);
    let cg = |k: usize| group(&candidate, &c, k);
    if tg(1) != cg(1) || tg(2) != cg(3) || tg(3) != cg(2) || tg(4) != cg(4) {
        return none;
    }
    if group(&target, &ct, 1) != group(&candidate, &cc, 1) || group(&target, &ct, 2) != group(&candidate, &cc, 2) {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let callee = st(&escape(group(&target, &ct, 2)));
    let body = part.body();
    // groups: 1 first, 2 base, 3 slot, 4 field, 5 condition, 6 cond, 7 test, 8 choice, 9 elsebody, 10 value, 11 owner
    let pattern = re(&format!(
        r"(M2C_FIELD\(\s*{IDENT}\s*,\s*s8\s*\*\s*,\s*{NUM}\s*\)\s*=\s*1\s*;)\s*M2C_FIELD\(\s*M2C_FIELD\(\s*&\s*({IDENT})\s*,\s*void\s*\*\*\s*,\s*({NUM})\s*\)\s*,\s*u16\s*\*\s*,\s*({NUM})\s*\)\s*=\s*0U?\s*;\s*if\s*\(\s*M2C_FIELD\(\s*(M2C_FIELD\(\s*&\s*\2\s*,\s*void\s*\*\*\s*,\s*({NUM})\s*\))\s*,\s*s16\s*\*\s*,\s*({NUM})\s*\)\s*==\s*{NUM}\s*\)\s*{{\s*({IDENT})\s*=\s*{NUM}\s*;\s*}}\s*else\s*{{([^{{}}]*?)\b\8\s*=\s*({NUM})\s*;\s*}}\s*{callee}\(\s*({IDENT})\s*,\s*\8\s*\)\s*;"
    ));
    let hits = finditer(&pattern, body, 0, body.len());
    if hits.len() != 1 {
        return none;
    }
    let m = &hits[0];
    let mg = |k: usize| group(body, m, k);
    if int_base0(mg(4))? != int_base0(tg(3))? || int_base0(mg(7))? != int_base0(tg(4))? {
        return none;
    }
    if int_base0(mg(10))? != int_base0(group(&target, &ct, 1))? {
        return none;
    }
    let Some(base) = resolve(mg(2)) else { return none };
    if resolve(tg(1)) != Some(base + int_base0(mg(3))?) || resolve(tg(2)) != Some(base + int_base0(mg(6))?) {
        return none;
    }
    let owner = st(&escape(mg(11)));
    let choice = st(&escape(mg(8)));
    if re(&format!(r"\bs32\s+{owner}\b")).search(&part.clean[..part.opening], 0).is_none() {
        return none;
    }
    if re(&format!(r"\b(?:s32|M2C_UNK)\s+{choice}\s*;")).search(body, 0).is_none() {
        return none;
    }
    if re(&format!(r"\b{IDENT}\s*\(")).search(mg(9), 0).is_none() {
        return none;
    }
    let (tmp_ptr, tmp_owner) = ("__repair_condition_owner", "__repair_call_owner");
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    for x in [tmp_ptr, tmp_owner] {
        if re(&format!(r"\b{}\b", st(&escape(&cs(x))))).search(&both, 0).is_some() {
            return none;
        }
    }
    let base_e = st(&escape(mg(2)));
    if re_m(&format!(r"^\s*#\s*define\s+(?:{base_e}|{owner}|{choice})\b")).search(&both, 0).is_some() {
        return none;
    }
    let start = part.opening + 1;
    let (m0, m1) = span(m, 0);
    let original = &source[(start + m0).min(source.len())..(start + m1).min(source.len())];
    if has(original, "/*") || has(original, "//") || has(original, "#") {
        return none;
    }
    let (f0, f1) = span(m, 1);
    let (c0, c1) = span(m, 5);
    let (e1, o0, o1) = (span(m, 9).1, span(m, 11).0, span(m, 11).1);
    let owner_text = st(mg(11));
    let condition = st(mg(5));
    let edits = vec![
        (start, start, cs(&format!("\n    void *{tmp_ptr};\n    s32 {tmp_owner};"))),
        (start + f0, start + f0, cs(&format!("{tmp_owner} = {owner_text};\n    "))),
        (start + f1, start + f1, cs(&format!("\n    {tmp_ptr} = {condition};"))),
        (start + c0, start + c1, cs(tmp_ptr)),
        (start + e1, start + e1, cs(&format!("{tmp_owner} = {owner_text};\n        "))),
        (start + o0, start + o1, cs(tmp_owner)),
    ];
    Some(vec![("measured_conditional_call_stage".to_string(), edit(source, &edits))])
}

/// The differential test's wire form: the fifth argument is the symbol table the Python generator's `resolve`
/// closure answers from (a list of `[name, address]` pairs; a name missing from it resolves to `None`).
pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_conditional_call_stage.variants" => {
            let table: Vec<(Text, i128)> = items(a[4])
                .iter()
                .map(|p| {
                    let q = items(p);
                    (text(q[0]), q[1].parse().unwrap())
                })
                .collect();
            let resolve = |n: &[char]| table.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            Some(answer(variants(&text(a[0]), &text(a[1]), &text(a[2]), &decode_rows(a[3]), Some(&resolve))))
        }
        _ => None,
    }
}
