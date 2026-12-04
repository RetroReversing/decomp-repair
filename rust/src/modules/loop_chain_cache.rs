//! loop_chain_cache.py: a pointer chain read in a loop's guard, body and test, kept in one local and read again at the loop's
//! end. Complete.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::run_weight_scope::match_close;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
pub const FAMILY: &str = "loop_chain_cache";
pub const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

fn contains(hay: &[char], needle: &[char]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

/// `_loops(clean, start, end)`: [(do_start, body_open, body_close, cond_open, cond_close, loop_end)] of every do-while.
pub fn loops(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, usize, usize, usize, usize)> {
    let mut found = vec![];
    let while_re = re(r"\s*while\s*\(");
    let semi = re(r"\s*;");
    for hit in finditer(&re(r"\bdo\s*\{"), clean, start, end) {
        let body_open = hit[1].unwrap() - 1;
        let body_close = match_close(clean, body_open, '{', '}');
        let Some(lp) = (if body_close > 0 { while_re.match_at(clean, body_close as usize) } else { None }) else { continue };
        let cond_open = lp[1].unwrap() - 1;
        let cond_close = match_close(clean, cond_open, '(', ')');
        let tail = if cond_close > 0 { semi.match_at(clean, cond_close as usize) } else { None };
        if let Some(t) = tail {
            found.push((hit[0].unwrap(), body_open, body_close as usize, cond_open, cond_close as usize, t[1].unwrap()));
        }
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut result = vec![];
    let Some(part) = view(source, name) else { return result };
    let clean = &part.clean;
    if re_m(r"\b(?:asm|__asm__|volatile|setjmp|longjmp)\b|^\s*#").search(slice(clean, 0, part.end), 0).is_some() {
        return result;
    }
    let chain_re = re(&format!(
        r"\*\(\((?P<type>(?:unsigned\s+)?{IDENT}(?:\s*\*)*)\s*\*\*\)\s*\(\(\(char\s*\*\)\s*(?P<ptr>{IDENT})\)\s*\+\s*(?P<offset>0x[0-9A-Fa-f]+|\d+)\)\)"
    ));
    let guard_re = re(r"\bif\s*\(");
    let block_re = re(r"\s*\{");
    for (do_start, body_open, body_close, cond_open, cond_close, loop_end) in loops(clean, part.opening + 1, part.end) {
        let condition = slice(clean, cond_open, cond_close);
        let body = slice(clean, body_open, body_close);
        let mut chains: Vec<Vec<Option<usize>>> = vec![];
        for m in finditer(&chain_re, condition, 0, condition.len()) {
            let t = group(condition, &m, 0);
            if !chains.iter().any(|c| group(condition, c, 0) == t) {
                chains.push(m);
            }
        }
        for m in &chains {
            let text = group(condition, m, 0).to_vec();
            let ptr = group(condition, m, 2).to_vec();
            let offset = group(condition, m, 3).to_vec();
            let typ = group(condition, m, 1).to_vec();
            let assign = re(&format!(
                r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)",
                escape(&ptr).iter().collect::<String>()
            ));
            if !contains(body, &text) || assign.search(slice(clean, body_open, cond_close), 0).is_some() {
                continue;
            }
            let (mut at, mut guard_end): (usize, Option<usize>) = (do_start, None);
            let mut last_guard_end = 0;
            for guard in finditer(&guard_re, clean, part.opening + 1, do_start) {
                let g_end = guard[1].unwrap();
                last_guard_end = g_end;
                let test_close = match_close(clean, g_end - 1, '(', ')');
                let block = if test_close > 0 { block_re.match_at(clean, test_close as usize) } else { None };
                if let Some(b) = block {
                    if contains(slice(clean, g_end, test_close as usize), &text) {
                        let block_close = match_close(clean, b[1].unwrap() - 1, '{', '}');
                        if block_close >= loop_end as isize {
                            at = guard[0].unwrap();
                            guard_end = Some(test_close as usize);
                        }
                    }
                }
            }
            let mut local = cs("__repair_chain_");
            let tail: Text = ptr.iter().chain(['_'].iter()).chain(offset.iter()).copied().collect();
            for c in tail {
                local.push(if re(r"\W").match_at(&[c], 0).is_some() { '_' } else { c });
            }
            let local_s: String = local.iter().collect();
            if re(&format!(r"\b{local_s}\b")).search(source, 0).is_some() {
                continue;
            }
            let kind: Text = {
                let mut words: Vec<&[char]> = vec![];
                for w in typ.split(|&c| py_isspace(c)) {
                    if !w.is_empty() {
                        words.push(w);
                    }
                }
                words.join(&' ')
            };
            let mut changes: Vec<Edit> = vec![];
            let mut decl = cs("\n  ");
            decl.extend(&kind);
            decl.extend(cs(" *"));
            decl.extend(&local);
            decl.push(';');
            changes.push((part.opening + 1, part.opening + 1, decl));
            let before = &clean[..at];
            let line_start = before.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let mut assign_text = local.clone();
            assign_text.extend(cs(" = "));
            assign_text.extend(&text);
            assign_text.extend(cs(";\n"));
            assign_text.extend_from_slice(&before[line_start..]);
            changes.push((at, at, assign_text));
            let mut spans = vec![(body_open, body_close), (cond_open, cond_close)];
            if let Some(ge) = guard_end {
                spans.push((last_guard_end, ge));
            }
            for (lo, hi) in spans {
                let piece = slice(clean, lo, hi);
                let mut i = 0;
                while i + text.len() <= piece.len() {
                    if piece[i..i + text.len()] == text[..] {
                        changes.push((lo + i, lo + i + text.len(), local.clone()));
                        i += text.len();
                    } else {
                        i += 1;
                    }
                }
            }
            let mut last = local.clone();
            last.extend(cs(" = "));
            last.extend(&text);
            last.extend(cs(";\n"));
            changes.push((body_close - 1, body_close - 1, last));
            result.push((cs(FAMILY), edit(source, &changes)));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if a.len() != 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "loop_chain_cache.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => Some("ni".into()),
    }
}
