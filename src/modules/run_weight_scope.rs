//! run_weight_scope.py: a whole `if` block, or a run of statements, wrapped in one one-shot scope. Complete.
//! `match_close`, `statement_end`, `block_statements`, `inner`, `declared` and `units` are `pub` for the modules that
//! build on them. `_match` here is the pure-Python loop (the typed kernel gives the same answers).
use super::call_weight_ladder::parameters;
use super::integer_repair_support::{edit, view, View};
use super::loop_weight_set_repairs::{declarations_end, strip};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet, HashSet};

type Text = Vec<char>;
pub const FAMILY: &str = "run_weight_scope";
pub const LIMIT: usize = 800;
pub const MAX_RUN: usize = 10;
const IDENT: &str = r"[A-Za-z_]\w*";
const KEYWORDS: [&str; 14] = ["if", "else", "while", "for", "do", "switch", "return", "goto", "break", "continue", "case", "default", "typedef", "sizeof"];
const KEYWORDS_TAIL: [&str; 0] = [];

/// A unit: start, end, text, {name: references}, kind (0 compound, 1 run, 2 single statement).
pub type Unit = (usize, usize, Text, BTreeMap<Text, usize>, usize);
/// A statement: start, end, compound.
pub type Stmt = (usize, usize, bool);

fn head_re() -> Regex {
    re(r"(?P<kw>if|while|for|switch)\s*\(")
}

/// `_match(clean, at, opening, closing)`: the index just past the bracket that closes the one opened at `at`, or -1.
pub fn match_close(clean: &[char], at: usize, opening: char, closing: char) -> isize {
    let mut depth: isize = 0;
    for i in at..clean.len() {
        if clean[i] == opening {
            depth += 1;
        } else if clean[i] == closing {
            depth -= 1;
            if depth == 0 {
                return i as isize + 1;
            }
        }
    }
    -1
}

/// `_statement_end(clean, at, limit)`: the end of the statement that starts at `at`, or -1.
pub fn statement_end(clean: &[char], at: usize, limit: usize) -> isize {
    let mut at = at;
    while at < limit && py_isspace(clean[at]) {
        at += 1;
    }
    if at >= limit {
        return -1;
    }
    if clean[at] == '{' {
        return match_close(clean, at, '{', '}');
    }
    if let Some(head) = head_re().match_at(clean, at) {
        let kw: Text = group(clean, &head, 1).to_vec();
        let open = head[1].unwrap() - 1;
        let close = match_close(clean, open, '(', ')');
        if close < 0 {
            return -1;
        }
        let end = statement_end(clean, close as usize, limit);
        if end < 0 || kw != cs("if") {
            return end;
        }
        let rest = slice(clean, end as usize, limit);
        if let Some(tail) = re(r"\s*else\b").match_at(rest, 0) {
            return statement_end(clean, end as usize + tail[1].unwrap(), limit);
        }
        return end;
    }
    if re(r"do\b").match_at(slice(clean, at, limit), 0).is_some() {
        let body = statement_end(clean, at + 2, limit);
        let looped = if body > 0 { re(r"\s*while\s*\(").match_at(clean, body as usize) } else { None };
        let Some(lp) = looped else { return -1 };
        let close = match_close(clean, lp[1].unwrap() - 1, '(', ')');
        let semicolon = if close > 0 { re(r"\s*;").match_at(clean, close as usize) } else { None };
        return semicolon.map_or(-1, |m| m[1].unwrap() as isize);
    }
    let stop = limit.min(clean.len());
    match clean[at..stop].iter().position(|&c| c == ';') {
        Some(p) => (at + p + 1) as isize,
        None => -1,
    }
}

/// `_block_statements(clean, start, end)`: [(start, end, compound)] of the statements directly inside `clean[start:end]`.
pub fn block_statements(clean: &[char], start: usize, end: usize) -> Vec<Stmt> {
    let mut found = vec![];
    let mut at = start;
    let head = head_re();
    // A label is no statement of its own: left on the front, `lbl: if (c) { a; b; }` was not seen as an `if` and was
    // cut at its body's first `;`, so swaps and one-shot scopes crossed its braces.
    let label = re(r"(?:case\b[^;{}?]*?:(?!:)|default\s*:(?!:)|[A-Za-z_]\w*\s*:(?!:))");
    while at < end {
        while at < end && (py_isspace(clean[at]) || clean[at] == ';') {
            at += 1;
        }
        if let Some(m) = label.match_at(slice(clean, at, end), 0) {
            at += m[1].unwrap();
            continue;
        }
        if at >= end {
            break;
        }
        let stop = statement_end(clean, at, end);
        if stop < 0 {
            break;
        }
        let three = slice(clean, at, at + 3);
        let compound = clean[at] == '{' || head.match_at(clean, at).is_some() || three == cs("do ").as_slice() || three == cs("do{").as_slice();
        found.push((at, stop as usize, compound));
        at = stop as usize;
    }
    found
}

/// `_inner(clean, start, end)`: the spans of the function body and of every block inside it (as a set).
pub fn inner(clean: &[char], start: usize, end: usize) -> BTreeSet<(usize, usize)> {
    let mut seen: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut stack = vec![(start, end)];
    while let Some(span) = stack.pop() {
        if !seen.insert(span) {
            continue;
        }
        for (first, stop, _) in block_statements(clean, span.0, span.1) {
            for (k, &c) in clean[first..stop].iter().enumerate() {
                if c != '{' {
                    continue;
                }
                let at = first + k;
                let close = match_close(clean, at, '{', '}');
                if close > 0 && (close as usize) <= stop && (at + 1, close as usize - 1) != span {
                    stack.push((at + 1, close as usize - 1));
                }
            }
        }
    }
    seen
}

fn declaration_re() -> Regex {
    re(&format!(
        r"^(?:(?:{IDENT})\s+)+\**\s*{IDENT}(?:\s*\[[^\]]*\])*(?:\s*,\s*\**\s*{IDENT}(?:\s*\[[^\]]*\])*)*(?:\s*=[^;{{}}]*)?\s*;$"
    ))
}

/// `_declared(part)`: the parameters and the locals of the function.
pub fn declared(part: &View) -> BTreeSet<Text> {
    let _ = KEYWORDS_TAIL;
    let mut names: BTreeSet<Text> = parameters(part).into_iter().collect();
    let mut depth: isize = 0;
    let body = slice(&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let word = re(r"\w+");
    let struct_open = re(r"(?:struct|union)\s*(?:\w+\s*)?\{$");
    let typeof_decl = re(&format!(r"^__typeof__\s*\([^;{{}}]*\)\s*\**\s*(?P<name>{IDENT})\s*;$"));
    let decl = declaration_re();
    let ident = re(IDENT);
    let brackets = re(r"\[[^\]]*\]");
    let tail_re = re(&format!(r"\}}\s*(?P<n>{IDENT})\s*;"));
    for line in body.split(|&c| c == '\n') {
        let text = strip(line);
        if text.is_empty() {
            continue;
        }
        if depth == 0 {
            let words = word.match_at(text, 0);
            if text.first() == Some(&'}') {
            } else if words.as_ref().map_or(false, |w| KEYWORDS.iter().any(|k| cs(k).as_slice() == group(text, w, 0))) {
                break;
            } else if struct_open.match_at(text, 0).is_some() {
                depth += 1;
                continue;
            } else if let Some(td) = typeof_decl.match_at(text, 0) {
                names.insert(group(text, &td, 1).to_vec());
                continue;
            } else if decl.match_at(text, 0).is_none() {
                break;
            } else {
                let first: &[char] = match text.iter().position(|&c| c == '=') {
                    Some(p) => &text[..p],
                    None => text,
                };
                let first = match first.last() {
                    Some(';') => {
                        // rstrip(';') removes every trailing semicolon
                        let mut e = first.len();
                        while e > 0 && first[e - 1] == ';' {
                            e -= 1;
                        }
                        &first[..e]
                    }
                    _ => first,
                };
                for piece in first.split(|&c| c == ',') {
                    // re.sub(r'\[[^\]]*\]', '', piece)
                    let mut cleaned: Text = vec![];
                    let mut at = 0;
                    for m in brackets.find_all(piece) {
                        cleaned.extend_from_slice(&piece[at..m[0].unwrap()]);
                        at = m[1].unwrap();
                    }
                    cleaned.extend_from_slice(&piece[at..]);
                    if let Some(m) = ident.find_all(&cleaned).last() {
                        names.insert(cleaned[m[0].unwrap()..m[1].unwrap()].to_vec());
                    }
                }
                continue;
            }
        }
        depth += text.iter().filter(|&&c| c == '{').count() as isize - text.iter().filter(|&&c| c == '}').count() as isize;
        if depth == 0 {
            if let Some(t) = tail_re.search(text, 0) {
                names.insert(group(text, &t, 1).to_vec());
            }
        }
    }
    let typeof_re = re(&format!(r"\b__typeof__\s*\(\s*{IDENT}\s*\+\s*0\s*\)\s*\**\s*(?P<name>{IDENT})\s*;"));
    for m in finditer(&typeof_re, body, 0, body.len()) {
        names.insert(group(body, &m, 1).to_vec());
    }
    names
}

/// `units(source, name)`: the units the function offers.
pub fn units(source: &[char], name: &[char]) -> Vec<Unit> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile|setjmp|longjmp)\b").search(slice(&part.clean, 0, part.end), 0).is_some()
        || re_m(r"^\s*#").search(slice(&part.clean, part.opening, part.end), 0).is_some()
    {
        return vec![];
    }
    let names = declared(&part);
    if names.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let skip = declarations_end(clean, &part);
    let first = part.opening + 1 + skip;
    let spans = inner(clean, first, part.end - 1);
    let control = re(r"\b(?:break|continue|goto|case|default|asm|__asm__|volatile|setjmp|longjmp)\b");
    let label = re(&format!(r"(?<![\w:?])(?:{IDENT})\s*:(?!:)"));
    let scope = re(r"do\s*\{[^{}]*\}\s*while\s*\(\s*0\s*\)\s*;?$");
    let initialised = re(&format!(
        r"(?:(?:unsigned|signed|const|volatile|static|register)\s+)*(?:(?:{IDENT}\s+)+|__typeof__\s*\([^;{{}}]*\)\s*)\**\s*{IDENT}\s*(?:\[[^\]]*\])?(?:\s*,\s*\**\s*{IDENT}(?:\s*\[[^\]]*\])?)*\s*(?:=[^;{{}}]*)?;$"
    ));
    let regexes: Vec<(Text, Regex)> = names
        .iter()
        .map(|n| (n.clone(), re(&format!(r"(?<![\w.>]){}\b", escape(n).iter().collect::<String>()))))
        .collect();
    let mut found: Vec<Unit> = vec![];
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    for (start, end) in spans {
        let listed = block_statements(clean, start, end);
        for (index, &(a, b, compound)) in listed.iter().enumerate() {
            let mut runs: Vec<(usize, usize, usize, Vec<Stmt>)> = vec![(a, b, if compound { 0 } else { 2 }, vec![(a, b, compound)])];
            let mut run = vec![(a, b, compound)];
            let hi = (index + MAX_RUN).min(listed.len());
            for &(c, d, other) in listed.iter().take(hi).skip(index + 1) {
                run.push((c, d, other));
                runs.push((a, d, 1, run.clone()));
            }
            for (x, y, kind, members) in runs {
                if seen.contains(&(x, y)) {
                    continue;
                }
                let text = slice(clean, x, y);
                if control.search(text, 0).is_some() || label.search(text, 0).is_some() || scope.match_at(strip(text), 0).is_some() {
                    continue;
                }
                if members.iter().any(|&(p, q, c)| !c && initialised.match_at(strip(slice(clean, p, q)), 0).is_some()) {
                    continue;
                }
                let mut counts = BTreeMap::new();
                for (n, r) in &regexes {
                    let c = r.find_all(text).len();
                    if c > 0 {
                        counts.insert(n.clone(), c);
                    }
                }
                if !counts.is_empty() {
                    seen.insert((x, y));
                    found.push((x, y, slice(source, x, y).to_vec(), counts, kind));
                }
            }
        }
    }
    found.sort_by_key(|u| (u.4 != 0, std::cmp::Reverse(u.3.values().sum::<usize>()), u.0, u.1));
    found
}

fn follows_one_shot_open(clean: &[char], start: usize) -> bool {
    let Some(previous_end) = start.checked_sub(1) else { return false };
    let previous_start = clean[..previous_end].iter().rposition(|&ch| ch == '\n').map_or(0, |i| i + 1);
    strip(&clean[previous_start..previous_end]) == ['d', 'o', ' ', '{']
}

/// Weight one indexed byte load without wrapping the other lookups in its block.
fn byte_lookup_weights(source: &[char], part: &View) -> Vec<(Text, Text)> {
    let body = &part.clean;
    let byte = re_m(&format!(r"^[ \t]*[su]8[ \t]+({IDENT})[ \t]*;"));
    let pointer = re_m(&format!(r"^[ \t]*[su]8[ \t]*\*[ \t]*({IDENT})[ \t]*(?:=|;)"));
    let bytes: BTreeSet<_> = finditer(&byte, body, part.opening, part.end).iter()
        .map(|hit| group(body, hit, 1).to_vec()).collect();
    let tables: BTreeSet<_> = finditer(&pointer, body, part.opening, part.end).iter()
        .map(|hit| group(body, hit, 1).to_vec()).collect();
    if bytes.is_empty() || tables.is_empty() {
        return vec![];
    }
    let lookup = re_m(&format!(
        r"^([ \t]*)({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*\[[ \t]*{IDENT}[ \t]*[+-][ \t]*{IDENT}[ \t]*\][ \t]*;"
    ));
    finditer(&lookup, body, part.opening, part.end).into_iter()
        .filter(|hit| bytes.contains(group(body, hit, 2)) && tables.contains(group(body, hit, 3)))
        .filter_map(|hit| {
            let start = hit[0]?;
            let end = hit[1]?;
            let indent = group(body, &hit, 1);
            if follows_one_shot_open(body, start) {
                return None;
            }
            let mut wrapped = indent.to_vec();
            wrapped.extend(cs("do {\n"));
            wrapped.extend_from_slice(&source[start..end]);
            wrapped.push('\n');
            wrapped.extend_from_slice(indent);
            wrapped.extend(cs("} while (0);"));
            Some((cs(FAMILY), edit(source, &[(start, end, wrapped)])))
        }).take(24).collect()
}

/// Group two adjacent byte lookup blocks when the mirrored lookup already has
/// its own weight. The enclosing one-shot scope also weights the index preparation.
fn byte_lookup_block_weights(source: &[char], part: &View) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let lookup = re_m(&format!(
        concat!(
            r"^([ \t]*)\{{[ \t]*\r?\n",
            r"[ \t]*[su]8[ \t]*\*[ \t]*({id})[ \t]*=[^;\n{{}}]+;[ \t]*\r?\n",
            r"[ \t]*(?:s32|u32|int)[ \t]+({id})[ \t]*=[^;\n{{}}]+;[ \t]*\r?\n",
            r"([ \t]*do[ \t]*\{{[ \t]*\r?\n)?",
            r"[ \t]*({id})[ \t]*=[ \t]*\2[ \t]*\[[ \t]*\3[ \t]*[+-][ \t]*{id}[ \t]*\][ \t]*;[ \t]*\r?\n",
            r"([ \t]*\}}[ \t]*while[ \t]*\([ \t]*0[ \t]*\)[ \t]*;[ \t]*\r?\n)?",
            r"([ \t]*{id}\.{id}[ \t]*=[ \t]*\5[ \t]*;[ \t]*\r?\n)?[ \t]*\}}"
        ),
        id = IDENT,
    ));
    let adjustment = re(&format!(
        r"^\s*if\s*\(\s*({IDENT})\s*<\s*0\s*\)\s*\{{\s*\1\s*\+=\s*[0-9]+\s*;\s*\}}\s*$"
    ));
    let blocks: Vec<_> = finditer(&lookup, clean, part.opening, part.end).into_iter().filter_map(|hit| {
        let (start, end) = (hit[0]?, hit[1]?);
        let captured = |group: usize| hit[2 * group].is_some();
        let inner_wrap = captured(4);
        if inner_wrap != captured(6) || follows_one_shot_open(clean, start) {
            return None;
        }
        let indent = group(clean, &hit, 1);
        let mut replacement = indent.to_vec();
        replacement.extend(cs("do {\n"));
        replacement.extend_from_slice(&source[start..end]);
        replacement.push('\n');
        replacement.extend_from_slice(indent);
        replacement.extend(cs("} while (0);"));
        Some(((start, end, replacement), inner_wrap, captured(7)))
    }).collect();
    let mut paired = vec![];
    for adjacent in blocks.windows(2) {
        let [(first, true, true), (second, false, false)] = adjacent else { continue };
        if adjustment.match_at(&clean[first.1..second.0], 0).is_some() {
            paired.extend([first.clone(), second.clone()]);
        }
    }
    let mut out: Vec<_> = blocks.iter().take(20).map(|(block, _, _)| {
        (cs(FAMILY), edit(source, std::slice::from_ref(block)))
    }).collect();
    for pair in paired.chunks_exact(2).take(8) {
        out.push((cs(FAMILY), edit(source, pair)));
    }
    if (4..=16).contains(&paired.len()) {
        out.push((cs(FAMILY), edit(source, &paired)));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut result: Vec<(Text, Text)> = vec![];
    let Some(part) = view(source, name) else { return result };
    let typeof_re = re(&format!(r"\b__typeof__\s*\(\s*{IDENT}\s*\+\s*0\s*\)\s*\**\s*(?P<name>{IDENT})\s*;"));
    let body = slice(&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let typeof_names: HashSet<Text> = finditer(&typeof_re, body, 0, body.len()).iter().map(|m| group(body, m, 1).to_vec()).collect();
    let assign = re(&format!(r"\s*(?P<name>{IDENT})\s*=\s*{IDENT}\s*;\s*"));
    for (start, end, text, _, kind) in units(source, name) {
        let mut wrapped = cs("do { ");
        wrapped.extend_from_slice(strip(&text));
        wrapped.extend(cs(" } while (0);"));
        let single: Vec<Edit> = vec![(start, end, wrapped.clone())];
        result.push((cs(FAMILY), edit(source, &single)));
        let full = assign.match_at(&text, 0).filter(|m| m[1] == Some(text.len()));
        if let Some(m) = full {
            if kind == 2 && typeof_names.contains(group(&text, &m, 1)) && result.len() < LIMIT {
                let mut twice = cs("do { ");
                twice.extend_from_slice(&wrapped);
                twice.extend(cs(" } while (0);"));
                result.push((cs(FAMILY), edit(source, &[(start, end, twice)])));
            }
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    for child in byte_lookup_weights(source, &part).into_iter().chain(byte_lookup_block_weights(source, &part)) {
        if !result.iter().any(|saved| saved.1 == child.1) {
            result.push(child);
        }
    }
    let _ = slice_from;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if a.len() != 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "run_weight_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "run_weight_scope.units" => Some(list(&units(&text(a[0]), &text(a[1])), |(st, en, t, counts, kind)| {
            let pairs: Vec<String> = counts.iter().map(|(k, v)| format!("[{},{}]", s(k), v)).collect();
            tuple(&[st.to_string(), en.to_string(), s(t), format!("[{}]", pairs.join(",")), kind.to_string()])
        })),
        _ => Some("ni".into()),
    }
}

#[cfg(test)]
mod indexed_byte_weight_tests {
    use super::*;

    #[test]
    fn weights_repeated_lookup_block_pairs_together() {
        let mirrored = concat!(
            "{\n",
            "    u8 *table = get_table();\n",
            "    s32 at = coordinate(z);\n",
            "    do {\n",
            "        alpha = table[at - lower];\n",
            "    } while (0);\n",
            "    vertex.opacity = alpha;\n",
            "}",
        );
        let single = concat!(
            "{\n",
            "    u8 *table = get_table();\n",
            "    s32 at = coordinate(z);\n",
            "    extra = table[at - lower];\n",
            "}",
        );
        let adjustment = "if (z < 0) { z += 3; }";
        let pair = format!("{mirrored}\n{adjustment}\n{single}");
        let arrange = |pair: &str| format!(
            "void f(s32 z, s32 lower) {{\n    u8 alpha;\n    u8 extra;\n    if (choose()) {{\n{pair}\n    }} else {{\n{pair}\n    }}\n}}\n"
        );
        let before = arrange(&pair);
        let expected = arrange(&format!(
            "do {{\n{mirrored}\n}} while (0);\n{adjustment}\ndo {{\n{single}\n}} while (0);"
        ));
        let children = variants(&cs(&before), &cs("f"));
        assert!(children.iter().any(|(_, candidate)| candidate == &cs(&expected)));
        let with_call = before.replace(adjustment, "reload_coordinate();");
        let wrong = expected.replace(adjustment, "reload_coordinate();");
        assert!(!variants(&cs(&with_call), &cs("f")).iter().any(|(_, candidate)| candidate == &cs(&wrong)));
    }

    #[test]
    fn weights_one_byte_table_load_in_a_nested_block() {
        let src = concat!(
            "void f(s32 start, s32 at) {\n",
            "    u8 alpha;\n",
            "    s32 word;\n",
            "    while (more()) {\n",
            "        {\n",
            "            u8 *table = get_table();\n",
            "            alpha = table[at - start];\n",
            "            word = table[at - start];\n",
            "            use(alpha, word);\n",
            "        }\n",
            "    }\n",
            "}\n",
        );
        let before = "            alpha = table[at - start];";
        let after = "            do {\n            alpha = table[at - start];\n            } while (0);";
        let expected = src.replace(before, after);
        let children = variants(&cs(src), &cs("f"));
        assert!(children.iter().any(|(_, candidate)| candidate == &cs(&expected)));
        let twice = expected.replace(before, after);
        assert!(!variants(&cs(&expected), &cs("f")).iter().any(|(_, candidate)| candidate == &cs(&twice)));
        let wider = src.replace("u8 *table", "u16 *table");
        let wide_candidate = wider.replace(before, after);
        assert!(!variants(&cs(&wider), &cs("f")).iter().any(|(_, candidate)| candidate == &cs(&wide_candidate)));
    }
}

#[cfg(test)]
mod label_tests {
    use super::*;

    #[test]
    fn a_labelled_if_is_one_statement() {
        let text = cs("loop:\n    if (c) {\n        a = 1;\n        b = 2;\n    }\n    d += 1;\ncase 3:\n    e = 0;\n");
        let got: Vec<String> = block_statements(&text, 0, text.len()).iter().map(|&(a, b, _)| text[a..b].iter().collect()).collect();
        assert_eq!(got, ["if (c) {\n        a = 1;\n        b = 2;\n    }", "d += 1;", "e = 0;"]);
    }
}
