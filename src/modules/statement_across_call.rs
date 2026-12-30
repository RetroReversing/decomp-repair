//! statement_across_call.py: a one-line store or initialiser moved across the call beside it, and a test's call taken out first.
//! Public: [`variants`]`(source, name, header)`, [`LIMIT`]. Complete. `None` (`ni`) where the Python raises
//! (`_insert_declaration` with no indented line) or would never end (a `do {} while` with no `;` after it).
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::local_split_reuse::{balanced, insert_declaration, return_type};
use super::pattern_repairs::{finditer, group, lstrip, re, slice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Out = Vec<(String, Text)>;
type R<T> = Option<T>;

const FAMILY_HOIST: &str = "statement_hoist_over_call";
const FAMILY_SINK: &str = "statement_sink_past_call";
const FAMILY_CONDITION: &str = "condition_call_before_store";
pub const LIMIT: usize = 8;
const REACH: usize = 2;
const KEYWORDS: [&str; 20] = [
    "break", "case", "continue", "default", "do", "else", "enum", "extern", "for", "goto", "if", "register", "return", "sizeof", "static", "struct",
    "switch", "typedef", "union", "while",
];
const SIMPLE: &str = r"(?:([^;{}=!<()]*(?:M2C_FIELD\s*\([^;{}=]*\)|\*\s*\([^;{}=]*\)[^;{}=]*)?[^;{}=!<()]*?)\s*=(?!=)\s*(-?\s*(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?[fFuU]*))\s*;)\Z";

fn call_re() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.>])(?!(?:{})\b)({IDENT})\s*\(", KEYWORDS.join("|")))
}

fn rfind(t: &[char], c: char, hi: usize) -> isize {
    t[..hi.min(t.len())].iter().rposition(|&x| x == c).map_or(-1, |p| p as isize)
}

/// `_statements(clean, lo, hi)`: `(start, end, compound)`.
pub fn statements(clean: &[char], lo: usize, hi: usize) -> R<Vec<(usize, usize, bool)>> {
    let mut out = vec![];
    let mut at = lo;
    let hi_len = hi.min(clean.len());
    while at < hi {
        while at < hi && matches!(clean.get(at), Some(' ' | '\t' | '\r' | '\n')) {
            at += 1;
        }
        if at >= hi {
            break;
        }
        let start = at;
        let (mut depth, mut brace) = (0i64, false);
        while at < hi {
            let c = *clean.get(at)?;
            if c == '(' {
                depth += 1;
            } else if c == ')' {
                depth -= 1;
            } else if c == '{' && depth == 0 {
                brace = true;
                let mut level = 0i64;
                while at < hi {
                    level += match clean.get(at) {
                        Some('{') => 1,
                        Some('}') => -1,
                        _ => 0,
                    };
                    at += 1;
                    if level == 0 {
                        break;
                    }
                }
                let rest = lstrip(slice(clean, at, hi));
                if rest.starts_with(&cs("else")) {
                    at = hi_len - rest.len() + 4;
                    continue;
                }
                if re(r"\s*while\b").match_at(rest, 0).is_some() && re(r"\s*do\b").match_at(slice(clean, start, start + 8), 0).is_some() {
                    let semi = clean.iter().skip(at).position(|&x| x == ';')?;
                    at += semi + 1;
                }
                break;
            } else if c == ';' && depth == 0 {
                at += 1;
                break;
            }
            at += 1;
        }
        let compound = brace || re(r"(?:if|for|while|switch|do)\b").match_at(slice(clean, start, at), 0).is_some();
        out.push((start, at, compound));
    }
    Some(out)
}

/// `_blocks(clean, lo, hi)`.
pub fn blocks(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut stack = vec![];
    let mut found = vec![(lo, hi.wrapping_sub(1))];
    for at in lo..hi.min(clean.len()) {
        if clean[at] == '{' {
            stack.push(at);
        } else if clean[at] == '}' {
            if let Some(o) = stack.pop() {
                found.push((o + 1, at));
            }
        }
    }
    found
}

fn line_span(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let begin = (rfind(source, '\n', start) + 1) as usize;
    let stop = source.iter().skip(end).position(|&c| c == '\n').map_or(source.len(), |p| end + p);
    let blank = |t: &[char]| t.iter().all(|&c| py_isspace(c));
    if blank(slice(source, begin, start)) && blank(slice(source, end, stop)) {
        return (begin, (stop + 1).min(source.len()));
    }
    (start, end)
}

/// `_simple(clean, start, end)`: the left side of a plain literal assignment (`None` for no match or a compound assignment).
fn simple(clean: &[char], start: usize, end: usize) -> Option<Text> {
    let text = super::csource::strip(slice(clean, start, end));
    let m = re(SIMPLE).match_at(text, 0)?;
    let lhs = group(text, &m, 1);
    if matches!(super::pattern_repairs::rstrip(lhs).last(), Some('+' | '-' | '*' | '/' | '%' | '&' | '|' | '^' | '<' | '>')) {
        return None;
    }
    Some(lhs.to_vec())
}

pub fn has_call(clean: &[char], start: usize, end: usize) -> bool {
    let t = slice(clean, start, end);
    let mut text: Text = vec![];
    let word = cs("M2C_FIELD");
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(&word) {
            i += word.len();
        } else {
            text.push(t[i]);
            i += 1;
        }
    }
    call_re().search(&text, 0).is_some()
}

fn squeeze(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn indent_at(source: &[char], start: usize) -> Text {
    let from = (rfind(source, '\n', start) + 1) as usize;
    source[from..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

fn move_children(source: &[char], name: &[char], part: &View) -> Out {
    let mut out: Out = vec![];
    let clean = &part.clean;
    for (lo, hi) in blocks(clean, part.opening + 1, part.end) {
        let Some(items) = statements(clean, lo, hi) else { return out };
        for (index, &(start, end, compound)) in items.iter().enumerate() {
            let Some(lhs) = (if compound { None } else { simple(clean, start, end) }) else { continue };
            // A call can read or write a global or what a pointer reaches, and nothing here shows the target's order.
            let target: String = lhs.iter().collect();
            if has_call(clean, start, end) || own_word(part, target.trim()).is_none() {
                continue;
            }
            for direction in [-1i64, 1] {
                for reach in 1..=REACH {
                    let passed: Vec<(usize, usize, bool)> = if direction < 0 {
                        if index < reach {
                            continue;
                        }
                        items[index - reach..index].to_vec()
                    } else {
                        items.iter().skip(index + 1).take(reach).copied().collect()
                    };
                    if passed.len() != reach {
                        continue;
                    }
                    if passed.iter().any(|i| i.2) || !passed.iter().any(|&(a, b, _)| has_call(clean, a, b)) {
                        continue;
                    }
                    let mut between: Text = vec![];
                    for &(a, b, _) in &passed {
                        between.extend(squeeze(slice(clean, a, b)));
                    }
                    let place = squeeze(&lhs);
                    let plain = re(&format!(r"(?:{IDENT})\Z")).match_at(&place, 0).is_some();
                    let hit = if plain {
                        re(&format!(r"(?<![\w.>]){}\b", escape(&place).iter().collect::<String>())).search(&between, 0).is_some()
                    } else {
                        place.is_empty() || between.windows(place.len()).any(|w| w == &place[..])
                    };
                    if hit {
                        continue;
                    }
                    let text = slice(source, start, end).to_vec();
                    let cut = line_span(source, start, end);
                    let indent = indent_at(source, start);
                    let (child, family) = if direction < 0 {
                        let first = passed[0].0;
                        let at = (rfind(source, '\n', first) + 1) as usize;
                        let mut ins = indent.clone();
                        ins.extend_from_slice(&text);
                        ins.push('\n');
                        let edits: Vec<Edit> = vec![(cut.0, cut.1, vec![]), (at, at, ins)];
                        (edit(source, &edits), FAMILY_HOIST)
                    } else {
                        let last = passed[passed.len() - 1].1;
                        let mut ins = vec!['\n'];
                        ins.extend_from_slice(&indent);
                        ins.extend_from_slice(&text);
                        let edits: Vec<Edit> = vec![(cut.0, cut.1, vec![]), (last, last, ins)];
                        (edit(source, &edits), FAMILY_SINK)
                    };
                    if view(&child, name).is_some() {
                        out.push((family.to_string(), child));
                    }
                }
            }
        }
    }
    out
}

/// The declared type of `name`, when it is a parameter or a local of this function whose address is never taken: a
/// call can then neither read it nor write it.
pub(super) fn own_word(part: &View, name: &str) -> Option<String> {
    let body = part.body();
    let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    if !plain || address_taken(body, &cs(name)) {
        return None;
    }
    let head = part.clean[..part.opening].iter().rposition(|&c| c == '(').unwrap_or(part.opening);
    let parameters = slice(&part.clean, head, part.opening);
    let declared = |pattern: String, text: &[char]| {
        let pattern = super::pattern_repairs::re_m(&pattern);
        let m = pattern.search(text, 0)?;
        let kind: String = group(text, &m, 1).iter().collect();
        let kind = kind.split_whitespace().collect::<Vec<_>>().join(" ");
        (!kind.starts_with("static") && !kind.starts_with("extern") && !matches!(kind.as_str(), "return" | "goto")).then_some(kind)
    };
    declared(format!(r"^[ \t]*((?:[A-Za-z_]\w*[ \t]+)*?[A-Za-z_]\w*[ \t*]*)(?<=[ \t*]){name}[ \t]*(?:=[^;]*)?;"), body)
        .or_else(|| declared(format!(r"[(,]\s*((?:[A-Za-z_]\w*\s+)*?[A-Za-z_]\w*[\s*]*)(?<=[\s*]){name}\s*[,)]"), parameters))
}

/// Whether `value` is made of this function's own words and constants only: no memory a call could write.
fn pure(part: &View, value: &str) -> bool {
    let value = cs(value);
    if re(r"->|\.[A-Za-z_]|\[|M2C_").search(&value, 0).is_some() {
        return false;
    }
    // a `*` that multiplies is as harmless as any operator, but one that reads is not told apart here
    if value.contains(&'*') {
        return false;
    }
    re(r"(?<![\w.])[A-Za-z_]\w*").find_all(&value).iter().all(|m| {
        let word: String = value[m[0].unwrap()..m[1].unwrap()].iter().collect();
        matches!(word.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "int" | "f32") || own_word(part, &word).is_some()
    })
}

/// Two sinks the one-statement move misses: the last statement of a `do { .. } while (0);` wrapper past the call after it
/// (a scheduling scope an earlier step put there), and a run of loads past the call whose result one of them is taken
/// from (`a = p->x; b = p->y; v = f(q) - a;` as `v = f(q); a = p->x; b = p->y; v -= a;`), which m2c writes above the call
/// though the target loads them after it. A load moved past a call is the same program only when the target loads there,
/// which `after(callee, loads)` answers: without a listing no load moves (`statement_loads_after_call`).
pub(super) fn after_call_children(source: &[char], name: &[char], part: &View, header: &[char], after: &dyn Fn(&str, &[String]) -> bool) -> Out {
    let mut out: Out = vec![];
    let clean = &part.clean;
    let text = |a: usize, b: usize| super::csource::strip(slice(clean, a, b)).iter().collect::<String>();
    let ident = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '_') && !t.starts_with(|c: char| c.is_ascii_digit());
    let names = |t: &str, v: &str| t.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == v);
    // `x = <a load>;`
    let load = |t: &str| -> Option<String> {
        let (lhs, value) = t.strip_suffix(';')?.split_once(" = ")?;
        let memory = value.contains("M2C_FIELD(") || value.contains("->") || value.starts_with('*');
        let calls = value.replace("M2C_FIELD(", "");
        let calls = call_re().search(&cs(&calls), 0).is_some();
        // a global written after the call instead of before it is another program
        let own = ident(lhs) && own_word(part, lhs).is_some();
        (own && memory && !calls && !value.contains("++") && !value.contains("--")).then(|| lhs.to_string())
    };
    for (lo, hi) in blocks(clean, part.opening + 1, part.end) {
        let Some(items) = statements(clean, lo, hi) else { return out };
        for index in 1..items.len() {
            let (start, end, compound) = items[index];
            if compound || !has_call(clean, start, end) {
                continue;
            }
            let call = text(start, end);
            let before = items[index - 1];
            let wrapper = text(before.0, before.1);
            if before.2 && wrapper.starts_with("do") && wrapper.split_whitespace().collect::<String>().ends_with("}while(0);") {
                let open = (before.0..before.1).find(|&i| clean[i] == '{');
                let close = (before.0..before.1).rev().find(|&i| clean[i] == '}');
                let inner = open.zip(close).and_then(|(a, b)| statements(clean, a + 1, b));
                if let Some(&(a, b, nested)) = inner.as_ref().and_then(|i| i.last()) {
                    let moved = text(a, b);
                    let (lhs, value) = moved.strip_suffix(';').and_then(|m| m.split_once(" = ")).unwrap_or(("", ""));
                    let assigned = call.split_once(" = ").map_or("", |x| x.0.trim());
                    if !nested && ident(lhs) && own_word(part, lhs).is_some() && pure(part, value) && (assigned.is_empty() || !names(value, assigned)) && !names(&call, lhs) {
                        let mut ins = vec!['\n'];
                        ins.extend(indent_at(source, start));
                        ins.extend_from_slice(slice(source, a, b));
                        let cut = line_span(source, a, b);
                        out.push((FAMILY_SINK.to_string(), edit(source, &[(cut.0, cut.1, vec![]), (end, end, ins)])));
                    }
                }
            }
            // The loads just above the call statement.
            let mut first = index;
            while first > 0 && !items[first - 1].2 && load(&text(items[first - 1].0, items[first - 1].1)).is_some() {
                first -= 1;
            }
            // A load the call reads stays above it, with those before it.
            let read: String = call.split_once(" = ").map_or(call.clone(), |x| x.1.to_string());
            let passed = read.rsplit_once(") ").map_or(read.as_str(), |x| x.0);
            while first < index && load(&text(items[first].0, items[first].1)).is_some_and(|l| names(passed, &l)) {
                first += 1;
            }
            if first == index {
                continue;
            }
            let loaded: Vec<String> = items[first..index].iter().filter_map(|i| load(&text(i.0, i.1))).collect();
            // `v = f(..) - x;` with `x` one of the loads is split.
            let split = call.strip_suffix(';').and_then(|c| {
                let (lhs, value) = c.split_once(" = ")?;
                let (rest, x) = value.rsplit_once(' ')?;
                let (rest, op) = rest.rsplit_once(' ')?;
                // `v = f() - x` converts after subtracting, `v -= x` before: alike for integers (truncating twice is
                // truncating once), not once a float is converted on the way
                let integer = |n: &str| own_word(part, n).is_some_and(|k| matches!(k.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "int"));
                let single = |n: &str| own_word(part, n).is_some_and(|k| k == "f32");
                let callee = rest.split('(').next().unwrap_or("").trim();
                let floats = |text: &[char]| super::pattern_repairs::re(&format!(r"\b(?:f32|f64|float|double)\s+{callee}\s*\(")).search(text, 0).is_some();
                let alike = integer(lhs) && integer(x) && ident(callee) && !floats(clean) && !floats(header) || single(lhs) && single(x);
                (ident(lhs) && alike && matches!(op, "-" | "+") && rest.ends_with(')') && loaded.iter().any(|l| l == x))
                    .then(|| (format!("{lhs} = {rest};"), format!("{lhs} {op}= {x};")))
            });
            let (head, tail) = match &split {
                Some((head, tail)) => (head.clone(), Some(tail.clone())),
                None => (call.clone(), None),
            };
            let args = head.split_once(" = ").map_or(head.as_str(), |x| x.1);
            if loaded.iter().any(|l| names(args, l)) || head.split_once(" = ").is_some_and(|x| loaded.iter().any(|l| l == x.0)) {
                continue;
            }
            let callee = args.split('(').next().unwrap_or("").trim();
            if !after(callee, &items[first..index].iter().map(|i| text(i.0, i.1)).collect::<Vec<_>>()) {
                continue;
            }
            let indent: String = indent_at(source, start).iter().collect();
            let mut block = vec![format!("{}", head)];
            block.extend(items[first..index].iter().map(|i| slice(source, i.0, i.1).iter().collect::<String>()));
            block.extend(tail);
            let joined = block.join(&format!("\n{indent}"));
            out.push((FAMILY_SINK.to_string(), edit(source, &[(items[first].0, end, cs(&joined))])));
        }
    }
    out.retain(|(_, child)| view(child, name).is_some());
    out
}

fn condition_children(source: &[char], name: &[char], part: &View, header: &[char]) -> R<Out> {
    let mut out: Out = vec![];
    let clean = &part.clean;
    let mut used: BTreeSet<Text> =
        re(IDENT).find_all(slice(clean, part.opening, part.end)).iter().map(|m| clean[part.opening + m[0].unwrap()..part.opening + m[1].unwrap()].to_vec()).collect();
    let calls = call_re();
    for (lo, hi) in blocks(clean, part.opening + 1, part.end) {
        let items = statements(clean, lo, hi)?;
        for pair in items.windows(2) {
            let ((start, end, compound), (nstart, nend, ncompound)) = (pair[0], pair[1]);
            // as in `move_children`: only a local of this function's own is out of the call's reach
            let own = simple(clean, start, end).is_some_and(|l| own_word(part, l.iter().collect::<String>().trim()).is_some());
            if compound || !ncompound || !own || has_call(clean, start, end) {
                continue;
            }
            if re(&format!(r"(?:case\b|default\b|{IDENT}\s*:(?!:))")).match_at(lstrip(slice(clean, start, end)), 0).is_some() {
                continue;
            }
            let Some(head) = re(r"if\s*\(").match_at(slice(clean, nstart, nend), 0) else { continue };
            let open_at = nstart + head[1].unwrap() - 1;
            let close = balanced(clean, open_at as isize);
            if close < 0 {
                continue;
            }
            let close = close as usize;
            let test = slice(clean, open_at + 1, close - 1);
            let found = finditer(&calls, test, 0, test.len());
            if found.len() != 1 || re(r"&&|\|\||\?").search(test, 0).is_some() {
                continue;
            }
            let c = &found[0];
            let callee = group(test, c, 1);
            let kind_name = return_type(header, callee);
            let last_word_void = kind_name.split(|&x| py_isspace(x)).filter(|w| !w.is_empty()).last().map_or(false, |w| w == &cs("void")[..]);
            if kind_name.is_empty() || (last_word_void && kind_name.last() != Some(&'*')) {
                continue;
            }
            let stop = balanced(clean, (open_at + c[1].unwrap()) as isize);
            if stop < 0 {
                continue;
            }
            let call_text: Text = slice(test, c[0].unwrap(), (stop as usize).saturating_sub(open_at + 1)).to_vec();
            let local = format!("call_{}", used.len());
            let indent = indent_at(source, start);
            let at = (rfind(source, '\n', start) + 1) as usize;
            let mut line = indent;
            line.extend(cs(&local));
            line.extend(cs(" = "));
            line.extend_from_slice(&call_text);
            line.extend(cs(";\n"));
            let s0 = open_at + 1 + c[0].unwrap();
            let edits: Vec<Edit> = vec![(s0, s0 + call_text.len(), cs(&local)), (at, at, line)];
            let child = edit(source, &edits);
            if let Some(moved) = view(&child, name) {
                let kn: String = kind_name.iter().collect();
                let declaration = if kind_name.last() == Some(&'*') { format!("{kn}{local};") } else { format!("{kn} {local};") };
                out.push((FAMILY_CONDITION.to_string(), insert_declaration(&child, &moved, &declaration, None)?));
                used.insert(cs(&local));
            }
        }
    }
    Some(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Out> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = slice(&part.clean, part.opening, part.end);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() || super::pattern_repairs::re_m(r"^\s*#").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let mut out = condition_children(source, name, &part, header)?;
    if re(r"\bgoto\b").search(body, 0).is_none() {
        out.extend(after_call_children(source, name, &part, header, &|_, _| false));
        out.extend(move_children(source, name, &part));
    }
    let mut seen: Out = vec![];
    for item in out {
        if item.1 != source && !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen.truncate(LIMIT);
    Some(seen)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_across_call.variants" => {
            if a.len() < 2 || a.len() > 3 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = if a.len() == 3 { text(a[2]) } else { vec![] };
            Some(variants(&text(a[0]), &text(a[1]), &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod after_call_tests {
    use super::*;

    #[test]
    fn sinks_out_of_a_wrapper_and_never_a_load_without_a_listing() {
        let out = |src: &str| -> Vec<String> { variants(&cs(src), &cs("f"), &[]).unwrap().iter().map(|(_, t)| t.iter().collect()).collect() };
        let found = out("void f(void) {\n    s32 v;\n    do {\n    D = 0;\n    v = 8;\n    } while (0);\n    g();\n    h(v);\n}\n");
        assert!(found.iter().any(|t| t.contains("g();\n    v = 8;")), "{found:?}");
        let found = out("void f(S *p) {\n    s32 a;\n    s32 v;\n    a = p->x;\n    v = g(1) - a;\n    h(v);\n}\n");
        assert!(!found.iter().any(|t| t.contains("v -= a;")), "{found:?}");
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    fn sunk(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).unwrap_or_default().into_iter().filter(|(f, _)| f == FAMILY_SINK).map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_wrapper_gives_up_only_a_value_the_call_cannot_touch() {
        let src = |set: &str| format!("void f(s32 a) {{\n    s32 v;\n    do {{\n        g = 0;\n        {set}\n    }} while (0);\n    h();\n    k(v);\n}}\n");
        assert!(sunk(&src("v = a + 1;")).iter().any(|c| c.contains("h();\n    v = a + 1;")));
        for set in ["g2 = 1;", "v = g2;", "v = *p;", "v = D_1[0];"] {
            assert!(!sunk(&src(set)).iter().any(|c| c.contains(&format!("h();\n    {set}"))), "{set}");
        }
    }

    #[test]
    fn a_store_a_call_could_see_stays_on_its_side_of_it() {
        let src = "void f(s32 *p) {\n    s32 v;\n    v = 0;\n    g();\n    v = 1;\n    if (h() == 0) {\n        k(v);\n    }\n}\n";
        let kids = |s: &str| variants(&cs(s), &cs("f"), &cs("s32 h(void);")).unwrap().len();
        assert!(kids(src) > 0);
        for place in ["D", "*p", "p[1]"] {
            assert_eq!(kids(&src.replace("    v = 0;", &format!("    {place} = 0;")).replace("    v = 1;", &format!("    {place} = 1;"))), 0, "{place}");
        }
    }

    #[test]
    fn loads_sink_only_into_locals_and_split_only_alike_words() {
        let sunk = |source: &str| -> Vec<String> {
            let source = cs(source);
            let part = view(&source, &cs("f")).unwrap();
            after_call_children(&source, &cs("f"), &part, &[], &|_, _| true).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
        };
        let src = "void f(void *p) {\n    s32 a;\n    s32 v;\n    a = M2C_FIELD(p, s32 *, 4);\n    v = g(1) - a;\n    k(v);\n}\n";
        assert!(sunk(src).iter().any(|c| c.contains("v = g(1);\n    a = M2C_FIELD(p, s32 *, 4);\n    v -= a;")));
        for (from, to) in [("    s32 a;\n", ""), ("void f(void *p) {", "f32 g(s32);\nvoid f(void *p) {"), ("    s32 a;", "    f32 a;")] {
            assert!(!sunk(&src.replace(from, to)).iter().any(|c| c.contains("v -= a;")), "{to}");
        }
    }
}
