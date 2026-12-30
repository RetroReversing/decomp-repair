//! loop_address_hoist_repairs.py: a repeated `&global` argument read once into a local pointer, in several scopes.
use super::csource::{blank, find};
use super::integer_repair_support::view;
use super::line_scan::declaration_end;
use super::pattern_repairs::span;
use super::wave3_m_util::*;
use super::{cs, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;

const LIMIT: usize = 16;
const EARLIER: usize = 2;
const USES: usize = 3;
const SYMBOLS: usize = 3;
const PREFIX: &str = "hoist_";

type Span = (usize, usize);

/// `_python_match(text, at, open_, close)`: index closing the bracket at `at`, or -1.
pub fn bracket(text: &[char], at: usize, o: char, c: char) -> isize {
    let mut depth = 0i64;
    for i in at..text.len() {
        depth += (text[i] == o) as i64 - (text[i] == c) as i64;
        if depth == 0 { return i as isize; }
    }
    -1
}

fn next(text: &[char], mut at: usize) -> usize {
    while at < text.len() && py_isspace(text[at]) { at += 1; }
    at
}

fn rfind_in(t: &[char], ch: char, lo: usize, hi: usize) -> Option<usize> { rfind_ch(t, ch, lo, hi) }

pub fn loops_of(clean: &[char], start: usize, end: usize) -> Vec<Span> {
    let mut found: Vec<Span> = vec![];
    let slice = &clean[start..end];
    for m in rx(&[&cs(r"\bdo\s*\{")], 0).find_all(slice) {
        let close = bracket(clean, start + m[1].unwrap() - 1, '{', '}');
        let tail = if close > 0 { rx(&[&cs(r"\s*while\s*\([^;]*\)\s*;")], 0).match_at(clean, close as usize + 1) } else { None };
        if let Some(t) = tail { found.push((start + m[0].unwrap(), t[1].unwrap())); }
    }
    for m in rx(&[&cs(r"\b(?:for|while)\s*\(")], 0).find_all(slice) {
        let at = start + m[1].unwrap() - 1;
        let close = bracket(clean, at, '(', ')');
        let after = if close > 0 { next(clean, close as usize + 1) } else { clean.len() };
        if after < end && clean[after] == '{' {
            let body = bracket(clean, after, '{', '}');
            if body > 0 { found.push((start + m[0].unwrap(), body as usize + 1)); }
        }
    }
    let label_re = rx(&[&cs(r"^[ \t]*([A-Za-z_]\w*)[ \t]*:(?!:)")], MULTILINE);
    for m in label_re.find_all(slice) {
        let label = grp(slice, &m, 1).unwrap();
        if ["default", "public", "private", "protected"].iter().any(|k| cs(k) == label) { continue; }
        let me = start + m[1].unwrap();
        let g = rx(&[&cs(r"\bgoto\s+"), label, &cs(r"\s*;")], 0);
        let gotos = g.find_all(&clean[me..end]);
        let Some(last) = gotos.last() else { continue };
        let mut stop = me + last[1].unwrap();
        let after = next(clean, stop);
        if after < end && clean[after] == '}' {
            if let Some(opening) = rfind_in(clean, '{', me, after) {
                if opening > 0 && bracket(clean, opening, '{', '}') == after as isize { stop = after + 1; }
            }
        }
        found.push((start + m[0].unwrap(), stop));
    }
    found.sort();
    found.dedup();
    found
}

/// Whether `to` is reached only by running on from `from`: no block that holds `from` closes between them, and nothing
/// jumps in between them from before `from` (a `goto` there, or the `case` of a `switch` that began there).
pub fn straight_path(clean: &[char], from: usize, to: usize) -> bool {
    if to < from {
        return false;
    }
    let mut depth = 0i64;
    for &c in &clean[from..to] {
        depth += i64::from(c == '{') - i64::from(c == '}');
        if depth < 0 {
            return false;
        }
    }
    let between = &clean[from..to];
    let case = rx(&[&cs(r"\bcase\b|\bdefault\b")], 0).search(between, 0);
    if case.is_some_and(|c| rx(&[&cs(r"\bswitch\b")], 0).search(&between[..c[0].unwrap()], 0).is_none()) {
        return false;
    }
    let label = rx(&[&cs(r"(?:^|[;{}])\s*([A-Za-z_]\w*)\s*:(?!:)")], MULTILINE);
    label.find_all(between).iter().all(|m| {
        let name = grp(between, m, 1).unwrap();
        name == cs("default") || rx(&[&cs(r"\bgoto\s+"), name, &cs(r"\b")], 0).search(&clean[..from], 0).is_none()
    })
}

/// Whether a statement written before `at` stands by itself there, not as the unbraced body of another.
pub fn starts_statement(clean: &[char], at: usize) -> bool {
    matches!(rstrip(&clean[..at]).last(), Some(';' | '{' | '}'))
}

fn anchors(clean: &[char], at: usize) -> Vec<usize> {
    let mut result = vec![at];
    let nl = |hi: usize| rfind_in(clean, '\n', 0, hi).map_or(0, |p| p + 1);
    let mut line = nl(at);
    let full = [cs(r"[ \t]*[^\s{}#:][^{}]*;[ \t]*")];
    let first = rx(&[&cs(r"[ \t]*(?:return|goto|break|continue)\b")], 0);
    for _ in 0..EARLIER {
        if line == 0 { break; }
        let previous = nl(line - 1);
        let text = &clean[previous..line - 1];
        if fullmatch(&[&full[0]], 0, text).is_none() || first.match_at(text, 0).is_some() { break; }
        result.push(previous);
        line = previous;
    }
    result
}

fn declared(clean: &[char], before: usize, symbol: &[char]) -> Option<Vec<char>> {
    let re = rx(&[&cs(r"^[ \t]*extern\s+([^;()=\[\]*]+?)\s+"), symbol, &cs(r"\s*;")], MULTILINE);
    let hay = &clean[..before];
    let bad = rx(&[&cs(r"\b(?:volatile|struct|union|enum)\b")], 0);
    for m in re.find_all(hay) {
        let parts: Vec<&[char]> = grp(hay, &m, 1).unwrap().split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
        let kind: Vec<char> = parts.join(&' ');
        if bad.search(&kind, 0).is_none() { return Some(kind); }
    }
    None
}

fn edit(text: &[char], mut edits: Vec<(usize, usize, Vec<char>)>) -> Vec<char> {
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1))); // stable, like sorted(reverse=True)
    let mut t = text.to_vec();
    for (at, stop, new) in edits { t = join(&[&t[..at], &new, &t[stop..]]); }
    t
}

/// `variants(source, name)`: `('loop_address_hoist', text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', start, end) else { return vec![] };
    if find_sub(&clean[start..end], &cs(PREFIX), 0).is_some() { return vec![]; }
    let body = &clean[opening..end];
    let loops = loops_of(&clean, opening, end);
    let mut counts: Vec<(Vec<char>, Vec<Span>)> = vec![];
    for m in rx(&[&cs(r"&[ \t]*([A-Za-z_]\w*)\b")], 0).find_all(body) {
        let at = opening + m[0].unwrap();
        let me = opening + m[1].unwrap();
        let before = rstrip(&clean[..at]).last().copied();
        let nx = next(&clean, me);
        let after = if nx < end { Some(clean[nx]) } else { None };
        if matches!(before, Some('(') | Some(',')) && matches!(after, Some(',') | Some(')')) {
            let sym = grp(body, &m, 1).unwrap().to_vec();
            match counts.iter_mut().find(|c| c.0 == sym) {
                Some(c) => c.1.push((at, me)),
                None => counts.push((sym, vec![(at, me)])),
            }
        }
    }
    let mut result: Vec<(Vec<char>, Vec<char>)> = vec![];
    let line_end = find_ch(&clean, '\n', opening, clean.len());
    counts.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    for (symbol, uses) in counts.into_iter().take(SYMBOLS) {
        let kind = declared(&clean, start, &symbol);
        let local = rx(&[&cs(r"\b[A-Za-z_]\w*[ \t*]+\**"), &symbol, &cs(r"\s*[;=,\[]")], 0).search(&clean[opening..end], 0).is_some();
        let (Some(kind), Some(line_end)) = (kind, line_end) else { continue };
        if uses.len() < USES || local { continue; }
        for text in scopes(source, &clean, (start, end), &loops, &symbol, &kind, &uses, line_end) {
            if text != source && !result.iter().any(|r| r.1 == text) { result.push((cs("loop_address_hoist"), text)); }
        }
    }
    result.extend(packet_address_variants(source, name, start, &loops, LIMIT.saturating_sub(result.len())));
    result.truncate(LIMIT);
    result
}

fn packet_address_variants(
    source: &[char],
    name: &[char],
    start: usize,
    loops: &[Span],
    limit: usize,
) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = Vec::new();
    if limit == 0 || loops.is_empty() { return out; }
    let Some(part) = view(source, name) else { return out };
    let anchor = declaration_end(&part).unwrap_or(part.opening + 1);
    let clean = &part.clean;
    let directive = rx(&[&cs(r"^[ \t]*#")], MULTILINE);
    if directive.search(&clean[part.opening..part.end], 0).is_some() { return out; }

    // Two adjacent blocks write the command and payload of successive packets.
    // The payload stores consume distinct, single-use external object addresses.
    // Separate immutable pointers let GCC rematerialize each address at its store.
    let packet = rx(&[&cs(concat!(
        r"^[ \t]*\{[ \t]*([A-Za-z_]\w*)\s*\*\s*([A-Za-z_]\w*)\s*=\s*",
        r"([A-Za-z_]\w*->\w*\+\+)\s*;\s*([A-Za-z_]\w*)->(\w+)\s*=\s*",
        r"\(?[ \t]*(?:0[xX][0-9a-fA-F]+|\d+)[uU]?[ \t]*\)?\s*;\s*",
        r"([A-Za-z_]\w*)->(\w+)\s*=\s*\(\s*(u32|uintptr_t)\s*\)\s*",
        r"\([ \t]*(&[ \t]*([A-Za-z_]\w*))[ \t]*\)\s*;[ \t]*\}[ \t]*;?[ \t]*$",
    ))], MULTILINE);
    let body = &clean[part.opening..part.end];
    let packets = packet.find_all(body);
    for pair in packets.windows(2) {
        let (first, second) = (&pair[0], &pair[1]);
        let at = first[0].unwrap();
        let stop = second[1].unwrap();
        if !body[first[1].unwrap()..second[0].unwrap()].iter().all(|&c| py_isspace(c))
            || !loops.iter().any(|&(lo, hi)| lo <= part.opening + at && part.opening + stop <= hi)
            || [1, 3, 5, 7, 8].iter().any(|&g| grp(body, first, g) != grp(body, second, g))
            || grp(body, first, 10) == grp(body, second, 10)
        {
            continue;
        }
        let mut declarations = Vec::new();
        let mut uses = Vec::new();
        for packet in pair {
            let local = grp(body, packet, 2).unwrap();
            if grp(body, packet, 4) != Some(local) || grp(body, packet, 6) != Some(local)
                || grp(body, packet, 5) == grp(body, packet, 7)
            {
                break;
            }
            let symbol = grp(body, packet, 10).unwrap();
            let mentions = rx(&[&cs(r"\b"), symbol, &cs(r"\b")], 0);
            let Some(kind) = declared(clean, start, symbol) else { break };
            let macro_name = rx(&[&cs(r"^[ \t]*#[ \t]*define[ \t]+"), symbol, &cs(r"\b")], MULTILINE);
            if mentions.find_all(&clean[start..part.end]).len() != 1
                || macro_name.search(&clean[..start], 0).is_some()
            {
                break;
            }
            let pointer = join(&[&cs(PREFIX), symbol]);
            let collision = rx(&[&cs(r"\b"), &pointer, &cs(r"\b")], 0);
            if collision.search(clean, 0).is_some() { break; }
            let (addr, addr_end) = span(packet, 9);
            declarations.push(join(&[&cs("\n    "), &kind, &cs(" *const "), &pointer, &cs(" = &"), symbol, &cs(";")]));
            uses.push((part.opening + addr, part.opening + addr_end, pointer));
        }
        if uses.len() != 2 { continue; }
        for chosen in [&[0usize][..], &[1][..], &[0, 1][..]] {
            let initializers = chosen.iter().flat_map(|&i| declarations[i].iter().copied()).collect();
            let mut edits = vec![(anchor, anchor, initializers)];
            edits.extend(chosen.iter().map(|&i| uses[i].clone()));
            out.push((cs("loop_address_hoist"), edit(source, edits)));
            if out.len() == limit { return out; }
        }
    }
    out
}

#[cfg(test)]
mod packet_tests {
    use super::*;

    const INPUT: &str = "extern u8 lightingA;
extern u8 lightingB;
void f(s32 n, Queue *queue) {
    s32 initial = seed();
    while (n--) {
        { Packet *p = queue->head++; p->opcode = (12); p->data = (u32)(&lightingA); };
        { Packet *p = queue->head++; p->opcode = (14); p->data = (u32)(&lightingB); };
    }
    finish(initial);
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter()
            .map(|(_, candidate)| candidate.into_iter().collect()).collect()
    }

    #[test]
    fn prepares_each_address_and_both_addresses_before_the_loop() {
        let out = children(INPUT);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("p->data = (u32)(&lightingB)"));
        assert!(out[1].contains("p->data = (u32)(&lightingA)"));
        assert!(out[2].contains("initial = seed();\n    u8 *const hoist_lightingA = &lightingA;\n    u8 *const hoist_lightingB = &lightingB;\n    while"));
        assert!(out[2].contains("p->opcode = (12); p->data = (u32)(hoist_lightingA)"));
        assert!(out[2].contains("p->opcode = (14); p->data = (u32)(hoist_lightingB)"));
    }

    #[test]
    fn rejects_shadowed_shared_and_separated_addresses() {
        assert!(children(&INPUT.replace("s32 n, Queue", "s32 n, u8 lightingA, Queue")).is_empty());
        assert!(children(&INPUT.replace("&lightingB);", "&lightingA);")).is_empty());
        assert!(children(&INPUT.replace("        { Packet *p = queue->head++; p->opcode = (14)", "        observe();\n        { Packet *p = queue->head++; p->opcode = (14)")).is_empty());
        assert!(children(&INPUT.replace("while (n--) {", "if (n--) {")).is_empty());
    }
}

fn scopes(source: &[char], clean: &[char], span: Span, loops: &[Span], symbol: &[char], kind: &[char], uses: &[Span], line_end: usize) -> Vec<Vec<char>> {
    let (start, end) = span;
    let pointer = join(&[&cs(PREFIX), symbol]);
    let declaration = (line_end + 1, line_end + 1, join(&[&cs("    "), kind, &cs(" *"), &pointer, &cs(";\n")]));
    let inside = |u: Span, r: Span| r.0 <= u.0 && u.1 <= r.1;
    let nested = |u: Span| loops.iter().filter(|&&r| inside(u, r)).count() > 1;
    let outer = |r: Span| !loops.iter().any(|&q| q != r && q.0 <= r.0 && r.1 <= q.1);
    let _ = (start, end);
    let build = |chosen: &[Span], anchor: usize| -> Option<Vec<char>> {
        if chosen.len() < 2 { return None; }
        let line = rfind_in(clean, '\n', 0, anchor).map_or(0, |p| p + 1);
        let ind = rx(&[&cs(r"[ \t]*")], 0).match_at(&clean[line..], 0).unwrap();
        let indent = &clean[line..line + ind[1].unwrap()];
        // the local must be set on every way to each use
        if !starts_statement(clean, line) || !chosen.iter().all(|&(a, _)| straight_path(clean, line, a)) {
            return None;
        }
        let mut edits = vec![declaration.clone(), (line, line, join(&[indent, &pointer, &cs(" = &"), symbol, &cs(";\n")]))];
        for &(a, b) in chosen { edits.push((a, b, pointer.clone())); }
        Some(edit(source, edits))
    };
    let first = |chosen: &[Span]| -> usize {
        loops.iter().find(|&&r| inside(chosen[0], r) && outer(r)).map_or(chosen[0].0, |r| r.0)
    };
    let flat: Vec<Span> = uses.iter().copied().filter(|&u| !nested(u)).collect();
    let mut options = vec![build(uses, first(uses)), build(&flat, first(if flat.is_empty() { uses } else { &flat }))];
    for region in loops.iter().copied().filter(|&r| outer(r)) {
        let held: Vec<Span> = uses.iter().copied().filter(|&u| inside(u, region)).collect();
        let held_flat: Vec<Span> = held.iter().copied().filter(|&u| !nested(u)).collect();
        for anchor in anchors(clean, region.0) {
            options.push(build(&held_flat, anchor));
            options.push(build(&held, anchor));
        }
    }
    options.into_iter().flatten().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_address_hoist_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn a_use_reached_by_another_way_keeps_the_address() {
        let src = "extern s32 D;\nvoid f(s32 a) {\n    if (a) {\n        g(&D);\n        h(&D);\n    } else {\n        goto done;\n    }\n    return;\ndone:\n    k(&D);\n}\n";
        for (_, t) in variants(&cs(src), &cs("f")) {
            let t: String = t.iter().collect();
            let set = t.find("hoist_D = &D;").expect("an assignment");
            assert!(t[..set].contains("void f(s32 a)") && (!t.contains("k(hoist_D)") || set < t.find("if (a)").unwrap()), "{t}");
        }
    }
}
