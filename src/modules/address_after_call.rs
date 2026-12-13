//! address_after_call.py: a store whose element address is a global array's base plus a scaled index and whose value is a
//! call: the call first, the base in a pointer of its own, then the sum. `variants(source, name, header)` is complete.
use super::increment_old_value_copy::{assignment, writes};
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{group, re, slice};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use crate::pyre::DOTALL;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Seg = (usize, usize, char);
const AFTER: &str = "address_after_call";
const BEFORE: &str = "address_base_before_call";
const SCALAR: &str = r"(?:(?:unsigned|signed)\s+)?(?:char|short|int|long|float|double)|[su](?:8|16|32|64)|f(?:32|64)";
const INTEGER: &str = r"(?:(?:unsigned|signed)\s+)?(?:char|short|int|long)|[su](?:8|16|32)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    let mut space = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}
fn full(p: &str, flags: u32, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], flags, t)
}
fn keyword(t: &[char]) -> bool {
    re(&format!(r"\s*(?:if|else|for|while|do|switch|return|goto|case|default|break|continue)\b|\s*{IDENT}\s*:(?!:)")).match_at(t, 0).is_some()
}

/// (symbol, ampersand, index text, symbol first).
fn split_sum(address: &[char]) -> Option<(Text, Text, Text, bool)> {
    let (mut depth, mut cut) = (0i64, None);
    for (at, &c) in address.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if c == '+' && depth == 0 {
            if cut.is_some() {
                return None;
            }
            cut = Some(at);
        }
    }
    let cut = cut?;
    let (left, right) = (strip(&address[..cut]), strip(&address[cut + 1..]));
    let call = re(&format!(r"(?<![\w.>])(?:{IDENT})\s*\("));
    for (symbol, index, first) in [(left, right, true), (right, left, false)] {
        if let Some(h) = full(&format!(r"((?&)?)\s*({IDENT})"), 0, symbol) {
            if call.search(index, 0).is_none() && full(r"[\w\s*+\-<>()&]+", 0, index).is_some() {
                return Some((group(symbol, &h, 2).to_vec(), group(symbol, &h, 1).to_vec(), index.to_vec(), first));
            }
        }
    }
    None
}

fn globals_of(text: &[char], name: &[char]) -> Option<(Text, bool)> {
    let r = re(&format!(
        r"(?m)^[ \t]*extern[ \t]+((?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*)[ \t]+{}[ \t]*(\[[^\]]*\])?[ \t]*;",
        st(&escape(name))
    ));
    let h = r.search(text, 0)?;
    Some((squash(group(text, &h, 1)), h[4].is_some()))
}

fn fresh(source: &[char], base: &str) -> String {
    let (mut name, mut number) = (base.to_string(), 1);
    while re(&format!(r"\b{name}\b")).search(source, 0).is_some() {
        number += 1;
        name = format!("{base}{number}");
    }
    name
}

fn indent_of(clean: &[char], at: usize) -> String {
    let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let lead = &clean[line..at];
    if strip(lead).is_empty() { st(lead) } else { "    ".to_string() }
}

fn lines(clean: &[char], begin: usize, stop: usize) -> (usize, usize) {
    let line = clean[..begin].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let start = if strip(&clean[line..begin]).is_empty() { line } else { begin };
    let tail = re(r"[ \t]*\n").match_at(super::pattern_repairs::slice_from(clean, stop + 1), 0);
    (start, stop + 1 + tail.map_or(0, |t| t[1].unwrap()))
}

fn real_call(text: &[char]) -> bool {
    re(&format!(r"(?<![\w.>])({IDENT})\s*\(")).find_all(text).iter().any(|m| {
        let n = group(text, m, 1);
        n != cs("sizeof").as_slice() && !n.starts_with(&cs("M2C_"))
    })
}

/// (pointer, address, type or none, access template with `{p}`, index of the statement before).
type Site = (Text, Text, Option<Text>, String, Option<usize>);

fn inside(left: &[char]) -> Option<Site> {
    let s0 = format!(r"M2C_FIELD\(\s*\(\s*({IDENT})\s*=\s*(.+?)\s*\)\s*,\s*({SCALAR})\s*\*\s*,\s*([^,()]+?)\s*\)");
    if let Some(h) = full(&s0, DOTALL, left) {
        let (t, o) = (group(left, &h, 3), group(left, &h, 4));
        return Some((group(left, &h, 1).to_vec(), group(left, &h, 2).to_vec(), Some(t.to_vec()), format!("M2C_FIELD({{p}}, {} *, {})", st(t), st(o)), None));
    }
    let s1 = format!(r"\*\s*\(\s*({IDENT})\s*=\s*(.+?)\s*\)");
    if let Some(h) = full(&s1, DOTALL, left) {
        return Some((group(left, &h, 1).to_vec(), group(left, &h, 2).to_vec(), None, "*{p}".to_string(), None));
    }
    None
}

fn before(clean: &[char], segments: &[Seg], index: usize, first: usize, left: &[char]) -> Option<Site> {
    if (index as isize) - 1 < first as isize {
        return None;
    }
    let (b, s, mark) = segments[index - 1];
    let previous = strip(slice(clean, b, s));
    let assigned = if mark == ';' && !keyword(previous) { assignment(previous) } else { None };
    let (pointer, address) = assigned?;
    full(IDENT, 0, &pointer)?;
    let pats = [
        format!(r"M2C_FIELD\(\s*({IDENT})\s*,\s*({SCALAR})\s*\*\s*,\s*([^,()]+?)\s*\)"),
        format!(r"\*\s*({IDENT})"),
        format!(r"({IDENT})\s*\[\s*([^\]]+)\s*\]"),
    ];
    for (number, p) in pats.iter().enumerate() {
        if let Some(h) = full(p, 0, left) {
            if group(left, &h, 1) == pointer.as_slice() {
                let (access, t) = match number {
                    0 => (format!("M2C_FIELD({{p}}, {} *, {})", st(group(left, &h, 2)), st(group(left, &h, 3))), Some(group(left, &h, 2).to_vec())),
                    1 => ("*{p}".to_string(), None),
                    _ => (format!("{{p}}[{}]", st(group(left, &h, 2))), None),
                };
                return Some((pointer, address, t, access, Some(index - 1)));
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn rewrite(
    source: &[char],
    part: &super::integer_repair_support::View,
    segments: &[Seg],
    index: usize,
    site: Site,
    right: &[char],
    declared: &BTreeMap<Text, (Text, Text)>,
    params: &BTreeMap<Text, (Text, Text)>,
    context: &[char],
    body: &[char],
) -> Vec<(&'static str, Text)> {
    let clean = &part.clean;
    let (pointer, address, kind, access, previous) = site;
    match declared.get(&pointer) {
        Some(d) if d.1 == cs("*") => {}
        _ => return vec![],
    }
    let Some((symbol, amp, offset, symbol_first)) = split_sum(strip(&squash(&address))) else { return vec![] };
    if !real_call(right) {
        return vec![];
    }
    if declared.contains_key(&symbol) || params.contains_key(&symbol) || symbol == pointer {
        return vec![];
    }
    let Some(found) = globals_of(context, &symbol) else { return vec![] };
    if found.1 == !amp.is_empty() {
        // `bool(found[1]) == bool(amp)`: an array is named as itself, a scalar by its address
        return vec![];
    }
    let element = found.0;
    let kind = match kind {
        Some(k) => k,
        None => {
            let k = squash(&declared[&pointer].0);
            if full(SCALAR, 0, &k).is_none() {
                return vec![];
            }
            k
        }
    };
    for m in re(&format!(r"(?<![\w.]){IDENT}")).find_all(&offset) {
        let each = group(&offset, &m, 0).to_vec();
        let Some(known) = declared.get(&each).or_else(|| params.get(&each)) else { return vec![] };
        if !known.1.is_empty() {
            return vec![];
        }
        let ty = st(&squash(&known.0)).replace("const ", "");
        if full(INTEGER, 0, &cs(&ty)).is_none() {
            return vec![];
        }
        if address_taken(body, &each) || writes(right, &each) {
            return vec![];
        }
    }
    if re(&format!(r"(?<![\w.>]){}\b", st(&escape(&pointer)))).search(right, 0).is_some() {
        return vec![];
    }
    let (store_begin, store_stop, _) = segments[index];
    let value = fresh(source, "call_value");
    let base = fresh(source, "table_base");
    let (o, b) = (st(&offset), &base);
    let sum_text = if symbol_first { format!("{b} + {o}") } else { format!("{o} + {b}") };
    let anchor = segments[previous.unwrap_or(index)];
    let indent = indent_of(clean, anchor.0);
    let ps = st(&pointer);
    let store = format!("{} = {value};", access.replace("{p}", &ps));
    let start = lines(clean, anchor.0, anchor.1).0;
    let end = lines(clean, store_begin, store_stop).1;
    let right_text = st(strip(right));
    let base_set = format!("{b} = {}{};", st(&amp), st(&symbol));
    let declare = (part.opening + 1, part.opening + 1, cs(&format!("\n{indent}{} {value};\n{indent}{} *{b};", st(&kind), st(&element))));
    let mut out = vec![];
    let call = format!("{value} = {right_text};");
    for (family, order) in [(AFTER, [call.clone(), base_set.clone()]), (BEFORE, [base_set.clone(), call.clone()])] {
        let mut block: String = [order[0].clone(), order[1].clone(), format!("{ps} = {sum_text};"), store.clone()]
            .iter()
            .map(|l| format!("{indent}{l}\n"))
            .collect();
        if start == store_begin || previous.is_some_and(|p| start == segments[p].0) {
            block = block[indent.len()..].to_string();
        }
        out.push((family, edit(source, &[declare.clone(), (start, end, cs(&block))])));
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile|goto)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let segments = crate::scan::segments(clean, part.opening as isize + 1, part.end as isize - 1).unwrap_or_default();
    let mut declared: BTreeMap<Text, (Text, Text)> = BTreeMap::new();
    let mut params: BTreeMap<Text, (Text, Text)> = BTreeMap::new();
    let headr = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*\{{", st(&escape(name)))).search(slice(clean, 0, part.opening + 1), 0);
    if let Some(h) = headr {
        let list = slice(clean, h[2].unwrap(), h[3].unwrap());
        for arg in list.split(|&c| c == ',') {
            if let Some(w) = full(&format!(r"\s*((?:(?:unsigned|signed|const)\s+)*{IDENT})\s*(\**)\s*({IDENT})\s*"), 0, arg) {
                params.insert(group(arg, &w, 3).to_vec(), (group(arg, &w, 1).to_vec(), group(arg, &w, 2).to_vec()));
            }
        }
    }
    let mut first = 0;
    for &(begin, stop, mark) in &segments {
        let hit = if mark == ';' {
            full(&format!(r"((?:(?:static|const|unsigned|signed)\s+)*{IDENT})\s*(\**)\s*({IDENT})"), 0, strip(slice(clean, begin, stop)))
        } else {
            None
        };
        let Some(h) = hit else { break };
        if keyword(slice(clean, begin, stop)) {
            break;
        }
        let t = strip(slice(clean, begin, stop));
        declared.insert(group(t, &h, 3).to_vec(), (group(t, &h, 1).to_vec(), group(t, &h, 2).to_vec()));
        first += 1;
    }
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let body = slice(clean, part.opening + 1, part.end - 1);
    let mut results: Vec<(&'static str, Text)> = vec![];
    for index in first..segments.len() {
        let (begin, stop, mark) = segments[index];
        let text = slice(clean, begin, stop);
        if mark != ';' || keyword(text) {
            continue;
        }
        let Some((left, right)) = assignment(strip(text)) else { continue };
        let site = inside(&left).or_else(|| before(clean, &segments, index, first, &left));
        if let Some(site) = site {
            results.extend(rewrite(source, &part, &segments, index, site, &right, &declared, &params, &context, body));
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (family, text) in results {
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((family.to_string(), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "address_after_call.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
