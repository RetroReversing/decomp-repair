//! guarded_do_while_for.py: m2c's guarded `do { } while` with the code after it copied into the guard's `else`,
//! written as the `for` it was. Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, lstrip, re, rstrip, slice, Edit};
use super::wave3_m_util::{grp, rfind_ch, strip, sub};
use super::{cs, escape};

const FAMILY: &str = "guarded_do_while_for";

type Text = Vec<char>;

fn norm(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

fn reindent(text: &[char], indent: &[char]) -> Text {
    let mut lines: Vec<Text> = text.split(|&c| c == '\n').map(|l| rstrip(l).to_vec()).collect();
    while lines.first().is_some_and(|l| strip(l).is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| strip(l).is_empty()) {
        lines.pop();
    }
    let width = lines.iter().filter(|l| !strip(l).is_empty()).map(|l| l.len() - lstrip(l).len()).min().unwrap_or(0);
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if !strip(l).is_empty() {
            out.extend_from_slice(indent);
            out.extend_from_slice(&l[width.min(l.len())..]);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut results = vec![];
    let guard = re(&format!(
        r"\bif\s*\(\s*(?:({IDENT})\s*(?:!=\s*0[uU]?|>\s*0)|0\s*<\s*({IDENT}))\s*\)\s*\{{"
    ));
    let loop_re = re(&format!(r"\s*(?:({IDENT})\s*=\s*([^;]+);\s*)?do\s*\{{"));
    let otherwise_re = re(r"\s*else\s*\{");
    let region = slice(clean, part.opening, part.end);
    for hit in finditer(&guard, region, 0, region.len()) {
        let start = part.opening + hit[0].unwrap();
        let bound: Text = grp(region, &hit, 1).or_else(|| grp(region, &hit, 2)).unwrap().to_vec();
        let opening = part.opening + hit[1].unwrap() - 1;
        let block_end = match close(clean, opening, '{', '}') {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        let inside = slice(clean, opening + 1, block_end - 1);
        let Some(lp) = loop_re.match_at(inside, 0) else { continue };
        let do_open = opening + 1 + lp[1].unwrap() - 1;
        let do_close = match close(clean, do_open, '{', '}') {
            Some(e) if e != 0 => e,
            _ => continue,
        };
        let b: String = escape(&bound).iter().collect();
        let cond_re = re(&format!(r"\s*while\s*\(\s*({IDENT})\s*<\s*{b}\s*\)\s*;"));
        let Some(cond) = cond_re.match_at(clean, do_close) else { continue };
        let counter = grp(clean, &cond, 1).unwrap().to_vec();
        let c: String = escape(&counter).iter().collect();
        let body = slice(clean, do_open + 1, do_close - 1);
        let steps = format!(r"(?:\s*(?:{c}\s*\+=\s*1|{c}\s*\+\+|\+\+\s*{c})\s*;)");
        let second = grp(inside, &lp, 1);
        let pat = match second {
            Some(sec) => {
                let s2: String = escape(sec).iter().collect();
                format!(r"{steps}(?:\s*{s2}\s*\+=\s*({NUMBER})\s*;)?\s*$")
            }
            None => format!(r"{steps}\s*$"),
        };
        let Some(tail_steps) = re(&pat).search(body, 0) else { continue };
        if re(r"\bcontinue\b").search(body, 0).is_some() {
            continue;
        }
        let stride: Option<Text> = if second.is_some() { grp(body, &tail_steps, 1).map(|s| s.to_vec()) } else { None };
        if second.is_some() && stride.is_none() {
            continue;
        }
        let ts = tail_steps[0].unwrap();
        let loop_body = slice(source, do_open + 1, do_open + 1 + ts);
        let modify = re(&format!(r"\b{c}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{c}"));
        if modify.search(slice(clean, do_open + 1, do_open + 1 + ts), 0).is_some() {
            continue;
        }
        let cond_end = cond[1].unwrap();
        let tail = slice(source, cond_end, block_end - 1);
        let mut statement_end = block_end;
        if let Some(o) = otherwise_re.match_at(clean, block_end) {
            let else_open = o[1].unwrap() - 1;
            let else_close = match close(clean, else_open, '{', '}') {
                Some(e) if e != 0 => e,
                _ => continue,
            };
            let other = slice(clean, else_open + 1, else_close - 1);
            let other = sub(&re(r"\bbreak\s*;\s*$"), &[], rstrip(other), 0);
            if norm(&other) != norm(slice(clean, cond_end, block_end - 1)) {
                continue;
            }
            statement_end = else_close;
        } else if !norm(tail).is_empty() {
            continue;
        }
        // `I = 0;` earlier in the enclosing code, with no use of `I` between it and the guard
        let before = slice(clean, part.opening + 1, start);
        let init = re(&format!(r"\b{c}\s*=\s*0\s*;")).find_all(before).pop();
        let Some(init) = init else { continue };
        if re(&format!(r"\b{c}\b")).search(slice(before, init[1].unwrap(), before.len()), 0).is_some() {
            continue;
        }
        let init_start = part.opening + 1 + init[0].unwrap();
        let init_end = part.opening + 1 + init[1].unwrap();
        let ls = rfind_ch(source, '\n', 0, start).map_or(0, |p| p + 1);
        let n = source[ls..].iter().take_while(|&&ch| ch == ' ' || ch == '\t').count();
        let indent: Text = source[ls..ls + n].to_vec();
        let mut update = counter.clone();
        update.extend(cs("++"));
        if let Some(sec) = second {
            update.extend(cs(", "));
            update.extend_from_slice(sec);
            update.extend(cs(" += "));
            update.extend_from_slice(stride.as_ref().unwrap());
        }
        let mut lines: Vec<Text> = vec![];
        if let Some(sec) = second {
            let mut l = sec.to_vec();
            l.extend(cs(" = "));
            l.extend_from_slice(strip(grp(inside, &lp, 2).unwrap()));
            l.extend(cs(";\n"));
            l.extend_from_slice(&indent);
            lines.push(l);
        }
        let mut f = cs("for (");
        f.extend_from_slice(&counter);
        f.extend(cs(" = 0; "));
        f.extend_from_slice(&counter);
        f.extend(cs(" < "));
        f.extend_from_slice(&bound);
        f.extend(cs("; "));
        f.extend_from_slice(&update);
        f.extend(cs(")\n"));
        f.extend_from_slice(&indent);
        f.push('{');
        lines.push(f);
        let mut ind2 = indent.clone();
        ind2.extend(cs("  "));
        lines.push(reindent(loop_body, &ind2));
        let mut close_line = indent.clone();
        close_line.push('}');
        lines.push(close_line);
        let join = |ls_: &[Text]| -> Text {
            let mut o = vec![];
            for (i, l) in ls_.iter().enumerate() {
                if i > 0 {
                    o.push('\n');
                }
                o.extend_from_slice(l);
            }
            o
        };
        let mut text = if second.is_some() {
            let mut t = lines[0].clone();
            t.extend(join(&lines[1..]));
            t
        } else {
            join(&lines)
        };
        if !strip(tail).is_empty() {
            text.push('\n');
            text.extend(reindent(tail, &indent));
        }
        let mut edits: Vec<Edit> = vec![(start, statement_end, text)];
        let line_start = rfind_ch(source, '\n', 0, init_start).map_or(0, |p| p + 1);
        let line_end: isize = source[init_end.min(source.len())..].iter().position(|&ch| ch == '\n').map_or(-1, |p| (init_end + p) as isize);
        let after_end = if line_end < 0 { source.len().saturating_sub(1) } else { line_end as usize };
        if strip(&source[line_start..init_start]).is_empty() && strip(slice(source, init_end, after_end)).is_empty() {
            edits.push((line_start, (line_end + 1) as usize, vec![]));
        } else {
            edits.push((init_start, init_end, vec![]));
        }
        results.push((FAMILY.to_string(), edit(source, &edits)));
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_do_while_for.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
