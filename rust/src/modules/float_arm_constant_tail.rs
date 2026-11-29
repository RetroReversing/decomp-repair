//! float_arm_constant_tail.py: a float constant each arm picks, multiplied after the join: the product goes into each arm.
//! Complete.
use super::csource::{blank, strip};
use super::float_arm_roles::{arms_of, body_of, statements_of};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "float_arm_constant_tail";
const LIMIT: usize = 2;
const LITERAL: &str = r"[-+]?(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?[fF]?";
const IDENT: &str = r"[A-Za-z_]\w*";

fn rfind_nl(t: &[char], end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == '\n').map_or(-1, |i| i as isize)
}
fn find_nl(t: &[char], from: usize) -> isize {
    (from..t.len()).find(|&i| t[i] == '\n').map_or(-1, |i| i as isize)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((clean, opening, end)) = body_of(source, name) else { return vec![] };
    let _ = blank;
    let mut result: Vec<(String, Text)> = vec![];
    let else_re = re(r"\belse\s*\{");
    let tail_re = re(r"\s*([^;={}]+?)\s*=(?!=)\s*([^;{}]+);");
    for keyword in else_re.find_all(slice(&clean, opening, end)) {
        let closing = close(&clean, opening + keyword[1].unwrap() - 1, '{', '}').filter(|&c| c != 0);
        let arms = closing.and_then(|c| arms_of(&clean, c - 1));
        let (Some(closing), Some(arms)) = (closing, arms) else { continue };
        let Some(tail) = tail_re.match_at(slice_from(&clean, closing), 0) else { continue };
        let (tstart, tend) = span(&tail, 0);
        if re(r"\+\+|--").search(slice(&clean, closing, closing + tend), 0).is_some() { continue; }
        let tc = slice_from(&clean, closing);
        let (lhs_s, lhs_e) = span(&tail, 1);
        let (rhs_s, rhs_e) = span(&tail, 2);
        let _ = tstart;
        let rhs = slice(source, closing + rhs_s, closing + rhs_e).to_vec();
        let arm_list = [arms.0, arms.1];
        let bodies: Text = [slice(&clean, arm_list[0].0, arm_list[0].1), &['\n'][..], slice(&clean, arm_list[1].0, arm_list[1].1)].concat();
        if re(r"\b(?:goto|return|break|continue|case|default|switch)\b|(?<![?:]):(?!:)|(?<![\w.>])asm\b").search(&bodies, 0).is_some() { continue; }
        let mut vars: Vec<Text> = vec![];
        for m in re(IDENT).find_all(&tc[rhs_s..rhs_e]) {
            let v = tc[rhs_s..rhs_e][m[0].unwrap()..m[1].unwrap()].to_vec();
            if !vars.contains(&v) { vars.push(v); }
        }
        for var in vars {
            let v = escape(&var).iter().collect::<String>();
            let use_ = re(&format!(r"(?<![\w.>]){v}\b"));
            if use_.find_all(&rhs).len() != 1 || use_.search(&tc[lhs_s..lhs_e], 0).is_some() { continue; }
            if re_m(&format!(r"^[ \t]*(?:f32|float)\s+{v}\s*;")).search(slice(&clean, opening, arm_list[0].0), 0).is_none() { continue; }
            let mentions = finditer(&use_, &clean, opening, end).len();
            let mut sets = vec![];
            let start_re = re(&format!(r"{v}\s*=(?!=)"));
            for &(a, b) in &arm_list {
                let found: Vec<(usize, usize)> = statements_of(&clean, a, b).unwrap_or_default().into_iter().flatten()
                    .filter(|&(s, e)| start_re.match_at(&clean[s..e], 0).is_some()).collect();
                sets.push(found);
            }
            if sets.iter().any(|f| f.len() != 1) || mentions != 4 { continue; }
            let lit_pat = cs(&format!(r"{v}\s*=\s*({LITERAL})\s*;"));
            let literals: Vec<Option<Text>> = sets.iter().map(|f| {
                let t = &clean[f[0].0..f[0].1];
                fullmatch(&[&lit_pat], 0, t).map(|m| grp(t, &m, 1).unwrap().to_vec())
            }).collect();
            if literals.iter().any(|l| l.is_none()) { continue; }
            let mut edits: Option<Vec<(usize, usize, Text)>> = Some(vec![(closing, closing + tend, vec![])]);
            for (k, &(_a, b)) in arm_list.iter().enumerate() {
                let value = literals[k].clone().unwrap();
                let found = sets[k][0];
                let statement = super::csource::sub_with(&use_, &rhs, |_, _| value.clone());
                let lhs = strip(slice(source, closing + lhs_s, closing + lhs_e)).to_vec();
                let line = (rfind_nl(&clean, b) + 1) as usize;
                let nl = rfind_nl(&clean, found.0) + 1;
                let indent: Text = slice_from(source, nl as usize).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
                let ed = edits.as_mut().unwrap();
                ed.push((line, line, [indent, lhs, cs(" = "), strip(&statement).to_vec(), cs(";\n")].concat()));
                let start = nl as usize;
                let stop = (find_nl(&clean, found.1) + 1) as usize;
                let before = strip(slice(&clean, start, found.0));
                let after = strip(slice(&clean, found.1, stop));
                if !before.is_empty() || !after.is_empty() { edits = None; break; }
                ed.push((start, stop, vec![]));
            }
            let Some(mut edits) = edits else { continue };
            let mut text = source.to_vec();
            edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
            for (x, y, new) in edits {
                let tail: Text = if y <= text.len() { text[y..].to_vec() } else { vec![] };
                text = [text[..x.min(text.len())].to_vec(), new, tail].concat();
            }
            result.push((FAMILY.to_string(), text));
            if result.len() >= LIMIT { return result; }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_arm_constant_tail.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
