//! float_word_load_retype.py: a word read into a float local as an integer (and so converted), retyped as `f32`.
//! Complete for every argument (no keep-Python domain).
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, re_m, rstrip, slice, splice, Edit};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "float_word_load_retype";
const LIMIT: usize = 8;
const WORD: &str = r"(?:s32|u32|int|unsigned int|unsigned|M2C_UNK32)";

/// One place to retype: the span of the word type, and the span of an explicit `(f32)` cast to drop.
struct Site {
    ptr: (usize, usize),
    cast: Option<(usize, usize)>,
}

/// `_read_end(clean, star)`: just past the dereference that starts at the `*` at `star`.
fn read_end(clean: &[char], star: usize) -> Option<usize> {
    let opening = (star..clean.len()).find(|&i| clean[i] == '(').unwrap();
    let after = close_paren(clean, opening).filter(|&a| a != 0)?;
    let lone = re(&format!(r"\(\s*{WORD}\s*\*\s*\)$"));
    if lone.match_at(slice(clean, opening, after), 0).is_none() {
        return Some(after);
    }
    let rest = re(r"\s*([A-Za-z_]\w*)?").match_at(clean, after).unwrap();
    if let Some(following) = re(r"\s*\(").match_at(clean, after) {
        return close_paren(clean, following[1].unwrap() - 1).filter(|&a| a != 0);
    }
    if rest[2].is_some() { rest[1] } else { None }
}

/// `_operands(clean, opening, end)`: the word dereferences that are an operand of `*` or `/`.
fn operands(clean: &[char], opening: usize, end: usize) -> Vec<Site> {
    let operand = re(&format!(r"\*\s*\(\s*(?:\(\s*)?({WORD})\s*\*\s*\)"));
    let before_re = re(r"[\w\])]\s*[*/]$");
    let tail_re = re(r"[(=,*/+\-]\s*$");
    let mut out = vec![];
    for m in finditer(&operand, clean, opening + 1, end) {
        let start = m[0].unwrap();
        let head = rstrip(&clean[..start]);
        let head: &[char] = {
            let mut e = head.len();
            while e > 0 && "( \t\n".contains(head[e - 1]) {
                e -= 1;
            }
            &head[..e]
        };
        let before = matches!(head.last(), Some('*') | Some('/')) && before_re.search(head, 0).is_some();
        let stop = read_end(clean, start);
        let after: Option<Text> = stop.map(|s| {
            let part = slice(clean, s, end);
            let mut a = 0;
            while a < part.len() && ") \t\n".contains(part[a]) {
                a += 1;
            }
            part[a..].to_vec()
        });
        let second = |a: &Text| a.get(1).copied();
        let ok = before
            || after.as_ref().is_some_and(|a| {
                !a.is_empty()
                    && matches!(a[0], '*' | '/')
                    && !matches!(second(a), Some('/') | Some('*'))
                    && tail_re.search(&clean[..start], 0).is_some()
            });
        if ok {
            out.push(Site { ptr: (m[2].unwrap(), m[3].unwrap()), cast: None });
        }
    }
    out
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let decl = re_m(r"^([ \t]*)((?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)([A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let register = re(r"\bregister\b");
    let mut floats: BTreeSet<Text> = BTreeSet::new();
    for m in finditer(&decl, &clean, opening + 1, end) {
        let kind = sub(&register, group(&clean, &m, 2), &[]);
        let kind: String = lstrip(rstrip(&kind)).iter().collect();
        if kind == "f32" || kind == "float" {
            floats.insert(group(&clean, &m, 3).to_vec());
        }
    }
    let site = re_m(&format!(
        r"(?:^|(?<=[;{{}}]))(\s*)([A-Za-z_]\w*)\s*=\s*(\(\s*(?:f32|float)\s*\)\s*)?(?:\*\s*\(\s*({WORD})\s*\*\s*\)[^;]*?|M2C_FIELD\s*\([^;]*?,\s*({WORD})\s*\*\s*,[^;]*?\))\s*;"
    ));
    let mut sites: Vec<Site> = vec![];
    for m in finditer(&site, &clean, opening + 1, end) {
        if !floats.contains(group(&clean, &m, 2)) {
            continue;
        }
        let ptr = if m[8].is_some() { (m[8].unwrap(), m[9].unwrap()) } else { (m[10].unwrap(), m[11].unwrap()) };
        let cast = m[6].map(|a| (a, m[7].unwrap())).filter(|c| c.0 != c.1);
        sites.push(Site { ptr, cast });
    }
    let mut converted = 0;
    if !asm.is_empty() {
        converted = re(r"\bcvt\.s\.w\b").find_all(asm).len();
        if re(r"\blwc1\b").search(asm, 0).is_none() {
            return vec![];
        }
        if converted >= sites.len() {
            sites.clear();
        }
    }
    let assigned: BTreeSet<usize> = sites.iter().map(|s| s.ptr.0).collect();
    if converted == 0 {
        for s in operands(&clean, opening, end) {
            if !assigned.contains(&s.ptr.0) {
                sites.push(s);
            }
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    let build = |chosen: &[&Site]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for s in chosen {
            edits.push((s.ptr.0, s.ptr.1, cs("f32")));
            if let Some(c) = s.cast {
                edits.push((c.0, c.1, vec![]));
            }
        }
        edits.sort_by(|a, b| b.cmp(a));
        splice(source.to_vec(), &edits)
    };
    let mut out: Vec<(String, Text)> = sites.iter().map(|s| (FAMILY.to_string(), build(&[s]))).collect();
    if sites.len() > 1 {
        let all: Vec<&Site> = sites.iter().collect();
        out.push((FAMILY.to_string(), build(&all)));
    }
    out.into_iter().filter(|(_, t)| t[..] != *source).take(LIMIT).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_word_load_retype.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
