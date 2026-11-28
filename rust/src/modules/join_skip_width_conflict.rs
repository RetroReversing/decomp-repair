//! join_skip_width_conflict.py: a command loop's skipped result copy given a wider result and a byte flag, and one arm
//! that sets the flag itself.
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::close_if;

type Text = Vec<char>;
const LIMIT: usize = 6;
const NARROW: [&str; 5] = ["u8", "s8", "unsigned char", "signed char", "char"];
const WIDE: [&str; 5] = ["s32", "u32", "int", "unsigned int", "long"];

fn re(p: &str, f: u32) -> Regex {
    rx(&[&cs(p)], f)
}
fn g(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}
fn gt<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    let (a, b) = g(m, k);
    &t[a..b]
}
/// Python slice `t[a:b]` for non-negative bounds.
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &[] } else { &t[a..b] }
}
fn skip_re() -> Regex {
    re(
        r"\n([ \t]*)default:\s*\n[ \t]*(\w+) = 0;\s*\n[ \t]*goto (\w+);\s*\n[ \t]*\}\s*\n[ \t]*\2 = (\w+);\s*\n[ \t]*\3:",
        0,
    )
}

/// `_decl`: the one declaration of `name` (`T name;`) as `(start, end, type)` of the type, else None.
fn decl(text: &[char], name: &[char]) -> Option<(usize, usize, Text)> {
    let p = format!(r"^([ \t]*)((?:unsigned |signed )?\w+) {};", escape(name).iter().collect::<String>());
    let found = re(&p, MULTILINE).find_all(text);
    if found.len() != 1 {
        return None;
    }
    let (a, b) = g(&found[0], 2);
    Some((a, b, text[a..b].to_vec()))
}

/// `_close(text, at, open, shut)`: the index closing the bracket at `at` (depth tested after a closer), -1 when none.
fn close(text: &[char], at: usize, open: char, shut: char) -> isize {
    match close_if(text, at as isize, &[open], &[shut]) {
        Some(Some(i)) => i as isize,
        _ => -1,
    }
}

fn rfind(t: &[char], pat: &[char], end: usize) -> Option<usize> {
    let end = end.min(t.len());
    if end < pat.len() {
        return None;
    }
    (0..=end - pat.len()).rev().find(|&i| t[i..i + pat.len()] == *pat)
}

fn arm_rewrites(text: &[char], result: &[char], flag: &[char], label: &[char], switch_at: usize) -> Vec<Text> {
    let mut out = vec![];
    let pat = format!(r"\b{} = 0(?=,)", escape(result).iter().collect::<String>());
    let head = &text[..switch_at];
    let brace_re = re(r"\s*\{", 0);
    let tail_re = re(r"\s*else\s*\{", 0);
    let brk_re = re(r"\s*break;", 0);
    for m in re(&pat, 0).find_all(head) {
        let (m0, m1) = g(&m, 0);
        let Some(start) = rfind(text, &cs("if ("), m0) else { continue };
        let cond_end = close(text, start + 3, '(', ')');
        if cond_end < m1 as isize {
            continue;
        }
        let Some(brace) = brace_re.match_at(text, cond_end as usize + 1) else { continue };
        let then_end = close(text, brace[1].unwrap() - 1, '{', '}');
        if then_end < 0 {
            continue; // Python goes on to test `brk` and then rejects `then_end < 0` either way
        }
        let then_end = then_end as usize;
        let mut after = then_end + 1;
        if let Some(tail) = tail_re.match_at(text, then_end + 1) {
            let c = close(text, tail[1].unwrap() - 1, '{', '}');
            after = (c + 1) as usize;
        }
        let Some(brk) = brk_re.match_at(text, after) else { continue };
        let line = rfind(text, &['\n'], then_end).map_or(0, |i| i + 1);
        let upto = &text[..line];
        let last_end = upto.iter().rposition(|&c| c != '\n').map_or(0, |i| i + 1);
        let last = &upto[..last_end];
        let lstart = last.iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let indent: Text = last[lstart..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let mut new: Text = text[..m0].to_vec();
        new.extend(flag);
        new.extend(cs(" = 0"));
        new.extend(sl(text, m1, line));
        new.extend(indent);
        new.extend(cs("goto "));
        new.extend(label);
        new.extend(cs(";\n"));
        new.extend(sl(text, line, after));
        new.extend(&text[brk[1].unwrap().min(text.len())..]);
        out.push(new);
    }
    out
}

/// `variants(source, name=None, header=None)`: `[(family, source)]`; None where the Python would raise (the rewritten
/// source no longer matching the skip shape).
pub fn variants(source: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(skip) = skip_re().search(source, 0) else { return Some(vec![]) };
    let (flag, label, result) = (gt(source, &skip, 2), gt(source, &skip, 3), gt(source, &skip, 4));
    let f: String = escape(flag).iter().collect();
    if re(&format!(r"if \(\(?{f}\)? & 0xFF\)|if \({f}\)"), 0).search(source, 0).is_none() {
        return Some(vec![]);
    }
    let (Some(rd), Some(fd)) = (decl(source, result), decl(source, flag)) else { return Some(vec![]) };
    let mut edits: Vec<(usize, usize, &str)> = vec![];
    let rt: String = rd.2.iter().collect();
    let ft: String = fd.2.iter().collect();
    if NARROW.contains(&rt.as_str()) {
        edits.push((rd.0, rd.1, "s32"));
    }
    if WIDE.contains(&ft.as_str()) {
        edits.push((fd.0, fd.1, "u8"));
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    edits.sort();
    let mut typed = source.to_vec();
    for (a, b, t) in edits.into_iter().rev() {
        let mut n = typed[..a].to_vec();
        n.extend(cs(t));
        n.extend(&typed[b..]);
        typed = n;
    }
    let mut out = vec![typed.clone()];
    let switch_at = skip_re().search(&typed, 0)?[0].unwrap();
    out.extend(arm_rewrites(&typed, result, flag, label, switch_at));
    out.truncate(LIMIT);
    Some(out.into_iter().filter(|s| s != source).map(|s| (cs("join_skip_width_conflict"), s)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_skip_width_conflict.variants" => Some(match variants(&text(a[0])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
