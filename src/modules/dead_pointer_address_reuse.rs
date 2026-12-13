//! dead_pointer_address_reuse.py: a dead pointer local reused for the address a later loop walks, with the one-shot scope
//! moved to match. Complete for every argument (`header` is accepted and unused, as in the Python).
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, slice_from, Edit};
use super::wave3_m_util::{grp, span, strip, sub};

const REUSE: &str = "dead_pointer_address_reuse";
const SHIFT: &str = "dead_pointer_reuse_fence_shift";
const LIMIT: usize = 4;

type Text = Vec<char>;

fn t(x: &[char]) -> String {
    String::from_iter(x)
}

fn loops(clean: &[char], floor: usize, end: usize) -> Vec<(usize, usize, usize)> {
    let mut found = vec![];
    for m in finditer(&re(r"\b(?:do|for|while)\b"), clean, floor, end) {
        let (s, e) = span(&m, 0);
        let word = &clean[s..e];
        let mut at = e;
        if word != ['d', 'o'] {
            let Some(paren) = (at..clean.len()).find(|&i| clean[i] == '(') else { continue };
            if !strip(&clean[at..paren]).is_empty() {
                continue;
            }
            let Some(c) = close_paren(clean, paren) else { continue };
            at = c;
            if word == ['w', 'h', 'i', 'l', 'e'] && re(r"\s*;").match_at(slice_from(clean, at), 0).is_some() {
                continue;
            }
        }
        let Some(brace) = re(r"\s*\{").match_at(slice_from(clean, at), 0) else { continue };
        let open_at = at + brace[1].unwrap() - 1;
        if let Some(body_end) = close(clean, open_at, '{', '}') {
            found.push((s, open_at, body_end));
        }
    }
    found
}

fn enclosing(clean: &[char], at: usize, floor: usize) -> Option<(usize, usize)> {
    let mut depth = 0;
    let mut pos = at as isize - 1;
    while pos >= floor as isize {
        match clean[pos as usize] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    let end = close(clean, pos as usize, '{', '}');
                    return end.filter(|&e| e > at).map(|e| (pos as usize, e));
                }
                depth -= 1;
            }
            _ => {}
        }
        pos -= 1;
    }
    None
}

fn outer_fence(clean: &[char], opening: usize, end: usize) -> Option<(usize, usize, usize, usize)> {
    let region = slice(clean, opening, end);
    let tail = re(r"(\})\s*while\s*\(\s*0\s*\)\s*;(\s*\}\s*)$").search(region, 0)?;
    let while_start = opening + tail[2].unwrap();
    let (mut start, mut depth) = (None, 0);
    let mut pos = while_start;
    while pos > opening {
        match clean[pos] {
            '}' => depth += 1,
            '{' => {
                depth -= 1;
                if depth == 0 {
                    start = Some(pos);
                    break;
                }
            }
            _ => {}
        }
        pos -= 1;
    }
    let start = start?;
    let inner = slice(clean, opening + 1, start);
    let head = re(r"\bdo\s*$").search(inner, 0)?;
    if inner[..head[0].unwrap()].contains(&'(') {
        return None;
    }
    Some((opening + 1 + head[0].unwrap(), start + 1, while_start, opening + tail[4].unwrap()))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let ls = loops(clean, part.opening, part.end);
    let fence = outer_fence(clean, part.opening, part.end);
    let mut out: Vec<(String, Text)> = vec![];
    let pointer_re = re(&format!(r"(\b[A-Za-z_][\w\s]*?)\s*\*\s*({IDENT})\s*=\s*&\s*({IDENT})\s*;"));
    for m in finditer(&pointer_re, clean, part.opening, part.end) {
        let (ty, pointer, own) = (grp(clean, &m, 1).unwrap(), grp(clean, &m, 2).unwrap(), grp(clean, &m, 3).unwrap());
        let mend = m[1].unwrap();
        let rest = slice(clean, mend, part.end);
        let uses: Vec<usize> = finditer(&re(&format!(r"\b{}\b", t(pointer))), rest, 0, rest.len()).iter().map(|u| u[0].unwrap()).collect();
        for &(start, open_at, body_end) in &ls {
            if start < mend || uses.iter().any(|u| mend + u >= start) {
                continue;
            }
            let body = slice(clean, open_at, body_end);
            let mut symbols: Vec<Text> = vec![];
            let sym_re = re(&format!(r"(?&)\s*({IDENT})\b(?!\s*[\[.])(?!\s*->)"));
            for h in finditer(&sym_re, body, 0, body.len()) {
                let sy = grp(body, &h, 1).unwrap().to_vec();
                if !symbols.contains(&sy) {
                    symbols.push(sy);
                }
            }
            for symbol in symbols {
                if symbol == own || symbol == pointer {
                    continue;
                }
                let pat = re(&format!(r"(?&)\s*{}\b", t(&symbol)));
                let inner = sub(&pat, pointer, slice(source, open_at, body_end), 0);
                let mut assign: Text = pointer.to_vec();
                assign.extend(cs(" = ("));
                assign.extend_from_slice(strip(ty));
                assign.extend(cs(" *) &"));
                assign.extend_from_slice(&symbol);
                assign.extend(cs(";\n  "));
                let base: Vec<Edit> = vec![(open_at, body_end, inner.clone()), (start, start, assign.clone())];
                out.push((REUSE.to_string(), edit(source, &base)));
                let block = enclosing(clean, start, part.opening);
                if let (Some(f), Some(b)) = (fence, block) {
                    if b.0 > f.1 && b.1 <= f.2 {
                        let mut a2 = assign.clone();
                        a2.extend(cs("do {\n  "));
                        let shifted: Vec<Edit> = vec![
                            (open_at, body_end, inner),
                            (start, start, a2),
                            (f.0, f.1, cs("{")),
                            (f.2, f.3, cs("}")),
                            (b.1 - 1, b.1 - 1, cs("} while (0);\n")),
                        ];
                        out.push((SHIFT.to_string(), edit(source, &shifted)));
                    }
                }
            }
        }
    }
    let (mut seen, mut result): (Vec<Text>, Vec<(String, Text)>) = (vec![], vec![]);
    for (family, text) in out.into_iter().take(2 * LIMIT) {
        if text != source && !seen.contains(&text) {
            seen.push(text.clone());
            result.push((family, text));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_pointer_address_reuse.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}
