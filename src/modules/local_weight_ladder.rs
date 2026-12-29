//! local_weight_ladder.py: a local's own statements wrapped in one-shot scopes several deep, all at once (the weight ladder of
//! one variable). `variants(source, name)` is complete.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip, slice, slice_from};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "local_weight_ladder";
const LIMIT: usize = 500;
const DEPTHS: [usize; 3] = [1, 2, 3];
const PIN_REACH: usize = 4;
const KEYWORDS: [&str; 19] = [
    "if", "else", "while", "for", "do", "switch", "return", "goto", "break", "continue", "case", "default", "typedef", "extern", "static", "register", "sizeof", "struct",
    "union",
];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn is_keyword(w: &str) -> bool {
    KEYWORDS.contains(&w) || w == "enum"
}
fn decl_re() -> crate::pyre::Regex {
    re(&format!(
        r"^([ \t]*)((?:{IDENT}[ \t]+)*{IDENT})([ \t]*\*+[ \t]*|[ \t]+)({IDENT})(?:[ \t]*=[ \t]*([^;{{}}]+?))?[ \t]*;[ \t]*$"
    ))
}
fn assign_re() -> crate::pyre::Regex {
    re(r"(?<![=!<>])(?:[-+*/%&|^]|<<|>>)?=(?!=)")
}

fn split_words(t: &[char]) -> Vec<Text> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
}

/// `_declaration(line)`: the match (groups: indent 1, type 2, gap 3, name 4, init 5) or `None`.
pub fn declaration(line: &[char]) -> Option<Caps> {
    let m = decl_re().match_at(line, 0)?;
    let words = split_words(group(line, &m, 2));
    if words.iter().any(|w| is_keyword(&st(w)) || st(w) == "const" || st(w) == "volatile") {
        return None;
    }
    let init: &[char] = if m[10].is_some() { group(line, &m, 5) } else { &[] };
    if lstrip(init).first() == Some(&'{') || (!init.is_empty() && assign_re().search(init, 0).is_some() && re(r"[=!<>]=").search(init, 0).is_none()) {
        return None;
    }
    Some(m)
}

fn split_lines(t: &[char]) -> Vec<(usize, Text)> {
    // `body.split('\n')` with each piece's offset from the start of the text
    let mut out = vec![];
    let mut at = 0;
    for piece in t.split(|&c| c == '\n') {
        out.push((at, piece.to_vec()));
        at += piece.len() + 1;
    }
    out
}

/// An unsupported declarator may still be part of the block's declaration prefix.
fn possible_declaration(tail: &[char]) -> bool {
    let tail = lstrip(tail);
    if tail.first() == Some(&'#') {
        return true;
    }
    let ident = re(IDENT);
    let Some(first) = ident.match_at(tail, 0) else { return false };
    let end = first[1].unwrap();
    let word = st(&tail[..end]);
    if matches!(word.as_str(), "struct" | "union" | "enum" | "typedef" | "extern" | "static" | "register"
        | "const" | "volatile" | "auto" | "typeof" | "__typeof" | "__typeof__" | "__attribute__") {
        return true;
    }
    if is_keyword(&word) {
        return false;
    }
    let rest = lstrip(&tail[end..]);
    ident.match_at(rest, 0).is_some()
        || rest.first() == Some(&'*')
        || (rest.first() == Some(&'(') && lstrip(&rest[1..]).first() == Some(&'*'))
}

/// `split_declarations(source, name)`.
pub fn split_declarations(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    let lines: Vec<(usize, Text)> = split_lines(body).into_iter().map(|(a, t)| (a + part.opening + 1, t)).collect();
    let mut changes: Vec<(usize, usize, Text)> = vec![];
    let mut index = 0;
    while index < lines.len() {
        let (start, text) = &lines[index];
        if rstrip(slice(clean, 0, *start)).last() != Some(&'{') || declaration(text).is_none() {
            index += 1;
            continue;
        }
        let mut run: Vec<(usize, Caps, &Text)> = vec![];
        while index < lines.len() {
            let Some(d) = declaration(&lines[index].1) else { break };
            run.push((lines[index].0, d, &lines[index].1));
            index += 1;
        }
        if !run.iter().any(|(_, m, _)| m[10].is_some()) {
            continue;
        }
        // Splitting only a prefix would put an assignment ahead of an unsplit
        // declarator (for example, `int a, b;`). Its initializer may also use a
        // value we would move past it. Leave the whole prefix in place.
        if lines.get(index).is_some_and(|(start, _)| possible_declaration(slice(clean, *start, part.end))) {
            continue;
        }
        let mut pieces: Vec<Text> = vec![];
        for (_, m, l) in &run {
            let mut p = group(l, m, 1).to_vec();
            p.extend_from_slice(group(l, m, 2));
            p.extend_from_slice(group(l, m, 3));
            p.extend_from_slice(group(l, m, 4));
            p.push(';');
            pieces.push(p);
        }
        for (line_start, m, l) in &run {
            if m[10].is_some() {
                let begin = line_start + m[10].unwrap();
                let len = group(l, m, 5).len();
                let mut p = group(l, m, 1).to_vec();
                p.extend_from_slice(group(l, m, 4));
                p.extend_from_slice(&cs(" = "));
                p.extend_from_slice(slice(source, begin, begin + len));
                p.push(';');
                pieces.push(p);
            }
        }
        let (last_start, _, last_text) = run.last().unwrap();
        let mut joined: Text = vec![];
        for (i, p) in pieces.iter().enumerate() {
            if i > 0 {
                joined.push('\n');
            }
            joined.extend_from_slice(p);
        }
        changes.push((run[0].0, last_start + last_text.len(), joined));
    }
    if changes.is_empty() {
        source.to_vec()
    } else {
        edit(source, &changes)
    }
}

pub fn parameters(part: &View) -> Vec<Text> {
    let head = slice(&part.clean, 0, part.opening);
    let lp = head.iter().rposition(|&c| c == '(');
    let rp = head.iter().rposition(|&c| c == ')');
    let signature: &[char] = match (lp, rp) {
        (Some(l), Some(r)) => slice(head, l + 1, r),
        _ => &[],
    };
    let pat = re(&format!(r"({IDENT})\s*(?:\[[^\]]*\])?\s*$"));
    signature.split(|&c| c == ',').filter_map(|piece| pat.search(piece, 0).map(|m| group(piece, &m, 1).to_vec())).collect()
}

/// One statement of `units`: (start, end, text, the tracked locals it names).
pub type Unit = (usize, usize, Text, BTreeSet<Text>);

/// `units(source, name)`: `(statements that assign or call, tracked locals)`.
pub fn units(source: &[char], name: &[char]) -> (Vec<Unit>, BTreeSet<Text>) {
    let (found, tracked) = units_counted(source, name);
    (found.into_iter().map(|(a, b, t, c)| (a, b, t, c.into_keys().collect())).collect(), tracked)
}

/// One statement of `units_counted`: (start, end, text, {local: references}).
pub type CountedUnit = (usize, usize, Text, std::collections::BTreeMap<Text, usize>);

/// `units(source, name)` with the Python's `{local: references}` dict kept (insertion order is not observable here).
pub fn units_counted(source: &[char], name: &[char]) -> (Vec<CountedUnit>, BTreeSet<Text>) {
    let Some(part) = view(source, name) else { return (vec![], BTreeSet::new()) };
    if re(r"(?m)\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return (vec![], BTreeSet::new());
    }
    let clean = &part.clean;
    let mut tracked: BTreeSet<Text> = parameters(&part).into_iter().collect();
    for (_, text) in split_lines(slice(clean, part.opening + 1, part.end)) {
        if let Some(m) = declaration(&text) {
            tracked.insert(group(&text, &m, 4).to_vec());
        }
    }
    let mut found = vec![];
    let ident_start = re(IDENT);
    let label = re(&format!(r"{IDENT}\s*:(?!:)"));
    let call = re(&format!(r"{IDENT}\s*\("));
    let step = re(r"\+\+|--");
    for hit in finditer(&re(r"(?<=[;{}])([ \t\r\n]*)([^;{}]+?)\s*;"), clean, part.opening + 1, part.end) {
        let text = group(clean, &hit, 2);
        let stripped = strip(text);
        let Some(first) = ident_start.match_at(stripped, 0) else { continue };
        if is_keyword(&st(group(stripped, &first, 0))) || label.match_at(stripped, 0).is_some() {
            continue;
        }
        let mut with_semi = stripped.to_vec();
        with_semi.push(';');
        if declaration(&with_semi).is_some() {
            continue;
        }
        if !(assign_re().search(text, 0).is_some() || call.match_at(stripped, 0).is_some() || step.search(text, 0).is_some()) {
            continue;
        }
        let mut counts = std::collections::BTreeMap::new();
        for n in &tracked {
            let c = re(&format!(r"(?<![\w.>]){}\b", esc(n))).find_all(text).len();
            if c > 0 {
                counts.insert(n.clone(), c);
            }
        }
        if !counts.is_empty() {
            found.push((hit[4].unwrap(), hit[1].unwrap(), slice(source, hit[4].unwrap(), hit[1].unwrap()).to_vec(), counts));
        }
    }
    (found, tracked)
}

fn wrap(text: &[char], depth: usize) -> Text {
    let mut out = cs(&"do { ".repeat(depth));
    out.extend_from_slice(strip(text));
    out.extend_from_slice(&cs(&" } while (0);".repeat(depth)));
    out
}

type Rank = (usize, usize, Vec<(usize, usize)>);

/// `ladders(found, limit)`: `(cost, {statement index: depth})`, cheapest first.
pub fn ladders(found: &[Unit], limit: Option<usize>) -> Vec<(usize, Vec<(usize, usize)>)> {
    let limit = limit.filter(|&l| l != 0);
    let names: BTreeSet<&Text> = found.iter().flat_map(|u| u.3.iter()).collect();
    let containing = |name: &Text| -> BTreeSet<usize> { found.iter().enumerate().filter(|(_, u)| u.3.contains(name)).map(|(i, _)| i).collect() };
    let mut ranked: Vec<Rank> = vec![];
    let mut selected: BTreeSet<Rank> = BTreeSet::new();
    let mut offer = |shape: &Vec<(usize, usize)>, total: usize, pin: Option<usize>, ranked: &mut Vec<Rank>, selected: &mut BTreeSet<Rank>| {
        let length = shape.len() + pin.is_some() as usize;
        let cost = total + pin.is_some() as usize;
        if let Some(l) = limit {
            if ranked.len() >= l && (cost, length) > (ranked.last().unwrap().0, ranked.last().unwrap().1) {
                return;
            }
        }
        let mut picks = shape.clone();
        if let Some(p) = pin {
            picks.push((p, 1));
        }
        picks.sort();
        let rank = (cost, length, picks);
        if selected.contains(&rank) {
            return;
        }
        if let Some(l) = limit {
            if ranked.len() >= l && rank >= *ranked.last().unwrap() {
                return;
            }
        }
        let at = ranked.partition_point(|r| *r <= rank);
        ranked.insert(at, rank.clone());
        selected.insert(rank);
        if let Some(l) = limit {
            if ranked.len() > l {
                let last = ranked.pop().unwrap();
                selected.remove(&last);
            }
        }
    };
    let names: Vec<&Text> = names.into_iter().collect();
    for v in &names {
        for w in &names {
            if v == w {
                continue;
            }
            let (cv, cw) = (containing(v), containing(w));
            if cv.is_disjoint(&cw) {
                continue;
            }
            let indexes: Vec<usize> = cv.difference(&cw).copied().collect();
            if indexes.is_empty() {
                continue;
            }
            for depth in DEPTHS {
                let shape: Vec<(usize, usize)> = indexes.iter().map(|&i| (i, depth)).collect();
                let total = depth * indexes.len();
                offer(&shape, total, None, &mut ranked, &mut selected);
                if depth > 1 && indexes.len() > 1 {
                    for &light in &indexes {
                        let with = |value: usize| -> Vec<(usize, usize)> { indexes.iter().map(|&i| (i, if i == light { value } else { depth })).collect() };
                        let lighter = with(depth - 1);
                        offer(&lighter, total - 1, None, &mut ranked, &mut selected);
                        if depth > 2 {
                            let lighter = with(1);
                            let light_total = total - depth + 1;
                            offer(&lighter, light_total, None, &mut ranked, &mut selected);
                            let go = match limit {
                                None => true,
                                Some(l) => ranked.len() < l || (light_total + 1, indexes.len() + 1) <= (ranked.last().unwrap().0, ranked.last().unwrap().1),
                            };
                            if go {
                                let mut pins: BTreeSet<usize> = BTreeSet::new();
                                for &i in &indexes {
                                    for p in (i + 1)..found.len().min(i + PIN_REACH + 1) {
                                        if !lighter.iter().any(|x| x.0 == p) {
                                            pins.insert(p);
                                        }
                                    }
                                }
                                for pin in pins {
                                    offer(&lighter, light_total, Some(pin), &mut ranked, &mut selected);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    ranked.into_iter().map(|(total, _, key)| (total, key)).collect()
}

/// A store through a pointer or a `return` wrapped alone: the statements `units` doesn't list, where one more weighed
/// reference is all a local needs to change places with another.
fn lone_statements(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let (_, tracked) = units(source, name);
    let clean = &part.clean;
    let mut out = vec![];
    for hit in finditer(&re(r"(?<=[;{}])([ \t\r\n]*)((?:\*|return\b)[^;{}]*;)"), clean, part.opening + 1, part.end) {
        let text = group(clean, &hit, 2);
        if tracked.iter().any(|n| re(&format!(r"(?<![\w.>]){}\b", esc(n))).search(text, 0).is_some()) {
            let (a, b) = (hit[4].unwrap(), hit[5].unwrap());
            out.push(edit(source, &[(a, b, wrap(slice(source, a, b), 1))]));
        }
    }
    out.truncate(12);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: std::collections::HashSet<Text> = std::collections::HashSet::new();
    for text in lone_statements(source, name) {
        if seen.insert(text.clone()) {
            result.push((FAMILY.to_string(), text));
        }
    }
    let split = split_declarations(source, name);
    let mut bases: Vec<Text> = vec![split];
    if bases[0] != source {
        bases.push(source.to_vec());
    }
    for base in bases {
        let (found, _) = units(&base, name);
        if found.len() < 2 {
            continue;
        }
        let mut count = LIMIT;
        loop {
            let shapes = ladders(&found, Some(count));
            for (_, picks) in &shapes {
                let edits: Vec<(usize, usize, Text)> = picks.iter().map(|&(i, depth)| (found[i].0, found[i].1, wrap(&found[i].2, depth))).collect();
                let text = edit(&base, &edits);
                if !seen.contains(&text) {
                    seen.insert(text.clone());
                    result.push((FAMILY.to_string(), text));
                    if result.len() >= LIMIT {
                        return result;
                    }
                }
            }
            if shapes.len() < count {
                break;
            }
            count *= 2;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_weight_ladder.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}


#[cfg(test)]
mod c89_declaration_tests {
    use super::*;

    fn split(source: &str) -> String {
        st(&split_declarations(&cs(source), &cs("f")))
    }

    #[test]
    fn leaves_initializers_before_unsupported_declarations_in_place() {
        for tail in ["int hi, lo;", "volatile int value = *cmd;", "int words[2];", "\nint later = *cmd;"] {
            let source = format!("void f(void) {{\n    int *cmd = next();\n    {tail}\n    emit(cmd);\n}}");
            assert_eq!(split(&source), source);
        }
    }

    #[test]
    fn splits_complete_declaration_run_in_initializer_order() {
        let before = "void f(void) {\n    int *cmd = next();\n    int word = *cmd;\n    emit(cmd, word);\n}";
        let after = "void f(void) {\n    int *cmd;\n    int word;\n    cmd = next();\n    word = *cmd;\n    emit(cmd, word);\n}";
        assert_eq!(split(before), after);
    }
}

#[cfg(test)]
mod lone_tests {
    use super::*;

    #[test]
    fn a_store_through_a_pointer_and_a_return_are_wrapped_alone() {
        let source = "s32 f(Block *block) {\n    *block->handle = 1;\n    return block->size;\n}\n";
        let made: Vec<String> = variants(&cs(source), &cs("f")).iter().map(|v| st(&v.1)).collect();
        assert!(made.iter().any(|t| t.contains("    do { *block->handle = 1; } while (0);\n")), "{made:?}");
        assert!(made.iter().any(|t| t.contains("    do { return block->size; } while (0);\n")), "{made:?}");
    }
}
