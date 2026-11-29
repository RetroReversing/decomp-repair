//! pointer_address_lifetime.py: stage a fixed global address in a dead pointer across a straight-line call.
//! Public (Python names): [`variants`]`(source, name, header) -> Result<Vec<(family, text)>, Bail>`, [`FAMILY`], [`LIMIT`], [`WINDOW`].
//! `Err(Bail)` (answered `ni`): a flow nested beyond `local_flow::MAX_DEPTH`.
use super::csource::{blank, strip};
use super::integer_abi;
use super::integer_repair_support::{edit, split_args, view, Decl, View, IDENT};
use super::local_flow::Flow;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip};
use super::pointer_pair_repairs::{declarations, qualified_types};
use super::wave21a_util::{encode, esc, st, Bail, Text};
use super::wave24a_util::fullmatch;
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

pub const FAMILY: &str = "pointer_address_lifetime";
pub const LIMIT: usize = 4;
pub const WINDOW: usize = 10;

type Change = ((usize, usize, Text), (usize, usize, Text));

fn words(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn py_blank(t: &[char]) -> Text {
    t.iter().map(|&c| if c == '\n' { c } else { ' ' }).collect()
}

/// `_views(source, name)`: each configuration of up to two `#ifdef` names, keeping source offsets.
fn views(source: &[char], name: &[char]) -> Vec<View> {
    let clean = blank(source);
    let dir = re_m(r"^[ \t]*#([^\n]*)");
    let directives: Vec<(usize, usize, Text)> =
        finditer(&dir, &clean, 0, clean.len()).iter().map(|m| (m[0].unwrap(), m[1].unwrap(), group(&clean, m, 1).to_vec())).collect();
    if directives.iter().any(|d| rstrip(&d.2).last() == Some(&'\\')) {
        return vec![];
    }
    let split = |t: &[char]| -> Vec<Text> { t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect() };
    let mut conditions: BTreeSet<Text> = BTreeSet::new();
    let word_re = format!(r"{IDENT}\Z");
    for d in &directives {
        let w = split(&d.2);
        let first: Option<String> = w.first().map(|f| f.iter().collect());
        if matches!(first.as_deref(), Some("ifdef" | "ifndef")) && w.len() == 2 && fullmatch(&word_re, &w[1]).is_some() {
            conditions.insert(w[1].clone());
        } else if w.is_empty() || !matches!(first.as_deref(), Some("define" | "else" | "endif")) {
            return vec![];
        }
    }
    if conditions.len() > 2 {
        return vec![];
    }
    let names: Vec<Text> = conditions.into_iter().collect();
    let mut result = vec![];
    for combo in 0..(1usize << names.len()) {
        // itertools.product((False, True), repeat=n): the first name varies slowest.
        let value = |k: usize| (combo >> (names.len() - 1 - k)) & 1 == 1;
        let mut stack: Vec<(bool, bool, bool)> = vec![];
        let mut active = true;
        let mut cursor = 0;
        let mut chunks: Text = vec![];
        for d in &directives {
            let chunk = &source[cursor..d.0];
            if active { chunks.extend_from_slice(chunk) } else { chunks.extend(py_blank(chunk)) }
            chunks.extend(py_blank(&clean[d.0..d.1]));
            cursor = d.1;
            let w = split(&d.2);
            let kind: String = w[0].iter().collect();
            let args = &w[1..];
            if kind == "ifdef" || kind == "ifndef" {
                let k = names.iter().position(|n| *n == args[0]).unwrap();
                let selected = value(k) == (kind == "ifdef");
                stack.push((active, selected, false));
                active = active && selected;
            } else if kind == "else" && !stack.is_empty() && !stack.last().unwrap().2 && args.is_empty() {
                let (outer, selected, _) = *stack.last().unwrap();
                *stack.last_mut().unwrap() = (outer, selected, true);
                active = outer && !selected;
            } else if kind == "endif" && !stack.is_empty() && args.is_empty() {
                active = stack.pop().unwrap().0;
            } else if kind != "define" {
                return vec![];
            }
        }
        if !stack.is_empty() {
            return vec![];
        }
        chunks.extend_from_slice(&source[cursor..]);
        let Some(part) = view(&chunks, name) else { return vec![] };
        if re(r"\b(?:asm|__asm__|setjmp|_setjmp|sigsetjmp|longjmp)\b").search(&part.clean, 0).is_some() {
            return vec![];
        }
        result.push(part);
    }
    result
}

fn unwrap(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

/// `_argument(text)`: `(type, address, base)` of a single typed pointer load from a byte-array base plus a literal.
fn argument(text: &[char]) -> Option<(Text, Text, Text)> {
    let text = unwrap(text);
    let cast = re(&format!(r"\(\s*({IDENT})\s*\*\s*\)\s*")).match_at(&text, 0);
    let deref = match &cast {
        Some(c) => unwrap(&text[c[1].unwrap()..]),
        None => unwrap(&text),
    };
    if deref.first() != Some(&'*') {
        return None;
    }
    let inner = unwrap(&deref[1..]);
    let load = fullmatch_s(&format!(r"\(\s*({IDENT})\s*\*\s*\*\s*\)\s*(.*)"), &inner)?;
    let ty = group(&inner, &load, 1).to_vec();
    if let Some(c) = &cast {
        if group(&text, c, 1) != ty.as_slice() {
            return None;
        }
    }
    let operand = strip(group(&inner, &load, 2)).to_vec();
    let address = unwrap(&operand);
    if address == operand {
        return None;
    }
    let parts = fullmatch(&format!(r"({IDENT})\s*\+\s*(0[xX][0-9a-fA-F]+|[0-9]+)"), &address)?;
    let base = group(&address, &parts, 1).to_vec();
    Some((ty, address, base))
}

/// `re.fullmatch(pattern, text, re.S)`.
fn fullmatch_s(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    crate::pyre::Regex::new(&cs(&format!(r"(?:{p})\Z")), crate::pyre::DOTALL).ok()?.match_at(t, 0)
}

fn call_at(clean: &[char], start: usize, end: usize) -> Option<Vec<Option<usize>>> {
    re(&format!(r"({IDENT})\s*\(")).match_at(&clean[..end.min(clean.len())], start)
}

fn straight_predecessors(flow: &Flow, incoming: &[Vec<usize>], sink: usize) -> Vec<(usize, Vec<usize>)> {
    let mut out = vec![];
    let (mut current, mut trail) = (sink, vec![]);
    for _ in 0..WINDOW {
        if incoming[current].len() != 1 {
            break;
        }
        let previous = incoming[current][0];
        let node = &flow.nodes[previous];
        if node.successors != BTreeSet::from([current]) || node.end > flow.nodes[current].start {
            break;
        }
        trail.push(previous);
        out.push((previous, trail.clone()));
        current = previous;
    }
    out
}

fn sites(part: &View, header: &[char], hidden: &BTreeSet<Text>, qualified: &BTreeSet<Text>, macros: &BTreeSet<Text>) -> Result<Vec<Change>, Bail> {
    let clean = &part.clean;
    let pointers: Vec<Decl> = declarations(part, false).into_iter().filter(|d| !hidden.contains(d.name(part))).collect();
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(&clean[..part.opening]);
    let mips = cs("mips");
    let mut donors: Vec<Decl> = vec![];
    for d in pointers {
        let ty = d.type_(part);
        let mut t = ty.to_vec();
        while t.last() == Some(&'*') {
            t.pop();
        }
        let typ = strip(&t).to_vec();
        let ok = typ == cs("void") || matches!(integer_abi::scalar(&typ, &context, Some(&mips), &[]), Some((32, true)) | Some((32, false)));
        if ok && ty.iter().filter(|&&c| c == '*').count() == 1 && !words(ty).iter().any(|w| qualified.contains(w)) {
            donors.push(d);
        }
    }
    if donors.is_empty() {
        return Ok(vec![]);
    }
    let Some(flow) = Flow::build(part.clone(), &donors)? else { return Ok(vec![]) };
    let mut addresses: BTreeSet<Text> = re(&format!(r"\bextern\s+(?:(?:signed|unsigned)\s+)?char\s+({IDENT})\s*\[\s*\]\s*;"))
        .find_all(&context)
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    let mut loads: BTreeSet<Text> = re(&format!(r"\bextern\s+(?:struct\s+)?{IDENT}\s*\*\s*({IDENT})\s*;"))
        .find_all(&context)
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    addresses = addresses.difference(macros).cloned().collect();
    loads = loads.difference(macros).cloned().collect();
    let from = clean[..part.opening].iter().rposition(|&c| c == ';').map_or(0, |p| p + 1);
    let active = &clean[from..part.end.min(clean.len())];
    let shadowed: BTreeSet<Text> = re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*)({IDENT})\s*(?=[;,=)\[])"))
        .find_all(active)
        .iter()
        .map(|m| group(active, m, 1).to_vec())
        .collect();
    addresses = addresses.difference(&shadowed).cloned().collect();
    loads = loads.difference(&shadowed).cloned().collect();
    let mut incoming: Vec<Vec<usize>> = vec![vec![]; flow.nodes.len()];
    for (i, node) in flow.nodes.iter().enumerate() {
        for &s in &node.successors {
            incoming[s].push(i);
        }
    }
    let assign = format!(r"({IDENT})\s*=\s*({IDENT})\s*;");
    let mut result: Vec<Change> = vec![];
    for (i, sink) in flow.nodes.iter().enumerate() {
        let Some(call) = call_at(clean, sink.start, sink.end) else { continue };
        let callee = group(clean, &call, 1);
        if macros.contains(callee) || shadowed.contains(callee) {
            continue;
        }
        let cend = call[1].unwrap();
        let Some(stop) = close_paren(clean, cend - 1) else { continue };
        if strip(&clean[stop.min(sink.end)..sink.end]) != [';'] {
            continue;
        }
        let inner = &clean[cend..stop - 1];
        for (a0, b0) in split_args(inner) {
            let (mut a, mut b) = (a0 + cend, b0 + cend);
            while a < b && py_isspace(clean[a]) {
                a += 1;
            }
            while b > a && py_isspace(clean[b - 1]) {
                b -= 1;
            }
            let Some(arg) = argument(&clean[a..b]) else { continue };
            if !addresses.contains(&arg.2) || qualified.contains(&arg.0) {
                continue;
            }
            for (anchor_i, trail) in straight_predecessors(&flow, &incoming, i) {
                let anchor = &flow.nodes[anchor_i];
                let atext = &clean[anchor.start..anchor.end];
                let Some(assignment) = fullmatch(&assign, atext) else { continue };
                let prefix = rstrip(&clean[..anchor.start]);
                if !loads.contains(group(atext, &assignment, 2)) || !prefix.last().map_or(true, |c| ";{}".contains(*c)) {
                    continue;
                }
                if !trail.iter().any(|&n| call_at(clean, flow.nodes[n].start, flow.nodes[n].end).is_some()) {
                    continue;
                }
                let line = clean[..anchor.start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let indent = &clean[line..anchor.start];
                if !strip(indent).is_empty() {
                    continue;
                }
                for donor in &donors {
                    let var = donor.name(part);
                    if donor.end > anchor.start
                        || sink.live.contains(var)
                        || trail.iter().any(|&n| flow.nodes[n].live.contains(var) || flow.nodes[n].defines.contains(var))
                    {
                        continue;
                    }
                    let take = re(&format!(r"{}\s*=\s*&", esc(var)));
                    let later_def = flow.nodes.iter().any(|n| {
                        n.start > sink.end && n.defines.contains(var) && take.match_at(&clean[n.start..n.end], 0).is_some()
                    });
                    if !later_def {
                        continue;
                    }
                    if !flow.nodes.iter().any(|n| n.start > sink.end && n.uses.contains(var)) {
                        continue;
                    }
                    let mut ins = cs(&format!("{} = (void *)(", st(var)));
                    ins.extend_from_slice(&arg.1);
                    ins.extend(cs(");\n"));
                    ins.extend_from_slice(indent);
                    let rep = cs(&format!("*({} **){}", st(&arg.0), st(var)));
                    result.push(((anchor.start, anchor.start, ins), (a, b, rep)));
                    if result.len() >= LIMIT {
                        return Ok(result);
                    }
                }
            }
        }
    }
    Ok(result)
}

/// `variants(source, name, header='')`: edits that have the same liveness proof in every supported branch.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let header = blank(header);
    let clean = blank(source);
    let mut combined = header.clone();
    combined.push('\n');
    combined.extend_from_slice(&clean);
    if re(r"\\\r?\n").search(&combined, 0).is_some() {
        return Ok(vec![]);
    }
    let dir = re_m(r"^[ \t]*#([^\n]*)");
    let directives: Vec<Text> = finditer(&dir, &combined, 0, combined.len()).iter().map(|m| group(&combined, m, 1).to_vec()).collect();
    for m in re_m(r"^[ \t]*#[ \t]*include\b([^\n]*)").find_all(&header) {
        let rest = strip(group(&header, &m, 1));
        if rest != cs("<stdint.h>") && rest != cs("<stdarg.h>") {
            return Ok(vec![]);
        }
    }
    let define = re(r"\s*define\b");
    let definitions: Vec<&Text> = directives.iter().filter(|d| define.match_at(d, 0).is_some()).collect();
    let bad = re(r"##|[;{}]|\b(?:goto|return|break|continue|case|default|asm|__asm__|longjmp)\b");
    if definitions.iter().any(|d| bad.search(d, 0).is_some()) {
        return Ok(vec![]);
    }
    let macro_re = re(&format!(r"\s*define\s+({IDENT})"));
    let macros: BTreeSet<Text> = definitions.iter().filter_map(|d| macro_re.match_at(d, 0).map(|m| group(d, &m, 1).to_vec())).collect();
    let mut joined: Text = vec![];
    for (k, d) in definitions.iter().enumerate() {
        if k > 0 {
            joined.push(' ');
        }
        joined.extend_from_slice(d);
    }
    let mut hidden: BTreeSet<Text> = words(&joined).into_iter().collect();
    for call in re(&format!(r"({IDENT})\s*\(")).find_all(&clean) {
        if macros.contains(group(&clean, &call, 1)) {
            let Some(end) = close_paren(&clean, call[1].unwrap() - 1) else { return Ok(vec![]) };
            hidden.extend(words(&clean[call[1].unwrap()..end - 1]));
        }
    }
    let mut text = header.clone();
    text.push('\n');
    text.extend(blank(source));
    let replaced = super::csource::sub(&re(r"\b(?:const|_Atomic)\b"), &text, &cs("volatile"));
    let mut qualified = macros.clone();
    qualified.extend(qualified_types(&replaced));
    let parts = views(source, name);
    if parts.is_empty() {
        return Ok(vec![]);
    }
    let mut candidates = sites(&parts[0], &header, &hidden, &qualified, &macros)?;
    for part in &parts[1..] {
        let available = sites(part, &header, &hidden, &qualified, &macros)?;
        candidates.retain(|c| available.contains(c));
    }
    let _ = close;
    Ok(candidates.into_iter().map(|(x, y)| (FAMILY, edit(source, &[x, y]))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "pointer_address_lifetime.variants" => {
            if a.len() < 2 || a.len() > 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
