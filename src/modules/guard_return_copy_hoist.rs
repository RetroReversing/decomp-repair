//! guard_return_copy_hoist.py: a plain copy written just after an early-return guard, moved above the guard.
//! Complete for every argument. `copies` is the function `selected_argument_call_split` calls (`only` = its keyword).
use super::pattern_repairs::blank_tail;
use super::csource::{blank, find};
use super::pattern_repairs::{group, re, slice};
use super::wave3_m_util::grp;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "guard_return_copy_hoist";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";
const CAST: &str = r"(?:\(\s*(?:unsigned\s+|signed\s+)?[A-Za-z_]\w*\s*\**\s*\)\s*)?";
const TYPES: [&str; 19] = [
    "u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "char", "short", "int", "long", "unsigned", "signed", "f32", "f64", "float",
    "double", "void",
];

/// `reassigned_local_inline._match`: where the `(`/`{` depth returns to 0 from `open_at`, or -1.
fn pmatch(clean: &[char], open_at: usize) -> isize {
    let mut depth = 0i64;
    for i in open_at..clean.len() {
        if clean[i] == '(' || clean[i] == '{' {
            depth += 1;
        }
        if clean[i] == ')' || clean[i] == '}' {
            depth -= 1;
        }
        if depth == 0 {
            return i as isize;
        }
    }
    -1
}

fn find_in(t: &[char], ch: char, start: usize, end: usize) -> Option<usize> {
    (start..end.min(t.len())).find(|&i| t[i] == ch)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    copies(source, name, None).into_iter().map(|t| (cs(FAMILY), t)).collect()
}

/// `copies(source, name, only=None)`.
pub fn copies(source: &[char], name: &[char], only: Option<&[char]>) -> Vec<Text> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__|setjmp|longjmp)\b").search(slice(&clean, start, end), 0).is_some() {
        return vec![];
    }
    let Some(opening) = find_in(&clean, '{', start, end) else { return vec![] };
    let mut known: Vec<Text> = vec![];
    let head = slice(&clean, start, opening);
    for m in re(&format!(r"\b{IDENT}\b")).find_all(head) {
        known.push(head[m[0].unwrap()..m[1].unwrap()].to_vec());
    }
    let body = slice(&clean, opening, end);
    for m in re(&format!(r"\b(?:{})\s+\**\s*({IDENT})\s*[;=,\[]", TYPES.join("|"))).find_all(body) {
        known.push(grp(body, &m, 1).unwrap().to_vec());
    }
    let is_type = |t: &[char]| TYPES.iter().any(|x| x.chars().eq(t.iter().copied()));
    let if_re = re(r"(?<![\w.])if\s*\(");
    let brace_re = re(r"\s*\{");
    let return_re = re(r"\breturn\b[^;]*;\s*$");
    let jump_re = re(r"\b(?:goto|break|continue)\b");
    let copy_re = re(&format!(r"\s*(?!else\b)({IDENT})\s*=(?!=)\s*({CAST}({IDENT}))\s*;"));
    let mut result: Vec<Text> = vec![];
    for hit in if_re.find_all(body) {
        let at = opening + hit[0].unwrap();
        let close = pmatch(&clean, opening + hit[1].unwrap() - 1);
        if close < 0 || brace_re.match_at(slice(&clean, close as usize + 1, end), 0).is_none() {
            continue;
        }
        let close = close as usize;
        let Some(brace) = find_in(&clean, '{', close, clean.len()) else { continue };
        let arm_end = pmatch(&clean, brace);
        if arm_end < 0 {
            continue;
        }
        let arm_end = arm_end as usize;
        let arm = slice(&clean, brace + 1, arm_end);
        if return_re.search(arm, 0).is_none() || jump_re.search(arm, 0).is_some() {
            continue;
        }
        let after = slice(&clean, arm_end + 1, end);
        let Some(copy) = copy_re.match_at(after, 0) else { continue };
        let var = group(after, &copy, 1).to_vec();
        let value = group(after, &copy, 2);
        let source_name = group(after, &copy, 3).to_vec();
        let has_value = !super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(value)).is_empty();
        if only.is_some_and(|o| o != var.as_slice())
            || !known.contains(&var)
            || is_type(&var)
            || !known.contains(&source_name)
            || source_name == var
        {
            continue;
        }
        let esc = |t: &[char]| -> String { super::escape(t).iter().collect() };
        let mention = re(&format!(r"(?<![\w.>]){}\b", esc(&var)));
        let guard = slice(&clean, at, close + 1);
        if mention.search(guard, 0).is_some() || mention.search(arm, 0).is_some() {
            continue;
        }
        let write = re(&format!(r"(?<![\w.>]){}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|\+\+|--", esc(&source_name)));
        if write.search(guard, 0).is_some() {
            continue;
        }
        let copy_start = arm_end + 1 + copy[2].unwrap();
        let copy_end = arm_end + 1 + copy[1].unwrap();
        let statement = &source[copy_start..copy_end];
        let before = &source[..at];
        let ind = blank_tail(before);
        let indent = &before[ind[0].unwrap()..ind[1].unwrap()];
        let rest = re(r"[ \t]*\n?").match_at(slice(source, copy_end, source.len()), 0).unwrap()[1].unwrap();
        let mut gap: &[char] = &source[at..copy_start];
        while let Some(&last) = gap.last() {
            if last == ' ' || last == '\t' {
                gap = &gap[..gap.len() - 1];
            } else {
                break;
            }
        }
        let mut text: Text = source[..at].to_vec();
        text.extend_from_slice(statement);
        text.push('\n');
        text.extend_from_slice(indent);
        text.extend_from_slice(gap);
        text.extend_from_slice(slice(source, copy_end + rest, source.len()));
        if has_value && text != source && !result.contains(&text) {
            result.push(text);
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_return_copy_hoist.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        "guard_return_copy_hoist.copies" => {
            let r = copies(&text(a[0]), &text(a[1]), None);
            Some(list(&r, |t| s(t)))
        }
        _ => None,
    }
}
