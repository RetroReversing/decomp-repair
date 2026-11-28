//! align_up_steps.py: rewrite `X = ((u32)(A + (1 << N) - 1) >> N) << N;` into register-reusing steps (`align_up_in_steps`).
use super::csource::{blank, rfind_char, strip, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "align_up_in_steps";
const LIMIT: usize = 6;

fn re_stmt() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?<=[;{{}}:])(?P<lead>\s*)(?P<x>{IDENT})\s*=(?!=)\s*(?P<rhs>[^;{{}}=]+);")))
}

fn re_cast() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\(\s*u32\s*\)\s*"))
}

fn re_effect() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\+\+|--(?!>)|\?|,|\b(?!(?:sizeof|u32|s32)\b){IDENT}\s*\(")))
}

fn re_ident_full() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"{IDENT}\Z")))
}

fn re_arrow() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"->"))
}

fn re_inner_group() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\([^()]*\)|\[[^\[\]]*\]"))
}

fn re_bad_op() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"<<|>>|[<>&|^=!]"))
}

fn closing(text: &[char], opening: usize) -> Option<usize> {
    let mut depth: i64 = 0;
    for (index, &c) in text.iter().enumerate().skip(opening) {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
        }
        if depth == 0 {
            return Some(index);
        }
    }
    None
}

fn strip_outer(input: &[char]) -> (Text, bool) {
    let mut text = strip(input).to_vec();
    let mut cast = false;
    loop {
        if let Some(hit) = re_cast().match_at(&text, 0) {
            let rest = strip(&text[hit[1].unwrap()..]).to_vec();
            if !rest.starts_with(&['(']) || closing(&rest, 0) != Some(rest.len() - 1) {
                return (text, cast);
            }
            text = rest;
            cast = true;
        } else if text.starts_with(&['(']) && closing(&text, 0) == Some(text.len() - 1) {
            text = strip(&text[1..text.len() - 1]).to_vec();
        } else {
            return (text, cast);
        }
    }
}

fn top_ops(text: &[char], op: [char; 2]) -> Vec<usize> {
    let mut depth: i64 = 0;
    let mut found = vec![];
    for (index, &ch) in text.iter().enumerate() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 && index + 1 < text.len() && text[index] == op[0] && text[index + 1] == op[1] {
            found.push(index);
        }
    }
    found
}

fn split_shift(text: &[char], op: [char; 2], count: Option<&[char]>) -> Option<(Text, Text)> {
    let places = top_ops(text, op);
    let &pos = places.last()?;
    let left = strip(&text[..pos]);
    let right = strip(&text[pos + 2..]);
    if re_ident_full().match_at(right, 0).is_none() || count.is_some_and(|c| c != right) {
        return None;
    }
    Some((left.to_vec(), right.to_vec()))
}

fn split_terms(text: &[char]) -> Vec<(char, Text)> {
    let mut terms = vec![];
    let mut depth: i64 = 0;
    let mut start = 0usize;
    let mut sign = '+';
    for (index, &ch) in text.iter().enumerate() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if depth != 0
            || (ch != '+' && ch != '-')
            || (ch == '-' && index + 1 < text.len() && text[index + 1] == '>')
            || strip(&text[start..index]).is_empty()
        {
            continue;
        }
        terms.push((sign, strip(&text[start..index]).to_vec()));
        sign = ch;
        start = index + 1;
    }
    terms.push((sign, strip(&text[start..]).to_vec()));
    let mut loose = sub(re_arrow(), text, &cs("."));
    let inner_re = re_inner_group();
    let v_repl = cs("v");
    while inner_re.search(&loose, 0).is_some() {
        loose = sub(inner_re, &loose, &v_repl);
    }
    if re_bad_op().search(&loose, 0).is_some() {
        vec![]
    } else {
        terms
    }
}

fn find_base(expr: &[char], count: &[char]) -> Option<Text> {
    let count_esc: String = escape(count).iter().collect();
    let power = re(&format!(r"1\s*<<\s*{count_esc}\Z"));
    let one = cs("1");
    let one_big = cs("1U");
    let one_small = cs("1u");
    let mut left: Vec<(char, Text)> = vec![];
    let (mut ones, mut powers, mut masks) = (0usize, 0usize, 0usize);
    for (sign, term) in split_terms(expr) {
        let (inner, _) = strip_outer(&term);
        let is_paren = term.starts_with(&['(']);
        let parts = if is_paren { split_terms(&inner) } else { vec![] };
        if sign == '+' && is_paren && power.match_at(&inner, 0).is_some() {
            powers += 1;
        } else if sign == '-' && (term == one || term == one_big || term == one_small) {
            ones += 1;
        } else if sign == '+'
            && parts.len() == 2
            && parts[1].0 == '-'
            && (parts[1].1 == one || parts[1].1 == one_big)
            && power.match_at(&strip_outer(&parts[0].1).0, 0).is_some()
        {
            masks += 1;
        } else {
            left.push((sign, term));
        }
    }
    if ((ones, powers, masks) != (1, 1, 0) && (ones, powers, masks) != (0, 0, 1))
        || left.is_empty()
        || left[0].0 != '+'
    {
        return None;
    }
    let mut out = left[0].1.clone();
    for (sign, term) in &left[1..] {
        out.push(' ');
        out.push(*sign);
        out.push(' ');
        out.extend_from_slice(term);
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(re_stmt(), &clean, part.opening, part.end) {
        let x = group(&clean, &hit, 2);
        let rhs = &source[hit[6].unwrap()..hit[7].unwrap()];
        let (outer, _first) = strip_outer(rhs);
        let Some((up_left, count)) = split_shift(&outer, ['<', '<'], None) else { continue };
        let (shifted, second) = strip_outer(&up_left);
        let Some((down_left, _)) = split_shift(&shifted, ['>', '>'], Some(&count)) else { continue };
        let (summed, third) = strip_outer(&down_left);
        let inner = re_cast().match_at(&down_left, 0).is_some();
        let Some(base) = find_base(&summed, &count) else { continue };
        if x == count.as_slice() || re_effect().search(&base, 0).is_some() {
            continue;
        }
        let x_esc: String = escape(x).iter().collect();
        let unsigned = re(&format!(r"\bu32\s+(?:[^;(){{}}*]*,\s*)?{x_esc}\b"))
            .search(&clean[..hit[0].unwrap()], 0)
            .is_some();
        let base_stripped = strip_outer(&base).0;
        let same = base_stripped.as_slice() == x;
        if !(second || third || inner || (same && unsigned)) {
            continue;
        }
        let start = hit[4].unwrap();
        let line = (rfind_char(source, '\n', start) + 1) as usize;
        let indent = &source[line..start];
        let joint: String = if strip(indent).is_empty() {
            let ind_s: String = indent.iter().collect();
            format!("\n{ind_s}")
        } else {
            " ".to_string()
        };
        let x_s: String = x.iter().collect();
        let count_s: String = count.iter().collect();
        let down_step = if unsigned {
            format!("{x_s} >>= {count_s};")
        } else {
            format!("{x_s} = (u32) {x_s} >> {count_s};")
        };
        let mut steps: Vec<String> = if same {
            vec![]
        } else {
            let base_s: String = base_stripped.iter().collect();
            vec![format!("{x_s} = {base_s};")]
        };
        steps.push(format!("{x_s} += (1 << {count_s}) - 1;"));
        steps.push(down_step);
        steps.push(format!("{x_s} <<= {count_s};"));
        edits.push((start, hit[1].unwrap(), cs(&steps.join(&joint))));
    }
    let fam = cs(FAMILY);
    let mut out: Vec<(Text, Text)> = edits
        .iter()
        .take(LIMIT)
        .map(|one| (fam.clone(), edit(source, std::slice::from_ref(one))))
        .collect();
    if edits.len() > 1 {
        out.insert(0, (fam, edit(source, &edits)));
    }
    out.truncate(LIMIT);
    out
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "align_up_steps.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
