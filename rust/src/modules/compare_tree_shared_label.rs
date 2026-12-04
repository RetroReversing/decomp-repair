//! compare_tree_shared_label.py: a switch recovered from a compare tree with a goto into another case's block.
//! Complete. `None` (keep the Python) where Python raises: `int(term, 0)` on a constant with a leading zero or beyond 128
//! bits (inside `_condition` and the tree's own bound checks).
use super::compare_tree_default_switch::{condition, leaf_for, own_break, statement_if, walk, Cond, Node, Span};
use super::arm_block_support::statements;
use super::csource::{blank, find, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, lstrip, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, int0};
use super::{cs, escape};

type Text = Vec<char>;
type Ni = ();

const FAMILY: &str = "compare_tree_shared_label";

fn st(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn tree(clean: &[char], start: usize, stop: usize, variable: &str) -> Result<Node, Ni> {
    let seg = slice(clean, start, stop);
    let lead = seg.len() - lstrip(seg).len();
    let leaf = || Ok(Node::Leaf((start, stop)));
    let Some(p) = statement_if(clean, start + lead) else { return leaf() };
    let ctext = slice(clean, p.cond.0, p.cond.1);
    let cond: Option<Cond> = condition(ctext)?;
    let simple = fullmatch(&[&cs(&format!(r"\s*{}\s*(?:==|!=|<=|>=|<|>)\s*(0[xX][0-9a-fA-F]+|\d+)\s*", esc(&cs(variable))))], 0, ctext);
    let Some(cond) = cond else { return leaf() };
    let Some(simple) = simple else { return leaf() };
    if cond.var != variable { return leaf(); }
    let value = int0(grp(ctext, &simple, 1).unwrap())?;
    if value.map_or(true, |v| v > 0x7fffffff) { return leaf(); }
    if strip(slice(clean, p.end, stop)).is_empty() {
        let yes = tree(clean, p.then.0, p.then.1, variable)?;
        let no = match p.other { Some(o) => tree(clean, o.0, o.1, variable)?, None => Node::Leaf((p.end, p.end)) };
        return Ok(Node::If(cond, Box::new(yes), Box::new(no)));
    }
    if p.other.is_none() {
        let items = statements(clean, p.then.0 as isize, p.then.1 as isize).ok_or(())?;
        if let Some(&(a, b)) = items.last() {
            let tail = cs(&format!(r"\s*(?:return\s*;|goto\s+{IDENT}\s*;)\s*"));
            if fullmatch(&[&tail], 0, slice(clean, a, b)).is_some() {
                let yes = tree(clean, p.then.0, p.then.1, variable)?;
                let no = tree(clean, p.end, stop, variable)?;
                return Ok(Node::If(cond, Box::new(yes), Box::new(no)));
            }
        }
    }
    leaf()
}

fn uniq(v: Vec<Text>) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    for x in v { if !out.contains(&x) { out.push(x); } }
    out
}

fn hex(v: i128) -> String { if v < 0 { format!("-0x{:x}", -v) } else { format!("0x{:x}", v) } }

fn variants_inner(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let both: Text = [source.to_vec(), vec!['\n'], header.to_vec()].concat();
    if re(r"\b__(?:LINE|COUNTER)__\b").search(&both, 0).is_some() { return Ok(vec![]); }
    let clean = &part.clean;
    let ident_re = re(IDENT);
    let mut macros: Vec<Text> = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})\b")).find_all(&both).iter().map(|m| grp(&both, m, 1).unwrap().to_vec()).collect();
    let null_defs: Vec<Text> = re_m(r"^\s*#\s*define\s+NULL\s+([^\n]+)").find_all(&both).iter().map(|m| grp(&both, m, 1).unwrap().to_vec()).collect();
    let null_pat = cs(r"\s*\(\s*\(\s*void\s*\*\s*\)\s*0\s*\)\s*");
    if re_m(r"^\s*#\s*undef\s+NULL\b").search(&both, 0).is_none() && !null_defs.is_empty() && null_defs.iter().all(|d| fullmatch(&[&null_pat], 0, d).is_some()) {
        macros.retain(|m| *m != cs("NULL"));
    }
    let mut result = vec![];
    let head_re = re(r"\bif\s*\(");
    for head in head_re.find_all(slice(clean, part.opening, part.end)) {
        let at = part.opening + head[0].unwrap();
        if rstrip(slice(clean, 0, at)).ends_with(&cs("else")) { continue; }
        let Some(parsed) = statement_if(clean, at) else { continue };
        let Some(cond) = condition(slice(clean, parsed.cond.0, parsed.cond.1))? else { continue };
        let variable = cs(&cond.var);
        if macros.contains(&variable) { continue; }
        let v = esc(&variable);
        let upto = slice(clean, 0, part.end);
        let decls: Vec<Text> = re(&format!(r"\b(s32|s16|s8|int|short)\s+{v}\b")).find_all(upto).iter().map(|m| grp(upto, m, 1).unwrap().to_vec()).collect();
        if decls.len() != 1 || macros.contains(&decls[0]) || re(&format!(r"\b(?:unsigned|volatile)\s+(?:s32|s16|s8|int|short)\s+{v}\b")).search(upto, 0).is_some() { continue; }
        if re(&format!(r"\btypedef\s+(?:unsigned|volatile)\b[^;]*\b{}\s*;", esc(&decls[0]))).search(&both, 0).is_some() { continue; }
        let stop = parsed.end;
        let rest = strip(slice(clean, stop, part.end));
        if (!rest.is_empty() && rest != ['}']) || re(&format!(r"\bvoid\s+{}\s*\(", esc(name))).search(slice(clean, 0, part.opening), 0).is_none() { continue; }
        let tr = tree(clean, at, stop, &cond.var)?;
        let mut nodes = vec![];
        walk(&tr, &mut nodes);
        let tests: Vec<&Cond> = nodes.iter().filter_map(|n| if let Node::If(c, _, _) = n { Some(c) } else { None }).collect();
        let leaves: Vec<Span> = nodes.iter().filter_map(|n| if let Node::Leaf(s) = n { Some(*s) } else { None }).collect();
        if tests.len() < 4 { continue; }
        let region = slice(clean, at, stop);
        let labels: Vec<Text> = uniq(re(&format!(r"(?<![\w?:])({IDENT})\s*:(?!:)")).find_all(region).iter().map(|m| grp(region, m, 1).unwrap().to_vec()).collect())
            .into_iter().filter(|l| *l != cs("case") && *l != cs("default")).collect();
        let jumps: Vec<Text> = re(&format!(r"\bgoto\s+({IDENT})\s*;")).find_all(region).iter().map(|m| grp(region, m, 1).unwrap().to_vec()).collect();
        if !labels.iter().any(|l| jumps.contains(l)) { continue; }
        let outside: Text = [slice(clean, part.opening, at), slice(clean, stop, part.end)].concat();
        if labels.iter().any(|l| re(&format!(r"\bgoto\s+{}\b", esc(l))).search(&outside, 0).is_some()) { continue; }
        if leaves.iter().any(|&s| own_break(clean, s)) { continue; }
        if labels.iter().any(|l| macros.contains(l)) { continue; }
        if ident_re.find_all(region).iter().any(|m| macros.contains(&region[m[0].unwrap()..m[1].unwrap()].to_vec())) { continue; }
        let arm = |value: i128| -> Option<Span> {
            let span = leaf_for(&tr, value);
            let text = strip(slice(clean, span.0, span.1));
            if text.is_empty() || text == cs("return;").as_slice() { None } else { Some(span) }
        };
        let mut constants: Vec<i128> = tests.iter().map(|c| c.bound).collect();
        constants.sort(); constants.dedup();
        let mut probes: Vec<i128> = constants.iter().flat_map(|k| [k - 1, *k, k + 1]).collect();
        probes.sort(); probes.dedup();
        if arm(constants[0] - 100000).is_some() || arm(constants[constants.len() - 1] + 100000).is_some() { continue; }
        let mut cases: Vec<(Span, Vec<i128>)> = vec![];
        for &value in &probes {
            if let Some(f) = arm(value) {
                match cases.iter_mut().find(|(k, _)| *k == f) { Some(slot) => slot.1.push(value), None => cases.push((f, vec![value])) }
            }
        }
        if cases.is_empty() || cases.iter().map(|(_, v)| v.len()).sum::<usize>() > 24 { continue; }
        if constants.windows(2).any(|w| w[1] - w[0] > 2 && { let mid = (w[0] + w[1]).div_euclid(2); arm(mid).is_some() && !probes.contains(&mid) }) { continue; }
        cases.sort_by_key(|(_, v)| *v.iter().min().unwrap());
        let mut chunks = String::new();
        for (sp, vals) in &cases {
            for v in vals { chunks += &format!("case {}:\n", hex(*v)); }
            chunks += &format!("{{\n{}\n}} break;\n", st(slice(source, sp.0, sp.1)));
        }
        let text = cs(&format!("switch ({}) {{\n{}default: break;\n}}", cond.var, chunks));
        result.push((FAMILY.to_string(), edit(source, &[(at, stop, text)])));
        break;
    }
    let _ = (blank, find, finditer, slice_from);
    Ok(result)
}

/// `variants(source, name, header='')`; `None` where Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> { variants_inner(source, name, header).ok() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_tree_shared_label.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
