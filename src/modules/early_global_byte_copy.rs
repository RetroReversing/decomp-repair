//! early_global_byte_copy.py: a byte global tested by an `if` and passed to the call inside it, read once earlier. Complete.
use super::integer_repair_support::{edit, view, IDENT};
use super::line_scan::{block_end, lines, Line};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, sub};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "early_global_byte_copy";
const LIMIT: usize = 8;
const BACK: usize = 12;

fn strip_is(t: &[char], s: &str) -> bool {
    let a = t.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
    let b = t.len() - t[a..].iter().rev().take_while(|&&c| crate::scan::py_isspace(c)).count();
    t[a..b.max(a)] == cs(s)[..]
}

fn strip_empty(t: &[char]) -> bool {
    t.iter().all(|&c| crate::scan::py_isspace(c))
}

fn depth_path(body: &[Line], index: usize) -> Vec<usize> {
    let mut stack = vec![];
    for k in 0..index {
        let t = &body[k].text;
        for _ in 0..t.iter().filter(|&&c| c == '{').count() {
            stack.push(k);
        }
        for _ in 0..t.iter().filter(|&&c| c == '}').count() {
            stack.pop();
        }
    }
    stack
}

fn unconditional(body: &[Line], opener: usize) -> bool {
    if !strip_is(&body[opener].text, "{") {
        return re(r"^\s*(?:if|else|for|while|switch)\b").match_at(&body[opener].text, 0).is_none();
    }
    let mut k = opener as isize - 1;
    while k >= 0 && strip_empty(&body[k as usize].text) {
        k -= 1;
    }
    if k < 0 {
        return true;
    }
    let t = &body[k as usize].text;
    re(r"^\s*(?:if|else|for|while|switch|case|default)\b").match_at(t, 0).is_none() || re(r"^\s*do\b").match_at(t, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile|goto)\b").search(part.body(), 0).is_some() || super::pattern_repairs::contains(&part.clean, "__repair_early_") {
        return vec![];
    }
    let start = [';', '}'].iter().map(|&ch| part.clean[..part.opening].iter().rposition(|&c| c == ch).map_or(-1, |p| p as isize)).max().unwrap() + 1;
    let extern_re = re_m(&format!(r"^[ \t]*extern\s+(?:u8|s8|char|unsigned\s+char)\s+({IDENT})\s*;[ \t]*$"));
    let head = &part.clean[..start as usize];
    let globals: BTreeSet<Text> = extern_re.find_all(head).iter().map(|m| slice(head, m[2].unwrap(), m[3].unwrap()).to_vec()).collect();
    if globals.is_empty() {
        return vec![];
    }
    let body = lines(&part, source);
    let guard_re = re(&format!(r"^[ \t]*if\s*\(\s*({IDENT})\s*(?:(?:!=|==)\s*0\s*)?\)\s*$"));
    let mut results: Vec<(String, Text)> = vec![];
    for (index, line) in body.iter().enumerate() {
        let Some(guard) = guard_re.match_at(&line.text, 0) else { continue };
        let g = grp(&line.text, &guard, 1).unwrap().to_vec();
        if !globals.contains(&g) || index + 1 >= body.len() || !strip_is(&body[index + 1].text, "{") {
            continue;
        }
        let Some(close) = block_end(&body, index + 1) else { continue };
        let gs: String = g.iter().collect();
        let write = re(&format!(r"(?<![\w.>]){gs}\s*(?:[-+*&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{gs}\b|{gs}\s*(?:\+\+|--)"));
        let mention = re(&format!(r"(?<![\w.>]){gs}\b"));
        let arm_all = if index + 2 <= close { &body[index + 2..close] } else { &body[0..0] };
        let first_write = arm_all.iter().position(|w| write.search(&w.text, 0).is_some()).unwrap_or(arm_all.len());
        let arm = &arm_all[..first_write];
        let uses: Vec<usize> = (0..arm.len()).filter(|&k| mention.search(&arm[k].text, 0).is_some()).collect();
        let call_use = re(&format!(r"\w\s*\([^;]*(?<![\w.>]){gs}\b"));
        if uses.is_empty() || !uses.iter().any(|&k| call_use.search(&arm[k].text, 0).is_some()) {
            continue;
        }
        let local = cs(&format!("__repair_early_{}", results.len()));
        let open_stack = depth_path(&body, index);
        let mut candidates = vec![];
        let lowest = (index as isize - 1 - BACK as isize).max(-1);
        let mut k = index as isize - 1;
        let between_call = re(&format!(r"(?<![\w.>])(?!(?:if|while|for|switch|sizeof|return)\b){IDENT}\s*\("));
        let between_store = re(r"->|\]\s*=(?!=)|(?:(?<=[;{}])|^)\s*\*\s*\(?\w+[^;=]*=(?!=)");
        let between_write = re(&format!(r"(?<![\w.>]){gs}\s*(?:[-+*&|^]|<<|>>)?=(?!=)|\+\+|--"));
        let jumps = re(r"[{}]|\breturn\b|\bbreak\b|\bcontinue\b");
        while k > lowest {
            let ku = k as usize;
            let text = &body[ku].text;
            let mut between: Text = vec![];
            for (n, b) in body[ku + 1..index].iter().enumerate() {
                if n > 0 {
                    between.push('\n');
                }
                between.extend_from_slice(&b.text);
            }
            if between_call.search(&between, 0).is_some() || between_store.search(&between, 0).is_some() || between_write.search(&between, 0).is_some() {
                break;
            }
            let trimmed_end = {
                let b = text.len() - text.iter().rev().take_while(|&&c| crate::scan::py_isspace(c)).count();
                text[..b].last() == Some(&';')
            };
            if !trimmed_end || jumps.search(text, 0).is_some() {
                k -= 1;
                continue;
            }
            let stack = depth_path(&body, ku + 1);
            let ok = stack.iter().filter(|o| !open_stack.contains(o)).all(|&o| unconditional(&body, o));
            if ok {
                candidates.push(ku);
            }
            k -= 1;
        }
        for k in candidates {
            let indent = body[k].indent();
            let insert_at = body[k].start + body[k].source.len();
            let mut ins = cs("\n");
            ins.extend_from_slice(indent);
            ins.extend_from_slice(&local);
            ins.extend(cs(" = "));
            ins.extend_from_slice(&g);
            ins.push(';');
            let mut edits: Vec<Edit> = vec![(insert_at, insert_at, ins)];
            edits.push((line.start, line.start + line.source.len(), sub(&mention, &local, &line.source, 0)));
            for w in arm {
                if mention.search(&w.text, 0).is_some() {
                    edits.push((w.start, w.start + w.source.len(), sub(&mention, &local, &w.source, 0)));
                }
            }
            let mut decl = cs("\n  u32 ");
            decl.extend_from_slice(&local);
            decl.push(';');
            edits.push((part.opening + 1, part.opening + 1, decl));
            let text = edit(source, &edits);
            if text != source && !results.iter().any(|r| r.1 == text) {
                results.push((FAMILY.to_string(), text));
            }
            if results.len() >= LIMIT {
                return results;
            }
        }
    }
    let _ = finditer;
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "early_global_byte_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
