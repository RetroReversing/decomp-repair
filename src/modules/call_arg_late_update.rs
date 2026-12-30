//! call_arg_late_update.py: a call argument staged in a local before the counters it reads are bumped, written in the
//! call with the bumps after it. Texts are `&[char]`, offsets code points. Complete.
use super::csource::{blank, strip};
use super::integer_repair_support::{address_taken, edit, view, IDENT, INTEGER};
use super::line_scan::{lines, Line};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, join};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "call_arg_late_update";
const LIMIT: usize = 8;
const GAP: usize = 6;
const TYPE_WORDS: [&str; 12] = ["u8", "u16", "u32", "s8", "s16", "s32", "int", "short", "char", "unsigned", "signed", "long"];
const KEYWORDS: [&str; 12] = ["if", "else", "for", "while", "do", "return", "break", "continue", "goto", "switch", "case", "sizeof"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn in_set(list: &[&str], t: &[char]) -> bool {
    let s: String = t.iter().collect();
    list.contains(&s.as_str())
}

/// `_names(text)`: the identifiers in `text`, not the tail of a hex literal.
fn names(text: &[char]) -> Vec<Text> {
    re(&format!(r"(?<![\w.]){IDENT}")).find_all(text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn name_set(text: &[char]) -> BTreeSet<Text> {
    names(text).into_iter().collect()
}

/// `_args(text)`: spans of the top-level comma-separated arguments.
fn args_of(text: &[char]) -> Vec<(usize, usize)> {
    let (mut parts, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (at, &ch) in text.iter().enumerate() {
        depth += (ch == '(' || ch == '[') as i64 - (ch == ')' || ch == ']') as i64;
        if ch == ',' && depth == 0 {
            parts.push((start, at));
            start = at + 1;
        }
    }
    parts.push((start, text.len()));
    parts
}

fn compound() -> crate::pyre::Regex {
    re(&format!(r"^[ \t]*({IDENT})\s*([-+*&|^]|<<|>>)?=(?!=)\s*([^;{{}}]*?)\s*;\s*$"))
}

/// `_new_value(text, written)`.
fn new_value(text: &[char], written: &[char]) -> Option<Text> {
    let w = esc(written);
    if let Some(step) = re(&format!(r"^[ \t]*(?:(?:\+\+|--)\s*{w}|{w}\s*(?:\+\+|--))\s*;\s*$")).match_at(text, 0) {
        let whole = &text[step[0].unwrap()..step[1].unwrap()];
        let plus = whole.windows(2).any(|p| p == ['+', '+']);
        return Some(join(&[written, &cs(if plus { " + 1" } else { " - 1" })]));
    }
    let hit = compound().match_at(text, 0)?;
    if grp(text, &hit, 1).unwrap() != written {
        return None;
    }
    let value = strip(grp(text, &hit, 3).unwrap());
    let Some(op) = grp(text, &hit, 2) else { return Some(join(&[&cs("("), value, &cs(")")])) };
    let term = format!(r"(?:{IDENT}|0[xX][0-9A-Fa-f]+|\d+)");
    if (op == ['+'] || op == ['-']) && fullmatch(&[&cs(&format!(r"{term}(?:\s*\*\s*{term})*"))], 0, value).is_some() {
        return Some(join(&[written, &cs(" "), op, &cs(" "), value]));
    }
    Some(join(&[&cs("("), written, &cs(" "), op, &cs(" ("), value, &cs("))")]))
}

/// `_read_new(arg, written, value)`.
fn read_new(arg: &[char], written: &[char], value: &[char]) -> Text {
    if strip(arg) == written {
        let a: String = arg.iter().collect();
        let (w, v): (String, String) = (written.iter().collect(), value.iter().collect());
        return cs(&a.replace(&w, &v));
    }
    let r = re(&format!(r"(?<![\w.>]){}\b", esc(written)));
    let rep = join(&[&cs("("), value, &cs(")")]);
    let mut out = vec![];
    let mut last = 0;
    for m in r.find_all(arg) {
        out.extend_from_slice(&arg[last..m[0].unwrap()]);
        out.extend_from_slice(&rep);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&arg[last..]);
    out
}

struct Site {
    i: usize,
    j: usize,
    updates: Vec<usize>,
    temp: Text,
    expr: Text,
    args: Text,
    slot: (usize, usize),
    new_values: Vec<(Text, Text)>,
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile|goto)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let head = slice(&part.clean, 0, part.opening);
    let pure = re_m(&format!(r"^[ \t]*(?:inline\s+static|static\s+inline)\s+{INTEGER}\s+({IDENT})\s*\([^)]*\)\s*\{{([^{{}}]*)\}}"));
    let blanked = blank(source);
    let mut helpers: BTreeSet<Text> = BTreeSet::new();
    let scan_to = &blanked[..part.opening.min(blanked.len())];
    for m in pure.find_all(scan_to) {
        let body: Text = {
            let b = &scan_to[m[4].unwrap()..m[5].unwrap()];
            let s: String = b.iter().collect();
            cs(&s.replace("return", ""))
        };
        if re(r"\+\+|--|[^=!<>]=(?!=)").search(&body, 0).is_none() {
            helpers.insert(scan_to[m[2].unwrap()..m[3].unwrap()].to_vec());
        }
    }
    let mut local_names: BTreeSet<Text> = BTreeSet::new();
    let region = slice(&part.clean, part.opening, part.end);
    let decl = re(&format!(r"(?<![\w*])(?:{INTEGER}|void\s*\*|s\d+\s*\*|u\d+\s*\*)\s*\**\s*({IDENT})\s*[;=,\[]"));
    for m in decl.find_all(region) {
        local_names.insert(region[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    let paren = head.iter().rposition(|&c| c == '(').map_or(head.len().saturating_sub(1), |p| p);
    local_names.extend(name_set(&head[paren..]));
    let local_names: BTreeSet<Text> = local_names.into_iter().filter(|n| !address_taken(part.body(), n)).collect();
    let body: Vec<Line> = lines(&part, source);
    let stage_re = re(&format!(r"^([ \t]*)({IDENT})\s*=\s*([^;{{}}=]*?)\s*;\s*$"));
    let call_re = re(&format!(r"^([ \t]*)({IDENT})\s*\(([^;{{}}]*)\)\s*;\s*$"));
    let update_re = re(&format!(
        r"^[ \t]*(?:({IDENT})\s*(?:[-+*&|^]|<<|>>)?=(?!=)\s*([^;{{}}]*?)|(?:\+\+|--)\s*({IDENT})|({IDENT})\s*(?:\+\+|--))\s*;\s*$"
    ));
    let braces = re(r"[{}]|\blabel\b");
    let mut sites: Vec<Site> = vec![];
    let allowed: BTreeSet<Text> = local_names.union(&helpers).cloned().collect();
    let subset = |s: &BTreeSet<Text>| s.iter().all(|n| allowed.contains(n));
    let drop_types = |s: BTreeSet<Text>| -> BTreeSet<Text> { s.into_iter().filter(|n| !in_set(&TYPE_WORDS, n)).collect() };
    for i in 0..body.len() {
        let line = &body[i];
        let Some(stage) = stage_re.match_at(&line.text, 0) else { continue };
        let temp = grp(&line.text, &stage, 2).unwrap().to_vec();
        if !local_names.contains(&temp) {
            continue;
        }
        let expr = strip(grp(&line.text, &stage, 3).unwrap()).to_vec();
        let ns = drop_types(name_set(&expr));
        if expr.is_empty() || ns.contains(&temp) || !subset(&ns) {
            continue;
        }
        let mut updates: Vec<(usize, Text)> = vec![];
        let mut call: Option<(usize, Vec<Option<usize>>)> = None;
        for j in i + 1..body.len().min(i + 2 + GAP) {
            let text = &body[j].text;
            if braces.search(text, 0).is_some() {
                break;
            }
            if let Some(hit) = call_re.match_at(text, 0) {
                let callee = grp(text, &hit, 2).unwrap();
                if !in_set(&KEYWORDS, callee) && !local_names.contains(callee) {
                    call = Some((j, hit));
                    break;
                }
            }
            let Some(upd) = update_re.match_at(text, 0) else { break };
            let written = grp(text, &upd, 1).or_else(|| grp(text, &upd, 3)).or_else(|| grp(text, &upd, 4)).unwrap().to_vec();
            let value: Text = grp(text, &upd, 2).map(|v| v.to_vec()).unwrap_or_default();
            // an update reading the staged local would read it unset: its assignment goes into the call
            if !local_names.contains(&written) || written == temp || name_set(&value).contains(&temp) || !subset(&drop_types(name_set(&value))) {
                break;
            }
            updates.push((j, written));
        }
        let Some((j, hit)) = call else { continue };
        if updates.is_empty() {
            continue;
        }
        let ctext = &body[j].text;
        let args: Text = grp(ctext, &hit, 3).unwrap().to_vec();
        let spans = args_of(&args);
        let slots: Vec<usize> = (0..spans.len()).filter(|&k| strip(&args[spans[k].0..spans[k].1]) == &temp[..]).collect();
        if slots.len() != 1 || re(&format!(r"(?<![\w.>]){}\b", esc(&temp))).find_all(&args).len() != 1 {
            continue;
        }
        let mut others: Text = vec![];
        let mut first = true;
        for (k, &(a, b)) in spans.iter().enumerate() {
            if k != slots[0] {
                if !first {
                    others.push(' ');
                }
                first = false;
                others.extend_from_slice(&args[a..b]);
            }
        }
        let written: Vec<Text> = updates.iter().map(|(_, w)| w.clone()).collect();
        let written_set: BTreeSet<Text> = written.iter().cloned().collect();
        let read: BTreeSet<Text> = written_set.intersection(&name_set(&others)).cloned().collect();
        let mut new_values: Vec<(Text, Text)> = vec![];
        for w in &read {
            let at: Vec<usize> = updates.iter().filter(|(_, x)| x == w).map(|(u, _)| *u).collect();
            let value = if at.len() == 1 { new_value(&body[at[0]].text, w) } else { None };
            let Some(value) = value else { break };
            let mut vn = name_set(&value);
            vn.remove(w);
            if vn.iter().any(|n| written_set.contains(n)) || names(&value).contains(&temp) {
                break;
            }
            new_values.push((w.clone(), value));
        }
        if new_values.len() != read.len() {
            continue;
        }
        let later = finditer(&re(&format!(r"(?<![\w.>]){}\b", esc(&temp))), &part.clean, body[j].end, part.end).into_iter().next();
        if let Some(l) = later {
            if re(r"\s*=(?!=)").match_at(slice(&part.clean, l[1].unwrap(), part.clean.len()), 0).is_none() {
                continue;
            }
        }
        sites.push(Site { i, j, updates: updates.iter().map(|(u, _)| *u).collect(), temp, expr, args, slot: spans[slots[0]], new_values });
    }
    if sites.is_empty() {
        return vec![];
    }
    let simple = re(&format!(r"(?:{IDENT}|\w+|[\w ]+\([^()]*\)|\(\s*[\w ]+\)\s*\w+)\Z"));
    let build = |chosen: &[&Site]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for s in chosen {
            let call = &body[s.j].source;
            let call_hit = call_re.match_at(&body[s.j].text, 0).unwrap();
            let wrapped: Text = if simple.match_at(&s.expr, 0).is_some() { s.expr.clone() } else { join(&[&cs("("), &s.expr, &cs(")")]) };
            let mut pieces: Vec<Text> = vec![];
            for &(c, d) in &args_of(&s.args) {
                let arg = &s.args[c..d];
                if (c, d) == s.slot {
                    let a: String = arg.iter().collect();
                    let (t, w): (String, String) = (s.temp.iter().collect(), wrapped.iter().collect());
                    pieces.push(cs(&a.replace(&t, &w)));
                } else {
                    let mut cur = arg.to_vec();
                    for (w, value) in &s.new_values {
                        cur = read_new(&cur, w, value);
                    }
                    pieces.push(cur);
                }
            }
            let mut new_args: Text = vec![];
            for (k, p) in pieces.iter().enumerate() {
                if k > 0 {
                    new_args.push(',');
                }
                new_args.extend_from_slice(p);
            }
            let (as_, ae) = (call_hit[6].unwrap(), call_hit[7].unwrap());
            let mut block: Text = call[..as_].to_vec();
            block.extend(new_args);
            block.extend_from_slice(&call[ae..]);
            for &u in &s.updates {
                block.push('\n');
                block.extend_from_slice(&body[u].source);
            }
            block.push('\n');
            edits.push((body[s.i].start, body[s.j].end, block));
        }
        edit(source, &edits)
    };
    let mut results: Vec<(String, Text)> = vec![];
    let mut sets: Vec<Vec<&Site>> = vec![];
    if sites.len() > 1 {
        sets.push(sites.iter().collect());
    }
    for s in &sites {
        sets.push(vec![s]);
    }
    for chosen in sets {
        let text = build(&chosen);
        if text != source && !results.iter().any(|(_, t)| *t == text) {
            results.push((FAMILY.into(), text));
        }
        if results.len() >= LIMIT {
            break;
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arg_late_update.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_reading_the_staged_local_keeps_it() {
        let src = |upd: &str| format!("void f(s32 a) {{\n    s32 t;\n\n    t = a & 0xFF;\n    {upd}\n    g(t);\n}}\n");
        assert!(variants(&cs(&src("a = t;")), &cs("f")).is_empty());
        assert!(!variants(&cs(&src("a += 1;")), &cs("f")).is_empty());
    }
}
