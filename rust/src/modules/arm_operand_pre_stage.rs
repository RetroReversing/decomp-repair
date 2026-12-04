//! arm_operand_pre_stage.py: a scaled operand one arm of an `if`/`else` passes to its call, computed before the branch.
//! Complete for every argument (no keep-Python domain).
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, split_args, view};
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, re_m, rstrip, slice};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "arm_operand_pre_stage";
const LIMIT: usize = 4;
const ID: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
const INTEGER: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int|long)|[su](?:8|16|32|64)|char|short|int|long)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_arm(clean, at)`: `(open, end)` of the brace block starting at the first non-space character from `at`.
fn arm(clean: &[char], mut at: usize) -> Option<(usize, usize)> {
    while at < clean.len() && crate::scan::py_isspace(clean[at]) {
        at += 1;
    }
    if at >= clean.len() || clean[at] != '{' {
        return None;
    }
    close(clean, at, '{', '}').map(|end| (at, end))
}

type Call = (Text, Vec<(usize, usize)>, usize);

/// `_call(clean, arm)`: the first statement-level call in the arm.
fn call(clean: &[char], arm: (usize, usize)) -> Option<Call> {
    let pattern = re_m(&format!(r"^[ \t]*({ID})\s*\("));
    for hit in finditer(&pattern, clean, arm.0 + 1, arm.1) {
        let f = group(clean, &hit, 1);
        if ["if", "while", "for", "switch", "return", "sizeof"].iter().any(|k| cs(k) == f) {
            continue;
        }
        let opening = hit[1].unwrap() - 1;
        let Some(ending) = close(clean, opening, '(', ')') else { continue };
        if lstrip(slice(clean, ending, clean.len())).first() != Some(&';') {
            continue;
        }
        let spans = split_args(slice(clean, opening + 1, ending.saturating_sub(1))).into_iter().map(|(a, b)| (opening + 1 + a, opening + 1 + b)).collect();
        return Some((f.to_vec(), spans, hit[0].unwrap()));
    }
    None
}

/// `_type_of(clean, opening, name)`.
fn type_of(clean: &[char], opening: usize, name: &[char]) -> Option<Text> {
    let pattern = re_m(&format!(r"^[ \t]*(?:register[ \t]+)?({INTEGER})[ \t]+{}[ \t]*;", escape(name).iter().collect::<String>()));
    let tail = slice(clean, opening, clean.len());
    let hit = pattern.search(tail, 0)?;
    let mut out: Text = vec![];
    for w in group(tail, &hit, 1).split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    Some(out)
}

type Site = (usize, usize, usize, Text, Text, Text, Text);

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let mut sites: Vec<Site> = vec![];
    let ident = re(ID);
    let scaled_re = format!(r"({ID})\s*(\*|<<)\s*({NUMBER})");
    for hit in finditer(&re(r"\bif\s*\("), clean, opening + 1, end) {
        if re(r"\belse\s*$").search(slice(clean, opening, hit[0].unwrap()), 0).is_some() {
            continue;
        }
        let Some(condition_end) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let condition = slice(clean, hit[1].unwrap(), condition_end.saturating_sub(1));
        if re(r"(?<![=!<>])=(?!=)|\+\+|--").search(condition, 0).is_some() {
            continue;
        }
        let Some(first) = arm(clean, condition_end) else { continue };
        let Some(rest) = re(r"\s*else\b").match_at(slice(clean, first.1, clean.len()), 0) else { continue };
        let Some(second) = arm(clean, first.1 + rest[1].unwrap()) else { continue };
        let (Some(c0), Some(c1)) = (call(clean, first), call(clean, second)) else { continue };
        if c0.0 != c1.0 {
            continue;
        }
        for (this, mine, theirs) in [(first, &c0, &c1), (second, &c1, &c0)] {
            let mut other_names: BTreeSet<Text> = BTreeSet::new();
            for &(a, b) in &theirs.1 {
                for m in ident.find_all(slice(clean, a, b)) {
                    other_names.insert(slice(clean, a, b)[m[0].unwrap()..m[1].unwrap()].to_vec());
                }
            }
            for &(a, b) in &mine.1 {
                let arg = strip(slice(clean, a, b));
                let Some(scaled) = fullmatch(&[&cs(&scaled_re)], 0, arg) else { continue };
                let v = group(arg, &scaled, 1);
                if !other_names.contains(v) {
                    continue;
                }
                let Some(kind) = type_of(clean, opening, v) else { continue };
                let prefix = slice(clean, this.0, mine.2);
                let ve = escape(v).iter().collect::<String>();
                if re(&format!(r"(?<![\w.]){ve}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{ve}")).search(prefix, 0).is_some() {
                    continue;
                }
                sites.push((hit[0].unwrap(), a, b, v.to_vec(), group(arg, &scaled, 2).to_vec(), group(arg, &scaled, 3).to_vec(), kind));
            }
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    sites.truncate(LIMIT);
    let mut out: Vec<(String, Text)> = vec![];
    let mut groups: Vec<Vec<&Site>> = vec![];
    if sites.len() > 1 {
        groups.push(sites.iter().collect());
    }
    for s in &sites {
        groups.push(vec![s]);
    }
    for group_sites in groups {
        let mut taken: Vec<String> = vec![];
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut declarations = String::new();
        let mut statements: Vec<(usize, Vec<String>)> = vec![];
        for (at, a, b, v, op, k, kind) in group_sites {
            let mut text = source.to_vec();
            text.extend(cs(&declarations));
            let stem = fresh(&text, header, &format!("staged_{}", st(v)));
            declarations.push_str(&format!(" {stem} "));
            let seg = slice(clean, *a, *b);
            let lead = seg.len() - lstrip(seg).len();
            let trail = seg.len() - rstrip(seg).len();
            edits.push((a + lead, b - trail, cs(&stem)));
            let line = format!("{stem} = {} {} {};", st(v), st(op), st(k));
            match statements.iter_mut().find(|(x, _)| x == at) {
                Some((_, l)) => l.push(line),
                None => statements.push((*at, vec![line])),
            }
            taken.push(format!("{} {stem};", st(kind)));
        }
        for (at, lines) in statements {
            edits.push((at, at, cs(&format!("{} ", lines.join(" ")))));
        }
        edits.push((opening + 1, opening + 1, cs(&format!("\n    {}", taken.join("\n    ")))));
        let item = (FAMILY.to_string(), edit(source, &edits));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_operand_pre_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
