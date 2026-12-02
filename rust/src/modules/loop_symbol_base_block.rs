//! loop_symbol_base_block.py: a byte array's address added to an index inside a nested loop, kept out of GCC 2.7's loop
//! hoisting. Complete for every argument.
use super::csource::{blank, find};
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{close, group, re, re_m, slice};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "loop_symbol_base_block";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const INDEX: &str = r"\(([^()]*(?:\([^()]*\)[^()]*)*)\)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

struct Use {
    start: usize,
    end: usize,
    index: Text,
    base: Text,
    first: bool,
}

/// `_uses(body, names)`.
fn uses(body: &[char], names: &[Text]) -> Vec<Use> {
    let mut found: Vec<Use> = vec![];
    for n in names {
        let e = esc(n);
        for m in re(&format!(r"{INDEX}\s*\+\s*({e})\b(?!\s*[\[(])")).find_all(body) {
            found.push(Use { start: m[0].unwrap(), end: m[1].unwrap(), index: group(body, &m, 1).to_vec(), base: n.clone(), first: true });
        }
        for m in re(&format!(r"(?<![\w.>])({e})\s*\+\s*{INDEX}")).find_all(body) {
            found.push(Use { start: m[0].unwrap(), end: m[1].unwrap(), index: group(body, &m, 2).to_vec(), base: n.clone(), first: false });
        }
    }
    found.sort_by(|a, b| (a.start, a.end, &a.index, &a.base, a.first).cmp(&(b.start, b.end, &b.index, &b.base, b.first)));
    let op = re(r"[-+*/<>&|]");
    found.into_iter().filter(|u| op.search(&u.index, 0).is_some()).collect()
}

/// `symbol_base_repairs._statement_start(body, at)`.
fn statement_start(body: &[char], at: usize) -> usize {
    let (mut depth, mut start) = (0i64, 1usize);
    for (i, &c) in body.iter().take(at).enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 && (c == ';' || c == '{' || c == '}') {
            start = i + 1;
        }
    }
    start
}

fn splice(t: &[char], a: usize, b: usize, new: &[char]) -> Text {
    let mut out = slice(t, 0, a).to_vec();
    out.extend_from_slice(new);
    out.extend_from_slice(super::pattern_repairs::slice_from(t, b));
    out
}

fn leading(t: &[char], class: fn(char) -> bool) -> usize {
    t.iter().take_while(|&&c| class(c)).count()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0.min(clean.len())..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let mut outside = clean[..span.0].to_vec();
    outside.extend_from_slice(slice(&clean, span.1, clean.len()));
    let body = slice(&clean, opening, end).to_vec();
    let loops = loops_of(&body, 0, body.len());
    let mut result: Vec<(String, Text)> = vec![];
    let array = re_m(&format!(r"^[ \t]*extern\s+((?:unsigned\s+|signed\s+)?{IDENT})\s+({IDENT})\s*\[\s*\]\s*;"));
    for m in array.find_all(&outside) {
        let symbol = group(&outside, &m, 2).to_vec();
        let ty = group(&outside, &m, 1);
        let words: Vec<&[char]> = ty.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect();
        let kind = st(words.last().unwrap());
        if !["char", "u8", "s8"].contains(&kind.as_str()) {
            continue;
        }
        let mut local = cs("__base_");
        local.extend_from_slice(&symbol);
        let held = re_m(&format!(r"^[ \t]*{}\s*=\s*{}\s*;[ \t]*\n", esc(&local), esc(&symbol))).search(&body, 0);
        let names: Vec<Text> = if re(&format!(r"\b{}\b", st(&local))).search(&body, 0).is_some() { vec![local.clone()] } else { vec![symbol.clone()] };
        for u in uses(&body, &names) {
            let (start, stop) = (u.start, u.end);
            if !loops.iter().any(|&(a, b)| a <= start && start < b) {
                continue;
            }
            if let Some(h) = &held {
                if !(h[0].unwrap() < start) && u.base == local {
                    continue;
                }
            }
            let at = statement_start(&body, start);
            if at >= start {
                continue;
            }
            let ws = leading(slice(&body, at, body.len()), crate::scan::py_isspace);
            let statement = at + ws;
            let lead = &body[at..at + ws];
            let indent: Text = match lead.iter().rposition(|&c| c == '\n') {
                Some(p) => lead[p + 1..].to_vec(),
                None => lead.to_vec(),
            };
            let indent = if indent.is_empty() { cs("    ") } else { indent };
            let mut temp = cs("__index_");
            temp.extend_from_slice(&symbol);
            if re(&format!(r"\b{}\b", st(&temp))).search(&body, 0).is_some() {
                continue;
            }
            for (order, zero) in [("index", true), ("base", true), ("index", false)] {
                let mut new_use = local.clone();
                new_use.extend(cs(" + "));
                new_use.extend_from_slice(&temp);
                let mut text = splice(source, opening + start, opening + stop, &new_use);
                let mut l1 = temp.clone();
                l1.extend(cs(" = "));
                l1.extend_from_slice(&u.index);
                l1.push(';');
                let mut l2 = local.clone();
                l2.extend(cs(" = "));
                l2.extend_from_slice(&symbol);
                l2.push(';');
                let lines = if order == "base" { [l2, l1] } else { [l1, l2] };
                let mut ins = lines[0].clone();
                ins.push('\n');
                ins.extend_from_slice(&indent);
                ins.extend_from_slice(&lines[1]);
                ins.push('\n');
                ins.extend_from_slice(&indent);
                text = splice(&text, opening + statement, opening + statement, &ins);
                let top = opening + 1;
                let declared: Text;
                if let Some(h) = &held {
                    let (first, last) = (opening + h[0].unwrap(), opening + h[1].unwrap());
                    let mut replacement: Text = vec![];
                    if zero {
                        let n = leading(slice(&body, h[0].unwrap(), body.len()), |c| c == ' ' || c == '\t');
                        replacement.extend_from_slice(&body[h[0].unwrap()..h[0].unwrap() + n]);
                        replacement.extend(cs(&format!("{} = 0;\n", st(&local))));
                    }
                    text = splice(&text, first, last, &replacement);
                    declared = cs(&format!("\n    s32 {};", st(&temp)));
                } else {
                    declared = cs(&format!("\n    u8 *{};\n    s32 {};", st(&local), st(&temp)));
                }
                text = splice(&text, top, top, &declared);
                if held.is_none() && zero {
                    let block = re(&format!(r"\{{(?:\s*(?:register\s+)?[\w ]+?[\s*]+{IDENT}(?:\s*\[[^]]*\])?\s*;)*")).match_at(slice(&text, opening, text.len()), 0).unwrap();
                    let cut = opening + block[1].unwrap();
                    text = splice(&text, cut, cut, &cs(&format!("\n\n    {} = 0;", st(&local))));
                }
                if text != source && !result.iter().any(|(_, t)| *t == text) {
                    result.push((FAMILY.to_string(), text));
                }
            }
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_symbol_base_block.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
