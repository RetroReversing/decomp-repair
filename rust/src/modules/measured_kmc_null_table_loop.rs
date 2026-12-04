//! measured_kmc_null_table_loop.py: recover a counted table loop when the increment was duplicated into both arms.
//! Public: [`variants`]`(source, name, header, rows)`. `None` (`ni`) only where Python's `integer` rejects a literal.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::measured_kmc_byte_or::{statement, Row};
use super::narrow_store_repairs::declared;
use super::operand_lifetime_repairs::escaped;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{cs, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let join = |side: usize| -> Text {
        let mut out = vec![];
        for r in rows {
            let t = if side == 1 { &r.1 } else { &r.2 };
            if !t.is_empty() {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.extend_from_slice(t);
            }
        }
        out
    };
    let (target, candidate) = (join(1), join(2));
    if !(re(r"\bbeql\s+\$\w+,\s*\$zero,").search(&target, 0).is_some()
        && re(r"\bbnez\s+\$\w+,").search(&candidate, 0).is_some()
        && re(r"\bj\s+\S+").search(&candidate, 0).is_some())
    {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:setjmp|longjmp|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return none;
    }
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let blanked = blank(&both);
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})([^\n]*)"));
    let definitions: Vec<(Text, Text)> =
        finditer(&define, &blanked, 0, blanked.len()).iter().map(|m| (group(&blanked, m, 1).to_vec(), group(&blanked, m, 2).to_vec())).collect();
    let field = format!(r"M2C_FIELD\(\s*(?P<obj>{IDENT})\s*,\s*s32\s*\*\s*,\s*{NUMBER}\s*\)");
    let indexed = format!(r"M2C_FIELD\(\s*\(\s*\(\s*(?P=idx)\s*\*\s*4\s*\)\s*\+\s*(?P=table)\s*\)\s*,\s*s32\s*\*\s*,\s*{NUMBER}\s*\)");
    let pattern = format!(
        r"(?P<idx>{IDENT})\s*=\s*0\s*;\s*do\s*{{\s*(?P<table>{IDENT})\s*=\s*{field}\s*;\s*if\s*\(\s*(?P=table)\s*==\s*0\s*\)\s*{{\s*(?P<nullinc>(?P=idx)\s*\+=\s*1\s*;)\s*}}\s*else\s*{{\s*(?P<value>{IDENT})\s*=\s*{indexed}\s*;\s*(?P<valueinc>(?P=idx)\s*\+=\s*1\s*;)\s*if\s*\(\s*(?P=value)\s*!=\s*0\s*\)\s*{{\s*(?P<call>{IDENT})\s*\(\s*(?P=value)\s*\)\s*;\s*}}\s*}}\s*}}\s*while\s*\(\s*(?P=idx)\s*<\s*(?P<limit>{NUMBER})\s*\)\s*;"
    );
    let loop_re = rx(&[&cs(&pattern)], 0);
    for hit in finditer(&loop_re, &part.clean, part.opening + 1, part.end - 1) {
        let k = |n: &str| loop_re.names[n];
        let g = |n: &str| group(&part.clean, &hit, k(n));
        let (idx, table, value, obj, call) = (g("idx"), g("table"), g("value"), g("obj"), g("call"));
        let start = hit[0].unwrap();
        if !statement(&part, start) {
            continue;
        }
        let roles = [idx, table, value, obj];
        let distinct: BTreeSet<&[char]> = roles.iter().copied().collect();
        if distinct.len() != roles.len() || declared(&part, idx, start, header) != Some((cs("s32"), vec![])) || escaped(part.body(), idx) {
            continue;
        }
        let limit = integer(g("limit"))?;
        if !(0 < limit && limit <= 0x7fffffff) {
            continue;
        }
        let esc = |t: &[char]| -> String { super::escape(t).iter().collect() };
        if re(&format!(r"\b{}\s*\([^;{{}}]*\)\s*\{{", esc(call))).search(part.body(), 0).is_some() {
            continue;
        }
        let word = re(&format!(r"\b{}\b", esc(idx)));
        if definitions.iter().any(|(m, body)| m == idx || m == call || word.search(body, 0).is_some()) {
            continue;
        }
        let (null_s, null_e) = span(&hit, k("nullinc"));
        let (val_s, val_e) = span(&hit, k("valueinc"));
        let opening = (start..null_s).find(|&i| part.clean[i] == '{').unwrap();
        let ending = (val_e..hit[1].unwrap()).rev().find(|&i| part.clean[i] == '}').unwrap();
        let prefix: String = format!("for ({0} = 0; {0} < {1}; {0}++) ", idx.iter().collect::<String>(), g("limit").iter().collect::<String>());
        let replacement = edit(slice(source, opening, ending + 1), &[(null_s - opening, null_e - opening, vec![]), (val_s - opening, val_e - opening, vec![])]);
        let mut with_prefix = cs(&prefix);
        with_prefix.extend_from_slice(&replacement);
        return Some(vec![("counted_null_table_for".to_string(), edit(source, &[(start, hit[1].unwrap(), with_prefix)]))]);
    }
    none
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_null_table_loop.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
