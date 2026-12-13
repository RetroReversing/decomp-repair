//! argument_spill_tail.py: parameter-copy slot drops, goto call-tail copies, call-result sums and one-shot copy forwards, and the
//! chain of every combination of them. Complete.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, slice_from, span, splice};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;

const SLOT_FAMILY: &str = "argument_slot_drop";
const TAIL_FAMILY: &str = "goto_call_tail_copy";
const SUM_FAMILY: &str = "call_result_sum_fold";
const FORWARD_FAMILY: &str = "one_shot_copy_forward";
const FAMILY: &str = "argument_spill_tail";
const LIMIT: usize = 6;
const TAIL_STATEMENTS: usize = 4;
const KEYWORDS: [&str; 15] = ["if", "else", "while", "for", "do", "switch", "goto", "break", "continue", "case", "default", "typedef", "struct", "union", "return"];
const ASSIGN: &str = r"(?<![=!<>+\-*/%&|^])\b(\w+)\s*=(?!=)";

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn is_kw(t: &[char]) -> bool {
    KEYWORDS.contains(&txt(t).as_str())
}

struct Body {
    clean: Text,
    opening: usize,
    end: usize,
    params: Vec<Text>,
}

fn body_of(source: &[char], name: &[char]) -> Option<Body> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    let header = slice(&clean, sp.0, opening);
    // `name.split("::")[-1]`
    let mut last = name;
    let mut i = 0;
    while i + 1 < name.len() {
        if name[i] == ':' && name[i + 1] == ':' {
            last = &name[i + 2..];
            i += 2;
        } else {
            i += 1;
        }
    }
    let call = re(&format!(r"\b{}\s*\(", esc(last))).search(header, 0);
    let mut params = vec![];
    if let Some(call) = call {
        let stop = close_paren(header, call[1].unwrap() - 1).filter(|&s| s != 0);
        let inner: &[char] = match stop {
            Some(s) => slice(header, call[1].unwrap(), s - 1),
            None => &[],
        };
        for part in inner.split(|c| *c == ',') {
            let found = re(r"[A-Za-z_]\w*").find_all(part);
            if let Some(l) = found.last() {
                let w = &part[l[0].unwrap()..l[1].unwrap()];
                if !["void", "int", "char", "short", "long", "float", "double"].contains(&txt(w).as_str()) {
                    params.push(w.to_vec());
                }
            }
        }
    }
    Some(Body { clean, opening, end, params })
}

fn depth_zero(clean: &[char], opening: usize, position: usize) -> bool {
    let r = slice(clean, opening + 1, position);
    r.iter().filter(|c| **c == '{').count() == r.iter().filter(|c| **c == '}').count()
}

type E = (usize, usize, Text);

/// `for start, stop, replacement in sorted(edits, reverse=True): text = text[:start] + replacement + text[stop:]`.
fn apply_reverse(source: &[char], mut edits: Vec<E>, dedup: bool) -> Text {
    edits.sort();
    if dedup {
        edits.dedup();
    }
    edits.reverse();
    splice(source.to_vec(), &edits)
}

fn slot_variants(source: &[char], name: &[char]) -> Out {
    let Some(b) = body_of(source, name) else { return vec![] };
    let (clean, opening, end) = (&b.clean, b.opening, b.end);
    let body = slice(clean, opening, end);
    let mut edits: Vec<E> = vec![];
    let mut dropped_volatile = false;
    let slot_re = re_m(r"^([ \t]*)([A-Za-z_]\w*)[ \t]*=[ \t]*([A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let assign = re(ASSIGN);
    for m in finditer(&slot_re, clean, opening, end) {
        let (slot, param) = (group(clean, &m, 2).to_vec(), group(clean, &m, 3).to_vec());
        let (m0, m1) = span(&m, 0);
        if !b.params.contains(&param) || b.params.contains(&slot) || !depth_zero(clean, opening, m0) {
            continue;
        }
        let sn = txt(&slot);
        let pn = txt(&param);
        let Some(declaration) = re_m(&format!(r"^[ \t]*(volatile[ \t]+)?[A-Za-z_][\w \t\*]*?\b{sn}[ \t]*;[ \t]*\n")).search(body, 0) else { continue };
        let (d0, d1) = span(&declaration, 0);
        if d0 > m0 - opening {
            continue;
        }
        let all = assign.find_all(body);
        let assigned = all.iter().filter(|x| group(body, x, 1) == &slot[..]).count();
        let param_assigned = all.iter().any(|x| group(body, x, 1) == &param[..]);
        if assigned != 1 || param_assigned {
            continue;
        }
        if re(&format!(r"(?&)\s*{sn}\b|\b{sn}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)|(?:\+\+|--)\s*{sn}\b")).search(body, 0).is_some() {
            continue;
        }
        if re(&format!(r"(?&)\s*{pn}\b|\b{pn}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)")).search(body, 0).is_some() {
            continue;
        }
        let reads: Vec<(usize, usize)> = re(&format!(r"\b{sn}\b"))
            .find_all(body)
            .iter()
            .map(|r| span(r, 0))
            .filter(|&(s, _)| !(m0 <= opening + s && opening + s < m1) && !(d0 <= s && s < d1))
            .collect();
        edits.push((opening + d0, opening + d1, vec![]));
        edits.push((m0, m1, vec![]));
        for (s, e) in reads {
            edits.push((opening + s, opening + e, param.clone()));
        }
        dropped_volatile = dropped_volatile || declaration[2].is_some();
    }
    if edits.is_empty() {
        return vec![];
    }
    if dropped_volatile {
        let vol = re_m(r"^[ \t]*volatile[ \t]+[A-Za-z_][\w \t\*]*?\b([A-Za-z_]\w*)[ \t]*;[ \t]*\n");
        for d in vol.find_all(body) {
            let n = txt(group(body, &d, 1));
            if re(&format!(r"\b{n}\b")).find_all(body).len() == 1 {
                edits.push((opening + d[0].unwrap(), opening + d[1].unwrap(), vec![]));
            }
        }
    }
    let text = apply_reverse(source, edits, true);
    if text != source { vec![(SLOT_FAMILY.to_string(), text)] } else { vec![] }
}

/// label -> (statements, labels inside, label start, label end), in first-seen order.
type Tails = Vec<(Text, (Vec<Text>, Vec<Text>, usize, usize))>;

fn tails_of(clean: &[char], source: &[char], opening: usize, end: usize) -> Tails {
    let mut found: Tails = vec![];
    let label_re = re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]*:[ \t]*(?=\n|$)");
    let inline = re_m(r"([A-Za-z_]\w*)[ \t]*:[ \t]*(?=\n|$)");
    let first_re = re(r"[A-Za-z_]\w*");
    for label in finditer(&label_re, clean, opening, end) {
        let lname = group(clean, &label, 1).to_vec();
        if is_kw(&lname) {
            continue;
        }
        let mut position = label[1].unwrap();
        let mut parts: Vec<Text> = vec![];
        let mut inside: Vec<Text> = vec![];
        let mut broke = false;
        while parts.len() <= TAIL_STATEMENTS {
            while position < end && py_isspace(clean[position]) {
                position += 1;
            }
            if let Some(nxt) = inline.match_at(clean, position) {
                let n = group(clean, &nxt, 1).to_vec();
                if !is_kw(&n) {
                    inside.push(n);
                    position = nxt[1].unwrap();
                    continue;
                }
            }
            let Some(stop) = (position..end.min(clean.len())).find(|&i| clean[i] == ';') else {
                parts = vec![];
                broke = true;
                break;
            };
            let statement = slice(clean, position, stop + 1);
            let first = first_re.match_at(statement, 0).map(|f| statement[f[0].unwrap()..f[1].unwrap()].to_vec());
            let first_kw = first.as_ref().map_or(false, |f| is_kw(f) && f != &cs("return"));
            if statement.contains(&'{') || statement.contains(&'}') || first_kw {
                parts = vec![];
                broke = true;
                break;
            }
            parts.push(strip(slice(source, position, stop + 1)).to_vec());
            position = stop + 1;
            if first.as_ref() == Some(&cs("return")) {
                broke = true;
                break;
            }
        }
        if !broke {
            parts = vec![];
        }
        if let Some(last) = parts.last() {
            if last.starts_with(&cs("return")) {
                let entry = (parts.clone(), inside, label[0].unwrap(), label[1].unwrap());
                match found.iter().position(|(n, _)| n == &lname) {
                    Some(i) => found[i].1 = entry,
                    None => found.push((lname, entry)),
                }
            }
        }
    }
    found
}

fn tail_variants(source: &[char], name: &[char]) -> Out {
    let Some(b) = body_of(source, name) else { return vec![] };
    let (clean, opening, end) = (&b.clean, b.opening, b.end);
    let tails = tails_of(clean, source, opening, end);
    let goto_re = re(r"\bgoto\s+(\w+)\s*;");
    let all_gotos = finditer(&goto_re, clean, opening, end);
    let gotos: Vec<&Vec<Option<usize>>> = all_gotos.iter().filter(|m| tails.iter().any(|(n, _)| n == group(clean, m, 1))).collect();
    if gotos.is_empty() {
        return vec![];
    }
    let rewrite = |chosen: &BTreeSet<Text>| -> Text {
        let mut edits: Vec<E> = vec![];
        for m in &gotos {
            let l = group(clean, m, 1).to_vec();
            if chosen.contains(&l) {
                let t = &tails.iter().find(|(n, _)| n == &l).unwrap().1;
                let joined: Vec<String> = t.0.iter().map(|p| txt(p)).collect();
                edits.push((m[0].unwrap(), m[1].unwrap(), cs(&format!("{{\n{}\n}}", joined.join("\n")))));
            }
        }
        let left: BTreeSet<Text> = all_gotos.iter().map(|m| group(clean, m, 1).to_vec()).filter(|l| !chosen.contains(l)).collect();
        for (label, (_, inside, start, stop)) in &tails {
            if (chosen.contains(label) || inside.contains(label)) && !left.contains(label) {
                edits.push((*start, *stop, vec![]));
            }
        }
        apply_reverse(source, edits, false)
    };
    let labels: BTreeSet<Text> = gotos.iter().map(|m| group(clean, m, 1).to_vec()).collect();
    let mut out: Out = vec![];
    let mut choices: Vec<BTreeSet<Text>> = vec![labels.clone()];
    choices.extend(labels.iter().map(|l| [l.clone()].into_iter().collect()));
    for chosen in choices {
        let text = rewrite(&chosen);
        if text != source && !out.iter().any(|(_, t)| t == &text) {
            out.push((TAIL_FAMILY.to_string(), text));
        }
    }
    out.truncate(LIMIT);
    out
}

fn sum_variants(source: &[char], name: &[char]) -> Out {
    let Some(b) = body_of(source, name) else { return vec![] };
    let (clean, opening, end) = (&b.clean, b.opening, b.end);
    let pattern = re(&format!(
        r"([ \t]*)({IDENT})[ \t]*=[ \t]*({IDENT}[ \t]*\([^;{{}}]*\))[ \t]*;\s*\2[ \t]*(?:=[ \t]*\2[ \t]*([-+*])|([-+*])=)[ \t]*({IDENT}[ \t]*\([^;{{}}]*\))[ \t]*;",
        IDENT = r"[A-Za-z_]\w*"
    ));
    let mut edits: Vec<E> = vec![];
    for m in finditer(&pattern, clean, opening, end) {
        let a = group(clean, &m, 3);
        let head: &[char] = &a[..a.iter().position(|c| *c == '(').unwrap_or(a.len())];
        if super::wave3_m_util::fullmatch(&[&cs(r"(?:if|while|for|switch|return|sizeof)")], 0, strip(head)).is_some() {
            continue;
        }
        let x = group(clean, &m, 2);
        let xs = txt(x);
        let bb = group(clean, &m, 6);
        if re(&format!(r"\b{xs}\b")).search(bb, 0).is_some() || re(&format!(r"\b{xs}\b")).search(a, 0).is_some() {
            continue;
        }
        let operator = if m[8].is_some() { group(clean, &m, 4) } else { group(clean, &m, 5) };
        let (a0, a1) = span(&m, 3);
        let (b0, b1) = span(&m, 6);
        let text = format!("{}{} = {} {} {};", txt(group(clean, &m, 1)), xs, txt(slice(source, a0, a1)), txt(operator), txt(slice(source, b0, b1)));
        edits.push((m[0].unwrap(), m[1].unwrap(), cs(&text)));
    }
    if edits.is_empty() {
        return vec![];
    }
    vec![(SUM_FAMILY.to_string(), apply_reverse(source, edits, false))]
}

fn forward_variants(source: &[char], name: &[char]) -> Out {
    let Some(b) = body_of(source, name) else { return vec![] };
    let (clean, opening, end) = (&b.clean, b.opening, b.end);
    let wrapper_re = re(r"do[ \t]*\{([^{}]*)\}[ \t]*while[ \t]*\([ \t]*0[ \t]*\)[ \t]*;");
    let assign = re(ASSIGN);
    let mut edits: Vec<E> = vec![];
    for w in finditer(&wrapper_re, clean, opening, end) {
        let (w0, w1) = span(&w, 0);
        let (bs, be) = span(&w, 1);
        let statements: Vec<&[char]> = slice(clean, bs, be).split(|c| *c == ';').filter(|p| !strip(p).is_empty()).collect();
        let last = statements.last().and_then(|s| {
            super::wave3_m_util::fullmatch(&[&cs(r"\s*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*")], 0, s).map(|m| (s.to_vec(), m))
        });
        let Some((ls, lm)) = last else { continue };
        let (var, param) = (group(&ls, &lm, 1).to_vec(), group(&ls, &lm, 2).to_vec());
        if !b.params.contains(&param) || b.params.contains(&var) {
            continue;
        }
        let (depth_end, mut depth, mut position) = (end, 0i64, w1);
        while position < depth_end {
            depth += (clean[position] == '{') as i64 - (clean[position] == '}') as i64;
            if depth < 0 {
                break;
            }
            position += 1;
        }
        let region = slice(clean, w1, position);
        let vn = txt(&var);
        let later = re(&format!(r"\b{vn}\b")).find_all(region);
        let found_assign = assign.find_all(region);
        let assigned = found_assign.iter().any(|m| group(region, m, 1) == &var[..]);
        let ends = re(r"\breturn\b[^;{}]*;\s*$").search(region, 0).is_some();
        if later.is_empty()
            || assigned
            || !ends
            || re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]*:[ \t]*(?=\n|$)").search(region, 0).is_some()
            || found_assign.iter().any(|m| group(region, m, 1) == &param[..])
            || re(&format!(r"(?&)\s*{vn}\b")).search(slice(clean, opening, end), 0).is_some()
        {
            continue;
        }
        let kept_src = slice(source, bs, be);
        let kept: Text = if statements.len() > 1 {
            let kr = rstrip(kept_src);
            let n = kr.len();
            let upto = n.saturating_sub(1);
            let found = kr[..upto.min(kr.len())].iter().rposition(|c| *c == ';');
            let cut = found.map_or(0, |p| p + 1);
            strip(&kept_src[..cut]).to_vec()
        } else {
            vec![]
        };
        for m in &later {
            edits.push((w1 + m[0].unwrap(), w1 + m[1].unwrap(), param.clone()));
        }
        edits.push((w0, w1, kept));
    }
    if edits.is_empty() {
        return vec![];
    }
    vec![(FORWARD_FAMILY.to_string(), apply_reverse(source, edits, false))]
}

const IDENT: &str = r"[A-Za-z_]\w*";

type Step = fn(&[char], &[char]) -> Out;

fn combinations(items: &[usize], size: usize) -> Vec<Vec<usize>> {
    fn go(items: &[usize], size: usize, start: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == size {
            out.push(cur.clone());
            return;
        }
        for i in start..items.len() {
            cur.push(items[i]);
            go(items, size, i + 1, cur, out);
            cur.pop();
        }
    }
    let mut out = vec![];
    go(items, size, 0, &mut vec![], &mut out);
    out
}

/// `variants(source, name)`: the edits one at a time, every combination that fits, and the chain of all of them.
pub fn variants(source: &[char], name: &[char]) -> Out {
    let steps: [(&str, Step); 4] = [(SLOT_FAMILY, slot_variants), (FORWARD_FAMILY, forward_variants), (TAIL_FAMILY, tail_variants), (SUM_FAMILY, sum_variants)];
    let dropped = slot_variants(source, name).into_iter().next().map_or(source.to_vec(), |x| x.1);
    let fits: Vec<usize> = (0..steps.len()).filter(|&i| !(steps[i].1)(source, name).is_empty() || !(steps[i].1)(&dropped, name).is_empty()).collect();
    let mut out: Out = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut add = |family: &str, text: Text, out: &mut Out| {
        if !seen.contains(&text) {
            seen.push(text.clone());
            out.push((family.to_string(), text));
        }
    };
    for size in (1..=fits.len()).rev() {
        for subset in combinations(&fits, size) {
            let mut text = source.to_vec();
            let mut used = vec![];
            for i in subset {
                if let Some(first) = (steps[i].1)(&text, name).into_iter().next() {
                    text = first.1;
                    used.push(i);
                }
            }
            if !used.is_empty() {
                add(if used.len() > 1 { FAMILY } else { steps[used[0]].0 }, text, &mut out);
            }
        }
    }
    let slot = slot_variants(source, name);
    let base = slot.first().map_or(source.to_vec(), |s| s.1.clone());
    for (_, text) in tail_variants(&base, name).into_iter().skip(1) {
        add(if slot.is_empty() { TAIL_FAMILY } else { FAMILY }, text, &mut out);
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "argument_spill_tail.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "argument_spill_tail.slot_variants" => Some(list(&slot_variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        "argument_spill_tail.tail_variants" => Some(list(&tail_variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        "argument_spill_tail.sum_variants" => Some(list(&sum_variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        "argument_spill_tail.forward_variants" => Some(list(&forward_variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
