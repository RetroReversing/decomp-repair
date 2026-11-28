//! high_half_halfword.py: a local that holds the upper half of a 32-bit word, declared `u16`.
use super::csource::{strip, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re};
use super::cs;

const FAMILY: &str = "high_half_halfword";
const UNSIGNED: &str = r"(?:u32|unsigned\s+int|unsigned\s+long|unsigned)";
const INTEGER: &str = r"(?:u32|s32|u16|s16|u8|s8|unsigned\s+int|signed\s+int|unsigned|int)";
type S = Vec<char>;

fn sign_free(statement: &[char], local: &str, body: &[char]) -> bool {
    let Some(hit) = re(&format!(r"(?s)({IDENT})\s*(?:[-+*&|^]|<<)?=(?!=)\s*(.+)\Z")).match_at(statement, 0) else { return false };
    let name: String = statement[hit[2].unwrap()..hit[3].unwrap()].iter().collect();
    if re(&format!(r"(?<![\w.]){INTEGER}\s+{name}\b")).search(body, 0).is_none() {
        return false;
    }
    let raw = &statement[hit[4].unwrap()..hit[5].unwrap()];
    let mut value: S = vec![];
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == '-' && raw.get(i + 1) == Some(&'>') {
            value.push('.');
            i += 2;
        } else {
            value.push(raw[i]);
            i += 1;
        }
    }
    if re(r"[?/%!]|==|<=|>=|(?<!<)<(?!<)|(?<!>)>(?!>)|\b(?:f32|f64|float|double|s64|u64|long|sizeof)\b").search(&value, 0).is_some() {
        return false;
    }
    for m in finditer(&re(&format!(r"({IDENT})\s*\(")), &value, 0, usize::MAX) {
        let call: String = value[m[2].unwrap()..m[3].unwrap()].iter().collect();
        if call != "if" && call != "while" {
            return false;
        }
    }
    let word = re(&format!(r"\b{local}\b"));
    let mut skip_to = 0;
    for i in 0..value.len().saturating_sub(1) {
        if i < skip_to || !(value[i] == '>' && value[i + 1] == '>') {
            continue;
        }
        skip_to = i + 2;
        let (mut depth, mut at) = (0i64, i);
        while at > 0 {
            let ch = value[at - 1];
            if ch == '(' && depth == 0 {
                break;
            }
            depth += (ch == ')') as i64 - (ch == '(') as i64;
            at -= 1;
        }
        let left = strip(&value[at..i]);
        if left != local.chars().collect::<S>() && word.search(left, 0).is_some() {
            return false;
        }
    }
    true
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let prefix = &part.clean[..part.opening];
    let start = (0..prefix.len().saturating_sub(name.len()) + 1)
        .rev()
        .find(|&i| prefix.len() >= name.len() && prefix[i..i + name.len()] == *name)
        .map(|i| i as isize)
        .unwrap_or(-1);
    let params: &[char] = if start >= 0 { &prefix[start as usize..] } else { &prefix[prefix.len().saturating_sub(1)..] };
    let mut declared: S = params.to_vec();
    declared.extend_from_slice(body);
    let mut out = vec![];
    let pattern = re(&format!(r"(?<=[;{{}}])\s*(u32|s32|unsigned\s+int|unsigned|int)\s+({IDENT})\s*;"));
    let assigned_pre = format!(r"(?:\(\s*({UNSIGNED})\s*\)\s*)?({IDENT})\s*>>\s*(?:16|0x10)\s*;");
    for hit in finditer(&pattern, &part.clean, part.opening, part.end) {
        let local: String = part.clean[hit[4].unwrap()..hit[5].unwrap()].iter().collect();
        let writes = finditer(
            &re(&format!(
                r"(?<![\w.>]){local}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{local}\b|\b{local}\s*(?:\+\+|--)"
            )),
            body,
            0,
            usize::MAX,
        );
        if writes.len() != 1 || re(&format!(r"(?<![&\w)\]])\s*(?<!&)&\s*{local}\b\s*[),;]")).search(body, 0).is_some() {
            continue;
        }
        let Some(assigned) = re(&format!(r"(?<![\w.>]){local}\s*=\s*{assigned_pre}")).search(body, 0) else { continue };
        if assigned[2].is_none() {
            let w: String = body[assigned[4].unwrap()..assigned[5].unwrap()].iter().collect();
            if re(&format!(r"\b{UNSIGNED}\s+{w}\b")).search(&declared, 0).is_none() {
                continue;
            }
        }
        let mut rest: S = body[..assigned[0].unwrap()].to_vec();
        rest.extend_from_slice(&body[assigned[1].unwrap()..]);
        let rest = sub(&re(&format!(r"\b(?:u32|s32|unsigned\s+int|unsigned|int)\s+{local}\s*;")), &rest, &cs(";"));
        let reader = re(&format!(r"(?<![\w.>]){local}\b"));
        let readers: Vec<S> = rest
            .split(|&c| c == ';' || c == '{' || c == '}')
            .map(|p| strip(p).to_vec())
            .filter(|line| reader.search(line, 0).is_some())
            .collect();
        if readers.is_empty() {
            continue;
        }
        let ty: String = part.clean[hit[2].unwrap()..hit[3].unwrap()].iter().collect();
        if ty == "s32" || ty == "int" {
            let amp = re(&format!(r"&\s*{local}\b\s*[),]"));
            if readers.iter().any(|line| amp.search(line, 0).is_some()) {
                continue;
            }
        } else if !readers.iter().all(|line| sign_free(line, &local, &declared)) {
            continue;
        }
        out.push((cs(FAMILY), edit(source, &[(hit[2].unwrap(), hit[3].unwrap(), cs("u16"))])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "high_half_halfword.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
