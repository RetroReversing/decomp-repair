//! guarded_goto_loop.py: a backward `goto` loop whose test sits inside a guard, written as the `do { } while` it came from.
//! Public Python-named function: `variants(source, name)`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span, Edit};
use super::escape;
use crate::scan::py_isalnum;

type Text = Vec<char>;
const FAMILY: &str = "guarded_goto_loop";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn esc(name: &[char]) -> String {
    escape(name).iter().collect()
}

fn is_word(c: char) -> bool {
    c == '_' || py_isalnum(c)
}

/// `_enclosed(text, at)`: position `at` sits inside a `switch`, `for`, `while` or `do` block opened within `text`.
pub fn enclosed(text: &[char], at: usize) -> bool {
    let mut depth = 0i64;
    let mut pos = at;
    let tail = re(r"\b(?:switch|for|while)\s*$");
    while pos > 0 {
        pos -= 1;
        let c = text[pos];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            if depth != 0 {
                depth -= 1;
                continue;
            }
            let head = super::pattern_repairs::rstrip(&text[..pos]);
            if head.ends_with(&['d', 'o']) {
                // head[-3:-2] is the character before "do" (empty when the head is just "do")
                let before_do = if head.len() >= 3 { Some(head[head.len() - 3]) } else { None };
                if !before_do.map_or(false, is_word) {
                    return true;
                }
            }
            if head.last() == Some(&')') {
                let mut depth_p = 0i64;
                for back in (0..head.len()).rev() {
                    depth_p += (head[back] == ')') as i64 - (head[back] == '(') as i64;
                    if depth_p == 0 {
                        if tail.search(&head[..back], 0).is_some() {
                            return true;
                        }
                        break;
                    }
                }
            }
        }
    }
    false
}

/// `_controlled(text)`: every `break` belongs to a construct inside `text` and there is no `continue`.
pub fn controlled(text: &[char]) -> bool {
    if re(r"\bcontinue\b").search(text, 0).is_some() {
        return false;
    }
    finditer(&re(r"\bbreak\b"), text, 0, text.len()).iter().all(|h| enclosed(text, h[0].unwrap()))
}

/// `_inner(clean, start, stop, label)`: (if start, condition span, statement end) of `if (B) [{] goto L; [}]` ending before `stop`.
fn inner(clean: &[char], start: usize, stop: usize, label: &[char]) -> Option<(usize, (usize, usize), usize)> {
    let region = slice(clean, start, stop);
    let tail_re = re(&format!(r"\s*(\{{\s*)?goto\s+{}\s*;\s*(\}})?", esc(label)));
    for hit in finditer(&re(r"\bif\s*\("), region, 0, region.len()) {
        let at = start + hit[0].unwrap();
        let paren = start + hit[1].unwrap() - 1;
        let after = match close(clean, paren, '(', ')') {
            Some(a) if a != 0 => a,
            _ => continue,
        };
        let part = slice(clean, after, stop);
        let Some(tail) = tail_re.match_at(part, 0) else { continue };
        if tail[2].is_some() != tail[4].is_some() || !strip(slice_from(part, tail[1].unwrap())).is_empty() {
            continue;
        }
        return Some((at, (paren + 1, after - 1), after + tail[1].unwrap()));
    }
    None
}

#[derive(Clone)]
struct Guard {
    start: usize,
    condition: (usize, usize),
    opening: usize,
    closing: usize,
}

#[derive(Clone)]
struct Loop {
    label: (usize, usize),
    name: Text,
    body: (usize, usize),
    guard: Option<Guard>,
    middle: Option<(usize, usize)>,
    condition: (usize, usize),
    end: usize,
}

fn loops(part: &View) -> Vec<Loop> {
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let mut found = vec![];
    for label in finditer(&re_m(&format!(r"^[ \t]*({IDENT})\s*:(?!:)")), region, 0, region.len()) {
        let name = group(region, &label, 1).to_vec();
        if name == chars("default") {
            continue;
        }
        let label_start = part.opening + label[0].unwrap();
        let label_end = part.opening + label[1].unwrap();
        let gotos = finditer(&re(&format!(r"\bgoto\s+{}\s*;", esc(&name))), region, 0, region.len());
        if gotos.len() != 1 || part.opening + gotos[0][0].unwrap() < label_end {
            continue;
        }
        let goto = part.opening + gotos[0][0].unwrap();
        let mut depth = 0i64;
        let mut block = None;
        let mut pos = label_start as isize - 1;
        while pos >= part.opening as isize {
            let p = pos as usize;
            if clean[p] == '}' {
                depth += 1;
            } else if clean[p] == '{' {
                if depth == 0 {
                    block = Some(p);
                    break;
                }
                depth -= 1;
            }
            pos -= 1;
        }
        let block_end = block.and_then(|b| close(clean, b, '{', '}'));
        let block_end = match block_end {
            Some(e) if e != 0 && goto <= e => e,
            _ => continue,
        };
        let mut guard: Option<Guard> = None;
        let mut depth = 0i64;
        let mut statement_end = None;
        let mut pos = label_end;
        let if_re = re(r"if\s*\(");
        let simple_re = re(&format!(r"\s*goto\s+{}\s*;", esc(&name)));
        let brace_re = re(r"\s*\{");
        while pos + 1 < block_end {
            let c = clean[pos];
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
            } else if depth == 0 && clean[pos..].starts_with(&['i', 'f']) && !is_word(clean[pos - 1]) && if_re.match_at(clean, pos).is_some() {
                let paren = pos + clean[pos..].iter().position(|&x| x == '(').unwrap();
                let after = close(clean, paren, '(', ')').filter(|&a| a != 0);
                let brace = after.and_then(|a| brace_re.match_at(clean, a));
                if let (Some(a), Some(b)) = (after, brace) {
                    let opening = b[1].unwrap() - 1;
                    let _ = a;
                    if let Some(closing) = close(clean, opening, '{', '}') {
                        if closing != 0 && opening < goto && goto < closing {
                            guard = Some(Guard { start: pos, condition: (paren + 1, a - 1), opening, closing });
                            statement_end = Some(closing);
                            break;
                        }
                    }
                }
                if let Some(a) = after {
                    if goto > a {
                        if let Some(sm) = simple_re.match_at(clean, a) {
                            if sm[1].unwrap() > goto {
                                statement_end = Some(sm[1].unwrap());
                                guard = None;
                                break;
                            }
                        }
                    }
                }
            }
            pos += 1;
        }
        let Some(statement_end) = statement_end else { continue };
        if re(r"^\s*else\b").search(slice_from(clean, statement_end), 0).is_some() {
            continue;
        }
        let (body, middle, condition);
        if let Some(g) = &guard {
            let Some(i) = inner(clean, g.opening + 1, g.closing - 1, &name) else { continue };
            body = (label_end, g.start);
            middle = Some((g.opening + 1, i.0));
            condition = i.1;
            if !controlled(slice(clean, g.opening + 1, i.0)) {
                continue;
            }
        } else {
            let Some(i) = inner(clean, label_end, statement_end, &name) else { continue };
            body = (label_end, i.0);
            middle = None;
            condition = i.1;
        }
        if !controlled(slice(clean, body.0, body.1)) {
            continue;
        }
        found.push(Loop { label: (label_start, label_end), name, body, guard, middle, condition, end: statement_end });
    }
    found
}

/// A literal stage: (start, end, local, value, start of its declaration relative to `opening`).
type Stage = (usize, usize, Text, Text, Option<usize>);

fn literal_stages(part: &View, lp: &Loop) -> Vec<Stage> {
    let clean = &part.clean;
    let before = slice(clean, part.opening + 1, lp.label.0);
    let hits = finditer(&re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*(-?\s*{NUMBER})\s*;[ \t]*\n?")), before, 0, before.len());
    let mut stages: Vec<(Vec<Option<usize>>, Text, Text)> = vec![];
    for hit in hits.iter().rev() {
        let end = hit[1].unwrap();
        if !strip(slice_from(before, end)).is_empty() {
            if let Some(last) = stages.last() {
                if !strip(slice(before, end, last.0[0].unwrap())).is_empty() {
                    break;
                }
            } else {
                break;
            }
        }
        let value: Text = group(before, hit, 2).iter().filter(|&&c| !crate::scan::py_isspace(c)).cloned().collect();
        stages.push((hit.clone(), group(before, hit, 1).to_vec(), value));
    }
    let region = slice(clean, part.opening, part.end);
    let inside = slice(clean, lp.label.1, lp.end);
    let mut found = vec![];
    for (hit, name, value) in stages {
        let n = esc(&name);
        let uses = finditer(&re(&format!(r"\b{n}\b")), region, 0, region.len()).len();
        let declared = re(&format!(r"\b\w+[\s*]+{n}\s*;")).search(region, 0);
        let inside_uses = finditer(&re(&format!(r"\b{n}\b")), inside, 0, inside.len()).len();
        if inside_uses == 0 || uses != inside_uses + 1 + declared.is_some() as usize {
            continue;
        }
        let assigned = re(&format!(
            r"\b{n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)|(?&)\s*{n}\b"
        ));
        if assigned.search(inside, 0).is_some() {
            continue;
        }
        found.push((part.opening + 1 + hit[0].unwrap(), part.opening + 1 + hit[1].unwrap(), name, value, declared.map(|d| d[0].unwrap())));
    }
    found
}

fn rewrite(source: &[char], part: &View, lp: &Loop) -> Text {
    let clean = &part.clean;
    let mut edits: Vec<Edit> = vec![(lp.label.0, lp.label.1, chars("do {"))];
    let condition = strip(slice(clean, lp.condition.0, lp.condition.1)).to_vec();
    let tail = chars(&format!("}} while ({});", condition.iter().collect::<String>()));
    if let Some(g) = &lp.guard {
        let gc = strip(slice(clean, g.condition.0, g.condition.1)).to_vec();
        // `re.fullmatch(r'!\s*(\(.*\))', test, re.S)`
        let mut negated: Option<&[char]> = None;
        if gc.first() == Some(&'!') {
            let mut k = 1;
            while k < gc.len() && crate::scan::py_isspace(gc[k]) {
                k += 1;
            }
            if k + 1 < gc.len() && gc[k] == '(' && gc[gc.len() - 1] == ')' {
                negated = Some(&gc[k..]);
            }
        }
        let test: Text = match negated {
            Some(n) if close(n, 0, '(', ')') == Some(n.len()) => strip(&n[1..n.len() - 1]).to_vec(),
            _ => chars(&format!("!({})", gc.iter().collect::<String>())),
        };
        edits.push((g.start, g.opening + 1, chars(&format!("if ({})\n      break;\n", test.iter().collect::<String>()))));
        edits.push((lp.middle.unwrap().1, lp.end, tail));
    } else {
        edits.push((lp.body.1, lp.end, tail));
    }
    edit(source, &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut results = vec![];
    for lp in loops(&part) {
        results.push((FAMILY.to_string(), rewrite(source, &part, &lp)));
        let stages = literal_stages(&part, &lp);
        if stages.is_empty() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        let label_region = slice(&part.clean, lp.label.1, lp.end);
        for (start, stop, local, value, declared) in &stages {
            edits.push((*start, *stop, vec![]));
            for u in finditer(&re(&format!(r"\b{}\b", esc(local))), label_region, 0, label_region.len()) {
                let at = lp.label.1 + u[0].unwrap();
                let rep = if value.first() == Some(&'-') { chars(&format!("({})", value.iter().collect::<String>())) } else { value.clone() };
                edits.push((at, at + local.len(), rep));
            }
            if let Some(d) = declared {
                let at = part.opening + d;
                let m = re(r"[^;]*;").match_at(source, at).unwrap();
                edits.push((at, m[1].unwrap(), vec![]));
            }
        }
        let staged = edit(source, &edits);
        if let Some(again) = view(&staged, name) {
            for other in loops(&again) {
                if other.name == lp.name {
                    results.push((FAMILY.to_string(), rewrite(&staged, &again, &other)));
                }
            }
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_goto_loop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
