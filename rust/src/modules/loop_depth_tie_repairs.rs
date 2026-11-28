//! loop_depth_tie_repairs.py: two loop-depth weight rewrites (a `do`/`while` as a goto loop; a parameter read in a one-statement `do { } while (0)` scope).
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{finditer, re};
use super::cs;
use std::collections::BTreeSet;

const GOTO_LOOP: &str = "do_while_goto_loop";
const PARAM_SCOPE: &str = "parameter_read_scope";
const LIMIT: usize = 12;
type Text = Vec<char>;

fn tx(t: &[char]) -> String {
    t.iter().collect()
}

/// `_python_close(text, opening)`: the index closing the bracket at `opening` (all of `({[` count), -1 if none.
fn close_at(text: &[char], opening: usize) -> isize {
    let mut depth = 0;
    for i in opening..text.len() {
        if "({[".contains(text[i]) {
            depth += 1;
        } else if ")}]".contains(text[i]) {
            depth -= 1;
            if depth == 0 {
                return i as isize;
            }
        }
    }
    -1
}

fn goto_loops(source: &[char], part: &View) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let mut out = vec![];
    let mut used: BTreeSet<String> = re(&format!(r"\b({IDENT})\s*:(?!:)")).find_all(clean).iter().map(|m| tx(&clean[m[2].unwrap()..m[3].unwrap()])).collect();
    let mut n = 0;
    let do_rx = re(r"\bdo\s*\{");
    let ws_while = re(r"\s*while\s*\(");
    let ws_semi = re(r"\s*;");
    let zero = re(r"\(*\s*0\s*\)*");
    let jump = re(r"\b(?:break|continue)\b");
    for hit in do_rx.find_all(&clean[..part.end.min(clean.len())]) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if hs < part.opening {
            continue;
        }
        let brace = he - 1;
        let end = close_at(clean, brace);
        let Some(tail) = (if end > 0 { ws_while.match_at(clean, end as usize + 1) } else { None }) else { continue };
        let paren = tail[1].unwrap() - 1;
        let stop = close_at(clean, paren);
        let semi = if stop > 0 { ws_semi.match_at(clean, stop as usize + 1) } else { None };
        let cond: Text = if stop > 0 { super::csource::strip(&clean[paren + 1..stop as usize]).to_vec() } else { vec![] };
        let Some(semi) = semi else { continue };
        let is_zero = zero.match_at(&cond, 0).map_or(false, |m| m[1] == Some(cond.len()));
        if cond.is_empty() || is_zero {
            continue;
        }
        let end = end as usize;
        let stop = stop as usize;
        if jump.search(&clean[brace + 1..end], 0).is_some() {
            continue;
        }
        while used.contains(&format!("loop_{n}")) {
            n += 1;
        }
        let label = format!("loop_{n}");
        used.insert(label.clone());
        let mut text = source[..hs].to_vec();
        text.extend(cs(&format!("{label}: {{")));
        text.extend_from_slice(&source[brace + 1..end]);
        text.extend(cs("} if ("));
        text.extend_from_slice(&source[paren + 1..stop]);
        text.extend(cs(&format!(") {{ goto {label}; }}")));
        text.extend_from_slice(&source[semi[1].unwrap()..]);
        out.push((cs(GOTO_LOOP), text));
    }
    out
}

fn params(clean: &[char], part: &View) -> Vec<(String, bool)> {
    let head = &clean[..part.opening];
    let Some(paren) = head.iter().rposition(|&c| c == ')') else { return vec![] };
    let mut start = head[..paren].iter().rposition(|&c| c == '(').unwrap_or(0);
    let mut depth = 0;
    for i in (0..=paren).rev() {
        if head[i] == ')' {
            depth += 1;
        } else if head[i] == '(' {
            depth -= 1;
            if depth == 0 {
                start = i;
                break;
            }
        }
    }
    let ident = re(IDENT);
    let float = re(r"\b(?:f32|f64|float|double)\b");
    let mut names = vec![];
    for piece in head[(start + 1).min(paren)..paren].split(|&c| c == ',') {
        let found = ident.find_all(piece);
        if let Some(l) = found.last() {
            let w = tx(&piece[l[0].unwrap()..l[1].unwrap()]);
            if w != "void" {
                names.push((w, float.search(piece, 0).is_some() && !piece.contains(&'*')));
            }
        }
    }
    names
}

fn param_scopes(source: &[char], part: &View, floats_only: bool) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let mut typed = params(clean, part);
    let all: Vec<String> = typed.iter().map(|(p, _)| p.clone()).collect();
    if floats_only {
        typed = typed.into_iter().rev().filter(|(_, f)| *f).collect();
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let statement = re(&format!(r"(?<=[;{{}}])(\s*)({IDENT}\s*=[^;{{}}]*;)(\s*if\s*\()?"));
    let else_rx = re(r"\s*else\b");
    let arm_rx = re(r"\s*\{");
    for (param, _) in &typed {
        let others: Vec<&String> = all.iter().filter(|p| *p != param).collect();
        let pw = re(&format!(r"\b{}\b", tx(&super::escape(&cs(param)))));
        let lead = re(&format!(r"\s*{}\b", tx(&super::escape(&cs(param)))));
        let mut hits = vec![];
        for m in finditer(&statement, clean, part.opening, part.end) {
            let s2 = &clean[m[4].unwrap()..m[5].unwrap()];
            let eq = s2.iter().position(|&c| c == '=').unwrap();
            if pw.search(&s2[eq + 1..], 0).is_some()
                && !others.iter().any(|o| re(&format!(r"\b{}\b", tx(&super::escape(&cs(o))))).search(s2, 0).is_some())
                && lead.match_at(s2, 0).is_none()
            {
                hits.push(m);
            }
        }
        let mut chosen: Vec<&Vec<Option<usize>>> = hits.iter().take(2).collect();
        chosen.extend(hits[hits.len().saturating_sub(2)..].iter());
        for m in chosen {
            let lo = m[4].unwrap();
            let mut hi = m[5].unwrap();
            if m[6].is_some() {
                let paren = (hi..clean.len()).find(|&i| clean[i] == '(').unwrap();
                let stop = close_at(clean, paren);
                let arm = if stop > 0 { arm_rx.match_at(clean, stop as usize + 1) } else { None };
                if let Some(arm) = arm {
                    let c = close_at(clean, arm[1].unwrap() - 1);
                    if c > 0 && else_rx.match_at(clean, c as usize + 1).is_none() {
                        hi = c as usize + 1;
                    }
                }
            }
            let mut text = source[..lo].to_vec();
            text.extend(cs("do { "));
            text.extend_from_slice(&source[lo..hi]);
            text.extend(cs(" } while (0);"));
            text.extend_from_slice(&source[hi..]);
            if out.iter().all(|(_, t)| *t != text) {
                out.push((cs(PARAM_SCOPE), text));
            }
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let loops = goto_loops(source, &part);
    let mut out: Vec<(Text, Text)> = loops.iter().cloned().chain(param_scopes(source, &part, false)).collect();
    out.truncate(LIMIT * 2);
    for (_, l) in loops.iter().take(4) {
        if let Some(inner) = view(l, name) {
            out.extend(param_scopes(l, &inner, true).into_iter().take(4));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_depth_tie_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
