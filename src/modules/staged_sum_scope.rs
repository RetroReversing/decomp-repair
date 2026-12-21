//! staged_sum_scope.py: loop-depth weight for a guarded copy block, and a quotient with a staged sum in one scope.
//! Complete for every argument.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, strip};
use super::{cs, escape};

type Text = Vec<char>;
const GUARDED: &str = "guarded_body_scope";
const STAGED: &str = "staged_sum_scope";
const LIMIT: usize = 8;
const EARLIER: usize = 3;
const SCALAR: &str = r"(?:unsigned\s+|signed\s+)?(?:char|short|int|long|[su](?:8|16|32))";

/// `_python_close(text, start)`: index after the parenthesis that closes the one at `start`, or -1.
fn pclose(text: &[char], start: usize) -> isize {
    let mut depth = 0isize;
    for i in start..text.len() {
        if text[i] == '(' {
            depth += 1;
        } else if text[i] == ')' {
            depth -= 1;
            if depth == 0 {
                return i as isize + 1;
            }
        }
    }
    -1
}

fn plain(statement: &[char]) -> bool {
    let jump = re(r"\b(?:return|goto|break|continue|if|else|for|while|do|switch|case|asm|__asm__)\b");
    let call = re(&format!(r"\b(?!M2C_(?:FIELD|BITWISE)\b){IDENT}\s*\(\s*(?!\s*(?:\w+\s*)+\**\s*\))"));
    !(jump.search(statement, 0).is_some() || call.search(statement, 0).is_some() || statement.iter().any(|c| matches!(c, '{' | '}' | '?')))
}

fn guarded(source: &[char], part: &View) -> Vec<(Text, Text)> {
    let mut out = vec![];
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let brace_re = re(r"\s*\{");
    for hit in re(r"\bif\s*\(").find_all(region) {
        let start = part.opening + hit[1].unwrap() - 1;
        let after = pclose(clean, start);
        if after < 0 {
            continue;
        }
        let after = after as usize;
        let Some(brace) = brace_re.match_at(slice(clean, after, clean.len()), 0) else { continue };
        let body_start = after + brace[1].unwrap();
        let (mut depth, mut i) = (1isize, body_start);
        while i < part.end && depth != 0 {
            match clean[i] {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let body = slice(clean, body_start, i - 1);
        let mut statements: Vec<&[char]> = body.split(|&c| c == ';').collect();
        statements.pop();
        let strip_end = super::wave3_m_util::rstrip(body);
        if statements.len() < 2 || strip(body).last() != Some(&';') || !statements.iter().all(|s| plain(s) && s.contains(&'=')) {
            continue;
        }
        let _ = strip_end;
        let text = slice(source, body_start, i - 1);
        let mut t = cs("\ndo {");
        t.extend_from_slice(super::wave3_m_util::rstrip(text));
        t.extend(cs("\n} while (0);\n"));
        out.push((cs(GUARDED), edit(source, &[(body_start, i - 1, t)])));
    }
    out
}

/// `do { if (c) { .. } } while (0);` with the wrapper moved inside the guard: `if (c) { do { .. } while (0); }`. The
/// wrapper's loop notes then bound the scheduler's region after the test, so the guard's first use of a value is
/// scheduled among the entry block's register saves (a 182-instruction N64 input handler, 120 -> 0).
fn moved_inward(source: &[char], part: &View) -> Vec<(Text, Text)> {
    let mut out = vec![];
    let clean = &part.clean;
    for hit in finditer(&re(r"\bdo\s*\{"), clean, part.opening, part.end) {
        let (start, open) = (hit[0].unwrap(), hit[1].unwrap() - 1);
        let Some(end) = close(clean, open, '{', '}') else { continue };
        let Some(tail) = re(r"\s*while\s*\(\s*0\s*\)\s*;").match_at(slice(clean, end, part.end), 0) else { continue };
        let Some(head) = re(r"\s*if\s*\(").match_at(slice(clean, open + 1, end - 1), 0) else { continue };
        let paren = open + head[1].unwrap();
        let Some(after) = close(clean, paren, '(', ')') else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice(clean, after, end - 1), 0) else { continue };
        let body_open = after + brace[1].unwrap() - 1;
        let Some(body_end) = close(clean, body_open, '{', '}') else { continue };
        if !strip(slice(clean, body_end, end - 1)).is_empty()
            || re(r"\b(?:break|continue)\b").search(slice(clean, body_open, body_end), 0).is_some()
        {
            continue;
        }
        let mut t = cs("if (");
        t.extend_from_slice(slice(source, paren + 1, after - 1));
        t.extend(cs(") { do {"));
        t.extend_from_slice(super::wave3_m_util::rstrip(slice(source, body_open + 1, body_end - 1)));
        t.extend(cs("\n} while (0); }"));
        out.push((cs(GUARDED), edit(source, &[(start, end + tail[1].unwrap(), t)])));
    }
    out
}

/// `_load(text)`: (start, end, type) of the first `(*((T *) (...)))` read.
fn load(text: &[char]) -> Option<(usize, usize, Text)> {
    for hit in re(&format!(r"\(\s*\*\s*\(\s*\(\s*({SCALAR})\s*\*\s*\)")).find_all(text) {
        let end = pclose(text, hit[0].unwrap());
        if end > 0 {
            return Some((hit[0].unwrap(), end as usize, text[hit[2].unwrap()..hit[3].unwrap()].to_vec()));
        }
    }
    None
}

fn fresh(part: &View, stem: &str) -> String {
    let (mut name, mut n) = (stem.to_string(), 0);
    while re(&format!(r"\b{name}\b")).search(&part.clean, 0).is_some() {
        n += 1;
        name = format!("{stem}{n}");
    }
    name
}

fn declare(part: &View, name: &str, ctype: &[char]) -> Edit {
    let mut t = cs("\n  ");
    t.extend_from_slice(ctype);
    t.extend(cs(&format!(" {name};")));
    (part.opening + 1, part.opening + 1, t)
}

fn staged(source: &[char], part: &View) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let pattern = re(&format!(
        r"(?<=[;{{}}])(\s*({IDENT})\s*=\s*[^;{{}}]*/\s*[0-9]+[uU]?\s*;)(\s*({IDENT})\s*=\s*([^;{{}}]+?)\s*;\s*\4\s*=\s*([^;{{}}]+?)\s*\+\s*\4\s*;)(\s*if\s*\(\s*\4\s*(<=|>=|<|>)\s*((?:0x[0-9A-Fa-f]+|[0-9]+)[uU]?)\s*\))"
    ));
    let prior_re = re(&format!(r"(?<=[;{{}}])(\s*{IDENT}\s*=\s*{IDENT}\s*\+\s*[^;{{}}]*;)"));
    let mut out = vec![];
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let sp = |k: usize| (hit[2 * k].unwrap(), hit[2 * k + 1].unwrap());
        let g = |k: usize| &clean[sp(k).0..sp(k).1];
        if !plain(g(1)) || !plain(g(3)) {
            continue;
        }
        let q_text = strip(slice(source, sp(1).0, sp(1).1)).to_vec();
        let ld = load(&q_text);
        let flag = fresh(part, "in_range");
        let (v, x, src_load) = (g(4), strip(slice(source, sp(6).0, sp(6).1)).to_vec(), strip(slice(source, sp(5).0, sp(5).1)).to_vec());
        let mut test = v.to_vec();
        test.push(' ');
        test.extend_from_slice(g(8));
        test.push(' ');
        test.extend_from_slice(g(9));
        let mut heads: Vec<(Text, Text, Option<(String, Text)>)> = vec![];
        if let Some((ls, le, ltype)) = ld {
            let factor = fresh(part, "factor");
            let mut pre = cs(&format!("{factor} = "));
            pre.extend_from_slice(&q_text[ls..le]);
            pre.extend(cs(";\n"));
            let mut quotient = q_text[..ls].to_vec();
            quotient.extend(cs(&factor));
            quotient.extend_from_slice(&q_text[le..]);
            heads.push((pre, quotient, Some((factor, ltype))));
        }
        heads.push((vec![], q_text.clone(), None));
        let mut earlier: Vec<(usize, usize)> = vec![];
        for prior in prior_re.find_all(slice(clean, part.opening, hit[0].unwrap())) {
            let s = slice(clean, part.opening + prior[2].unwrap(), part.opening + prior[3].unwrap());
            if plain(s) && load(s).is_some() && s.contains(&'+') {
                earlier.push((part.opening + prior[2].unwrap(), part.opening + prior[3].unwrap()));
            }
        }
        let keep = earlier.len().saturating_sub(EARLIER);
        let earlier: Vec<(usize, usize)> = earlier[keep..].iter().rev().copied().collect();
        for (pre, quotient, factor) in &heads {
            let mut block = cs("\n");
            block.extend_from_slice(pre);
            block.extend(cs("do {\n"));
            block.extend_from_slice(quotient);
            block.push('\n');
            block.extend_from_slice(v);
            block.extend(cs(" = "));
            block.extend_from_slice(&x);
            block.extend(cs(";\n"));
            block.extend_from_slice(v);
            block.extend(cs(" += "));
            block.extend_from_slice(&src_load);
            block.extend(cs(&format!(";\n{flag} = ")));
            block.extend_from_slice(&test);
            block.extend(cs(&format!(";\n}} while (0);\nif ({flag})")));
            let mut base: Vec<Edit> = vec![(sp(1).0, sp(7).1, block), declare(part, &flag, &cs("s32"))];
            if let Some((fname, ftype)) = factor {
                base.push(declare(part, fname, ftype));
            }
            for &(s, e) in &earlier {
                let mut wrapped = cs("do {");
                wrapped.extend_from_slice(super::wave3_m_util::rstrip(slice(source, s, e)));
                wrapped.extend(cs("\n} while (0);"));
                let mut edits = base.clone();
                edits.push((s, e, wrapped));
                out.push((cs(STAGED), edit(source, &edits)));
            }
            out.push((cs(STAGED), edit(source, &base)));
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let _ = (escape, grp, re_m);
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp|volatile)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut all = staged(source, &part);
    all.extend(moved_inward(source, &part));
    all.extend(guarded(source, &part));
    all.truncate(LIMIT * 2);
    all
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_sum_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wrapper_moves_inside_the_guard() {
        let src = "void f(s32 p) {\n    do {\n    if (p != 0) {\n        g(p);\n    } } while (0);\n}\n";
        let out: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(out.iter().any(|t| t.contains("    if (p != 0) { do {\n        g(p);\n} while (0); }\n}")), "{out:?}");
    }
}
