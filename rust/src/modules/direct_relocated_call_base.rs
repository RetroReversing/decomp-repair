//! direct_relocated_call_base.py: use the relocated symbol directly when a byte-pointer copy changes call registers.
//! Complete for every argument (no `None`/keep-Python domain).
use super::csource::blank;
use super::integer_repair_support::{calls, edit, split_args, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{fullmatch, grp, span};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "direct_relocated_call_base";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Vec<(Text, Text)> {
    let join = |side: usize| -> Text {
        let lines: Vec<&Text> = rows.iter().map(|r| if side == 1 { &r.1 } else { &r.2 }).filter(|t| !t.is_empty()).collect();
        let mut out = vec![];
        for (k, l) in lines.iter().enumerate() {
            if k > 0 {
                out.push('\n');
            }
            out.extend_from_slice(l);
        }
        out
    };
    let (target, candidate) = (join(1), join(2));
    let Some(part) = view(source, name) else { return vec![] };
    let mut declarations = blank(header);
    declarations.push('\n');
    declarations.extend_from_slice(&part.clean);
    let macros: Vec<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&declarations).iter().map(|m| grp(&declarations, m, 1).unwrap().to_vec()).collect();
    let witness_re = re(&format!(
        r"lui (\$a[0-3]), %hi\(({IDENT})\)\naddiu \1, \1, %lo\(\2\)\n(?:[^\n]+\n){{0,8}}?jal ({IDENT})\naddu \1, (\$v[01]), \1(?:\n|$)"
    ));
    let mut results: Vec<(Text, Text)> = vec![];
    for w in finditer(&witness_re, &target, 0, target.len()) {
        let g = |n: usize| grp(&target, &w, n).unwrap().to_vec();
        let (arg, symbol, callee, offset) = (g(1), g(2), g(3), g(4));
        let (sym, cal) = (st(&symbol), st(&callee));
        let second = re(&format!(
            r"lui (\$t[0-9]), %hi\({sym}\)\naddiu \1, \1, %lo\({sym}\)\n(?:[^\n]+\n){{0,8}}?jal {cal}\naddu {}, \1, {}(?:\n|$)",
            esc(&arg),
            esc(&offset)
        ));
        if second.search(&candidate, 0).is_none() {
            continue;
        }
        if re(&format!(r"\bextern\s+char\s+{sym}\s*\[\s*\w*\s*\]\s*;")).search(&declarations, 0).is_none() {
            continue;
        }
        let sites = calls(&part, &callee);
        if sites.len() != 1 {
            continue;
        }
        let (start, end) = sites[0];
        let spans = split_args(&part.clean[start..end.max(start)]);
        let slot = (arg[arg.len() - 1] as u8 - b'0') as usize;
        if spans.len() <= slot {
            continue;
        }
        let (begin, end) = (start + spans[slot].0, start + spans[slot].1);
        let original = &source[begin.min(source.len())..end.min(source.len())];
        let Some(hit) = fullmatch(
            &[&cs(r"(\s*\(s32\)\s*\()"), &cs(&format!(r"({IDENT})")), &cs(r"\s*\+\s*"), &cs(&format!(r"({IDENT})")), &cs(r"(\)\s*)")],
            0,
            original,
        ) else {
            continue;
        };
        let (prefix, base, index, suffix) = (
            grp(original, &hit, 1).unwrap().to_vec(),
            grp(original, &hit, 2).unwrap().to_vec(),
            grp(original, &hit, 3).unwrap().to_vec(),
            grp(original, &hit, 4).unwrap().to_vec(),
        );
        if [&base, &index, &symbol, &callee, &cs("s32")].iter().any(|w| macros.contains(w)) {
            continue;
        }
        let (bs, is) = (st(&base), st(&index));
        let bindings = re_m(&format!(r"\bchar\s*\*\s*{bs}\s*=\s*{sym}\s*;")).find_all(&part.clean);
        if bindings.len() != 1 || re(&format!(r"\b{bs}\b")).find_all(part.body()).len() != 2 {
            continue;
        }
        if re(&format!(r"\b{sym}\b")).find_all(part.body()).len() != 1 {
            continue;
        }
        if re(&format!(r"\b{INTEGER}\s+{is}\s*;")).search(part.body(), 0).is_none() {
            continue;
        }
        let declaration = span(&bindings[0], 0).0;
        if !(part.opening < declaration && declaration < begin) {
            continue;
        }
        let mut replacement = prefix;
        replacement.extend_from_slice(&index);
        replacement.extend(cs(" + "));
        replacement.extend_from_slice(&symbol);
        replacement.extend_from_slice(&suffix);
        let edits: Vec<Edit> = vec![(begin, end, replacement)];
        let item = (cs(FAMILY), edit(source, &edits));
        if !results.contains(&item) {
            results.push(item);
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "direct_relocated_call_base.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows);
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
