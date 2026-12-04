//! later_arm_tail_else.py: a `goto` from one `if` into the tail of a later one, written as two arms that each end with
//! that tail. Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::wave3_m_util::{grp, lstrip, rstrip, span, strip, Caps};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "later_arm_tail_else";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_arm(clean, match)`: (block's `{`, past its `}`) of an `if` with a braced arm and no `else`.
fn arm(clean: &[char], m: &Caps) -> Option<(usize, usize)> {
    let closing = close(clean, m[1].unwrap() - 1, '(', ')')?;
    let brace = re(r"\s*\{").match_at(clean, closing)?;
    let bopen = brace[1].unwrap() - 1;
    let end = close(clean, bopen, '{', '}')?;
    if re(r"\s*else\b").match_at(clean, end).is_some() {
        return None;
    }
    Some((bopen, end))
}

type Wrapper = ((usize, usize), (usize, usize));

/// `_wrapper(clean, opening, first, arm_end)`.
fn wrapper(clean: &[char], opening: usize, first: usize, arm_end: usize) -> Option<Wrapper> {
    let do_re = re(r"(?<![\w.>])do\s*\{");
    let tail_re = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let ctl = re(r"\b(?:break|continue|case|default)\b");
    let decl = re(&format!(r"(?<![\w.>])(?:[su](?:8|16|32)|char|short|int|float|double)\s+{IDENT}\s*[;=\[]"));
    for found in finditer(&do_re, clean, opening + 1, first).iter().rev() {
        let brace = found[1].unwrap() - 1;
        let Some(end) = close(clean, brace, '{', '}') else { continue };
        if end <= arm_end {
            continue;
        }
        let tail = tail_re.match_at(clean, end);
        let region = slice(clean, brace, end);
        if tail.is_none() || !strip(slice(clean, arm_end, end - 1)).is_empty() || ctl.search(region, 0).is_some() || decl.search(region, 0).is_some() {
            return None;
        }
        return Some(((found[0].unwrap(), found[1].unwrap()), (end - 1, tail.unwrap()[1].unwrap())));
    }
    None
}

fn count(pat: &str, t: &[char]) -> usize {
    re(pat).find_all(t).len()
}

/// `_unread(body, name)`.
fn unread(body: &[char], name: &[char]) -> bool {
    let n = st(name);
    let declared = count(&format!(r"(?<![\w.>])(?:[su](?:8|16|32)|int|short|char)\s+{n}\s*;"), body);
    let assigned = count(&format!(r"(?:(?<=[;{{}}])|\A)\s*{n}\s*=(?!=)"), body);
    declared == 1 && count(&format!(r"(?<![\w.>]){n}\b"), body) == assigned + 1
}

/// `_unread_before(prefix, name)`.
fn unread_before(prefix: &[char], name: &[char]) -> bool {
    let n = st(name);
    count(&format!(r"(?<![\w.>])(?:[su](?:8|16|32)|int|short|char)\s+{n}\s*;"), prefix) == 1 && count(&format!(r"(?<![\w.>]){n}\b"), prefix) == 1
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !part.body().windows(4).any(|w| w == ['g', 'o', 't', 'o']) {
        return vec![];
    }
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let body = part.body();
    let if_re = re(r"(?<![\w.>])if\s*\(");
    let goto_re = re(&format!(r"(?<=[;{{}}])\s*goto\s+({IDENT})\s*;\s*\Z"));
    let dead_re = re(&format!(r"\s*(?P<name>{IDENT})\s*=\s*(?P<value>-?{NUMBER})\s*;"));
    let space = re(r"\s*");
    let mut out: Vec<Text> = vec![];
    for first in finditer(&if_re, clean, opening + 1, end) {
        let Some(arm1) = arm(clean, &first) else { continue };
        let Some(jump) = goto_re.search(&clean[..arm1.1 - 1], arm1.0 + 1) else { continue };
        let label = st(grp(clean, &jump, 1).unwrap());
        if count(&format!(r"\b{label}\b"), body) != 2 {
            continue;
        }
        let wrap = wrapper(clean, opening, first[0].unwrap(), arm1.1);
        let mut at = wrap.map_or(arm1.1, |w| (w.1).1);
        let mut dead: Vec<Caps> = vec![];
        while let Some(found) = dead_re.match_at(clean, at) {
            if !unread(body, grp(clean, &found, 1).unwrap()) {
                break;
            }
            at = found[1].unwrap();
            dead.push(found);
        }
        let Some(second) = if_re.match_at(clean, space.match_at(clean, at).unwrap()[1].unwrap()) else { continue };
        let Some(other) = arm(clean, &second) else { continue };
        let Some(mark) = re(&format!(r"(?<=[;{{}}])\s*{label}\s*:(?!:)")).search(&clean[..other.1 - 1], other.0 + 1) else { continue };
        let (mark_start, mark_end) = span(&mark, 0);
        let lead = slice(clean, other.0 + 1, mark_start);
        if lead.iter().filter(|&&c| c == '{').count() != lead.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let tail = slice(clean, mark_end, other.1 - 1);
        if re(&format!(r"\b(?:case|default|goto)\b|(?:(?<=[;{{}}])|\A)\s*{IDENT}\s*:(?!:)")).search(tail, 0).is_some() {
            continue;
        }
        if re(&format!(r"\s*(?:[su](?:8|16|32)|char|short|int|float|double)\s+{IDENT}")).match_at(tail, 0).is_some() {
            continue;
        }
        let copy = strip(slice(source, mark_end, other.1 - 1)).to_vec();
        if copy.is_empty() {
            continue;
        }
        let (js, je) = span(&jump, 0);
        let jt = &clean[js..je];
        let goto_at = js + jt.len() - lstrip(jt).len();
        let mut changes = vec![
            (goto_at, je - (jt.len() - rstrip(jt).len()), copy),
            (arm1.1, arm1.1, cs(" else")),
            (mark_start, mark_end, vec![]),
        ];
        if let Some((a, b)) = wrap {
            changes.push((a.0, a.1, vec![]));
            changes.push((b.0, b.1, vec![]));
        }
        for d in &dead {
            let (a, b) = span(d, 0);
            changes.push((a, b, vec![]));
        }
        out.push(edit(source, &changes));
        let returned = re(&format!(r"\breturn\s+({IDENT})\s*;[\s}}]*\Z")).search(body, 0);
        let call = re_m(&format!(r"^[ \t]*(?:do\s*\{{\s*)?(?!if\b|while\b|for\b|switch\b|return\b){IDENT}\s*\(")).search(&clean[..first[0].unwrap()], opening + 1);
        if let (false, Some(ret), Some(call)) = (dead.is_empty(), &returned, &call) {
            let rname = grp(body, ret, 1).unwrap();
            if unread_before(slice(clean, opening + 1, call[0].unwrap()), rname) && dead.len() == 1 {
                let value = grp(clean, &dead[0], 2).unwrap();
                let mut preset = cs("    ");
                preset.extend_from_slice(rname);
                preset.extend(cs(" = "));
                preset.extend_from_slice(value);
                preset.extend(cs(";\n"));
                let mut more = changes.clone();
                more.push((call[0].unwrap(), call[0].unwrap(), preset));
                out.push(edit(source, &more));
            }
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for o in out {
        if !uniq.contains(&o) {
            uniq.push(o);
        }
    }
    uniq.into_iter().map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "later_arm_tail_else.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
