//! loop_giv_local_arm_inline.py: a pointer local set from the loop counter at the top of a loop body, written into each arm that reads it.
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, close_paren, slice, slice_from};
use super::wave3_m_util::{find_ch, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

const FAMILY: &str = "loop_giv_local_arm_inline";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const TYPE_WORDS: [&str; 14] = ["return", "goto", "break", "continue", "else", "case", "default", "typedef", "extern", "static", "if", "while", "for", "do"];

type Text = Vec<char>;

fn pat(p: &str, flags: u32) -> Regex { rx(&[&cs(&p.replace("@I", IDENT).replace("@N", NUMBER))], flags) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn t(s: &str) -> Text { cs(s) }
fn cap<'a>(text: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (m.get(2 * n).copied().flatten(), m.get(2 * n + 1).copied().flatten()) { (Some(a), Some(b)) => Some(&text[a..b]), _ => None }
}
fn esc(x: &str) -> String { st(&escape(&t(x))) }

/// `_loops`: (at, body_open, stop) of every loop whose body is a block.
fn loops(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    let region = slice(clean, opening, end);
    for hit in pat(r"\b(?:do|for|while)\b", 0).find_all(region) {
        let at = opening + hit[0].unwrap();
        let after = opening + hit[1].unwrap();
        let body;
        if region[hit[0].unwrap()..hit[1].unwrap()] == t("do")[..] {
            let Some(b) = pat(r"\s*\{", 0).match_at(slice(clean, after, end), 0) else { continue };
            body = after + b[1].unwrap() - 1;
        } else {
            let Some(p) = pat(r"\s*\(", 0).match_at(slice(clean, after, end), 0) else { continue };
            let Some(cp) = close_paren(clean, after + p[1].unwrap() - 1) else { continue };
            let Some(b) = pat(r"\s*\{", 0).match_at(slice(clean, cp, end), 0) else { continue };
            body = cp + b[1].unwrap() - 1;
        }
        if let Some(stop) = close(clean, body, '{', '}') { out.push((at, body, stop)); }
    }
    out
}

fn whole_line(clean: &[char], first: usize, last: usize, end: usize) -> Option<(usize, usize)> {
    let begin = (rfind_char(clean, '\n', first) + 1) as usize;
    let stop = match find_ch(clean, '\n', last, clean.len()) { Some(s) => s, None => end };
    if !strip(slice(clean, begin, first)).is_empty() || !strip(slice(clean, last, stop)).is_empty() { return None; }
    Some((begin, stop + 1))
}

/// `_leading`: the assignments that open a loop body: (name, expression, start, end).
fn leading(clean: &[char], body: usize, stop: usize) -> Vec<(Text, Text, usize, usize)> {
    let asg = pat(r"\s*(?P<name>@I)\s*=(?!=)\s*(?P<value>[^;{}=]+?)\s*;", 0);
    let mut out = vec![];
    let mut at = body + 1;
    let limited = &clean[..stop.min(clean.len())];
    loop {
        let Some(h) = asg.match_at(limited, at).filter(|_| at <= limited.len()) else { return out };
        let lead = limited[h[0].unwrap()..h[1].unwrap()].iter().take_while(|&&c| py_isspace(c)).count();
        out.push((cap(limited, &h, 1).unwrap().to_vec(), cap(limited, &h, 2).unwrap().to_vec(), h[0].unwrap() + lead, h[1].unwrap()));
        at = h[1].unwrap();
    }
}

fn spelled(expression: &[char]) -> Text {
    let text = strip(expression);
    if pat(r"(?:(?:\(\s*[^()]*\)|@I)(?:\s*(?:\[[^\[\]]*\]|\.\s*@I|->\s*@I))*)\Z", 0).match_at(text, 0).is_some() { text.to_vec() }
    else { let mut v = t("("); v.extend_from_slice(text); v.push(')'); v }
}

struct Plan { pointer: String, value: Text, d_start: usize, d_end: usize, d_type: String, first: usize, last: usize, reads: Vec<usize>, opening: usize }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if slice(&clean, opening, end).windows(8).any(|w| *w == t("volatile")[..]) { return vec![]; }
    let function = slice(&clean, opening, end).to_vec();
    let taken: BTreeSet<String> = pat("@I", 0).find_all(&clean).iter().map(|m| st(&clean[m[0].unwrap()..m[1].unwrap()])).collect();
    let mut plans: Vec<Plan> = vec![];
    let step_re = pat(r"(?<![\w.>])(@I)\s*(?:\+\+|\+=\s*1\b|=\s*\1\s*\+\s*1\b)|\+\+\s*(@I)", 0);
    for (_, body, stop) in loops(&clean, opening, end) {
        let text = slice(&clean, body, stop);
        if pat(r"\bif\b", 0).search(text, 0).is_none() { continue; }
        let counters: BTreeSet<String> = step_re.find_all(text).iter()
            .map(|m| st(cap(text, m, 1).or(cap(text, m, 2)).unwrap())).collect();
        let mut assigned: BTreeSet<String> = BTreeSet::new();
        for p in [r"(?<![\w.>])(@I)\s*(?:[-+*/&|^]|<<|>>)?=(?!=)", r"(?:\+\+|--)\s*(@I)", r"(@I)\s*(?:\+\+|--)"] {
            for m in pat(p, 0).find_all(text) { assigned.insert(st(cap(text, &m, 1).unwrap())); }
        }
        for (pointer, value, first, last) in leading(&clean, body, stop) {
            let names: BTreeSet<String> = pat(r"(?<![\w.>])@I", 0).find_all(&value).iter().map(|m| st(&value[m[0].unwrap()..m[1].unwrap()])).collect();
            let diff: BTreeSet<String> = assigned.difference(&counters).cloned().collect();
            if pat(r"\w\s*\(|=|\+\+|--|;", 0).search(&value, 0).is_some() || names.intersection(&counters).next().is_none()
                || names.intersection(&diff).next().is_some() { continue; }
            let ps = st(&pointer);
            let region = slice(&clean, opening, body);
            let declared = pat(&format!(r"^[ \t]*(?P<type>(?:unsigned\s+)?[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*?\s*\**)\s*{}\s*;[ \t]*$", esc(&ps)), MULTILINE).search(region, 0);
            let Some(d) = declared else { continue };
            let dtype = st(cap(region, &d, 1).unwrap());
            let first_word = dtype.split(|c: char| py_isspace(c)).find(|w| !w.is_empty()).unwrap_or("");
            if TYPE_WORDS.contains(&first_word) { continue; }
            let e = esc(&ps);
            let writes = pat(&format!(r"(?<![\w.>]){e}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{e}\b|\b{e}\s*(?:\+\+|--)"), 0).find_all(&function).len();
            if writes != 1 { continue; }
            if pat(&format!(r"(?&)\s*{e}\b"), 0).search(&function, 0).is_some() { continue; }
            let uses: Vec<usize> = pat(&format!(r"(?<![\w.>]){e}\b"), 0).find_all(&function).iter().map(|m| opening + m[0].unwrap()).collect();
            let (ds, de) = (opening + d[0].unwrap(), opening + d[1].unwrap());
            let reads: Vec<usize> = uses.into_iter().filter(|&at| !(ds <= at && at < de) && !(first <= at && at < last)).collect();
            if reads.len() < 2 || reads.iter().any(|&at| !(body < at && at < stop)) { continue; }
            // written where it is read, the value must still be what it was: no step of a name in it on the way
            let until = reads.iter().copied().max().unwrap_or(last).max(last);
            let between = slice(&clean, last, until);
            let tail = between.iter().rposition(|&c| matches!(c, ';' | '{' | '}')).map_or(0, |p| p + 1);
            let stepped = |part: &[char], ahead: &str, n: &str| pat(&format!(r"(?<![{ahead}]){n}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{n}\b"), 0).search(part, 0).is_some();
            if names.iter().any(|n| { let n = esc(n); stepped(&between[..tail], r"\w.>", &n) || stepped(&between[tail..], r"\w.>*", &n) }) { continue; }
            plans.push(Plan { pointer: ps, value, d_start: d[0].unwrap(), d_end: d[1].unwrap(), d_type: dtype, first, last, reads, opening });
        }
    }
    if plans.is_empty() { return vec![]; }
    let mut children: Vec<Text> = vec![];
    let mut groups: Vec<Vec<&Plan>> = vec![plans.iter().collect()];
    if plans.len() > 1 { for p in &plans { groups.push(vec![p]); } }
    for group in groups {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let (mut declarations, mut fresh, mut decl_starts): (Vec<String>, BTreeSet<String>, Vec<usize>) = (vec![], BTreeSet::new(), vec![]);
        let mut ok = true;
        for p in &group {
            let line = whole_line(&clean, p.first, p.last, end);
            let decl_line = whole_line(&clean, p.opening + p.d_start, p.opening + p.d_end, end);
            let (Some(line), Some(decl_line)) = (line, decl_line) else { ok = false; break };
            let kind = {
                let k = st(&super::csource::sub(&pat(r"\s+", 0), &t(&p.d_type), &t(" ")));
                let k = st(strip(&t(&k)));
                let k = st(&super::csource::sub(&pat(r"\s*\*", 0), &t(&k), &t(" *")));
                k.replace("* *", "**")
            };
            decl_starts.push(decl_line.0);
            edits.push((line.0, line.1, vec![]));
            edits.push((decl_line.0, decl_line.1, vec![]));
            let mut count = 0;
            let e = esc(&p.pointer);
            let tailre = pat(&format!(r"{e}\s*\[\s*@N\s*\]"), 0);
            let plen = p.pointer.chars().count();
            for &at in &p.reads {
                let tail = tailre.match_at(slice(&clean, at, end), 0).is_some();
                let before = &clean[..at];
                let last_ch = before.iter().rposition(|&c| !py_isspace(c)).map(|i| before[i]);
                let starts_statement = tail && matches!(last_ch, Some(';') | Some('{') | Some('}'));
                if !starts_statement {
                    edits.push((at, at + plen, spelled(&p.value)));
                    continue;
                }
                count += 1;
                let mut local = format!("{}_{count}", p.pointer);
                while taken.contains(&local) || fresh.contains(&local) { local.push('_'); }
                fresh.insert(local.clone());
                let ls = (rfind_char(&clean, '\n', at) + 1) as usize;
                let raw = &clean[ls..at];
                let indent = if strip(raw).is_empty() { st(raw) } else { String::new() };
                edits.push((at, at, t(&format!("{local} = {};\n{indent}", st(strip(&p.value))))));
                edits.push((at, at + plen, t(&local)));
                declarations.push(if kind.ends_with('*') { format!("  {kind}{local};\n") } else { format!("  {kind} {local};\n") });
            }
        }
        if !ok { continue; }
        if !declarations.is_empty() {
            let m = *decl_starts.iter().min().unwrap();
            edits.push((m, m, t(&declarations.concat())));
        }
        let mut text = source.to_vec();
        edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
        for (first, last, replacement) in &edits {
            let mut out = slice(&text, 0, *first).to_vec();
            out.extend_from_slice(replacement);
            out.extend_from_slice(slice_from(&text, *last));
            text = out;
        }
        if text != source && !children.contains(&text) { children.push(text); }
    }
    children.into_iter().take(LIMIT).map(|x| (t(FAMILY), x)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_giv_local_arm_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_read_after_its_cursor_steps_keeps_its_local() {
        let src = |step: &str| format!("void f(u8 *p, s32 n) {{\n    u8 t;\n    do {{\n        t = *p;\n{step}        if (n) {{\n            g(t);\n        }} else {{\n            h(t);\n        }}\n        p += 1;\n    }} while (--n);\n}}\n");
        let made = |step: &str| variants(&cs(&src(step)), &cs("f")).len();
        assert!(made("") > 0);
        assert_eq!(made("        p += 1;\n"), 0);
    }
    #[test]
    fn a_store_through_the_value_reads_before_it_writes() {
        let src = |store: &str| format!("void f(u8 *p, s32 n) {{\n    u8 t;\n    do {{\n        t = *p;\n        if (t > 1) {{\n            {store}\n        }}\n        p += 1;\n    }} while (--n);\n}}\n");
        let made = |store: &str| variants(&cs(&src(store)), &cs("f")).len();
        assert!(made("*p = t - 1;") > 0);
        assert_eq!(made("*p = 0;\n            g(t);"), 0);
    }
}
