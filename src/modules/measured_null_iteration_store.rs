//! measured_null_iteration_store.py: recover a null-result loop edge and its successful call's delay-slot store.
use super::adjacent_halfword_fields::int_base0;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span};
use super::wave7_i_util::*;
use super::cs;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "measured_null_iteration_store";
const REG: &str = r"\$\w+";
const VALUE: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn halfword(base: &str, offset: &str) -> String {
    format!(r"\(\s*\*\s*\(\s*s16\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(\s*{base}\s*\)\s*\+\s*{offset}\s*\)\s*\)")
}

/// `variants(source, name, rows)`. Outer `None`: an `int(x, 0)` Python would reject (a leading zero) or too long.
pub fn variants(source: &[char], name: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !has(source, "NULL") || !rows.iter().any(|r| has(&r.1, "beql ")) {
        return none;
    }
    let target = side_text(rows.iter().map(|r| &r.1[..]));
    // groups: 1 object, 2 count, 3 inner, 4 inner_offset, 5 arg, 6 value_reg, 7 value, 8 zero, 9 call, 10 field, 11 result,
    // 12 bonus, 13 result_field
    let edge_re = re(&format!(
        r"move ({REG}), \$v0\nbeql \1, \$zero, [^\n]+\naddiu ({REG}), \2, 1\nlw ({REG}), ({VALUE})\(\1\)\naddiu \$a0, \$zero, ({VALUE})\naddiu ({REG}), \$zero, ({VALUE})\nsh \$zero, ({VALUE})\(\1\)\njal ({IDENT})\nsh \6, ({VALUE})\(\1\)\naddiu ({REG}), \$v0, ({VALUE})\nsh \11, ({VALUE})\(\3\)"
    ));
    let evidence = edge_re.find_all(&target);
    if evidence.is_empty() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return none;
    }
    let clean = &part.clean;
    let entry_re = re(&format!(
        r"\bdo\s*{{\s*({IDENT})\s*=\s*{IDENT}\s*\([^;{{}}]+\)\s*;\s*(if\s*\(\s*\1\s*!=\s*NULL\s*\)\s*){{"
    ));
    let tail_re = re(&format!(r"\s*(({IDENT})\s*\+=\s*1\s*;)\s*}}\s*while\s*\("));
    let mut result: Vec<(String, Text)> = vec![];
    for entry in finditer(&entry_re, clean, part.opening + 1, part.end) {
        let opening = span(&entry, 0).1 - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let after = super::pattern_repairs::slice(clean, end, part.end);
        let Some(tail) = tail_re.match_at(after, 0) else { continue };
        if re(r"\b(?:break|continue)\b").search(super::pattern_repairs::slice(clean, opening + 1, end - 1), 0).is_some() {
            continue;
        }
        let count = st(group(after, &tail, 2));
        if re(&format!(r"(?<=[;{{}}])\s*(?:int|s32|u32)\s+{count}\s*;"))
            .search(&clean[part.opening..span(&entry, 0).0], 0)
            .is_none()
        {
            continue;
        }
        let obj = st(group(clean, &entry, 1));
        // groups: 1 inner, 2 inner_offset, 3 zero, 4 result_store, 5 result_field, 6 call, 7 arg, 8 bonus, 9 space,
        // 10 field_store, 11 field, 12 value
        let stores_re = re(&format!(
            r"\s*({IDENT})\s*=\s*\(\s*\*\s*\(\s*void\s*\*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(\s*{obj}\s*\)\s*\+\s*({VALUE})\s*\)\s*\)\s*;\s*{h0}\s*=\s*0\s*;\s*({h1}\s*=\s*\(\s*s16\s*\)\s*\(\s*({IDENT})\(\s*({VALUE})\s*\)\s*\+\s*({VALUE})\s*\)\s*;)(\s*)({h2}\s*=\s*({VALUE})\s*;)",
            h0 = halfword(&obj, &format!("({VALUE})")),
            h1 = halfword(r"\1", &format!("({VALUE})")),
            h2 = halfword(&obj, &format!("({VALUE})")),
        ));
        // `match(clean, pos, endpos)`: the text ends at `end`
        let limited = &clean[..end];
        let Some(stores) = stores_re.match_at(limited, opening + 1) else { continue };
        // named groups of the pattern in the Python's `_stores`: the halfword's offset groups come first in the text
        // (zero 3, result_field 5, field 11) and the Python's names map as below
        let sg = |k: usize| group(limited, &stores, k);
        let mut found = false;
        for edge in &evidence {
            if sg(6) != group(&target, edge, 9) {
                continue;
            }
            let pairs = [(2, 4), (7, 5), (12, 7), (3, 8), (11, 10), (8, 12), (5, 13)];
            let mut all = true;
            for (sk, ek) in pairs {
                if int_base0(sg(sk))? != int_base0(group(&target, edge, ek))? {
                    all = false;
                    break;
                }
            }
            if all {
                found = true;
                break;
            }
        }
        if !found {
            continue;
        }
        let step = st(group(after, &tail, 1));
        let guard = format!("if (!{obj}) {{ {step} continue; }}\n");
        let g0 = span(&entry, 2).0;
        let line_start = source[..g0.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let indent = &source[line_start..g0];
        if !super::csource::strip(indent).is_empty() {
            continue;
        }
        let mut swap: Text = vec![];
        for k in [10usize, 9, 4] {
            let (a, b) = span(&stores, k);
            swap.extend_from_slice(&source[a..b]);
        }
        let mut guard_text = cs(&guard);
        guard_text.extend_from_slice(indent);
        let (s0, s1) = span(&tail, 1);
        result.push((
            FAMILY.to_string(),
            edit(source, &[
                (g0, span(&entry, 2).1, guard_text),
                (span(&stores, 4).0, span(&stores, 10).1, swap),
                (end + s0, end + s1, cs(&format!("do {{ {step} }} while (0);"))),
            ]),
        ));
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_null_iteration_store.variants" => Some(answer(variants(&text(a[0]), &text(a[1]), &decode_rows(a[2])))),
        _ => None,
    }
}
