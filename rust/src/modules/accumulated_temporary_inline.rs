//! accumulated_temporary_inline.py: a value m2c built up in a local over several statements, written whole at each place
//! it is read. Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{decl_regex, edit, locals_for, refs, view, View, IDENT, INTEGER};
use super::pattern_repairs::{close, re, rstrip, slice};
use super::wave3_m_util::{fullmatch, grp, span, strip, sub};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "accumulated_temporary_inline";
const LIMIT: usize = 6;
const TYPE_WORDS: [&str; 11] = ["u8", "s8", "u16", "s16", "u32", "s32", "int", "short", "char", "unsigned", "signed"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_type_word(w: &[char]) -> bool {
    let s = st(w);
    s == "long" || TYPE_WORDS.contains(&s.as_str())
}

fn words(t: &[char]) -> Vec<Text> {
    re(r"(?<![\w])[A-Za-z_]\w*").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn replace_all(t: &[char], from: &str, to: &str) -> Text {
    st(t).replace(from, to).chars().collect()
}

/// `_plain(expression, operands)`.
pub fn plain(expression: &[char], operands: &[Text]) -> bool {
    if re(r"[\w\s()+\-*/%&|^~<>!]+\Z").match_at(expression, 0).is_none() || re(r"\+\+|--|->").search(expression, 0).is_some() {
        return false;
    }
    let spaced = replace_all(&replace_all(expression, "&&", " "), "<<", " << ");
    if re(r"(?:^|[(+\-*/%&|^~!<>])\s*(?:\*|&(?!&))(?!\))").search(&spaced, 0).is_some() {
        return false;
    }
    let call = format!(r"\b(?!(?:{}|long)\b)[A-Za-z_]\w*\s*\(", TYPE_WORDS.join("|"));
    if re(&call).search(expression, 0).is_some() {
        return false;
    }
    words(expression).iter().all(|n| operands.contains(n) || is_type_word(n))
}

/// `_assigned(name, text)`.
pub fn assigned(name: &[char], text: &[char]) -> bool {
    let n = st(name);
    re(&format!(
        r"(?<![\w.]){n}\s*(?:<<|>>|[-+*/%&|^])?=(?!=)|\b{n}\s*(?:\+\+|--)|(?:\+\+|--)\s*{n}\b|(?<![&\w)\]]\s)(?<![&\w)\]])&\s*{n}\b"
    ))
    .search(text, 0)
    .is_some()
}

/// `_block_end(part, position)`.
pub fn block_end(part: &View, position: usize) -> Option<usize> {
    let mut stack = vec![part.opening];
    for hit in re(r"[{}]").find_all(slice(&part.clean, part.opening + 1, position)) {
        let at = part.opening + 1 + hit[0].unwrap();
        if part.clean[at] == '{' {
            stack.push(at);
        } else if stack.len() > 1 {
            stack.pop();
        }
    }
    let end = close(&part.clean, *stack.last().unwrap(), '{', '}')?;
    Some(end - 1)
}

fn split_ws(t: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let mut cur: Text = vec![];
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn rfind_before(t: &[char], ch: char, end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let declared = locals_for(&part);
    let h0 = (rfind_before(clean, ';', part.opening).max(rfind_before(clean, '}', part.opening)) + 1) as usize;
    let header = slice(clean, h0, part.opening);
    let mut parameters: Vec<Text> = vec![];
    let amp = |n: &[char]| re(&format!(r"&\s*{}\b", st(n))).search(part.body(), 0).is_some();
    for hit in re(&format!(r"\b{INTEGER}\s+({IDENT})\s*(?=[,)])")).find_all(header) {
        let n = grp(header, &hit, 1).unwrap().to_vec();
        if !amp(&n) && !parameters.contains(&n) {
            parameters.push(n);
        }
    }
    let mut operands: Vec<Text> = declared.iter().map(|d| d.name(&part).to_vec()).collect();
    operands.extend(parameters);
    let step_re = re(&format!(r"[ \t\n]*({IDENT})\s*(<<|>>|[-+*/%&|^])?=(?!=)([^;{{}}=]+);"));
    let narrow = cs(r"(?:unsigned\s+|signed\s+)?(?:char|short(?:\s+int)?)|[su](?:8|16)");
    let label = re(&format!(r"(?<![?\w]){IDENT}\s*:(?!:)\s*(?!\s*\d)"));
    let qmark = re(r"\?[^;]*:");
    let mut result = vec![];
    for decl in &declared {
        let local = decl.name(&part).to_vec();
        let mentions = refs(&part, decl);
        if mentions.len() < 3 {
            continue;
        }
        let first = mentions[0].0;
        match rstrip(slice(clean, part.opening, first)).last() {
            Some(c) if ";{}".contains(*c) => {}
            _ => continue,
        }
        let mut steps: Vec<Vec<Option<usize>>> = vec![];
        let mut position = first;
        loop {
            let Some(found) = step_re.match_at(clean, position) else { break };
            let has_op = found[4].is_some();
            if grp(clean, &found, 1).unwrap() != &local[..] || has_op != !steps.is_empty() {
                break;
            }
            position = found[1].unwrap();
            steps.push(found);
        }
        if steps.len() < 2 {
            continue;
        }
        let Some(bend) = block_end(&part, first) else { continue };
        let reads: Vec<&(usize, usize)> = mentions.iter().filter(|h| h.0 >= position).collect();
        if reads.is_empty() || reads.last().unwrap().0 >= bend {
            continue;
        }
        if mentions.iter().filter(|h| h.0 < position).count() != steps.len() {
            continue;
        }
        let tail = slice(clean, position, bend);
        let between = sub(&qmark, &[], slice(clean, position, reads.last().unwrap().0), 0);
        if assigned(&local, tail) || label.search(&between, 0).is_some() {
            continue;
        }
        let values: Vec<Text> = steps.iter().map(|s| strip(&source[s[6].unwrap()..s[7].unwrap()]).to_vec()).collect();
        let local_less: Vec<Text> = operands.iter().filter(|o| **o != local).cloned().collect();
        if !steps.iter().all(|s| plain(strip(slice(clean, s[6].unwrap(), s[7].unwrap())), &local_less)) {
            continue;
        }
        let used: Vec<Text> = values.iter().flat_map(|v| re(r"(?<!\w)[A-Za-z_]\w*").find_all(v).into_iter().map(|m| v[m[0].unwrap()..m[1].unwrap()].to_vec()).collect::<Vec<_>>()).filter(|w| !is_type_word(w)).collect();
        if used.iter().any(|w| assigned(w, tail)) {
            continue;
        }
        let kind: Text = split_ws(decl.type_(&part)).join(&' ');
        let mut expression = values[0].clone();
        for (step, value) in steps[1..].iter().zip(&values[1..]) {
            let op = grp(clean, step, 2).unwrap().to_vec();
            if matches!(st(&op).as_str(), ">>" | "/" | "%") || fullmatch(&[&narrow], 0, &kind).is_some() {
                expression = [cs("("), kind.clone(), cs(") ("), expression, cs(")")].concat();
            }
            let mut v = value.clone();
            if fullmatch(&[&cs(r"\w+")], 0, &v).is_none() {
                v = [cs("("), v, cs(")")].concat();
            }
            expression = [cs("("), expression, cs(") "), op, cs(" "), v].concat();
        }
        let spelled: Text = [cs("(("), kind.clone(), cs(") ("), expression, cs("))")].concat();
        let mut start = span(&steps[0], 1).0;
        while start > 0 && (source[start - 1] == ' ' || source[start - 1] == '\t') {
            start -= 1;
        }
        let mut end = position;
        if (start == 0 || source[start - 1] == '\n') && source.get(end) == Some(&'\n') {
            end += 1;
        }
        let mut edits = vec![(start, end, vec![])];
        for hit in &reads {
            edits.push((hit.0, hit.1, spelled.clone()));
        }
        if let Some(line) = decl_regex().match_at(source, decl.start) {
            let (ls, le) = (line[0].unwrap(), line[1].unwrap());
            let begin = (rfind_before(source, '\n', ls) + 1) as usize;
            if strip(slice(source, begin, ls)).is_empty() && source.get(le) == Some(&'\n') {
                edits.push((begin, le + 1, vec![]));
            }
        }
        result.push((FAMILY.to_string(), edit(source, &edits)));
        if result.len() == LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "accumulated_temporary_inline.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
