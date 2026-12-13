//! measured_interpolation_calls.py: stage two signed-halfword lookups used in a fixed-point interpolation.
//! Domain: a hexadecimal digit that is not ASCII in an assembly row (Python's `int` accepts it) makes `variants` answer `None`
//! (keep the Python), when the rows are reached.
use super::csource::rfind_str;
use super::integer_repair_support::{edit, locals_for, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, Edit};
use super::wave3_m_util::{find_sub, fullmatch, grp, span};
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "measured_interpolation_calls";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let Some(part) = view(source, name) else { return none };
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\b(?:volatile|asm|__asm__|setjmp|longjmp)\b").search(&part.clean, 0).is_some()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s16|s32)\s*;").search(header, 0).is_some()
        || find_sub(&context, &cs("__repair_interp_"), 0).is_some()
    {
        return none;
    }
    let pattern = re(&format!(
        r"(?P<low>{IDENT})\s*=\s*(?P<call>{IDENT})\s*\(\s*(?P<index>{IDENT})\s*\)\s*;\s*return\s*\(\s*s16\s*\)\s*\(\s*(?P=low)\s*\+\s*\(\s*\(\s*\(\s*(?P<input>{IDENT})\s*&\s*(?P<mask>{NUMBER})\s*\)\s*\*\s*\(\s*(?P=call)\s*\(\s*(?P=index)\s*\+\s*1\s*\)\s*-\s*(?P=low)\s*\)\s*\)\s*/\s*(?P<divisor>{NUMBER})\s*\)\s*\)\s*;"
    ));
    let matches = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if matches.len() != 1 {
        return none;
    }
    let m = &matches[0];
    let g = |n: usize| grp(&part.clean, m, n).unwrap().to_vec();
    let (low, call, index, input) = (g(1), g(2), g(3), g(4));
    let decls = locals_for(&part);
    let ty = |n: &[char]| decls.iter().rev().find(|d| d.name(&part) == n).map(|d| d.type_(&part).to_vec());
    let at = rfind_str(&part.clean, name, part.opening);
    let signature: Text = if at < 0 { vec![] } else { slice(&part.clean, at as usize, part.opening).to_vec() };
    let (ms, me) = span(m, 0);
    let (el, ei, en) = (esc(&low), esc(&index), esc(&input));
    let body = part.body();
    if ty(&low) != Some(cs("s16"))
        || ty(&index) != Some(cs("s32"))
        || !(low != index && low != input && index != input)
        || re(&format!(r"\bs32\s+{en}\s*(?:,|\))")).search(&signature, 0).is_none()
        || re(&format!(r"(?&)\s*(?:{el}|{ei}|{en})\b")).search(body, 0).is_some()
        || re(r"/[*/]|#").search(slice(source, ms, me), 0).is_some()
    {
        return none;
    }
    let prefix = rstrip(slice(&part.clean, part.opening + 1, ms));
    if let Some(&last) = prefix.last() {
        if !";{}".contains(last) {
            return none;
        }
    }
    let ec = esc(&call);
    if re(&format!(r"\bs16\s+{ec}\s*\(\s*(?:s32\s*(?:{IDENT})?\s*)?\)\s*;")).search(&context, 0).is_none()
        || re(&format!(r"\b{ec}\s*\([^;{{}}]*\)\s*\{{")).search(&part.clean, 0).is_some()
    {
        return none;
    }
    let names = re(&format!(r"\b(?:{el}|{ei}|{en}|{ec})\b"));
    for line in re_m(r"^\s*#\s*define[^\n]*").find_all(&context) {
        if names.search(slice(&context, line[0].unwrap(), line[1].unwrap()), 0).is_some() {
            return none;
        }
    }
    let mut left: Vec<Text> = vec![];
    let mut right: Vec<Text> = vec![];
    for (_, a, b) in rows {
        let n = normalized_integer_lines(&[a.clone(), b.clone()])?;
        if !n[0].is_empty() {
            left.push(n[0].clone());
        }
        if !n[1].is_empty() {
            right.push(n[1].clone());
        }
    }
    let jal = cs(&format!("jal {}", string(&call)));
    let calls: Vec<Vec<usize>> = [&left, &right].iter().map(|seq| seq.iter().enumerate().filter(|(_, l)| **l == jal).map(|(i, _)| i).collect()).collect();
    if calls.iter().any(|c| c.len() != 2) {
        return none;
    }
    let (target_first, target_second) = (calls[0][0], calls[0][1]);
    let cand_second = calls[1][1];
    let shift = cs(r"sll (\$s[0-7]), \$v0, 16");
    let mut regs: Vec<Text> = vec![];
    for line in &left[target_first + 1..target_second] {
        if let Some(c) = fullmatch(&[&shift], 0, line) {
            let r = grp(line, &c, 1).unwrap().to_vec();
            if !regs.contains(&r) {
                regs.push(r);
            }
        }
    }
    let tail = &right[cand_second + 1..];
    let ok = regs.iter().any(|reg| {
        let moved = cs(&format!("move {}, $v0", string(reg)));
        let pat = cs(&format!(r"sll \$\w+, {}, 16", esc(reg)));
        tail.contains(&moved) && tail.iter().any(|line| fullmatch(&[&pat], 0, line).is_some())
    });
    if !ok {
        return none;
    }
    let (mask, divisor) = (string(grp(&part.clean, m, 5).unwrap()), string(grp(&part.clean, m, 6).unwrap()));
    let (l, c, i, inp) = (string(&low), string(&call), string(&index), string(&input));
    let staged = cs(&format!(
        "__repair_interp_first = {c}({i});\n    {l} = __repair_interp_first;\n    __repair_interp_delta = {c}({i} + 1) - {l};\n    return (s16) ({l} + ((({inp} & {mask}) * __repair_interp_delta) / {divisor}));"
    ));
    let o = part.opening + 1;
    let edits: Vec<Edit> = vec![
        (o, o, cs("\n    s32 __repair_interp_first;\n    s32 __repair_interp_delta;")),
        (ms, me, staged),
    ];
    Some(vec![(cs(FAMILY), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_interpolation_calls.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
