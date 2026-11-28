//! paired_call_argument_inline_repairs.py: a local set on one line and used only as an argument of the call on the next,
//! written into the call. Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, strip};
use super::{cs, escape};

const FAMILY: &str = "paired_call_argument_inline";
const LIMIT: usize = 8;
const FIELD: &str = "M2C_FIELD";

fn plain(expression: &[char]) -> bool {
    let stripped = super::wave3_m_util::sub(&re(&format!(r"\b{FIELD}\b")), &[], expression, 0);
    if re(r"\+\+|--|\w\s*\(|(?<![=!<>])=(?!=)|(?<!&)&(?![&\s\d(])").search(&stripped, 0).is_some() {
        return false;
    }
    fullmatch(&[&cs(r"[\w\s()+\-*/%&|^~<>!,.\[\]]+")], 0, expression).is_some()
}

fn arguments(text: &[char]) -> Vec<Vec<char>> {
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

fn simple(argument: &[char]) -> bool {
    re(&format!(r"\b(?!{FIELD}\b){IDENT}\s*\(")).search(argument, 0).is_none()
        && re(r"\+\+|--|(?<![=!<>])=(?!=)").search(argument, 0).is_none()
}

fn local_re(local: &[char]) -> crate::pyre::Regex {
    let l: String = escape(local).iter().collect();
    re(&format!(r"(?<![\w.>]){l}\b"))
}

fn decl_re(local: &[char]) -> crate::pyre::Regex {
    let l: String = escape(local).iter().collect();
    re_m(&format!(r"^[ \t]*[A-Za-z_][\w \t]*?[ \t*]{l}[ \t]*;"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let (clean, base) = (&part.clean, part.opening + 1);
    let pair = re_m(&format!(
        r"^([ \t]*)({IDENT})[ \t]*=(?!=)[ \t]*([^;{{}}=\n][^;{{}}\n]*);[ \t]*\n([ \t]*({IDENT})[ \t]*\()"
    ));
    let mut pairs: Vec<(Vec<char>, Vec<(Vec<Option<usize>>, usize)>)> = vec![];
    for hit in finditer(&pair, clean, base, part.end) {
        let local = grp(clean, &hit, 2).unwrap().to_vec();
        let (es, ee) = (hit[6].unwrap(), hit[7].unwrap());
        if decl_re(&local).search(slice(clean, part.opening, clean.len()), 0).is_none() || !plain(&source[es..ee]) {
            continue;
        }
        let opening = hit[9].unwrap() - 1;
        let Some(closing) = close_paren(clean, opening) else { continue };
        if closing == 0 || re(r"\s*;").match_at(&clean[closing.min(clean.len())..], 0).is_none() {
            continue;
        }
        let inner = slice(clean, opening + 1, closing - 1);
        let args = arguments(inner);
        let lr = local_re(&local);
        let reading: Vec<usize> = (0..args.len()).filter(|&i| lr.search(&args[i], 0).is_some()).collect();
        if reading.len() != 1 {
            continue;
        }
        if !args.iter().enumerate().all(|(i, a)| i == reading[0] || simple(a)) {
            continue;
        }
        let argument = &args[reading[0]];
        if lr.find_all(argument).len() != 1 || !simple(argument) {
            continue;
        }
        let use_at = opening + 1 + args[..reading[0]].iter().map(|a| a.len() + 1).sum::<usize>()
            + lr.search(argument, 0).unwrap()[0].unwrap();
        match pairs.iter_mut().find(|(l, _)| *l == local) {
            Some((_, items)) => items.push((hit, use_at)),
            None => pairs.push((local, vec![(hit, use_at)])),
        }
    }
    let mut result: Vec<(String, Vec<char>)> = vec![];
    let field_arg = format!(r"(?:{FIELD}\((?:[^()]|\([^()]*\))*\)|\w+)");
    for (local, items) in &pairs {
        let region = slice(clean, base, part.end);
        let mentions = local_re(local).find_all(region).len() as isize;
        let covered = (items.len() * 2) as isize;
        let declaration = decl_re(local).find_all(region).len() as isize;
        if mentions - declaration != covered {
            continue;
        }
        let mut edits: Vec<Vec<Edit>> = vec![];
        for (hit, use_at) in items {
            let expression = strip(&source[hit[6].unwrap()..hit[7].unwrap()]);
            let spelled: Vec<char> = if fullmatch(&[&cs(&field_arg)], 0, expression).is_some() {
                expression.to_vec()
            } else {
                let mut v = cs("(");
                v.extend_from_slice(expression);
                v.push(')');
                v
            };
            edits.push(vec![(*use_at, use_at + local.len(), spelled), (hit[0].unwrap(), hit[8].unwrap(), vec![])]);
        }
        let mut groups = edits.clone();
        if edits.len() > 1 {
            groups.push(edits.iter().flatten().cloned().collect());
        }
        for group in groups {
            result.push((FAMILY.to_string(), edit(source, &group)));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "paired_call_argument_inline_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
