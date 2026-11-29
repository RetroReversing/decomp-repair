//! equal_value_flow.py: must-equal scalar values across explicit CFG edges (`variants`, `macros_safe`, `changed`, `transfer`, `analyze`...).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH`, or a place where the Python raises
//! (`ValueError` from `statement_end`/`condition`), is handed back (`ni`).
//! Facts are an insertion-ordered map (Python dict); a node's successors iterate in ascending order (Python sets of small ints do).
use super::csource::blank;
use super::integer_repair_support::{edit, refs, Decl, IDENT};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, rstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::DOTALL;
use std::collections::{BTreeSet, VecDeque};

const LIMIT: usize = 8;
const MAX_FACTS: usize = 512;
const MAX_WORK: usize = 200000;
const M2C_PRELUDE: [&str; 6] = ["M2C_FIELD", "M2C_BITWISE", "M2C_UNK", "M2C_ERROR", "M2C_CARRY", "M2C_OVERFLOW"];
const FAM: [&str; 2] = ["cfg_equal_value_increment", "cfg_equal_value_alias"];

pub type Key = (Text, Text);
/// The local names and their types in declaration order (a Python dict).
pub type Types = Vec<(Text, Text)>;

/// An insertion-ordered dict from a pair of names to a delta.
#[derive(Clone, Debug, Default)]
pub struct Facts(pub Vec<(Key, i128)>);

impl Facts {
    pub fn get(&self, k: &Key) -> Option<i128> {
        self.0.iter().find(|(x, _)| x == k).map(|e| e.1)
    }
    pub fn set(&mut self, k: Key, v: i128) {
        match self.0.iter_mut().find(|(x, _)| *x == k) {
            Some(e) => e.1 = v,
            None => self.0.push((k, v)),
        }
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    fn same(&self, o: &Facts) -> bool {
        self.len() == o.len() && self.0.iter().all(|(k, v)| o.get(k) == Some(*v))
    }
}

fn type_of<'a>(types: &'a Types, n: &[char]) -> Option<&'a Text> {
    types.iter().find(|(k, _)| k == n).map(|e| &e.1)
}

fn bits_of(t: Option<&Text>) -> Option<u32> {
    let t = t?;
    for (k, v) in [("u8", 8), ("unsigned char", 8), ("u16", 16), ("unsigned short", 16), ("u32", 32), ("unsigned int", 32)] {
        if cs(k) == *t {
            return Some(v);
        }
    }
    None
}

/// `canonical(a, b, delta, types)`.
pub fn canonical(a: &[char], b: &[char], mut delta: i128, types: &Types) -> Option<(Key, i128)> {
    if a == b || type_of(types, a) != type_of(types, b) {
        return None;
    }
    let bits = bits_of(type_of(types, a));
    match bits {
        Some(n) => delta = delta.rem_euclid(1i128 << n),
        None if delta != 0 => return None,
        None => {}
    }
    let (mut a, mut b) = (a.to_vec(), b.to_vec());
    if a > b {
        std::mem::swap(&mut a, &mut b);
        delta = -delta;
        if let Some(n) = bits {
            delta = delta.rem_euclid(1i128 << n);
        }
    }
    Some(((a, b), delta))
}

/// `changed(text, names)`.
pub fn changed(text: &[char], names: &[Text]) -> BTreeSet<Text> {
    let mut out = BTreeSet::new();
    for n in names {
        let e = esc(n);
        let p = format!(r"(?<![\w.>]){e}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))|(?:\+\+|--)\s*\b{e}\b");
        if re(&p).search(text, 0).is_some() {
            out.insert(n.clone());
        }
    }
    out
}

fn names_of(types: &Types) -> Vec<Text> {
    types.iter().map(|e| e.0.clone()).collect()
}

fn rstrip_semicolons(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && t[e - 1] == ';' {
        e -= 1;
    }
    &t[..e]
}

/// `transfer(facts, text, types)`.
pub fn transfer(facts: &Facts, text: &[char], types: &Types) -> Facts {
    let text = strip(rstrip_semicolons(strip(text)));
    let writes = changed(text, &names_of(types));
    let mut result = Facts(facts.0.iter().filter(|((a, b), _)| !writes.contains(a) && !writes.contains(b)).cloned().collect());
    let assign = fullmatch(&[&cs(&format!(r"({IDENT})\s*=\s*({IDENT})(?:\s*([+-])\s*1)?"))], 0, text);
    let update = fullmatch(&[&cs(&format!(r"(?:\+\+\s*({IDENT})|({IDENT})\s*\+\+|--\s*({IDENT})|({IDENT})\s*--|({IDENT})\s*([+-])=\s*1)"))], 0, text);
    let prefix = fullmatch(&[&cs(&format!(r"({IDENT})\s*=\s*(\+\+|--)\s*({IDENT})"))], 0, text);
    let g = |m: &Vec<Option<usize>>, k: usize| -> Option<Text> {
        match (m.get(2 * k).copied().flatten(), m.get(2 * k + 1).copied().flatten()) {
            (Some(a), Some(b)) => Some(text[a..b].to_vec()),
            _ => None,
        }
    };
    let (mut dest, mut base): (Option<Text>, Option<Text>) = (None, None);
    let mut delta: i128 = 0;
    if let Some(a) = &assign {
        dest = g(a, 1);
        base = g(a, 2);
        delta = match g(a, 3) {
            Some(s) if s == ['+'] => 1,
            Some(s) if s == ['-'] => -1,
            _ => 0,
        };
    }
    let mut source_facts = facts.clone();
    if update.is_some() || prefix.is_some() {
        let variable: Text = if let Some(p) = &prefix {
            g(p, 3).unwrap()
        } else {
            let u = update.as_ref().unwrap();
            (1..=5).find_map(|i| g(u, i).filter(|t| !t.is_empty())).unwrap()
        };
        let step: i128 = if let Some(p) = &prefix {
            if g(p, 2).unwrap() == ['+', '+'] { 1 } else { -1 }
        } else {
            let u = update.as_ref().unwrap();
            let nz = |k: usize| g(u, k).map_or(false, |t| !t.is_empty());
            if nz(1) || nz(2) || g(u, 6) == Some(vec!['+']) { 1 } else { -1 }
        };
        for ((a, b), value) in &facts.0 {
            if *a != variable && *b != variable {
                continue;
            }
            let d = value + if *a == variable { step } else { -step };
            if let Some((k, v)) = canonical(a, b, d, types) {
                result.set(k, v);
            }
        }
        if let Some(p) = &prefix {
            dest = g(p, 1);
            base = Some(variable);
            delta = 0;
            source_facts = result.clone();
        }
    }
    let has = |t: &Option<Text>| t.as_ref().map_or(false, |n| types.iter().any(|(k, _)| k == n));
    if has(&dest) && has(&base) && dest != base {
        let (d, b) = (dest.clone().unwrap(), base.clone().unwrap());
        if let Some((k, v)) = canonical(&d, &b, delta, types) {
            result.set(k, v);
        }
        for ((a, bb), value) in &source_facts.0 {
            let other = if *a == b { Some(bb) } else if *bb == b { Some(a) } else { None };
            if let Some(o) = other {
                if !o.is_empty() && *o != d {
                    let dd = delta + if *a == b { *value } else { -*value };
                    if let Some((k, v)) = canonical(&d, o, dd, types) {
                        result.set(k, v);
                    }
                }
            }
        }
    } else if dest == base && delta != 0 {
        let d = dest.unwrap();
        for ((a, b), value) in &source_facts.0 {
            if *a == d || *b == d {
                let dd = value + if *a == d { delta } else { -delta };
                if let Some((k, v)) = canonical(a, b, dd, types) {
                    result.set(k, v);
                }
            }
        }
    }
    result
}

/// `macros_safe(source, header, body, names)`.
pub fn macros_safe(source: &[char], header: &[char], body: &[char], names: &[Text]) -> bool {
    let both = joined(source, header);
    let definitions: Vec<(Text, Text)> = finditer(&re_m(&format!(r"^\s*#\s*define[ \t]+({IDENT})([^\n]*)")), &both, 0, both.len())
        .iter()
        .map(|m| (group(&both, m, 1).to_vec(), group(&both, m, 2).to_vec()))
        .collect();
    let bad = re(&format!(r"[;{{}}#=&\\]|\+\+|--|\b(?:goto|return|break|continue|setjmp|longjmp)\b|\b{IDENT}\s*\("));
    for (macro_, expression) in &definitions {
        if word_re(macro_).search(body, 0).is_none() {
            continue;
        }
        if M2C_PRELUDE.iter().any(|p| cs(p) == *macro_) {
            continue;
        }
        if names.contains(macro_) {
            return false;
        }
        if definitions.iter().any(|(other, _)| word_re(other).search(expression, 0).is_some()) {
            return false;
        }
        let mut expression: &[char] = expression;
        if expression.first() == Some(&'(') {
            let Some(p) = re(r"\([^()]*\)").match_at(expression, 0) else { return false };
            expression = &expression[p[1].unwrap()..];
        }
        if bad.search(expression, 0).is_some() || names.iter().any(|n| word_re(n).search(expression, 0).is_some()) {
            return false;
        }
    }
    true
}

pub struct Analysis {
    pub flow: Flow,
    pub types: Types,
    pub incoming: Vec<Option<Facts>>,
}

/// `analyze(source, name, header='')`.
pub fn analyze(source: &[char], name: &[char], header: &[char]) -> Result<Option<Analysis>, Bail> {
    let Some(mut flow) = analyze_checked(source, name, None, false)? else { return Ok(None) };
    let Some(entry) = flow.entry else { return Ok(None) };
    if flow.locals.len() > 96 {
        return Ok(None);
    }
    let (opening, pend) = (flow.part.opening, flow.part.end);
    let region: Text = flow.part.clean[opening..pend].to_vec();
    for hit in re(r"\bdo\b").find_all(&region) {
        let start = opening + hit[1].unwrap();
        let body = flow.skip(start, pend);
        let Some(stop) = flow.statement_end_at(body, pend)? else { return Err(Bail) };
        let clean = flow.part.clean.clone();
        let Some(c) = clean.iter().skip(stop).position(|&c| c == '(').map(|p| p + stop) else { return Err(Bail) };
        let Some(e) = close_paren(&clean, c) else { return Err(Bail) };
        if strip(&clean[c + 1..e - 1]) == ['0'] {
            if let Some(i) = flow.nodes.iter().position(|n| n.start <= c + 1 && c + 1 < n.end) {
                let keep: BTreeSet<usize> = flow.nodes[i].successors.iter().copied().filter(|&s| !(body <= flow.nodes[s].start && flow.nodes[s].start < stop)).collect();
                flow.nodes[i].successors = keep;
            }
        }
    }
    let mut types: Types = vec![];
    for d in &flow.locals {
        let (n, t) = (d.name(&flow.part).to_vec(), d.type_(&flow.part).to_vec());
        match types.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => types.push((n, t)),
        }
    }
    if !macros_safe(source, header, flow.part.body(), &names_of(&types)) {
        return Ok(None);
    }
    let mut incoming: Vec<Option<Facts>> = vec![None; flow.nodes.len()];
    incoming[entry] = Some(Facts::default());
    let mut pending: VecDeque<usize> = VecDeque::from([entry]);
    let (mut steps, mut work) = (0usize, 0usize);
    while let Some(index) = pending.pop_front() {
        let node = &flow.nodes[index];
        let inc = incoming[index].clone().unwrap();
        let outgoing = transfer(&inc, &flow.part.clean[node.start..node.end], &types);
        work += inc.len() + outgoing.len() + 1;
        if outgoing.len() > MAX_FACTS || work > MAX_WORK {
            return Ok(None);
        }
        for &nxt in &node.successors {
            let merged = match &incoming[nxt] {
                None => outgoing.clone(),
                Some(old) => Facts(old.0.iter().filter(|(k, v)| outgoing.get(k) == Some(*v)).cloned().collect()),
            };
            let differs = match &incoming[nxt] {
                None => true,
                Some(old) => !old.same(&merged),
            };
            if differs {
                incoming[nxt] = Some(merged);
                pending.push_back(nxt);
            }
        }
        steps += 1;
        if steps > flow.nodes.len() * 128 {
            return Ok(None);
        }
    }
    Ok(Some(Analysis { flow, types, incoming }))
}

/// `statement_span(source, start, end)`.
pub fn statement_span(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let left = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let right = source[end..].iter().position(|&c| c == '\n').map_or(source.len(), |p| p + end);
    if strip(&source[left..start]).is_empty() && strip(&source[end..right.max(end)]).is_empty() {
        return (left, (right + 1).min(source.len()));
    }
    (start, end)
}

fn ordinary_scalar_types(context: &[char]) -> BTreeSet<Text> {
    let expected: [(&str, &[&str]); 6] = [
        ("s8", &["signed char"]),
        ("u8", &["unsigned char"]),
        ("s16", &["short", "signed short", "short int", "signed short int"]),
        ("u16", &["unsigned short", "unsigned short int"]),
        ("s32", &["int", "signed", "signed int"]),
        ("u32", &["unsigned", "unsigned int"]),
    ];
    let mut macros: BTreeSet<Text> = BTreeSet::new();
    for m in finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")), context, 0, context.len()) {
        macros.insert(group(context, &m, 1).to_vec());
    }
    if ["signed", "unsigned", "int", "char", "short"].iter().any(|k| macros.contains(&cs(k))) {
        return BTreeSet::new();
    }
    let mut result: BTreeSet<Text> = ["int", "signed int", "unsigned int", "char", "signed char", "unsigned char", "short", "signed short", "unsigned short"].iter().map(|s| cs(s)).collect();
    let mut depth = 0i64;
    for hit in re(r"\btypedef\s+([A-Za-z_\s]+?)\s+([su](?:8|16|32))\s*;|[{}]").find_all(context) {
        let whole = &context[hit[0].unwrap()..hit[1].unwrap()];
        if whole == ['{'] {
            depth += 1;
        } else if whole == ['}'] {
            depth -= 1;
        } else if depth == 0 {
            let alias = group(context, &hit, 2);
            let spelled = collapse(group(context, &hit, 1));
            if !macros.contains(alias) && expected.iter().any(|(k, v)| cs(k) == alias && v.iter().any(|s| cs(s) == spelled)) {
                result.insert(alias.to_vec());
            }
        }
    }
    result
}

fn initialized_locals(flow: &Flow) -> Option<BTreeSet<Text>> {
    let names: Vec<&Text> = flow.names.iter().collect();
    let bit = |n: &[char]| names.iter().position(|x| x[..] == *n).map(|i| 1u128 << i);
    let mut reachable: BTreeSet<usize> = BTreeSet::new();
    let mut pending = vec![flow.entry?];
    while let Some(i) = pending.pop() {
        if !reachable.insert(i) {
            continue;
        }
        pending.extend(flow.nodes[i].successors.iter().copied());
    }
    let mut predecessors: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); flow.nodes.len()];
    for &i in &reachable {
        for &n in &flow.nodes[i].successors {
            predecessors[n].insert(i);
        }
    }
    let full: u128 = if names.len() >= 128 { u128::MAX } else { (1u128 << names.len()) - 1 };
    let mut incoming = vec![full; flow.nodes.len()];
    let mut outgoing = incoming.clone();
    let mut queue: VecDeque<usize> = reachable.iter().copied().collect();
    let mut queued: BTreeSet<usize> = reachable.clone();
    let assign = cs(&format!(r"\s*({IDENT})\s*=(?!=).*;\s*"));
    let mut work = 0usize;
    while let Some(i) = queue.pop_front() {
        queued.remove(&i);
        let node = &flow.nodes[i];
        let mut prior = if i != flow.entry? && !predecessors[i].is_empty() { full } else { 0 };
        for &p in &predecessors[i] {
            prior &= outgoing[p];
        }
        let killed: u128 = node.defines.iter().map(|n| bit(n).unwrap_or(0)).sum();
        let text = &flow.part.clean[node.start..node.end];
        let assigned = match fullmatch(&[&assign], DOTALL, text) {
            Some(m) => bit(group(text, &m, 1)).unwrap_or(0),
            None => 0,
        };
        let after = (prior & !killed) | assigned;
        incoming[i] = prior;
        if outgoing[i] != after {
            outgoing[i] = after;
            for &n in &node.successors {
                if !queued.contains(&n) {
                    queue.push_back(n);
                    queued.insert(n);
                }
            }
        }
        work += 1 + predecessors[i].len();
        if work > MAX_WORK {
            return None;
        }
    }
    Some(
        names
            .iter()
            .filter(|n| reachable.iter().all(|&i| !flow.nodes[i].uses.contains(**n) || incoming[i] & bit(n).unwrap() != 0))
            .map(|n| (*n).clone())
            .collect(),
    )
}

fn alias_variants(source: &[char], a: &Analysis, header: &[char]) -> Vec<(&'static str, Text)> {
    let (flow, types, incoming) = (&a.flow, &a.types, &a.incoming);
    let part = &flow.part;
    let clean = &part.clean;
    let body = part.body();
    if re(r"\b(?:_asm|__asm|__builtin_[A-Za-z_]\w*|__attribute__|__declspec|typeof|__typeof|__typeof__|auto|decltype|using|typedef|try|catch|throw|__try|__except|__finally|__leave)\b").search(body, 0).is_some()
        || re(r"\(\s*\{").search(body, 0).is_some()
    {
        return vec![];
    }
    let context = blank(&joined(source, header));
    let outside = [&clean[..part.opening], &clean[part.end.min(clean.len())..], &blank(header)[..]].concat();
    if outside.contains(&'&') {
        return vec![];
    }
    if re_m(r"^\s*#\s*(?:include|include_next|import|if|ifdef|ifndef|elif|else|endif)\b|^\s*#\s*define[^\n]*&|^\s*(?:export\s+)?(?:import|module)\b").search(&context, 0).is_some() {
        return vec![];
    }
    let reference = format!(r"(?:^|[;{{}}(,])\s*(?:(?:const|volatile|signed|unsigned)\s+)*{IDENT}(?:\s+{IDENT})?\s*(?:\(\s*)?&&?\s*(?:{IDENT})?\s*\)?\s*(?=[;,)=])");
    if re_m(&reference).search(&context, 0).is_some() || re(r"\[[^\]\n]*&[^\]\n]*\]").search(body, 0).is_some() {
        return vec![];
    }
    let scalar_types = ordinary_scalar_types(&context);
    let mut declarations: Vec<(Text, &Decl)> = vec![];
    for d in &flow.locals {
        let before = &clean[part.opening + 1..d.start.max(part.opening + 1)];
        if before.iter().filter(|&&c| c == '{').count() == before.iter().filter(|&&c| c == '}').count() {
            let n = d.name(part).to_vec();
            match declarations.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = d,
                None => declarations.push((n, d)),
            }
        }
    }
    let decl_of = |n: &[char]| declarations.iter().find(|(k, _)| k[..] == *n).map(|e| e.1);
    let Some(initialized) = initialized_locals(flow) else { return vec![] };
    let copy_p = cs(&format!(r"\s*({IDENT})\s*=\s*({IDENT})\s*;\s*"));
    let mut result: Vec<(&'static str, Text)> = vec![];
    for (index, node) in flow.nodes.iter().enumerate() {
        let text = &clean[node.start..node.end];
        let Some(copy) = fullmatch(&[&copy_p], 0, text) else { continue };
        let (alias, base) = (group(text, &copy, 1), group(text, &copy, 2));
        let (Some(da), Some(_)) = (decl_of(alias), decl_of(base)) else { continue };
        if alias == base || type_of(types, alias) != type_of(types, base) || !type_of(types, alias).map_or(false, |t| scalar_types.contains(t)) || incoming[index].is_none() {
            continue;
        }
        if !matches!(rstrip(&clean[part.opening + 1..node.start.max(part.opening + 1)]).last(), Some(';' | '{' | '}')) {
            continue;
        }
        let one = [alias.to_vec()];
        if flow.nodes.iter().enumerate().any(|(i, n)| i != index && !changed(&clean[n.start..n.end], &one).is_empty()) {
            continue;
        }
        if !(initialized.contains(base) && initialized.contains(alias)) {
            continue;
        }
        let uses: Vec<(usize, usize)> = refs(part, da).into_iter().filter(|h| !(node.start <= h.0 && h.0 < node.end)).collect();
        if uses.is_empty() || uses.len() > 64 {
            continue;
        }
        let mut pair = (alias.to_vec(), base.to_vec());
        if pair.0 > pair.1 {
            std::mem::swap(&mut pair.0, &mut pair.1);
        }
        let mut safe = true;
        for h in &uses {
            let owner = flow.nodes.iter().position(|n| n.start <= h.0 && h.0 < n.end);
            let Some(o) = owner else {
                safe = false;
                break;
            };
            let ok = match &incoming[o] {
                Some(f) => f.get(&pair) == Some(0),
                None => false,
            };
            if !ok {
                safe = false;
                break;
            }
            let n = &flow.nodes[o];
            if !changed(&clean[n.start..n.end], &[base.to_vec()]).is_empty() {
                safe = false;
                break;
            }
        }
        if !safe {
            continue;
        }
        let s1 = statement_span(source, da.start, da.end);
        let s2 = statement_span(source, node.start, node.end);
        let mut edits: Vec<Edit> = vec![(s1.0, s1.1, vec![]), (s2.0, s2.1, vec![])];
        edits.extend(uses.iter().map(|h| (h.0, h.1, base.to_vec())));
        result.push((FAM[1], edit(source, &edits)));
        if result.len() >= 4 {
            break;
        }
    }
    result
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(a) = analyze(source, name, header)? else { return Ok(vec![]) };
    let mut out = alias_variants(source, &a, header);
    let hit_p = cs(&format!(r"\s*(?:\+\+\s*({IDENT})|({IDENT})\s*\+\+|({IDENT})\s*\+=\s*1)\s*;\s*"));
    for (node, facts) in a.flow.nodes.iter().zip(&a.incoming) {
        let Some(facts) = facts else { continue };
        if facts.len() == 0 {
            continue;
        }
        let text = &a.flow.part.clean[node.start..node.end];
        let Some(hit) = fullmatch(&[&hit_p], 0, text) else { continue };
        let variable = (1..=3).find_map(|i| super::wave3_m_util::grp(text, &hit, i).filter(|t| !t.is_empty())).unwrap().to_vec();
        let mut sorted = facts.0.clone();
        sorted.sort();
        for ((x, y), delta) in sorted {
            if (x != variable && y != variable) || delta != 0 {
                continue;
            }
            let earlier = if x == variable { y } else { x };
            let replacement = [&variable[..], &cs(" = "), &earlier, &cs(" + 1;")].concat();
            out.push((FAM[0], edit(source, &[(node.start, node.end, replacement)])));
        }
    }
    let out = dedup(out);
    Ok(out.into_iter().take(LIMIT).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "equal_value_flow.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        "equal_value_flow.macros_safe" => {
            let names: Vec<Text> = items(a[3]).iter().map(|x| text(x)).collect();
            Some(b(macros_safe(&text(a[0]), &text(a[1]), &text(a[2]), &names)))
        }
        "equal_value_flow.changed" => {
            let names: Vec<Text> = items(a[1]).iter().map(|x| text(x)).collect();
            let r: Vec<Text> = changed(&text(a[0]), &names).into_iter().collect();
            Some(list(&r, |t| s(t)))
        }
        _ => Some("ni".to_string()),
    }
}
