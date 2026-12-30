//! call_pointer_dead_temp.py: an indirect call's function pointer loaded into an integer temp that is dead by then.
//! Unlike the Python, a call is a whole declared name: its alternation was not grouped, so a longer name that began with a
//! pointer's (`runHead` beside `run`) raised a KeyError and lost the function every child of this family.
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, slice, slice_from};
use super::reassigned_local_inline::pmatch;
use super::wave10_p_util::*;
use super::wave3_m_util::strip;
use super::escape;

const FAMILY: &str = "call_pointer_dead_temp";
const LIMIT: usize = 8;
const INTEGER: &str = r"(?:unsigned\s+|signed\s+)?(?:u8|s8|u16|s16|u32|s32|int|long|short|char)";

/// `_pointers(text)`: function-pointer globals, name -> (return type, parameter list), first seen first.
fn pointers(text: &[char]) -> Vec<(Text, (Text, Text))> {
    let r = rxf(r"(?:^|[;}\n])\s*(?:extern\s+|static\s+)?((?:const\s+)?@ID@(?:\s*\*)*)\s*\(\s*\*\s*(@ID@)\s*\)\s*\(([^()]*)\)\s*;", 0);
    let mut found: Vec<(Text, (Text, Text))> = vec![];
    for c in r.find_all(text) {
        let g = |k: usize| text[c[2 * k].unwrap()..c[2 * k + 1].unwrap()].to_vec();
        let name = g(2);
        if !found.iter().any(|(n, _)| *n == name) {
            found.push((name, (strip(&g(1)).to_vec(), strip(&g(3)).to_vec())));
        }
    }
    found
}

/// `_python_block_of(clean, at, opening, end)`: the innermost `{` before `at` whose block contains it.
fn block_of(clean: &[char], at: usize, opening: usize) -> usize {
    let mut depth = 0;
    let mut i = at as isize - 1;
    while i > opening as isize {
        match clean[i as usize] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 {
                    return i as usize;
                }
                depth -= 1;
            }
            _ => {}
        }
        i -= 1;
    }
    opening
}

/// `_statement_ends(clean, start, stop)`.
fn statement_ends(clean: &[char], start: usize, stop: usize) -> Vec<usize> {
    let tail = rxf(r"\s*(?:else\b|while\b|;)", 0);
    let (mut ends, mut depth, mut paren) = (vec![], 0i64, 0i64);
    for i in start..stop.min(clean.len()) {
        match clean[i] {
            '(' => paren += 1,
            ')' => paren -= 1,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 && paren == 0 && tail.match_at(slice(clean, i + 1, stop), 0).is_none() {
                    ends.push(i + 1);
                }
            }
            ';' if depth == 0 && paren == 0 => ends.push(i + 1),
            _ => {}
        }
    }
    ends
}

fn rfind(t: &[char], ch: char, lo: usize, hi: usize) -> isize {
    if hi <= lo {
        return -1;
    }
    t[lo..hi.min(t.len())].iter().rposition(|&c| c == ch).map_or(-1, |i| (i + lo) as isize)
}

/// `variants(source, name, header='')`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return Some(vec![]) };
    let Some(opening) = clean[start..end.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + start) else { return Some(vec![]) };
    let ptext: Text = [&blank(header)[..], &['\n'][..], slice(&clean, 0, start)].concat();
    let pointers = pointers(&ptext);
    if pointers.is_empty() {
        return Some(vec![]);
    }
    let body = slice(&clean, opening, end);
    let mut declared: Vec<(Text, usize)> = vec![];
    let dr = rxf(&format!(r"(?<![\w*])(?:const\s+)?{INTEGER}\s+(?!\*)(@ID@)\s*[;=,]"), 0);
    for h in finditer(&dr, &clean, opening, end) {
        let n = clean[h[2].unwrap()..h[3].unwrap()].to_vec();
        if !declared.iter().any(|(k, _)| *k == n) {
            declared.push((n, h[0].unwrap()));
        }
    }
    let vol = rxf(r"volatile[^;]*?\b(@ID@)\s*[;=,\[]", 0);
    for h in vol.find_all(body) {
        let n = &body[h[2].unwrap()..h[3].unwrap()];
        declared.retain(|(k, _)| &k[..] != n);
    }
    let declaration = rxf(&format!(r"\s*(?:const\s+)?{INTEGER}\s+[\w\s,=*]*$"), 0);
    let alternatives: Vec<String> = pointers.iter().map(|(n, _)| st(&escape(n))).collect();
    let call_rx = rxf(&format!(r"(?<![\w.>&])(?:{})\s*\(", alternatives.join("|")), 0);
    let ident = rxf("@ID@", 0);
    let eq_rx = rxf(r"\s*=(?!=)", 0);
    let mut result: Vec<Text> = vec![];
    let region = slice(&clean, opening, end);
    for call in call_rx.find_all(region) {
        let at = opening + call[0].unwrap();
        let callee_end = ident.match_at(&clean, at).unwrap()[1].unwrap();
        let callee = clean[at..callee_end].to_vec();
        if eq_rx.match_at(&clean, callee_end).is_some() {
            continue;
        }
        let Some((_, (ret, params))) = pointers.iter().find(|(n, _)| *n == callee) else { continue };
        let block = block_of(&clean, at, opening);
        let stop = rfind(&clean, ';', block, at);
        let head = (stop.max(rfind(&clean, '{', block, at)).max(rfind(&clean, '}', block, at)) + 1) as usize;
        let call_end: isize = clean[at..].iter().position(|&c| c == ';').map_or(-1, |p| (p + at) as isize);
        let ends: Vec<usize> = statement_ends(&clean, block + 1, head).into_iter().filter(|&e| e <= head).collect();
        let mut vars: Vec<&(Text, usize)> = declared.iter().collect();
        vars.sort_by(|a, b| a.0.cmp(&b.0));
        for (var, at_decl) in vars {
            let scope = block_of(&clean, *at_decl, opening);
            if pmatch(&clean, scope) < at as isize {
                continue;
            }
            let ev = st(&escape(var));
            let mention = rxf(&format!(r"(?<![\w.>]){ev}\b"), 0);
            let upto = (call_end + 1) as usize;
            if mention.search(&clean[..upto.min(clean.len())], head).is_some() {
                continue;
            }
            if let Some(later) = mention.search(&clean[..end.min(clean.len())], upto) {
                if eq_rx.match_at(&clean, later[1].unwrap()).is_none() {
                    continue;
                }
            }
            let Some(last) = finditer(&mention, &clean, block + 1, head).pop() else { continue };
            let (ls, le) = (last[0].unwrap(), last[1].unwrap());
            let Some(&insert) = ends.iter().find(|&&e| e > le) else { continue };
            let begin = ends.iter().copied().filter(|&e| e <= ls).chain([block + 1]).max().unwrap();
            if declaration.match_at(slice(&clean, begin, ls), 0).is_some() {
                continue;
            }
            if mention.search(&clean[..head.min(clean.len())], insert).is_some() {
                continue;
            }
            let cast = if rxf(&format!(r"\bu32\s+(?:[^;]*,\s*)?{}\b", st(&escape(var))), 0).search(body, 0).is_some() { "u32" } else { "s32" };
            let typed = format!("(({} (*)({})) {})", st(ret), st(params), st(var));
            let text: Text = [
                slice(source, 0, insert),
                &tx(&format!(" {} = ({}) {};", st(var), cast, st(&callee)))[..],
                slice(source, insert, at),
                &tx(&typed)[..],
                slice_from(source, at + callee.len()),
            ]
            .concat();
            if text != source && !result.contains(&text) {
                result.push(text);
            }
        }
    }
    Some(result.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_pointer_dead_temp.variants" => match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => Some("ni".into()),
            Some(r) => Some(list(&r, |(f, x)| tuple(&[s(&super::cs(f)), s(x)]))),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_only_begins_like_a_pointer_is_not_its_call() {
        let source = "extern s32 (*gRun)(s32);\nextern s32 (*gStop)(s32);\nvoid f(void) {\n    s32 kind;\n    kind = 1;\n    gUse(kind);\n    gRunHead(2);\n    gStopAll();\n    gRun(3);\n}\n";
        let out = variants(&tx(source), &tx("f"), &tx("")).expect("an answer");
        assert_eq!(out.len(), 1);
        let child = st(&out[0].1);
        assert!(child.contains("kind = (s32) gRun;"), "{child}");
        assert!(child.contains("gRunHead(2);") && child.contains("gStopAll();"), "{child}");
    }
}
