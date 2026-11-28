//! arm_call_result_inline.py: a call made in each arm, with the arm's other call written into it.
//! Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, re, re_m, slice, slice_from, Edit};
use super::tail_call_arm_repairs;
use super::wave3_m_util::{find_sub, grp, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "call_into_arms_inline";
const LIMIT: usize = 6;

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_arguments(text)`: the top-level comma-separated pieces of a call's argument text.
fn arguments(text: &[char]) -> Vec<Text> {
    let (mut pieces, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (i, &c) in text.iter().enumerate() {
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        if c == ',' && depth == 0 {
            pieces.push(text[start..i].to_vec());
            start = i + 1;
        }
    }
    pieces.push(text[start..].to_vec());
    pieces
}

fn calls(text: &[char]) -> bool {
    re(&format!(r"{IDENT}\s*\(")).search(text, 0).is_some()
}

fn effects(text: &[char]) -> bool {
    re(r"\+\+|--|(?<![=!<>])=(?!=)").search(text, 0).is_some()
}

fn mentions(clean: &[char], local: &[char]) -> usize {
    re(&format!(r"(?<![\w.>]){}\b", e(local))).find_all(clean).len()
}

fn inlined(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let base = part.opening + 1;
    let pair = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<local>{IDENT})[ \t]*=(?!=)[ \t]*(?P<expr>{IDENT}[ \t]*\([^;{{}}\n]*\));[ \t]*\n(?P<next>[ \t]*(?P<callee>{IDENT})[ \t]*\()"
    ));
    let mut pairs: Vec<(Text, Vec<(Vec<Option<usize>>, usize)>)> = vec![];
    for hit in finditer(&pair, clean, base, part.end) {
        let local = grp(clean, &hit, 2).unwrap().to_vec();
        let (es, ee) = (hit[6].unwrap(), hit[7].unwrap());
        let expression = slice(source, es, ee);
        let paren = expression.iter().position(|&c| c == '(').unwrap();
        if effects(&expression[paren..]) {
            continue;
        }
        let opening = hit[9].unwrap() - 1;
        let Some(closing) = close_paren(clean, opening) else { continue };
        if re(r"\s*;").match_at(slice_from(clean, closing), 0).is_none() {
            continue;
        }
        let args = arguments(slice(clean, opening + 1, closing - 1));
        let reader = re(&format!(r"(?<![\w.>]){}\b", e(&local)));
        let reading: Vec<usize> = (0..args.len()).filter(|&i| reader.search(&args[i], 0).is_some()).collect();
        if reading.len() != 1 {
            continue;
        }
        let index = reading[0];
        let argument = &args[index];
        if strip(argument) != &local[..] || args[..index].iter().any(|a| calls(a) || effects(a)) {
            continue;
        }
        if args[index + 1..].iter().any(|a| effects(a)) {
            continue;
        }
        let use_ = opening + 1 + args[..index].iter().map(|a| a.len() + 1).sum::<usize>() + find_sub(argument, &local, 0).unwrap();
        match pairs.iter_mut().find(|(l, _)| *l == local) {
            Some((_, v)) => v.push((hit, use_)),
            None => pairs.push((local, vec![(hit, use_)])),
        }
    }
    let mut group: Vec<Edit> = vec![];
    let region = slice(clean, base, part.end);
    for (local, items) in &pairs {
        let m = mentions(region, local) as isize;
        let decl = re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t*]*?[ \t*]{}[ \t]*;[ \t]*\n", e(local)));
        let declared = decl.find_all(region);
        if items.len() < 2 || m - declared.len() as isize != 2 * items.len() as isize {
            continue;
        }
        for (hit, use_) in items {
            let expression = strip(slice(source, hit[6].unwrap(), hit[7].unwrap())).to_vec();
            group.push((*use_, use_ + local.len(), expression));
            group.push((hit[0].unwrap(), hit[8].unwrap(), vec![]));
        }
        for d in &declared {
            group.push((base + d[0].unwrap(), base + d[1].unwrap(), vec![]));
        }
    }
    if group.is_empty() {
        return None;
    }
    Some(edit(source, &group))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    let mut bases: Vec<Text> = vec![source.to_vec()];
    bases.extend(tail_call_arm_repairs::variants(source, name).into_iter().map(|(_, t)| t));
    for b in &bases {
        if let Some(made) = inlined(b, name) {
            if made != source && !result.iter().any(|(_, t)| *t == made) {
                result.push((FAMILY.to_string(), made));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_call_result_inline.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
