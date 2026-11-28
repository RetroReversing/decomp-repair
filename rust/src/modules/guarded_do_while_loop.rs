//! guarded_do_while_loop.py: a guard over a do-while with the same test, whose block only sets up the loop, written as the `while`
//! it was. `ni` when a declared value contains a backslash (Python's `re.sub` would read it as a template) or the loop's test
//! never closes (Python raises).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "guarded_do_while_loop";
const LIMIT: usize = 6;
const TYPE: &str = r"(?:unsigned\s+(?:int|short|char)|s32|u32|s16|u16|s8|u8|int|short|f32)";

fn st(t: &[char]) -> String { t.iter().collect() }

/// `_python_close(text, at, left, right)`: the index of the closing bracket itself.
fn close_at(text: &[char], at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..text.len() {
        depth += (text[i] == left) as i64 - (text[i] == right) as i64;
        if depth == 0 { return Some(i); }
    }
    None
}

fn norm(t: &[char]) -> Text { t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect() }

fn assigned(text: &[char], name: &[char]) -> bool {
    let n = st(name);
    re(&format!(r"(?<![\w.>])(?:{n}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{n}\b)")).search(text, 0).is_some()
}

fn replace_var(var: &[char], with: &[char], text: &[char]) -> Text {
    sub(&re(&format!(r"(?<![\w.>]){}\b", st(var))), with, text, 0)
}

/// `variants(source, name, header='')`; `None`: Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let region = slice(clean, lo, hi);
    if re(r"\bvolatile\b").search(region, 0).is_some() { return Some(vec![]); }
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    let mut tables: Vec<Text> = vec![];
    for m in re_m(&format!(r"^[ \t]*extern\s+{TYPE}\s+({IDENT})\s*\[")).find_all(&both) {
        let t = grp(&both, &m, 1).unwrap().to_vec();
        if !tables.contains(&t) { tables.push(t); }
    }
    let decl_re = re(&format!(r"\s*({TYPE})\s*(\*?)\s*({IDENT})\s*=\s*([^;]+);"));
    let (brace_re, else_re, loop_re, tail_re, end_re) = (re(r"\s*\{"), re(r"\s*else\b"), re(r"\s*do\s*\{"), re(r"\s*while\s*\("), re(r"\s*;\s*"));
    let jump = re(r"\b(?:continue|break)\b");
    let mut out = vec![];
    for guard in re(r"\bif\s*\(").find_all(region) {
        let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
        let cond_open = lo + ge - 1;
        let Some(cond_close) = close_at(clean, cond_open, '(', ')') else { continue };
        let Some(brace) = brace_re.match_at(clean, cond_close + 1) else { continue };
        let opening = brace[1].unwrap() - 1;
        let Some(closing) = close_at(clean, opening, '{', '}') else { continue };
        if else_re.match_at(clean, closing + 1).is_some() { continue; }
        let mut at = opening + 1;
        let mut decls = vec![];
        while let Some(f) = decl_re.match_at(clean, at) {
            at = f[1].unwrap();
            decls.push(f);
        }
        let Some(lp) = loop_re.match_at(clean, at) else { continue };
        let body_open = lp[1].unwrap() - 1;
        let body_close = close_at(clean, body_open, '{', '}');
        let tail = match body_close { Some(b) if b != 0 => tail_re.match_at(clean, b + 1), _ => None };
        let (Some(tail), Some(body_close)) = (tail, body_close) else { continue };
        let c2_open = tail[1].unwrap() - 1;
        let c2_close = close_at(clean, c2_open, '(', ')')?;
        let Some(end) = end_re.match_at(clean, c2_close + 1) else { continue };
        if end[1].unwrap() != closing { continue; }
        let mut body = slice(source, body_open + 1, body_close).to_vec();
        if jump.search(slice(clean, body_open + 1, body_close), 0).is_some() { continue; }
        let cond = slice(source, cond_open + 1, cond_close).to_vec();
        let mut cond2 = slice(source, c2_open + 1, c2_close).to_vec();
        let mut ok = true;
        for d in &decls {
            let var = grp(clean, d, 3).unwrap();
            let value = strip(grp(clean, d, 4).unwrap());
            let pointer = !grp(clean, d, 2).unwrap().is_empty();
            if pointer && tables.iter().any(|t| t == value) {
                cond2 = replace_var(var, value, &cond2);
                body = replace_var(var, value, &body);
                continue;
            }
            let ids: Vec<Text> = re(IDENT).find_all(value).iter().map(|m| grp(value, m, 0).unwrap().to_vec()).collect();
            if re(r"\(\s*[^)]*\)\s*\(|\+\+|--|(?<![=!<>])=(?!=)").search(value, 0).is_some()
                || re(&format!(r"\b{}\b", st(var))).search(&cond2, 0).is_some()
                || assigned(&body, var)
                || ids.iter().any(|i| assigned(&body, i))
            {
                ok = false;
                break;
            }
            if value.contains(&'\\') { return None; }
            let mut with = vec!['('];
            with.extend_from_slice(value);
            with.push(')');
            body = replace_var(var, &with, &body);
        }
        if !ok || norm(&cond2) != norm(&cond) { continue; }
        let pos = gs + lo;
        let line_start = (0..pos).rev().find(|&i| clean[i] == '\n').map_or(0, |i| i + 1);
        let indent: Text = clean[line_start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let after = slice_from(source, body_open + 1);
        let inner_ws: Option<usize> = if after.first() == Some(&'\n') { Some(after[1..].iter().take_while(|&&c| c == ' ' || c == '\t').count()) } else { None };
        let step = inner_ws.map_or(0, |n| (n as i64 - indent.len() as i64).div_euclid(2));
        if step > 1 {
            let spaces = " ".repeat((2 * (step - 1)) as usize);
            body = sub(&re_m(&format!("^{spaces}")), &[], &body, 0);
        }
        let mut text = cs("while (");
        text.extend_from_slice(&cond);
        text.extend(") {".chars());
        text.extend_from_slice(&body);
        text.push('}');
        out.push((cs(FAMILY), edit(source, &[(lo + gs, closing + 1, text)])));
    }
    out.truncate(LIMIT);
    let _ = (finditer, escape);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_do_while_loop.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
