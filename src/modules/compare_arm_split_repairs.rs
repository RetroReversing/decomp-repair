//! compare_arm_split_repairs.py: a two-arm lookup with one compare after it, written with the compare in each arm; and a
//! byte-masked helper compare split into arms. Complete for every argument (the Python `_strip` kernel and loop agree).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, slice_from};
use super::wave3_m_util::{grp, strip, sub};
use super::csource::blank;
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "compare_into_arms";

fn t(s: &str) -> Text {
    cs(s)
}
fn st(x: &[char]) -> String {
    x.iter().collect()
}

fn pattern() -> crate::pyre::Regex {
    // groups: 1 indent 2 y 3 key 4 flag 5 arm1 6 x 7 table 8 ptype 9 row 10 base 11 offset 12 index
    re(&format!(
        r"([ \t]*)({IDENT})\s*=\s*({IDENT})\s*;[ \t]*\n[ \t]*if\s*\(([^\n;]+)\)\s*(\{{?\s*({IDENT})\s*=\s*({IDENT})\s*\[\s*\(\s*u8\s*\)\s*\2\s*\]\s*;\s*\}}?)\s*else\s*\{{\s*((?:u8|char|unsigned\s+char))\s*\*\s*({IDENT})\s*=\s*({IDENT})\s*\+\s*(\([^;]*\)|[^;]+?)\s*;\s*\6\s*=\s*\9\s*\[\s*({IDENT})\s*\]\s*;\s*\}}\s*if\s*\(\s*\6\s*==\s*\(\s*u8\s*\)\s*\2\s*\)\s*return\s+1\s*;\s*return\s+0\s*;"
    ))
}

/// `_python_strip(expression)`.
fn py_strip(e: &[char]) -> Text {
    let e = strip(e);
    if e.first() == Some(&'(') && e.last() == Some(&')') {
        let mut depth = 0i64;
        for (at, &c) in e.iter().enumerate() {
            depth += (c == '(') as i64;
            depth -= (c == ')') as i64;
            if depth == 0 && at + 1 < e.len() {
                return e.to_vec();
            }
        }
        return e[1..e.len() - 1].to_vec();
    }
    e.to_vec()
}

struct G {
    i: Text,
    y: Text,
    x: Text,
    key: Text,
    table: Text,
    row: Text,
    base: Text,
    index: Text,
    ptype: Text,
    flag: Text,
    offset: Text,
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn build(g: &G, direct: bool, split: bool) -> Text {
    let (i, y, x, key, table, row) = (st(&g.i), st(&g.y), st(&g.x), st(&g.key), st(&g.table), st(&g.row));
    let first = if direct {
        format!("if ({table}[(u8){y}] != (u8){y})\n{i}    return 0;\n{i}  return 1;")
    } else {
        format!("{x} = {table}[(u8){y}];\n{i}  if ({x} != (u8){y})\n{i}    return 0;\n{i}  return 1;")
    };
    let (ptype, base, offset, flag, index) = (st(&g.ptype), st(&g.base), st(&g.offset), st(&g.flag), st(&g.index));
    let address = if split {
        format!("{ptype} *__repair_base = {base};\n{i}  u32 __repair_off = {offset};\n{i}  {ptype} *{row} = __repair_base + __repair_off;")
    } else {
        format!("{ptype} *{row} = {base} + ({offset});")
    };
    t(&format!(
        "{i}{y} = {key};\n{i}{key} = 0;\n{i}{key} = {y};\n{i}if ({flag})\n{i}{{\n{i}  {first}\n{i}}}\n{i}else\n{i}{{\n{i}  {address}\n{i}  {x} = {row}[{index}];\n{i}  if ({x} == (u8){y})\n{i}    return 1;\n{i}  return 0;\n{i}}}"
    ))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let clean = blank(source);
    let mut result: Vec<(String, Text)> = vec![];
    for hit in finditer(&pattern(), &clean, 0, clean.len()) {
        let end = hit[1].unwrap();
        let rest = slice_from(&clean, end);
        let tail = match super::wave3_m_util::find_sub(rest, &t("\n}"), 0) {
            Some(p) => &rest[..p],
            None => rest,
        };
        if re(&format!(r"\b{}\b", st(grp(&clean, &hit, 3).unwrap()))).search(tail, 0).is_some() {
            continue;
        }
        let ptype: Text = {
            let raw = st(grp(&clean, &hit, 8).unwrap());
            t(&raw.split_whitespace().collect::<Vec<_>>().join(" "))
        };
        let gs = |n: usize| grp(&clean, &hit, n).unwrap().to_vec();
        let g = G {
            i: gs(1),
            y: gs(2),
            x: gs(6),
            key: gs(3),
            table: gs(7),
            row: gs(9),
            base: gs(10),
            index: gs(12),
            ptype,
            flag: grp(source, &hit, 4).unwrap().to_vec(),
            offset: py_strip(grp(source, &hit, 11).unwrap()),
        };
        for (direct, split) in [(false, false), (true, false), (true, true)] {
            let candidate = join(&[slice(source, 0, hit[0].unwrap()), &build(&g, direct, split), slice_from(source, end)]);
            if !result.iter().any(|(_, c)| *c == candidate) {
                result.push((FAMILY.to_string(), candidate));
            }
        }
    }
    result.extend(masked_copy_variants(source, name));
    result.truncate(6);
    result
}

fn count(pattern: &str, text: &[char]) -> usize {
    re(pattern).find_all(text).len()
}

/// `masked_copy_variants(source, name)`.
pub fn masked_copy_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body().to_vec();
    if super::pattern_repairs::re_m(r"\b(?:volatile|asm|__asm__|goto)\b|^\s*#").search(&body, 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let helper = re(&format!(
        r"\b(?:inline\s+static|static\s+inline)\s+int\s+({IDENT})\s*\(\s*s32\s+({IDENT})\s*,\s*u8\s+({IDENT})\s*\)\s*\{{\s*return\s*\(\s*\2\s*&\s*0[xX][fF][fF]\s*\)\s*==\s*\3\s*;\s*\}}"
    ))
    .search(clean, 0);
    let Some(helper) = helper else { return vec![] };
    let h1 = st(grp(clean, &helper, 1).unwrap());
    let h2 = grp(clean, &helper, 2).unwrap().to_vec();
    let h3 = grp(clean, &helper, 3).unwrap().to_vec();
    let after_open = slice_from(clean, part.opening + 1);
    for copy in finditer(&re(&format!(r"\bs32\s+({IDENT})\s*;")), after_open, 0, after_open.len()) {
        let key = grp(after_open, &copy, 1).unwrap().to_vec();
        let ks = st(&key);
        let decl_start = part.opening + 1 + copy[0].unwrap();
        if key == h2 || key == h3 || count(&format!(r"\bs32\s+{ks}\s*;"), &body) != 1 {
            continue;
        }
        let from_decl = slice_from(clean, decl_start);
        for branch in finditer(&re(r"\bif\s*\("), from_decl, 0, from_decl.len()) {
            let start = decl_start + branch[0].unwrap();
            let matched = slice(from_decl, branch[0].unwrap(), branch[1].unwrap());
            let rp = matched.iter().rposition(|&c| c == '(').unwrap();
            let Some(cond) = close_paren(clean, start + rp) else { continue };
            let Some(arm) = re(r"\s*\{").match_at(slice_from(clean, cond), 0) else { continue };
            let a = cond + arm[1].unwrap() - 1;
            let Some(b) = close(clean, a, '{', '}') else { continue };
            let Some(other) = re(r"\s*else\s*\{").match_at(slice_from(clean, b), 0) else { continue };
            let c = b + other[1].unwrap() - 1;
            let Some(d) = close(clean, c, '{', '}') else { continue };
            let Some(tail) = re(&format!(
                r"\s*if\s*\(\s*{h1}\s*\(\s*{ks}\s*,\s*({IDENT})\s*\)\s*\)\s*\{{\s*return\s+1\s*;\s*\}}"
            ))
            .match_at(slice_from(clean, d), 0) else {
                continue;
            };
            let value = grp(slice_from(clean, d), &tail, 1).unwrap().to_vec();
            let vs = st(&value);
            if count(&format!(r"\bu8\s+{vs}\s*;"), &body) != 1 {
                continue;
            }
            let bodies = join(&[slice(clean, a + 1, b.saturating_sub(1)), &t("\n"), slice(clean, c + 1, d.saturating_sub(1))]);
            if re(r"\b(?:if|else|for|while|do|switch|return|break|continue)\b|[?:]").search(&bodies, 0).is_some() {
                continue;
            }
            let assigns = re(&format!(r"\b{vs}\s*="));
            if ![(a, b), (c, d)].iter().all(|&(x, y)| assigns.search(slice(clean, x + 1, y.saturating_sub(1)), 0).is_some()) {
                continue;
            }
            let region = slice(clean, decl_start, part.end);
            let mut uses = region.to_vec();
            for p in [
                format!(r"\b{ks}\s*=\s*{IDENT}\s*;"),
                format!(r"\b{ks}\s*&\s*0[xX][fF][fF]\b"),
                format!(r"\b{h1}\s*\(\s*{ks}\s*,"),
                format!(r"\bs32\s+{ks}\s*;"),
            ] {
                uses = sub(&re(&p), &[], &uses, 0);
            }
            if re(&format!(r"\b{ks}\b")).search(&uses, 0).is_some() || count(&format!(r"\b{ks}\s*=\s*{IDENT}\s*;"), region) != 1 {
                continue;
            }
            let label = "__repair_compare_no";
            if re(&format!(r"\b{label}\b")).search(source, 0).is_some() {
                continue;
            }
            let check = t(&format!("\nif (!{h1}({ks}, {vs})) goto {label};\n"));
            let reverse = t(&format!("\nif (!{h1}({vs}, {ks})) goto {label};\n"));
            let tail_end = tail[1].unwrap();
            return [check.clone(), reverse]
                .into_iter()
                .map(|second| {
                    (
                        FAMILY.to_string(),
                        edit(
                            source,
                            &[
                                (decl_start, decl_start + 3, t("u8")),
                                (b - 1, b - 1, check.clone()),
                                (d - 1, d - 1, second),
                                (d, d + tail_end, t(&format!("\nreturn 1; {label}:;"))),
                            ],
                        ),
                    )
                })
                .collect();
        }
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_arm_split_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(&cs(f)), s(x)]))),
        "compare_arm_split_repairs.masked_copy_variants" => {
            Some(list(&masked_copy_variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}
