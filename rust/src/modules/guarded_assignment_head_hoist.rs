//! guarded_assignment_head_hoist.py: a temporary the game computed with its siblings at the head, assigned instead
//! inside the `if` that first uses it. Keep-Python domain: `variants` answers `Err` only if the typed kernels hand
//! `brace_pairs` or `statements` a range outside the text (the Python would then raise or wrap).
use super::arm_block_support::{brace_pairs, statements};
use super::csource::sub;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, re_m, slice, Edit};
use super::wave3_m_util::{grp, rstrip, strip, sub as sub_lit};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "guarded_assignment_head_hoist";
const LIMIT: usize = 6;
const TYPES: [&str; 12] = ["char", "int", "long", "s16", "s32", "s8", "short", "signed", "u16", "u32", "u8", "unsigned"];
const IDENT: &str = r"[A-Za-z_]\w*";

fn is_type(t: &[char]) -> bool {
    TYPES.iter().any(|x| cs(x) == t)
}
fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn call_re() -> crate::pyre::Regex {
    re(&format!(r"\b(?!(?:if|while|for|switch|return|else)\b)[A-Za-z_]\w*\s*\("))
}

fn scalars(text: &[char]) -> Vec<Text> {
    let p = re_m(r"^[ \t]*(?:extern[ \t]+)?((?:(?:unsigned|signed)[ \t]+)?[A-Za-z_]\w*)[ \t]+([A-Za-z_]\w*)[ \t]*;");
    let mut out = vec![];
    for h in p.find_all(text) {
        let ty = grp(text, &h, 1).unwrap();
        let last = ty.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).last();
        if last.is_some_and(is_type) {
            out.push(grp(text, &h, 2).unwrap().to_vec());
        }
    }
    out
}

/// `_shape(rhs, scalars)`: `None` also for an empty shape (falsy in Python).
fn shape(rhs: &[char], scalars: &[Text]) -> Option<Text> {
    if call_re().search(rhs, 0).is_some() || re(r"\+\+|--|[=\[\]]|->|\.|&(?!&)").search(rhs, 0).is_some() {
        return None;
    }
    for w in re(IDENT).find_all(rhs) {
        let word = &rhs[w[0].unwrap()..w[1].unwrap()];
        if !scalars.iter().any(|s| s == word) && !is_type(word) {
            return None;
        }
    }
    let rhs = sub(&re(r"\b0[xX][0-9A-Fa-f]+\b|\b\d+\b"), rhs, &cs("N"));
    let rhs = sub(&re(&format!(r"\b(?!(?:{})\b)[A-Za-z_]\w*", TYPES.join("|"))), &rhs, &cs("I"));
    let out: Text = rhs.into_iter().filter(|&c| !crate::scan::py_isspace(c)).collect();
    if out.is_empty() { None } else { Some(out) }
}

/// `_locals(clean, opening)`: `(names, integers)`.
fn locals(clean: &[char], opening: usize) -> (Vec<Text>, Vec<Text>) {
    let p = re(&format!(r"\s*(?:(?:unsigned|signed|const|volatile|struct|union)\s+)*[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*?\s+(\*{{0,3}}\s*[A-Za-z_]\w*(?:\s*,\s*\*{{0,3}}\s*[A-Za-z_]\w*)*)\s*;"));
    let (mut names, mut integers, mut at): (Vec<Text>, Vec<Text>, usize) = (vec![], vec![], opening + 1);
    while let Some(f) = p.match_at(clean, at) {
        let (ds, de) = (f[2].unwrap(), f[3].unwrap());
        let last = clean[at..ds].split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).last();
        let decls = &clean[ds..de];
        let star = decls.contains(&'*');
        for decl in decls.split(|&c| c == ',') {
            let d = strip(decl);
            let d: &[char] = strip(&d[d.iter().take_while(|&&c| c == '*').count()..]);
            names.push(d.to_vec());
            if !star && last.is_some_and(is_type) {
                integers.push(d.to_vec());
            }
        }
        at = f[1].unwrap();
    }
    (names, integers)
}

fn store_re() -> crate::pyre::Regex {
    re(r"(?<![=!<>])=(?!=)")
}

fn crossing_is_safe(text: &[char], locals_: &[Text], reads: &[Text]) -> bool {
    if call_re().search(text, 0).is_some() || re(r"\+\+|--").search(text, 0).is_some() {
        return false;
    }
    let (strip_op, word_re) = (re(r"[-+*/%&|^]+$|<<$|>>$"), re(r"(?<![\w.>\]])([A-Za-z_]\w*)\Z"));
    for chunk in text.split(|c| ";{}".contains(*c)) {
        let mut hit = store_re().search(chunk, 0);
        while let Some(h) = hit {
            let left = rstrip(&chunk[..h[0].unwrap()]);
            let left = sub_lit(&strip_op, &[], left, 0);
            let left = rstrip(&left).to_vec();
            let Some(w) = word_re.search(&left, 0) else { return false };
            let word = grp(&left, &w, 1).unwrap();
            if !locals_.iter().any(|l| l == word) || reads.iter().any(|r| r == word) || left.last() == Some(&')') || left.last() == Some(&']') {
                return false;
            }
            hit = store_re().search(chunk, h[1].unwrap());
        }
    }
    true
}

fn assign_match(clean: &[char], low: usize, high: usize) -> Option<(Text, Text)> {
    let seg = slice(clean, low, high);
    let h = re(&format!(r"(?P<lhs>{IDENT})\s*=(?!=)\s*(?P<rhs>[^;{{}}]+);\Z")).match_at(seg, 0)?;
    Some((grp(seg, &h, 1)?.to_vec(), grp(seg, &h, 2)?.to_vec()))
}

fn rfind_any(clean: &[char], o: usize) -> isize {
    ";{}".chars().map(|c| (0..o).rev().find(|&i| clean[i] == c).map_or(-1, |i| i as isize)).max().unwrap()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize) {
        None => return Err(()),
        Some(p) => p.unwrap_or_default(),
    };
    let hdr = sub(&super::rx(&[&cs(r"/\*.*?\*/|//[^\n]*")], crate::pyre::DOTALL), header, &[]);
    let mut sc = scalars(slice(clean, 0, part.opening));
    sc.extend(scalars(&hdr));
    let (locals_, integers) = locals(clean, part.opening);
    let Some(top) = statements(clean, part.opening as isize + 1, part.end as isize - 1) else { return Err(()) };
    let mut siblings: Vec<(usize, Text)> = vec![];
    for &(begin, end) in &top {
        if let Some((lhs, rhs)) = assign_match(clean, begin, end) {
            if integers.contains(&lhs) {
                if let Some(sh) = shape(&rhs, &sc) {
                    siblings.push((end, sh));
                }
            }
        }
    }
    let mut found: Vec<(usize, usize, usize)> = vec![];
    for &(begin, end) in &top {
        if !slice(clean, begin, end).contains(&'{') {
            continue;
        }
        let before: Vec<&(usize, Text)> = siblings.iter().filter(|(stop, _)| *stop <= begin).collect();
        let mut openings: Vec<usize> = pairs.iter().map(|p| p.0).filter(|&o| begin <= o && o < end).collect();
        openings.sort();
        for opening in openings {
            let close_ = pairs.iter().find(|p| p.0 == opening).unwrap().1;
            let Some(inner) = statements(clean, opening as isize + 1, close_ as isize) else { return Err(()) };
            for (low, high) in inner {
                let Some((lhs, rhs)) = assign_match(clean, low, high) else { continue };
                if !integers.contains(&lhs) {
                    continue;
                }
                let sh = shape(&rhs, &sc);
                let Some(sh) = sh else { continue };
                let partners: Vec<usize> = before.iter().filter(|(_, o)| *o == sh).map(|(s, _)| *s).collect();
                if partners.is_empty() {
                    continue;
                }
                let n = re(&format!(r"\b{}\b\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", e(&lhs))).find_all(slice(clean, part.opening, part.end)).len();
                if n != 1 {
                    continue;
                }
                let opening_if = re(r"\s*(?:else\b|if\b)");
                let blocked = pairs.iter().any(|&(o, c)| {
                    begin <= o && o < low && low < c && {
                        let from = (rfind_any(clean, o) + 1) as usize;
                        opening_if.match_at(slice(clean, from, o), 0).is_none()
                    }
                });
                if blocked {
                    continue;
                }
                let reads: Vec<Text> = re(r"\w+").find_all(&rhs).iter().map(|m| rhs[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
                if !crossing_is_safe(slice(clean, *partners.last().unwrap(), low), &locals_, &reads) {
                    continue;
                }
                found.push((*partners.last().unwrap(), low, high));
            }
        }
    }
    found.sort();
    let mut seen: Vec<usize> = vec![];
    let mut sites: Vec<(usize, usize, usize)> = vec![];
    for site in found {
        if !seen.contains(&site.1) {
            seen.push(site.1);
            sites.push(site);
        }
    }
    let moved = |chosen: &[(usize, usize, usize)]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for &(after, low, high) in chosen {
            let line = (0..low).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
            let start = if strip(slice(source, line, low)).is_empty() { line } else { low };
            let stop = if source.get(high) == Some(&'\n') { high + 1 } else { high };
            let ls = (0..after).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
            let indent: Text = source[ls..after].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
            let mut ins: Text = vec!['\n'];
            ins.extend(indent);
            ins.extend_from_slice(slice(source, low, high));
            edits.push((start, stop, vec![]));
            edits.push((after, after, ins));
        }
        edit(source, &edits)
    };
    let mut result: Vec<(String, Text)> = sites.iter().map(|s| (FAMILY.to_string(), moved(&[*s]))).collect();
    if sites.len() > 1 {
        result.insert(0, (FAMILY.to_string(), moved(&sites)));
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_assignment_head_hoist.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
