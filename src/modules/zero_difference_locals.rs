//! zero_difference_locals.py: the differences a condition tests against zero, each named in a local before the `if`.
//! Public Python-named function: `variants(source, name, header)`. Python's `lru_cache` on `_integer_declared` is not
//! reproduced (it only saves recompiling). `re.S` patterns are written with `[\s\S]`.
use super::pattern_repairs::blank_tail;
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::escape;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Set = BTreeSet<Text>;
const FAMILY: &str = "zero_difference_locals";
const EVERY: &str = "zero_difference_locals_all";
const WIDE: &str = "zero_difference_locals_wide";
const LIMIT: usize = 12;
const NARROW: &str = r"(?:s8|u8|s16|u16|signed\s+char|unsigned\s+char|unsigned\s+short|short)";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn string(t: &[char]) -> String {
    t.iter().collect()
}

fn full(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!("(?:{pattern})\\Z")).match_at(text, 0)
}

/// `_outer(text)`: `text` stripped, without the parentheses around all of it.
pub fn outer(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

/// `_flat(text)`: everything inside brackets blanked (to NUL and spaces), `->` written `..`.
pub fn flat(text: &[char]) -> Text {
    let pattern = re(r"([(\[])([^()\[\]]*)([)\]])");
    let mut text = text.to_vec();
    loop {
        let mut blanked: Text = vec![];
        let mut at = 0;
        for h in finditer(&pattern, &text, 0, text.len()) {
            let (s, e) = span(&h, 0);
            let inner = span(&h, 2);
            blanked.extend_from_slice(&text[at..s]);
            blanked.push('\0');
            blanked.extend(std::iter::repeat(' ').take(inner.1 - inner.0));
            blanked.push('\0');
            at = e;
        }
        blanked.extend_from_slice(&text[at..]);
        if blanked == text {
            let mut out = vec![];
            let mut i = 0;
            while i < text.len() {
                if text[i] == '-' && text.get(i + 1) == Some(&'>') {
                    out.extend(['.', '.']);
                    i += 2;
                } else {
                    out.push(text[i]);
                    i += 1;
                }
            }
            return out;
        }
        text = blanked;
    }
}

/// `_lines(name, context)`: the lines of `context` that name `name`.
fn lines(name: &[char], context: &[char]) -> Text {
    let mut found: Vec<Text> = vec![];
    let mut at = super::pattern_repairs::find_text(context, name, 0).map_or(-1isize, |a| a as isize);
    for hit in finditer(&re(&format!(r"{}(?![\w])", string(name))), context, 0, context.len()) {
        let (hs, he) = span(&hit, 0);
        if hs as isize >= at {
            let start = context[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let next = context[he..].iter().position(|&c| c == '\n').map(|p| p + he);
            let end = next.unwrap_or(context.len());
            at = end as isize;
            found.push(context[start..end].to_vec());
        }
    }
    found.join(&'\n')
}

/// `_integer_declared(name, context)`.
fn integer_declared(name: &[char], context: &[char]) -> bool {
    let text = lines(name, context);
    let pattern = re_m(&format!(
        r"(?:^|[;{{}},(]|\b(?:unsigned|signed|const|static|extern))\s*({IDENT})((?:\s*\*)*)\s*(?:{IDENT}\s*(?:\[[^\]\n]*\])?\s*,\s*)*(?<![\w.>]){}\s*(?=[;,=)\[:])",
        string(name)
    ));
    let declared: Vec<(Text, Text)> = finditer(&pattern, &text, 0, text.len())
        .iter()
        .map(|h| (group(&text, h, 1).to_vec(), group(&text, h, 2).to_vec()))
        .filter(|(k, _)| !["return", "goto", "case", "else"].iter().any(|w| string(k) == *w))
        .collect();
    !declared.is_empty()
        && declared.iter().all(|(kind, stars)| full(r"[su](?:8|16|32)|char|short|int|long|signed|unsigned", kind).is_some() && stars.is_empty())
}

fn pointer_cast_sub(text: &[char]) -> Text {
    let pattern = re(&format!(r"\(\s*(?:(?:struct|union|const|unsigned|signed)\s+)*{IDENT}\s*\*+\s*\)"));
    let mut out = vec![];
    let mut at = 0;
    for h in finditer(&pattern, text, 0, text.len()) {
        out.extend_from_slice(&text[at..h[0].unwrap()]);
        at = h[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    out
}

type Operand = (Set, Option<Text>);

/// `_operand(text, context)`: (the pointer names it reads through, the local it is) of an integer operand, or None.
fn operand(text: &[char], context: &[char]) -> Option<Operand> {
    let mut text = outer(text);
    let cast = re(&format!(r"^\(\s*{INTEGER}\s*\)\s*"));
    while let Some(m) = cast.match_at(&text, 0) {
        text = outer(slice_from(&text, m[1].unwrap()));
    }
    if full(NUMBER, &text).is_some() {
        return Some((Set::new(), None));
    }
    if full(IDENT, &text).is_some() {
        return if integer_declared(&text, context) { Some((Set::new(), Some(text))) } else { None };
    }
    if let Some(f) = full(&format!(r"M2C_FIELD\s*\(\s*({IDENT})\s*,\s*{INTEGER}\s*\*\s*,\s*-?{NUMBER}\s*\)"), &text) {
        return Some((Set::from([group(&text, &f, 1).to_vec()]), None));
    }
    if let Some(d) = full(&format!(r"\*\s*\(\s*{INTEGER}\s*\*\s*\)\s*([\s\S]+)"), &text) {
        let inner = pointer_cast_sub(&outer(group(&text, &d, 1)));
        let base = full(&format!(r"\(?\s*({IDENT})\s*\)?\s*(?:\+\s*{NUMBER})?"), &outer(&inner));
        let o = outer(&inner);
        return base.map(|b| (Set::from([group(&o, &b, 1).to_vec()]), None));
    }
    if let Some(m) = full(&format!(r"([\s\S]+?)(?:->|\.)\s*({IDENT})"), &text) {
        if integer_declared(group(&text, &m, 2), context) {
            let base = outer(&pointer_cast_sub(&outer(group(&text, &m, 1))));
            // `re.sub(r'\[\s*NUMBER\s*\]$', '', base)`
            let tail = re(&format!(r"\[\s*{NUMBER}\s*\]$"));
            let mut stripped = vec![];
            let mut at = 0;
            for h in finditer(&tail, &base, 0, base.len()) {
                stripped.extend_from_slice(&base[at..h[0].unwrap()]);
                at = h[1].unwrap();
            }
            stripped.extend_from_slice(&base[at..]);
            return if full(IDENT, &stripped).is_some() { Some((Set::from([stripped]), None)) } else { None };
        }
    }
    None
}

/// `_split(inner, operator)`: the two sides of the only top-level `operator` of `inner`.
fn split(inner: &[char], operator: &str) -> Option<(Text, Text)> {
    let f = flat(inner);
    let found: Vec<usize>;
    if operator == "-" {
        if re("&&|\\|\\||[<>=!?,&|^]|\\+").search(&f, 0).is_some() {
            return None;
        }
        let pattern = re("(?<=[\\w\0\\]])\\s*-(?![-=])");
        found = finditer(&pattern, &f, 0, f.len())
            .iter()
            .map(|h| {
                let at = h[0].unwrap();
                at + f[at..].iter().position(|&c| c == '-').unwrap()
            })
            .collect();
    } else {
        if re(r"&&|\|\||[?,]").search(&f, 0).is_some() || finditer(&re(r"==|!="), &f, 0, f.len()).len() != 1 {
            return None;
        }
        found = vec![re(r"==|!=").search(&f, 0).unwrap()[0].unwrap()];
    }
    if found.len() != 1 {
        return None;
    }
    Some((inner[..found[0]].to_vec(), inner[found[0] + operator.chars().count()..].to_vec()))
}

/// One test: (start, end, left, right, sign, pointer bases, locals, is a difference).
type Test = (usize, usize, Text, Text, Text, Set, Set, bool);

fn tests(condition: &[char], context: &[char]) -> Vec<Test> {
    let mut found: Vec<Test> = vec![];
    for opening in finditer(&re(r"\("), condition, 0, condition.len()) {
        let start = opening[0].unwrap();
        let Some(past) = close(condition, start, '(', ')') else { return vec![] };
        let end = past - 1;
        let inner = slice(condition, start + 1, end).to_vec();
        let zero = re(r"\s*([=!]=)\s*0(?![\w.])").match_at(slice_from(condition, end + 1), 0);
        if let Some(z) = &zero {
            if let Some(sides) = split(&outer(&inner), "-") {
                let parts = [operand(&sides.0, context), operand(&sides.1, context)];
                if let [Some(p0), Some(p1)] = parts {
                    let after = slice_from(condition, end + 1);
                    let mut bases = p0.0.clone();
                    bases.extend(p1.0.clone());
                    let locals: Set = [p0.1, p1.1].into_iter().flatten().collect();
                    found.push((
                        start,
                        end + 1 + z[1].unwrap(),
                        strip(&sides.0).to_vec(),
                        strip(&sides.1).to_vec(),
                        group(after, z, 1).to_vec(),
                        bases,
                        locals,
                        true,
                    ));
                    continue;
                }
            }
        }
        let f = flat(&inner);
        if let Some(c) = re(r"==|!=").search(&f, 0) {
            let sign = f[c[0].unwrap()..c[1].unwrap()].to_vec();
            if let Some(sides) = split(&inner, &string(&sign)) {
                if !(full(r"0|NULL", &outer(&sides.0)).is_some() || full(r"0|NULL", &outer(&sides.1)).is_some()) {
                    let parts = [operand(&sides.0, context), operand(&sides.1, context)];
                    if let [Some(p0), Some(p1)] = parts {
                        let mut bases = p0.0.clone();
                        bases.extend(p1.0.clone());
                        let locals: Set = [p0.1, p1.1].into_iter().flatten().collect();
                        found.push((start, end + 1, strip(&sides.0).to_vec(), strip(&sides.1).to_vec(), sign, bases, locals, false));
                    }
                }
            }
        }
    }
    found
}

/// `_pure(condition)`.
fn pure(condition: &[char]) -> bool {
    if re(r"\+\+|--|(?<![=!<>])=(?!=)|<<=|>>=|\bvolatile\b").search(condition, 0).is_some() {
        return false;
    }
    let called = finditer(&re(&format!(r"\b({IDENT})\s*\(")), condition, 0, condition.len())
        .iter()
        .any(|h| !["M2C_FIELD", "sizeof"].iter().any(|k| group(condition, h, 1) == chars(k).as_slice()));
    !called && re(r"[\])]\s*\((?=[^()]*,)").search(condition, 0).is_none()
}

fn read_through(text: &[char], base: &[char]) -> bool {
    let b = string(base);
    re(&format!(
        r"M2C_FIELD\s*\(\s*{b}\s*,|(?<![\w.>]){b}\s*(?:->|\[)|\*\s*\([^()]*\*\s*\)\s*\(*\s*{b}\b|\*\s*\)\s*{b}\s*\)\s*->|(?<![\w)\]])\s*\*\s*{b}\b"
    ))
    .search(text, 0)
    .is_some()
}

/// `_before(clean, opening, at)`: the statements of the enclosing blocks that always run before offset `at`.
fn before(clean: &[char], opening: usize, at: usize) -> Text {
    let mut text = slice(clean, opening + 1, at).to_vec();
    let block = re(r"\{[^{}]*\}");
    loop {
        let mut shorter = vec![];
        let mut pos = 0;
        for h in finditer(&block, &text, 0, text.len()) {
            shorter.extend_from_slice(&text[pos..h[0].unwrap()]);
            shorter.push(';');
            pos = h[1].unwrap();
        }
        shorter.extend_from_slice(&text[pos..]);
        if shorter == text {
            break;
        }
        text = shorter;
    }
    let keyword = re(r"\s*(?:if|else|while|for|case|default|switch)\b");
    let mut pieces: Vec<Text> = vec![];
    let mut piece: Text = vec![];
    for &c in &text {
        if c == ';' || c == '{' || c == '}' {
            pieces.push(std::mem::take(&mut piece));
        } else {
            piece.push(c);
        }
    }
    pieces.push(piece);
    pieces.into_iter().filter(|p| keyword.match_at(p, 0).is_none()).collect::<Vec<_>>().join(&' ')
}

/// `_widen`: the edits that declare `s32` each narrow local in `names` that only ever holds a load of its own type.
fn widen(clean: &[char], opening: usize, end: usize, names: &Set) -> Vec<Edit> {
    let mut edits = vec![];
    let body = slice(clean, opening, end);
    for name in names {
        let n = string(name);
        let Some(declared) = re(&format!(r"\b({NARROW})(\s+){n}\s*;")).search(body, 0) else { continue };
        let writes = re(&format!(
            r"(?<![\w.>]){n}\s*(?:\+\+|--|[-+*/%&|^]=|<<=|>>=)|(?:\+\+|--)\s*{n}\b|(?&)\s*{n}\b"
        ));
        if writes.search(body, 0).is_some() {
            continue;
        }
        let kind: String = escape(group(body, &declared, 1)).iter().collect();
        let values: Vec<Text> = finditer(&re(&format!(r"(?<![\w.>]){n}\s*=(?!=)\s*([^;]*);")), body, 0, body.len())
            .iter()
            .map(|h| group(body, h, 1).to_vec())
            .collect();
        let shape = format!(r"(?:M2C_FIELD\s*\([^,]*,\s*{kind}\s*\*\s*,[^()]*\)|\*\s*\(\s*{kind}\s*\*\s*\)[\s\S]*)");
        if !values.is_empty() && values.iter().all(|v| full(&shape, strip(v)).is_some()) {
            let (s, e) = span(&declared, 1);
            edits.push((opening + s, opening + e, chars("s32")));
        }
    }
    edits
}

/// `_term(source, offset, condition, side)`.
fn term(source: &[char], offset: usize, condition: &[char], side: &[char]) -> Text {
    let at = offset + super::pattern_repairs::find_text(condition, side, 0).unwrap();
    let text = slice(source, at, at + side.len()).to_vec();
    if re(r"[-+]").search(&flat(&text), 0).is_some() && text.first() != Some(&'*') {
        let mut t = vec!['('];
        t.extend(text);
        t.push(')');
        t
    } else {
        text
    }
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(clean, opening, end), 0).is_some() {
        return vec![];
    }
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(clean);
    if !finditer(&re(r"\bzdiff\d+\b"), clean, 0, clean.len()).is_empty() {
        return vec![];
    }
    let mut children: Vec<(String, Text)> = vec![];
    let region = slice(clean, opening, end);
    for statement in finditer(&re(r"\bif\s*\("), region, 0, region.len()) {
        let at = opening + statement[0].unwrap();
        let start = opening + statement[1].unwrap() - 1;
        let Some(past) = close(clean, start, '(', ')') else { continue };
        let prior = rstrip(slice(clean, 0, at));
        if !matches!(prior.last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        let condition = slice(clean, start + 1, past - 1).to_vec();
        if !pure(&condition) {
            continue;
        }
        let all_tests = tests(&condition, &context);
        if !all_tests.iter().any(|t| t.7) {
            continue;
        }
        let cut = re(r"&&|\|\|").search(&condition, 0).map_or(condition.len(), |m| m[0].unwrap());
        let mut earlier = before(clean, opening, at);
        earlier.extend(chars(" ; "));
        earlier.extend_from_slice(&condition[..cut]);
        let offset = start + 1;
        let diffs: Vec<&Test> = all_tests.iter().filter(|t| t.7).collect();
        for (family, chosen) in [(FAMILY, diffs.clone()), (EVERY, all_tests.iter().collect())] {
            if family == EVERY && chosen.len() == diffs.len() {
                continue;
            }
            if !chosen.iter().all(|t| t.5.iter().all(|b| read_through(&earlier, b))) {
                continue;
            }
            let before_if = slice(source, 0, at);
            let indent = {
                let m = blank_tail(before_if);
                before_if[m[0].unwrap()..m[1].unwrap()].to_vec()
            };
            let names: Vec<String> = (0..chosen.len()).map(|i| format!("zdiff{i}")).collect();
            let mut sets: Text = vec![];
            for (new, t) in names.iter().zip(&chosen) {
                sets.extend(chars(&format!("{new} = ")));
                sets.extend(term(source, offset, &condition, &t.2));
                sets.extend(chars(" - "));
                sets.extend(term(source, offset, &condition, &t.3));
                sets.extend(chars(";\n"));
                sets.extend_from_slice(&indent);
            }
            let declarations: String = names.iter().map(|n| format!("\n    s32 {n};")).collect();
            let mut edits: Vec<Edit> = vec![(opening + 1, opening + 1, chars(&declarations)), (at, at, sets)];
            for (new, t) in names.iter().zip(&chosen) {
                edits.push((offset + t.0, offset + t.1, chars(&format!("({new} {} 0)", string(&t.4)))));
            }
            children.push((family.to_string(), edit(source, &edits)));
            let mut locals = Set::new();
            for t in &chosen {
                locals.extend(t.6.iter().cloned());
            }
            let wider = widen(clean, opening, end, &locals);
            if !wider.is_empty() {
                let mut with = edits.clone();
                with.extend(wider);
                children.push((WIDE.to_string(), edit(source, &with)));
            }
        }
        if children.len() >= LIMIT {
            break;
        }
    }
    children.truncate(LIMIT);
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_difference_locals.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
