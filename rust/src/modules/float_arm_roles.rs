//! float_arm_roles.py: an if/else whose arms store the same field, rewritten as an in-place update or through a shared float local.
//! Complete (`_scan` kernels are the loops written out here).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span, splice};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::{py_isalnum, py_isspace};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;
pub type Stmts = Vec<Option<(usize, usize)>>;

const UPDATE: &str = "float_arm_update";
const SHARED: &str = "float_arm_shared_local";
const BOTH: &str = "float_arm_roles";
const IDENT: &str = r"[A-Za-z_]\w*";
const FLOAT: &str = r"(?:f32|float)";
const DOUBLE: &str = r"(?:f64|double)";
const LIMIT: usize = 2;

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Out {
    let updated = update(source, name);
    let mut result: Out = vec![];
    for candidate in &updated {
        for t in shared(candidate, name, header).into_iter().take(1) {
            result.push((BOTH.to_string(), t));
        }
    }
    for t in &updated {
        result.push((UPDATE.to_string(), t.clone()));
    }
    for t in shared(source, name, header) {
        result.push((SHARED.to_string(), t));
    }
    let mut seen: Vec<Text> = vec![];
    let mut out = vec![];
    for (f, t) in result {
        if !seen.contains(&t) {
            seen.push(t.clone());
            out.push((f, t));
        }
    }
    out
}

pub fn body_of(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let sp = find(source, name);
    let clean = blank(source);
    let sp = sp?;
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&clean, sp.0, sp.1), 0).is_some() {
        return None;
    }
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    Some((clean, opening, end))
}

fn opening_brace(text: &[char], closing: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in (0..=closing).rev() {
        depth += (text[pos] == '}') as i64 - (text[pos] == '{') as i64;
        if depth == 0 {
            return Some(pos);
        }
    }
    None
}

pub type Arms = ((usize, usize), (usize, usize));

pub fn arms_of(clean: &[char], closing: usize) -> Option<Arms> {
    let else_open = opening_brace(clean, closing)?;
    let keyword = re(r"\belse\s*$").search(&clean[..else_open], 0)?;
    let if_close = rstrip(&clean[..keyword[0].unwrap()]).len();
    if if_close == 0 || clean[if_close - 1] != '}' {
        return None;
    }
    let if_open = opening_brace(clean, if_close - 1)?;
    re(r"\)\s*$").search(&clean[..if_open], 0)?;
    Some(((if_open + 1, if_close - 1), (else_open + 1, closing)))
}

pub fn statements_of(clean: &[char], start: usize, end: usize) -> Option<Stmts> {
    let mut result: Stmts = vec![];
    let mut depth = 0i64;
    let mut at: Option<usize> = None;
    for pos in start..end {
        let c = clean[pos];
        if at.is_none() && !py_isspace(c) && depth == 0 && c != '{' && c != '}' {
            at = Some(pos);
        }
        if "({[".contains(c) {
            depth += 1;
        } else if ")}]".contains(c) {
            depth -= 1;
            if c == '}' && depth == 0 {
                result.push(None);
                at = None;
            }
        } else if c == ';' && depth == 0 && at.is_some() {
            result.push(Some((at.unwrap(), pos + 1)));
            at = None;
        }
    }
    if at.is_none() && depth == 0 { Some(result) } else { None }
}

fn spaces(text: &[char]) -> Text {
    text.iter().copied().filter(|c| !py_isspace(*c)).collect()
}

fn after_cast(text: &[char], pos: usize) -> bool {
    let before = rstrip(&text[..pos]);
    if before.last() != Some(&')') {
        return false;
    }
    let mut depth = 0i64;
    for start in (0..before.len()).rev() {
        depth += (before[start] == ')') as i64 - (before[start] == '(') as i64;
        if depth == 0 {
            let inside = strip(&before[start + 1..before.len() - 1]);
            return fullmatch(&[&cs(&format!(r"(?:const\s+|unsigned\s+|signed\s+|struct\s+)*{IDENT}(?:\s*\*+)?"))], 0, inside).is_some()
                && fullmatch(&[&cs(r"[fsu](?:8|16|32|64)|float|double|int|char|short|long|\w+_t|.*\*")], 0, inside).is_some();
        }
    }
    false
}

fn operators(text: &[char]) -> Vec<(usize, Text)> {
    let mut result = vec![];
    let mut depth = 0i64;
    let mut pos = 0;
    let two = ["<<", ">>", "==", "!=", "<=", ">=", "&&", "||", "++", "--"];
    while pos < text.len() {
        let c = text[pos];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if depth == 0 && text[pos..].starts_with(&['-', '>']) {
            pos += 2;
            continue;
        } else if depth == 0 && "+-*/%<>=!&|^?:,".contains(c) {
            let before = rstrip(&text[..pos]).last().copied();
            let binary = matches!(before, Some(b) if py_isalnum(b) || b == '_' || b == ')' || b == ']') && !after_cast(text, pos);
            let pair: String = text[pos..(pos + 2).min(text.len())].iter().collect();
            let width = if two.contains(&pair.as_str()) { 2 } else { 1 };
            if binary || !"+-*&".contains(c) {
                result.push((pos, text[pos..pos + width].to_vec()));
            }
            pos += width;
            continue;
        }
        pos += 1;
    }
    result
}

fn unwrap(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

fn in_place(rhs: &[char], lhs: &[char], old: Option<&[char]>) -> Option<Text> {
    let mut rhs = unwrap(rhs);
    if let Some(cast) = re(&format!(r"\(\s*{FLOAT}\s*\)\s*(?=\()")).match_at(&rhs, 0) {
        let e = cast[1].unwrap();
        if close_paren(&rhs, e) == Some(rhs.len()) {
            rhs = unwrap(&rhs[e..]);
        }
    }
    let ops = operators(&rhs);
    let non_mul: Vec<&Text> = ops.iter().map(|(_, o)| o).filter(|o| **o != ['*'] && **o != ['/']).collect();
    if non_mul.len() != 1 || *non_mul[0] != ['+'] {
        return None;
    }
    let plus = ops.iter().find(|(_, o)| *o == ['+']).unwrap().0;
    if ops.iter().any(|(p, _)| *p > plus) && ops.iter().any(|(p, _)| *p < plus) {
        return None;
    }
    let sides = [strip(&rhs[..plus]).to_vec(), strip(&rhs[plus + 1..]).to_vec()];
    let widen = re(&format!(r"\(\s*{DOUBLE}\s*\)\s*"));
    let widen_bare = re(&format!(r"\(\s*{DOUBLE}\s*\)"));
    for (mine, other) in [(&sides[0], &sides[1]), (&sides[1], &sides[0])] {
        let widened = widen.match_at(mine, 0);
        let value = match &widened {
            Some(w) => unwrap(&mine[w[1].unwrap()..]),
            None => unwrap(mine),
        };
        if Some(&value[..]) != old && spaces(&value) != spaces(lhs) {
            continue;
        }
        if widened.is_some() && widen_bare.match_at(other, 0).is_none() {
            continue;
        }
        if widened.is_none() && widen_bare.search(other, 0).is_some() {
            continue;
        }
        return Some(other.clone());
    }
    None
}

fn calls(text: &[char]) -> bool {
    let stripped = super::wave3_m_util::sub(&re(r"\bM2C_FIELD\s*\("), &cs("("), text, 0);
    re(&format!(r"(?<![\w.>]){IDENT}\s*\(")).search(&stripped, 0).is_some() || re(r"\+\+|--").search(text, 0).is_some()
}

fn apply_reverse(source: &[char], mut edits: Vec<(usize, usize, Text)>) -> Text {
    edits.sort();
    edits.reverse();
    splice(source.to_vec(), &edits)
}

fn update(source: &[char], name: &[char]) -> Vec<Text> {
    let Some((clean, opening, end)) = body_of(source, name) else { return vec![] };
    let mut result: Vec<Text> = vec![];
    let store = re_m(&format!(r"^([ \t]*)([^;={{}}\n]+?)\s*=(?!=)\s*({IDENT})\s*;[ \t]*\n"));
    'hits: for hit in finditer(&store, &clean, opening, end) {
        let var = group(&clean, &hit, 3).to_vec();
        let (l0, l1) = span(&hit, 2);
        let lhs = strip(slice(source, l0, l1)).to_vec();
        let (h0, h1) = span(&hit, 0);
        let vs = txt(&var);
        let mention = re(&format!(r"(?<![\w.>]){vs}\b"));
        if mention.search(&lhs, 0).is_some() || calls(&lhs) {
            continue;
        }
        if re_m(&format!(r"^[ \t]*{FLOAT}\s+{vs}\s*;")).search(slice(&clean, opening, h0), 0).is_none() {
            continue;
        }
        let before = rstrip(&clean[..h0]);
        let arms = if before.last() == Some(&'}') { arms_of(&clean, before.len() - 1) } else { None };
        let Some(arms) = arms else { continue };
        let arm_list = [arms.0, arms.1];
        let outside = finditer(&mention, &clean, opening, end)
            .iter()
            .map(|m| m[0].unwrap())
            .filter(|&s| !arm_list.iter().any(|&(a, b)| a <= s && s < b) && !(h0 <= s && s < h1))
            .count();
        if outside != 1 {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![(h0, h1, vec![])];
        let mut updated = false;
        for &(a, b) in &arm_list {
            let statements = statements_of(&clean, a, b);
            let last = statements.as_ref().and_then(|s| s.last().copied().flatten());
            let assign = last.and_then(|l| {
                let region = slice(&clean, l.0, l.1).to_vec();
                fullmatch(&[&cs(&format!(r"{}\s*=(?!=)\s*([^;]+);", vs))], 0, &region).map(|m| (region, m))
            });
            let (Some(last), Some((aregion, am))) = (last, assign) else { continue 'hits };
            let (r0, r1) = span(&am, 1);
            let rhs = slice(source, last.0 + r0, last.0 + r1).to_vec();
            let _ = aregion;
            let stmts = statements.as_ref().unwrap();
            let previous: Option<(usize, usize)> = if stmts.len() > 1 { stmts[stmts.len() - 2] } else { None };
            let copy = previous.and_then(|p| {
                let region = slice(&clean, p.0, p.1).to_vec();
                fullmatch(&[&cs(&format!(r"({IDENT})\s*=(?!=)\s*([^;]+);"))], 0, &region).map(|m| (region, m))
            });
            let old: Option<Text> = match &copy {
                Some((region, m)) if group(region, m, 1) != &var[..] && spaces(group(region, m, 2)) == spaces(&lhs) => Some(group(region, m, 1).to_vec()),
                _ => None,
            };
            let added = in_place(&rhs, &lhs, old.as_deref());
            let Some(mut added) = added else {
                let mut t = lhs.clone();
                t.extend(cs(" = "));
                t.extend_from_slice(strip(&rhs));
                t.push(';');
                edits.push((last.0, last.1, t));
                continue;
            };
            updated = true;
            if let Some(old) = &old {
                let os = txt(old);
                let word = re(&format!(r"(?<![\w.>]){os}\b"));
                added = super::wave3_m_util::sub(&word, &lhs, &added, 0);
                let prev = previous.unwrap();
                let elsewhere = word.find_all(slice(&clean, opening, end)).iter().filter(|m| {
                    let at = opening + m[0].unwrap();
                    !(prev.0 <= at && at < last.1)
                }).count();
                if elsewhere == 1 {
                    let line = clean[..prev.0.min(clean.len())].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
                    let nl = clean.iter().skip(prev.1).position(|c| *c == '\n').map_or(0, |p| prev.1 + p + 1);
                    edits.push((line, nl, vec![]));
                }
            }
            let mut t = lhs.clone();
            t.extend(cs(" += "));
            t.extend(added);
            t.push(';');
            edits.push((last.0, last.1, t));
        }
        if !updated {
            continue;
        }
        result.push(apply_reverse(source, edits));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

fn float_load(text: &[char], context: &[char]) -> bool {
    let text = unwrap(text);
    if fullmatch(&[&cs(&format!(r"M2C_FIELD\s*\(\s*[^,()]+,\s*{FLOAT}\s*\*\s*,\s*\w+\s*\)"))], 0, &text).is_some() {
        return true;
    }
    if calls(&text) || fullmatch(&[&cs(&format!(r"{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\s*\[\s*\w+\s*\])*"))], 0, &text).is_none() {
        return false;
    }
    let names: Vec<Text> = re(IDENT).find_all(&text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let after = if names.len() > 1 || text.contains(&'[') { "[;,]" } else { "[;,=)]" };
    let last = esc(names.last().unwrap());
    re(&format!(r"\b{FLOAT}\s+(?:{IDENT}\s*(?:\[\w*\])?\s*,\s*)*{last}\b\s*(?:\[\w*\])?\s*{after}")).search(context, 0).is_some()
}

/// `(place, operator, value span)` of a stored statement.
fn stored(clean: &[char], statement: (usize, usize)) -> Option<(Text, Text, (usize, usize))> {
    let region = slice(clean, statement.0, statement.1).to_vec();
    let hit = fullmatch(&[&cs(r"([^;=]+?)\s*([-+*/]?=)(?!=)\s*([^;]+);")], 0, &region)?;
    let lhs = group(&region, &hit, 1);
    if matches!(rstrip(lhs).last(), None) || matches!(rstrip(lhs).last(), Some(c) if "<>!".contains(*c)) {
        return None;
    }
    let (r0, r1) = span(&hit, 3);
    Some((strip(lhs).to_vec(), group(&region, &hit, 2).to_vec(), (statement.0 + r0, statement.0 + r1)))
}

fn shared(source: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let Some((clean, opening, end)) = body_of(source, name) else { return vec![] };
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean);
    let mut result: Vec<Text> = vec![];
    let region = slice(&clean, opening, end);
    for keyword in re(r"\belse\s*\{").find_all(region) {
        let closing = close(&clean, opening + keyword[1].unwrap() - 1, '{', '}').filter(|&c| c != 0);
        let arms = closing.and_then(|c| arms_of(&clean, c - 1));
        let Some(arms) = arms else { continue };
        let arm_list = [arms.0, arms.1];
        let mut lasts = vec![];
        for &(a, b) in &arm_list {
            let statements = statements_of(&clean, a, b);
            let last = statements.and_then(|s| s.last().copied().flatten());
            lasts.push(last.and_then(|l| stored(&clean, l)));
        }
        let (Some(l0), Some(l1)) = (lasts[0].clone(), lasts[1].clone()) else { continue };
        if spaces(&l0.0) != spaces(&l1.0) || calls(&l0.0) {
            continue;
        }
        if fullmatch(&[&cs(IDENT)], 0, &l0.0).is_some() {
            continue;
        }
        let lasts = [l0, l1];
        for (keeper, other) in [(0usize, 1usize), (1, 0)] {
            let (a, b) = arm_list[keeper];
            let mut locals: Vec<Text> = vec![];
            for m in re_m(&format!(r"^[ \t]*({IDENT})\s*=(?!=)")).find_all(slice(&clean, a, b)) {
                let l = group(slice(&clean, a, b), &m, 1).to_vec();
                if !locals.contains(&l) {
                    locals.push(l);
                }
            }
            for local in locals {
                let ls = txt(&local);
                let mention = re(&format!(r"(?<![\w.>]){ls}\b"));
                let outside = finditer(&mention, &clean, opening, end).iter().filter(|m| !(a <= m[0].unwrap() && m[0].unwrap() < b)).count();
                if outside != 1 || re_m(&format!(r"^[ \t]*{FLOAT}\s+{ls}\s*;")).search(slice(&clean, opening, arm_list[0].0), 0).is_none() {
                    continue;
                }
                let (place, operator, (start, stop)) = &lasts[other];
                let value = slice(source, *start, *stop).to_vec();
                let ops = operators(&value);
                if operator != &['='] || ops.len() != 1 || !["*", "/", "+", "-"].contains(&txt(&ops[0].1).as_str()) {
                    continue;
                }
                let lead = value[..ops[0].0].to_vec();
                if !float_load(&lead, &context) || mention.search(place, 0).is_some() {
                    continue;
                }
                let line = clean[..(*start).min(clean.len())].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
                let indent: Text = slice_from(source, line).iter().copied().take_while(|c| *c == ' ' || *c == '\t').collect();
                let first = place[0];
                let found = (line..(*start).min(clean.len())).rev().find(|&i| clean[i] == first);
                let stop_at = found.unwrap_or(clean.len().saturating_sub(1));
                if !strip(slice(&clean, line, stop_at)).is_empty() {
                    continue;
                }
                let mut text = slice(source, 0, line).to_vec();
                text.extend_from_slice(&indent);
                text.extend_from_slice(&local);
                text.extend(cs(" = "));
                text.extend_from_slice(strip(&lead));
                text.extend(cs(";\n"));
                text.extend_from_slice(slice(source, line, *start));
                text.extend_from_slice(&local);
                text.push(' ');
                text.extend_from_slice(lstrip(&value[ops[0].0..]));
                text.extend_from_slice(slice_from(source, *stop));
                result.push(text);
                break;
            }
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    let _ = BTreeSet::<u8>::new();
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_arm_roles.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
