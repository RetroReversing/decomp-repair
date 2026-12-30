//! m2c_join_ladder.py: m2c's join ladder, its uninitialised saved register and its halfword read of a byte-declared table.
//! `variants(source, name, header)` answers `(family, new_source)` pairs, in the Python's order, de-duplicated.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re, rstrip};
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
const SAVED: &str = "m2c_saved_register_local";
const LADDER: &str = "m2c_goto_join_ladder";
const TABLE: &str = "m2c_halfword_byte_table";
const CHAIN: &str = "m2c_goto_arm_chain";
const ARGUMENT: &str = "m2c_argument_register_local";
const LIMIT: usize = 8;

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn g<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn gs(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}
fn squash(t: &[char]) -> Text {
    sub(&re(r"\s+"), &[], t, 0)
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn lstrip_len(t: &[char]) -> usize {
    t.iter().take_while(|&&c| crate::scan::py_isspace(c)).count()
}
fn uniq<T: PartialEq + Clone>(v: Vec<T>) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn saved_register(body: &[char]) -> Vec<Text> {
    let clean = blank(body);
    let mut results = vec![];
    let regs: Vec<Text> = re(r"\bsaved_reg_(s[0-7]|f\d{1,2}|fp)\b").find_all(&clean).iter().map(|m| g(&clean, m, 1).to_vec()).collect();
    for register in uniq(regs) {
        let r = st(&register);
        let saved = format!("saved_reg_{r}");
        if re(&format!(r"\b{saved}\b\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?&)\s*{saved}\b")).search(&clean, 0).is_some() {
            continue;
        }
        let locals: Vec<Text> = re(&format!(r"\b(?:var|temp)_{r}(?:_\d+)?\b")).find_all(&clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        for local in uniq(locals) {
            let text = sub(&super::pattern_repairs::re_m(&format!(r"^[ \t]*[A-Za-z_]\w*[ \t*]+{saved};[ \t]*\n")), &[], body, 0);
            results.push(sub(&re(&format!(r"\b{saved}\b")), &local, &text, 0));
        }
    }
    results
}

/// (start, (cond start, cond end), body start, body end), by end, in the dict's insertion order.
type Block = (usize, (usize, usize), usize, usize);
struct Blocks {
    order: Vec<(usize, Block)>,
}
impl Blocks {
    fn get(&self, end: usize) -> Option<&Block> {
        self.order.iter().find(|e| e.0 == end).map(|e| &e.1)
    }
}

fn blocks(clean: &[char]) -> Blocks {
    let mut order: Vec<(usize, Block)> = vec![];
    let else_ = re(r"\s*else\b");
    for m in re(r"(?<![\w])if\s*\(").find_all(clean) {
        let Some(condition_end) = close(clean, m[1].unwrap() - 1, '(', ')') else { continue };
        let brace = condition_end + lstrip_len(sl(clean, condition_end, clean.len()));
        if clean.get(brace) != Some(&'{') {
            continue;
        }
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        if else_.match_at(sl(clean, end, clean.len()), 0).is_some() {
            continue;
        }
        let entry = (m[0].unwrap(), (m[1].unwrap(), condition_end - 1), brace + 1, end - 1);
        match order.iter().position(|e| e.0 == end) {
            Some(p) => order[p].1 = entry,
            None => order.push((end, entry)),
        }
    }
    Blocks { order }
}

fn indent_at(body: &[char], at: usize) -> Text {
    let line = (0..at.min(body.len())).rev().find(|&i| body[i] == '\n').map_or(0, |p| p + 1);
    let ind = body[line..at.min(body.len())].to_vec();
    if strip(&ind).is_empty() { ind } else { vec![] }
}

fn ends_with_else(t: &[char]) -> bool {
    re(r"\belse\s*$").search(t, 0).is_some()
}

fn goto_join(body: &[char]) -> Vec<Text> {
    let clean = blank(body);
    let bl = blocks(&clean);
    let mut results = vec![];
    let lab = re(r"(?<![\w?])([A-Za-z_]\w*)\s*:(?!:)\s*([A-Za-z_][^;{}:?]*;)\s*$");
    for (end, (start, condition, inner, inner_end)) in bl.order.iter().map(|e| (e.0, e.1)) {
        let region = sl(&clean, inner, inner_end);
        let Some(labelled) = lab.search(region, 0) else { continue };
        let label = st(g(region, &labelled, 1));
        let (j0, j1) = gs(&labelled, 2);
        let join = body[inner + j0..inner + j1].to_vec();
        let Some(target) = re(r"([A-Za-z_]\w*)\s*=(?!=)").match_at(&join, 0) else { continue };
        if label == "case" || label == "default" {
            continue;
        }
        let before = rstrip(sl(&clean, 0, start));
        let default_start = {
            let b = &before[..before.len().saturating_sub(1)];
            let m = ";{}".chars().map(|mark| b.iter().rposition(|&c| c == mark).map_or(-1i64, |p| p as i64)).max().unwrap();
            (m + 1) as usize
        };
        if before.last() != Some(&';') || squash(sl(body, default_start, before.len())) != squash(&join) {
            continue;
        }
        let mut arms: Vec<(usize, (usize, usize), (usize, usize))> = vec![];
        let mut cursor = rstrip(sl(&clean, 0, default_start)).len();
        let jump_re = re(&format!(r"\bgoto\s+{label}\s*;\s*$"));
        while let Some(&(arm_start, arm_condition, arm_inner, arm_end)) = bl.get(cursor) {
            let r = sl(&clean, arm_inner, arm_end);
            let Some(jump) = jump_re.search(r, 0) else { break };
            if rx(&[&cs(r".*\belse\s*$")], DOTALL).match_at(sl(&clean, 0, arm_start), 0).is_some() {
                break;
            }
            arms.push((arm_start, arm_condition, (arm_inner, arm_inner + jump[0].unwrap())));
            cursor = rstrip(sl(&clean, 0, arm_start)).len();
        }
        if arms.is_empty() || arms.len() != re(&format!(r"\bgoto\s+{label}\b")).find_all(&clean).len() {
            continue;
        }
        arms.reverse();
        arms.push((start, condition, (inner, inner + labelled[0].unwrap())));
        let mut read: Text = vec![];
        let mut first_piece = true;
        for (_, cond, inside) in &arms {
            for (a, b) in [*cond, *inside] {
                if !first_piece {
                    read.push(' ');
                }
                first_piece = false;
                read.extend_from_slice(sl(&clean, a, b));
            }
        }
        let tname = st(g(&join, &target, 1));
        if re(&format!(r"\b{tname}\b")).search(&read, 0).is_some() || re(r"(?<![?\w])\b[A-Za-z_]\w*\s*:(?!:)").search(&read, 0).is_some() {
            continue;
        }
        let indent = indent_at(body, arms[0].0);
        let mut chain: Vec<Text> = vec![];
        for (_, (c0, c1), (a, b)) in &arms {
            let statements = rstrip(sl(body, *a, *b));
            chain.push(cat(&[&cs("if ("), sl(body, *c0, *c1), &cs(") {"), statements, &cs("\n"), &indent, &cs("}")]));
        }
        let mut text: Text = body[..arms[0].0].to_vec();
        for (k, c) in chain.iter().enumerate() {
            if k > 0 {
                text.extend(cs(" else "));
            }
            text.extend_from_slice(c);
        }
        text.push('\n');
        text.extend_from_slice(&indent);
        text.extend_from_slice(&join);
        text.extend_from_slice(sl(body, end, body.len()));
        results.push(text);
    }
    results
}

fn carried(arms: &[Text], join: &[char], body: &[char]) -> Option<Vec<Text>> {
    let u = full(r"([^;=]+?)\s*=\s*([A-Za-z_]\w*)\s*;", join)?;
    let (target, value) = (g(join, &u, 1), st(g(join, &u, 2)));
    let setter = re(&format!(r"\b{value}\s*=\s*(-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*)\s*;\s*$"));
    let found: Vec<Option<Caps>> = arms.iter().map(|s| setter.search(s, 0)).collect();
    if found.iter().any(|f| f.is_none()) || re(&format!(r"\b{value}\b")).search(target, 0).is_some() {
        return None;
    }
    if re(&format!(r"\b{value}\b")).find_all(&blank(body)).len() != arms.len() + 2 {
        return None;
    }
    Some(
        arms.iter()
            .zip(found)
            .map(|(s, m)| {
                let m = m.unwrap();
                cat(&[&s[..m[0].unwrap()], target, &cs(" = "), g(s, &m, 1), &cs(";")])
            })
            .collect(),
    )
}

fn goto_arm_chain(body: &[char]) -> Vec<Text> {
    let clean = blank(body);
    let bl = blocks(&clean);
    let mut results = vec![];
    let lab = re(r"(?<![\w?])([A-Za-z_]\w*)\s*:(?!:)\s*((?:(?:[^;{}:?\s][^;{}:?]*)?;\s*)+)$");
    for (end, (start, condition, inner, inner_end)) in bl.order.iter().map(|e| (e.0, e.1)) {
        let region = sl(&clean, inner, inner_end);
        let Some(labelled) = lab.search(region, 0) else { continue };
        let label = st(g(region, &labelled, 1));
        if label == "case" || label == "default" {
            continue;
        }
        let (j0, _) = gs(&labelled, 2);
        if re(r"\bgoto\b").search(g(region, &labelled, 2), 0).is_some() {
            continue;
        }
        let join = strip(sl(body, inner + j0, inner_end)).to_vec();
        let mut first = start;
        let mut arms: Vec<((usize, usize), Text)> = vec![];
        let mut cursor = rstrip(sl(&clean, 0, start)).len();
        let jump_re = re(&format!(r"\bgoto\s+{label}\s*;\s*$"));
        while let Some(&(arm_start, arm_condition, arm_inner, arm_end)) = bl.get(cursor) {
            let r = sl(&clean, arm_inner, arm_end);
            let Some(jump) = jump_re.search(r, 0) else { break };
            if ends_with_else(sl(&clean, 0, arm_start)) {
                break;
            }
            arms.push((arm_condition, rstrip(sl(body, arm_inner, arm_inner + jump[0].unwrap())).to_vec()));
            first = arm_start;
            cursor = rstrip(sl(&clean, 0, arm_start)).len();
        }
        if arms.is_empty() || arms.len() != re(&format!(r"\bgoto\s+{label}\b")).find_all(&clean).len() {
            continue;
        }
        if ends_with_else(sl(&clean, 0, start)) {
            continue;
        }
        arms.reverse();
        arms.push((condition, rstrip(sl(body, inner, inner + labelled[0].unwrap())).to_vec()));
        let indent = indent_at(body, first);
        let inside: Text = indent.iter().copied().chain("    ".chars()).collect();
        let texts: Vec<Text> = arms.iter().map(|a| a.1.clone()).collect();
        let copied: Vec<Text> = texts.iter().map(|s| cat(&[s, &cs("\n"), &inside, &join])).collect();
        let mut options: Vec<Vec<Text>> = vec![];
        if let Some(c) = carried(&texts, &join, body) {
            options.push(c.iter().map(|t| rstrip(t).to_vec()).collect());
        }
        options.push(copied);
        for written in options {
            let mut text: Text = body[..first].to_vec();
            for (k, ((c0, c1), _)) in arms.iter().enumerate() {
                if k > 0 {
                    text.extend(cs(" else "));
                }
                text.extend(cat(&[&cs("if ("), sl(body, *c0, *c1), &cs(") {"), &written[k], &cs("\n"), &indent, &cs("}")]));
            }
            text.extend_from_slice(sl(body, end, body.len()));
            results.push(text);
        }
    }
    results
}

fn halfword_table(body: &[char], declarations: &[char]) -> Vec<Text> {
    let clean = blank(body);
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for m in re(r"\(\s*(u16|s16|u32|s32)\s*\)\s*\*\s*\(").find_all(&clean) {
        let Some(end) = close(&clean, m[1].unwrap() - 1, '(', ')') else { continue };
        let ty = st(g(&clean, &m, 1));
        let width = if ty.ends_with("16") { 2 } else { 4 };
        let address = sl(&clean, m[1].unwrap(), end - 1);
        if re(&format!(r"\*\s*{width}\b")).search(address, 0).is_none() {
            continue;
        }
        let arrays: Vec<Text> = re(r"(?:^\s*|\+\s*)([A-Za-z_]\w*)(?=\s*(?:\+|$))").find_all(address).iter().map(|a| g(address, a, 1).to_vec()).collect();
        if !arrays.iter().any(|n| re(&format!(r"\bextern\s+(?:u8|s8)\s+{}\s*\[", esc(n))).search(declarations, 0).is_some()) {
            continue;
        }
        edits.push((m[0].unwrap(), end, cat(&[&cs(&format!("*({ty} *)(")), sl(body, m[1].unwrap(), end - 1), &cs(")")])));
    }
    if edits.is_empty() {
        return vec![];
    }
    let mut groups: Vec<Vec<usize>> = (0..edits.len()).map(|i| vec![i]).collect();
    if edits.len() > 1 {
        groups.push((0..edits.len()).collect());
    }
    let mut results = vec![];
    for group in groups {
        let mut text = body.to_vec();
        for &i in group.iter().rev() {
            let (s, e, n) = &edits[i];
            text = cat(&[sl(&text, 0, *s), n, sl(&text, *e, text.len())]);
        }
        results.push(text);
    }
    results
}

fn argument_register(head: &[char], body: &[char]) -> Vec<(Text, Text)> {
    let Some(signature) = re(r"\(([^()]*)\)\s*\{?\s*\Z").search(head, 0) else { return vec![] };
    let (s0, s1) = gs(&signature, 1);
    let parameters: Vec<Text> = head[s0..s1].split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
    let Some(last) = full(r"([^()\[\]]*?[\s*])arg([0-3])", parameters.last().unwrap()) else { return vec![] };
    let n = st(g(parameters.last().unwrap(), &last, 2));
    let ty = g(parameters.last().unwrap(), &last, 1);
    if n.parse::<usize>().unwrap() != parameters.len() - 1 || ty.contains(&'*') || re(r"\b(?:f32|f64|float|double)\b(?![^*]*\*)").search(ty, 0).is_some() {
        return vec![];
    }
    let argument = format!("arg{n}");
    let clean = blank(body);
    let reads = re(&format!(r"\b{argument}\b")).find_all(&clean);
    let default = re(r"(?:\A|[;{}:])\s*[A-Za-z_]\w*\s*=\s*(?:\([^()]*\)\s*)?\Z");
    let after = re(r"\s*(?:(?:&|\||>>|<<)\s*(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*)?;");
    for read in &reads {
        let before = sl(&clean, 0, read[0].unwrap());
        if default.search(before, 0).is_none() || after.match_at(sl(&clean, read[1].unwrap(), clean.len()), 0).is_none() {
            return vec![];
        }
    }
    if reads.is_empty() {
        return vec![];
    }
    let kept_params: Vec<String> = parameters[..parameters.len() - 1].iter().map(|p| st(p)).collect();
    let kept = if kept_params.join(", ").is_empty() { "void".to_string() } else { kept_params.join(", ") };
    let new_head = cat(&[&head[..s0], &cs(&kept), &head[s1..]]);
    let locals: Vec<Text> = re(&format!(r"\b(?:var|temp)_a{n}(?:_\d+)?\b")).find_all(&clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let mut results = vec![];
    for local in uniq(locals) {
        if re(&format!(r"\b{}\s*=(?!=)", esc(&local))).search(&clean, 0).is_some() {
            results.push((new_head.clone(), sub(&re(&format!(r"\b{argument}\b")), &local, body, 0)));
        }
    }
    results
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    let (head, body, tail) = (&source[..s0], &source[s0..s1], &source[s1..]);
    let renamed = saved_register(body);
    let top: Vec<Text> = renamed.iter().take(LIMIT).cloned().collect();
    let mut children: Vec<(&str, Text)> = top.iter().map(|t| (SAVED, t.clone())).collect();
    let mut bases: Vec<Text> = vec![body.to_vec()];
    bases.extend(top.iter().cloned());
    for base in &bases {
        children.extend(goto_join(base).into_iter().map(|t| (LADDER, t)));
        children.extend(goto_arm_chain(base).into_iter().map(|t| (CHAIN, t)));
    }
    let decls = cat(&[header, &cs("\n"), source]);
    children.extend(halfword_table(body, &decls).into_iter().take(LIMIT).map(|t| (TABLE, t)));
    let mut found: Vec<(String, Text)> = children.into_iter().map(|(f, t)| (f.to_string(), cat(&[head, &t, tail]))).collect();
    if let Some(opening) = body.iter().position(|&c| c == '{') {
        let start = cat(&[head, &body[..opening + 1]]);
        for (new_start, rest) in argument_register(&start, &body[opening + 1..]).into_iter().take(LIMIT) {
            let mut joined: Vec<Text> = goto_join(&rest);
            joined.extend(goto_arm_chain(&rest));
            if joined.is_empty() {
                joined.push(rest.clone());
            }
            for j in joined {
                found.push((ARGUMENT.to_string(), cat(&[&new_start, &j, tail])));
            }
        }
    }
    Some(uniq(found))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_join_ladder.variants" => Some(match variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] }) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod pointer_argument_tests {
    use super::*;

    #[test]
    fn a_pointer_argument_stays_a_parameter() {
        let body = "\n    var_a0 = arg0;\n    if (*var_a0 != 0) {\n        var_a0 = q;\n    }\n}\n";
        assert!(argument_register(&cs("void f(u8 *arg0) {"), &cs(body)).is_empty());
        assert!(!argument_register(&cs("void f(s32 arg0) {"), &cs("\n    var_a0 = arg0;\n    var_a0 = 1;\n}\n")).is_empty());
    }
}
