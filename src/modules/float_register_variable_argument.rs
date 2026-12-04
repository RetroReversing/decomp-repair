//! float_register_variable_argument.py: a float m2c kept in integer variables on its way to an integer register: the
//! variable, its data and the parameter are `f32`. Public: [`moved_floats`], [`variants`]`(source, name, asm)`.
//! `Err(())` (answered `ni`) only where the Python raises (`int(x, 0)` rejects a decimal literal with a leading zero).
use super::csource::{blank, find, splitlines};
use super::float_bit_argument_repairs::{float_text, prototypes};
use super::integer_repair_support::{edit, split_args};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::cs;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "float_register_variable_argument";
const IDENT: &str = r"[A-Za-z_]\w*";
const WORD: &str = r"(?:s32|u32|int|M2C_UNK32|M2C_UNK)";
const BITS: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const ENDS: [&str; 16] = ["j", "jr", "b", "beq", "bne", "beqz", "bnez", "blez", "bgtz", "bltz", "bgez", "bc1t", "bc1f", "beql", "bnel", "jalr"];
const TYPE_WORDS: [&str; 9] = ["signed", "unsigned", "const", "s32", "u32", "int", "long", "M2C_UNK", "M2C_UNK32"];
const INTEGER_PARAMETER: &str = r"\s*(?:(?:signed|unsigned|const)\s+)*(?:s32|u32|int|long|M2C_UNK|M2C_UNK32|unsigned)(?:\s+[A-Za-z_]\w*)?\s*";

fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}

/// `moved_floats(asm)`: `{callee: {argument positions an `mfc1 $aN` fills before one of its `jal`s}}`.
pub fn moved_floats(asm: &[char]) -> BTreeMap<Text, BTreeSet<usize>> {
    let line_re = re(r"^\s*(?:/\*.*?\*/)?\s*(?P<op>[a-z][\w.]*)\s*(?P<args>[^\n]*)$");
    let reg = re(r"\$a([1-3])\s*,");
    let mut found: BTreeMap<Text, BTreeSet<usize>> = BTreeMap::new();
    let mut filled: BTreeSet<usize> = BTreeSet::new();
    let mut pending: Text = vec![];
    for line in splitlines(asm) {
        let Some(h) = line_re.match_at(line, 0) else {
            filled.clear();
            continue;
        };
        let op: String = line[h[2].unwrap()..h[3].unwrap()].iter().collect();
        let args = strip(&line[h[4].unwrap()..h[5].unwrap()]).to_vec();
        if op == "mfc1" {
            if let Some(r) = reg.match_at(&args, 0) {
                filled.insert((args[r[2].unwrap()].to_digit(10).unwrap()) as usize);
            }
        }
        if !pending.is_empty() {
            found.entry(pending.clone()).or_default().extend(filled.iter().copied());
            filled.clear();
            pending.clear();
        } else if op == "jal" {
            pending = args;
        } else if ENDS.contains(&op.as_str()) {
            filled.clear();
        }
    }
    found.into_iter().filter(|(_, p)| !p.is_empty()).collect()
}

fn trim(clean: &[char], mut a: usize, mut b: usize) -> (usize, usize) {
    while a < b && py_isspace(clean[a]) {
        a += 1;
    }
    while b > a && py_isspace(clean[b - 1]) {
        b -= 1;
    }
    match re(r"^\(\s*(?:s32|u32|int)\s*\)\s*").match_at(&clean[a..b], 0) {
        Some(c) => (a + c[1].unwrap(), b),
        None => (a, b),
    }
}

fn words(clean: &[char], symbol: &[char]) -> Option<(usize, usize)> {
    let p = re_m(&format!(r"^[ \t]*extern[ \t]+({WORD})[ \t]+{}[ \t]*;", symbol.iter().collect::<String>()));
    let hits = p.find_all(clean);
    if hits.len() == 1 { Some((hits[0][2].unwrap(), hits[0][3].unwrap())) } else { None }
}

fn calls_of(clean: &[char], callee: &[char], opening: usize, end: usize) -> Option<Vec<Vec<(usize, usize)>>> {
    let mut calls = vec![];
    let region = slice(clean, opening, end);
    let r = re(&format!(r"(?<![\w.>]){}\s*\(", super::escape(callee).iter().collect::<String>()));
    for h in finditer(&r, region, 0, region.len()) {
        let start = opening + h[1].unwrap() - 1;
        let c = close(clean, start, '(', ')').filter(|&c| c != 0)?;
        let args = split_args(slice(clean, start + 1, c - 1));
        calls.push(args.into_iter().map(|(a, b)| (start + 1 + a, start + 1 + b)).collect());
    }
    Some(calls)
}

fn bits(t: &[char]) -> R<Option<String>> {
    Ok(int0(t)?.and_then(float_text))
}

type Spans = Vec<(usize, usize)>;

fn push_set(map: &mut Vec<(Text, Spans)>, key: &[char], spans: &[(usize, usize)]) {
    match map.iter_mut().find(|(k, _)| k == key) {
        Some(e) => {
            for s in spans {
                if !e.1.contains(s) {
                    e.1.push(*s);
                }
            }
        }
        None => {
            let mut v: Spans = vec![];
            for s in spans {
                if !v.contains(s) {
                    v.push(*s);
                }
            }
            map.push((key.to_vec(), v));
        }
    }
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    let positions = moved_floats(asm);
    let span = find(source, name);
    let (true, Some(span)) = (!positions.is_empty(), span) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return Ok(vec![]) };
    let mut edits: BTreeMap<(usize, usize), Text> = BTreeMap::new();
    let mut values: Vec<(Text, Spans)> = vec![]; // value -> its spans (a list, repeats kept)
    let mut value_lists: Vec<(Text, Spans)> = vec![];
    for (callee, (low, high)) in prototypes(&clean, span) {
        if callee == name {
            continue;
        }
        let Some(pos) = positions.get(&callee) else { continue };
        let params: Spans = split_args(&clean[low..high]).into_iter().map(|(a, b)| (low + a, low + b)).collect();
        let calls = match calls_of(&clean, &callee, opening, span.1) {
            Some(c) if !c.is_empty() => c,
            _ => continue,
        };
        if calls.iter().any(|a| a.len() != params.len()) {
            continue;
        }
        for &index in pos {
            if index >= params.len() || !full(INTEGER_PARAMETER, &clean[params[index].0..params[index].1]) {
                continue;
            }
            let mut literals: Vec<(usize, usize, String)> = vec![];
            let mut named: Vec<(Text, (usize, usize), (usize, usize))> = vec![];
            let mut ok = true;
            for args in &calls {
                let (a, b) = trim(&clean, args[index].0, args[index].1);
                let text = &clean[a..b];
                if full(BITS, text) {
                    if let Some(f) = bits(text)? {
                        literals.push((a, b, f));
                        continue;
                    }
                }
                if full(IDENT, text) {
                    named.push((text.to_vec(), (a, b), args[index]));
                } else {
                    ok = false;
                    break;
                }
            }
            if !ok || named.is_empty() {
                continue;
            }
            let ptext = &clean[params[index].0..params[index].1];
            let last = ptext.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).last().unwrap();
            let lead: Text = ptext.iter().copied().take_while(|&c| py_isspace(c)).collect();
            let mut rep = lead;
            rep.extend(cs("f32"));
            if !TYPE_WORDS.iter().any(|w| cs(w) == last) {
                rep.push(' ');
                rep.extend_from_slice(last);
            }
            edits.insert(params[index], rep);
            for (a, b, t) in literals {
                edits.insert((a, b), cs(&t));
            }
            for (value, at, whole) in named {
                match value_lists.iter_mut().find(|(k, _)| *k == value) {
                    Some(e) => e.1.push(at),
                    None => value_lists.push((value.clone(), vec![at])),
                }
                let gap = &clean[whole.0..at.0];
                let stripped_len = gap.iter().skip_while(|&&c| py_isspace(c)).count();
                if gap.iter().any(|&c| !py_isspace(c)) {
                    edits.insert((whole.0 + gap.len() - stripped_len, at.0), vec![]);
                }
            }
        }
    }
    if value_lists.is_empty() {
        return Ok(vec![]);
    }
    for (k, s) in value_lists {
        values.push((k, s));
    }
    let body = &clean[opening..span.1.min(clean.len())];
    let mut symbols: Vec<(Text, Spans)> = vec![];
    for (value, spans) in &values {
        let v: String = value.iter().collect();
        let declared = re_m(&format!(r"^[ \t]*({WORD})[ \t]+{v}[ \t]*;")).search(body, 0);
        let Some(declared) = declared else {
            push_set(&mut symbols, value, spans);
            continue;
        };
        let mut allowed: BTreeSet<(usize, usize)> = spans.iter().copied().collect();
        let store_re = re(&format!(r"(?<![\w.>]){v}\s*=\s*({IDENT}|0[xX][0-9a-fA-F]+)\s*;"));
        for st in finditer(&store_re, body, 0, body.len()) {
            allowed.insert((opening + st[0].unwrap(), opening + st[0].unwrap() + value.len()));
            let right = (opening + st[2].unwrap(), opening + st[3].unwrap());
            let g = &body[st[2].unwrap()..st[3].unwrap()];
            if full(BITS, g) {
                match bits(g)? {
                    None => return Ok(vec![]),
                    Some(f) => {
                        edits.insert(right, cs(&f));
                    }
                }
            } else {
                push_set(&mut symbols, g, &[right]);
            }
        }
        let uses_re = re(&format!(r"(?<![\w.>]){v}(?!\w)"));
        let (ds, de) = (declared[0].unwrap(), declared[1].unwrap());
        let uses: BTreeSet<(usize, usize)> = finditer(&uses_re, body, 0, body.len())
            .iter()
            .filter(|u| !(ds <= u[0].unwrap() && u[0].unwrap() < de))
            .map(|u| (opening + u[0].unwrap(), opening + u[1].unwrap()))
            .collect();
        if uses.iter().any(|u| !allowed.contains(u)) {
            return Ok(vec![]);
        }
        edits.insert((opening + declared[2].unwrap(), opening + declared[3].unwrap()), cs("f32"));
    }
    for (symbol, allowed) in &symbols {
        let kind = words(&clean, symbol);
        let sy: String = symbol.iter().collect();
        let uses_re = re(&format!(r"(?<![\w.>]){sy}(?!\w)"));
        let uses: BTreeSet<(usize, usize)> = finditer(&uses_re, body, 0, body.len()).iter().map(|u| (opening + u[0].unwrap(), opening + u[1].unwrap())).collect();
        let Some(kind) = kind else { return Ok(vec![]) };
        if uses.iter().any(|u| !allowed.contains(u)) {
            return Ok(vec![]);
        }
        edits.insert(kind, cs("f32"));
    }
    let list: Vec<Edit> = edits.into_iter().map(|((a, b), t)| (a, b, t)).collect();
    Ok(vec![(FAMILY.to_string(), edit(source, &list))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_register_variable_argument.variants" => {
            let asm = if a.len() < 3 || a[2] == "none" { vec![] } else { text(a[2]) };
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
