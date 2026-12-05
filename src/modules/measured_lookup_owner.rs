//! measured_lookup_owner.py: recover a missing owner argument in a guarded lookup.
use super::adjacent_halfword_fields::int_base0;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::wave7_i_util::*;
use super::{cs, escape};

type Text = Vec<char>;

const NUM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";

/// `variants(source, name, header, rows)`. Outer `None`: an `int(x, 0)` Python would reject (a leading zero) or too long.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let target = side_text(rows.iter().map(|r| &r.1[..]));
    let candidate = side_text(rows.iter().map(|r| &r.2[..]));
    // groups: 1 outer, 2 inner, 3 callee
    let t_re = re(&format!(
        r"lw \$v0, ({NUM})\(\$s0\)\nlw \$v0, ({NUM})\(\$v0\)\nbeqz \$v0, [^\n]+\nnop\njal ({IDENT})\nmove \$a1, \$v0"
    ));
    let c_re = re(&format!(
        r"lw \$v0, ({NUM})\(\$s0\)\nlw \$a0, ({NUM})\(\$v0\)\nbeqz \$a0, [^\n]+\nnop\njal ({IDENT})\nnop"
    ));
    let (Some(t), Some(c)) = (t_re.search(&target, 0), c_re.search(&candidate, 0)) else { return none };
    for k in 1..=3 {
        if group(&target, &t, k) != group(&candidate, &c, k) {
            return none;
        }
    }
    if !has(&target, "move $s0, $a0") || !has(&candidate, "move $s0, $a0") {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let callee = group(&target, &t, 3);
    let ce = st(&escape(callee));
    if re(&format!(r"\b{ce}\b")).search(header, 0).is_some() || re(&format!(r"\b{ce}\b")).find_all(&part.clean).len() != 2 {
        return none;
    }
    let before = &part.clean[..part.opening];
    let Some(proto) = re(&format!(r"\bvoid\s*\*\s*{ce}\s*\(\s*s32\s*\)\s*;")).search(before, 0) else { return none };
    let body = part.body();
    // groups: 1 first, 2 owner, 3 outer, 4 inner, 5 second
    let pattern = re(&format!(
        r"({IDENT})\s*=\s*M2C_FIELD\(\s*M2C_FIELD\(\s*({IDENT})\s*,\s*void\s*\*\*\s*,\s*({NUM})\s*\)\s*,\s*s32\s*\*\s*,\s*({NUM})\s*\)\s*;\s*if\s*\(\s*\1\s*!=\s*0\s*\)\s*{{\s*({IDENT})\s*=\s*{ce}\(\s*\1\s*\)\s*;\s*if\s*\(\s*\5\s*!=\s*NULL\s*\)\s*{{"
    ));
    let hits = finditer(&pattern, body, 0, body.len());
    if hits.len() != 1 {
        return none;
    }
    let m = &hits[0];
    if int_base0(group(body, m, 3))? != int_base0(group(&target, &t, 1))? || int_base0(group(body, m, 4))? != int_base0(group(&target, &t, 2))? {
        return none;
    }
    let (first, second, owner) = (group(body, m, 1), group(body, m, 5), group(body, m, 2));
    if first == second || first == owner || second == owner {
        return none;
    }
    let (fe, se, oe) = (st(&escape(first)), st(&escape(second)), st(&escape(owner)));
    let Some(_sig) = re(&format!(r"\bvoid\s*\*\s*{oe}\b")).search(before, 0) else { return none };
    let Some(d1) = re(&format!(r"\bs32\s+{fe}\s*;")).search(body, 0) else { return none };
    let Some(d2) = re(&format!(r"\bvoid\s*\*\s*{se}\s*;")).search(body, 0) else { return none };
    if re(&format!(r"\b{fe}\b")).find_all(body).len() != 4 {
        return none;
    }
    let refs = finditer(&re(&format!(r"\b{se}\b")), body, 0, body.len());
    let (m0, m1) = span(m, 0);
    let _ = m0;
    let inner_end = close(&part.clean, part.opening + m1, '{', '}');
    let after = refs.iter().filter(|h| span(h, 0).0 >= m1).count();
    let Some(inner_end) = inner_end.filter(|&e| e != 0) else { return none };
    if refs.len() != 4 || after != 1 || refs.iter().any(|h| part.opening + 1 + span(h, 0).0 >= inner_end) {
        return none;
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re_m(&format!(r"^\s*#\s*define\s+(?:{fe}|{se}|{oe})\b")).search(&both, 0).is_some() {
        return none;
    }
    let start = part.opening + 1;
    let old = &source[(start + m0).min(source.len())..(start + m1).min(source.len())];
    if has(old, "/*") || has(old, "//") {
        return none;
    }
    let (f, s, o, co, outer, inner) = (st(first), st(second), st(owner), st(callee), st(group(body, m, 3)), st(group(body, m, 4)));
    let _ = s;
    let replacement = format!(
        "{f} = M2C_FIELD(M2C_FIELD({o}, void **, {outer}), void **, {inner});\n    if ({f} != NULL) {{\n        {f} = {co}({o}, {f});\n        if ({f} != NULL) {{"
    );
    let (ps, pe) = span(&proto, 0);
    let mut edits = vec![
        (ps, pe, cs(&format!("void *{co}(void *, void *);"))),
        (start + span(&d1, 0).0, start + span(&d1, 0).1, cs(&format!("void *{f};"))),
        (start + span(&d2, 0).0, start + span(&d2, 0).1, vec![]),
        (start + m0, start + m1, cs(&replacement)),
    ];
    for h in refs.iter().filter(|h| span(h, 0).0 >= m1) {
        edits.push((start + span(h, 0).0, start + span(h, 0).1, cs(&f)));
    }
    Some(vec![("measured_lookup_owner".to_string(), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_lookup_owner.variants" => Some(answer(variants(&text(a[0]), &text(a[1]), &text(a[2]), &decode_rows(a[3])))),
        _ => None,
    }
}
