//! loop_invariant_expression_hoist.py: a loop-invariant expression computed inside a loop, written once into a local before
//! the loop (and the empty `do { } while (0);` fences gone). Complete for every argument except a function with no `(` ... `)`
//! before its body (Python slices from the end there), which is handed back (`ni`).
use super::csource::sub;
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER};
use super::loop_invariant_key_copy::{block_end, loop_end, write_pattern};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, rstrip, slice, span};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Edit = (usize, usize, Text);

const HOIST: &str = "loop_invariant_expression_hoist";
const UNWRAP: &str = "loop_fence_unwrap";
const BOTH: &str = "loop_invariant_hoist_unfenced";
const LIMIT: usize = 10;
const KEYWORDS: [&str; 12] = ["return", "goto", "break", "continue", "else", "case", "default", "do", "if", "while", "for", "switch"];
const PURE_MACROS: [&str; 2] = ["M2C_FIELD", "M2C_BITWISE"];

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn is_kw(c: &[char]) -> bool {
    KEYWORDS.iter().any(|k| t(k) == c)
}

fn is_pure(c: &[char]) -> bool {
    PURE_MACROS.iter().any(|k| t(k) == c)
}

fn is_integer(c: &[char]) -> bool {
    fullmatch(&[&cs(INTEGER)], 0, c).is_some()
}

fn squeeze_ws(x: &[char]) -> Text {
    sub(&re(r"\s+"), x, &[' '])
}

/// `CALL.findall(text)`.
fn calls_in(text: &[char]) -> Vec<Text> {
    re(&format!(r"\b({IDENT})\s*\(")).find_all(text).iter().map(|m| group(text, m, 1).to_vec()).collect()
}

fn writes(name: &BTreeSet<Text>, text: &[char]) -> bool {
    name.iter().any(|n| re(&write_pattern(&s(&escape(n)))).search(text, 0).is_some())
}

/// `_names(declared, text)`: `None` when a name is not a local or parameter.
fn names_of(declared: &BTreeSet<Text>, text: &[char]) -> Option<BTreeSet<Text>> {
    let plain = sub(&re(&format!(r"(?:->|\.)\s*{IDENT}")), text, &[' ']);
    let skip = ["M2C_FIELD", "M2C_BITWISE", "const", "unsigned", "signed", "char", "short", "int", "NULL"];
    let all = re(&format!(r"\b{IDENT}")).find_all(&plain);
    let mut names: BTreeSet<Text> = BTreeSet::new();
    for m in &all {
        let n = group(&plain, m, 0).to_vec();
        if skip.iter().any(|k| t(k) == n) || is_integer(&n) {
            continue;
        }
        if fullmatch(&[&cs(r"[su](?:8|16|32)|0[xX]\w*")], 0, &n).is_some() {
            continue;
        }
        names.insert(n);
    }
    if names.is_subset(declared) { Some(names) } else { None }
}

fn rfind(x: &[char], ch: char, end: usize) -> Option<usize> {
    x[..end.min(x.len())].iter().rposition(|&c| c == ch)
}

/// `_declared(clean, part)`: (names, position after the leading declarations); `None` for the slice-from-the-end case.
fn declared_of(clean: &[char], part: &View) -> Option<(BTreeSet<Text>, usize)> {
    let head_start = rfind(clean, ')', part.opening)?;
    let open_paren = rfind(clean, '(', head_start + 1)?;
    let mut found: BTreeSet<Text> = BTreeSet::new();
    let pieces = if open_paren + 1 <= head_start { &clean[open_paren + 1..head_start] } else { &clean[0..0] };
    for piece in pieces.split(|&c| c == ',') {
        let ids = re(IDENT).find_all(piece);
        if let Some(l) = ids.last() {
            found.insert(group(piece, l, 0).to_vec());
        }
    }
    found.remove(&t("void"));
    let mut position = part.opening + 1;
    let decl = re(&format!(r"\s*(?:const\s+)?(?:(?:struct|union)\s*\{{[^{{}}]*\}}|struct\s+\w+|unsigned\s+\w+|{IDENT})[\s*]+({IDENT})(?:\[[^\]]*\])?\s*;"));
    loop {
        let Some(hit) = decl.match_at(clean, position) else { break };
        let ident = group(clean, &hit, 1).to_vec();
        let first_word = clean[position..span(&hit, 1).0].split(|&c| py_isspace(c)).find(|w| !w.is_empty());
        let stop = first_word.map_or(false, |w| w == t("return").as_slice() || w == t("goto").as_slice());
        if is_kw(&ident) || stop {
            break;
        }
        found.insert(ident);
        position = hit[1].unwrap();
    }
    let ws = re(r"\s*").match_at(clean, position).map_or(0, |m| m[1].unwrap() - position);
    Some((found, position + ws))
}

fn split_top(text: &[char]) -> Vec<Text> {
    let (mut pieces, mut depth, mut last) = (vec![], 0i64, 0);
    for (i, &c) in text.iter().enumerate() {
        if "([{".contains(c) {
            depth += 1;
        }
        if ")]}".contains(c) {
            depth -= 1;
        }
        if c == ',' && depth == 0 {
            pieces.push(text[last..i].to_vec());
            last = i + 1;
        }
    }
    pieces.push(text[last..].to_vec());
    pieces
}

/// `_candidates(clean, start, end)`: (span start, span end, type, expression).
fn candidates(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, Text, Text)> {
    let mut found: Vec<(usize, usize, Text, Text)> = vec![];
    let cast = re(&format!(r"\(\s*({INTEGER})\s*\)\s*\("));
    for hit in finditer(&cast, clean, start, end) {
        if let Some(stop) = close_paren(clean, hit[1].unwrap() - 1) {
            if stop <= end {
                let h0 = hit[0].unwrap();
                found.push((h0, stop, squeeze_ws(group(clean, &hit, 1)), clean[h0..stop].to_vec()));
            }
        }
    }
    let field = re(r"\bM2C_FIELD\s*\(");
    for hit in finditer(&field, clean, start, end) {
        let Some(stop) = close_paren(clean, hit[1].unwrap() - 1) else { continue };
        let h0 = hit[0].unwrap();
        if stop > end || found.iter().any(|(a, b, _, _)| *a <= h0 && stop <= *b) {
            continue;
        }
        let pieces = split_top(slice(clean, hit[1].unwrap(), stop - 1));
        let kind = if pieces.len() == 3 { fullmatch(&[&cs(&format!(r"\s*(?:const\s+)?({INTEGER})\s*\*\s*"))], 0, &pieces[1]).map(|m| squeeze_ws(group(&pieces[1], &m, 1))) } else { None };
        if let Some(k) = kind {
            found.push((h0, stop, k, clean[h0..stop].to_vec()));
        }
    }
    float_candidates(clean, start, end, &mut found);
    found
}

/// The outermost parenthesized float expressions of literals, `(f32)` casts and names: `(((f32) n * 2.0f) / 100.0f)`.
/// GCC 2.7.2 leaves such a value in the loop body where the source had it in a local before the loop, and then has no
/// room to hoist the loop's other invariants (a 131-instruction N64 fade loop: 1982 -> 0).
fn float_candidates(clean: &[char], start: usize, end: usize, found: &mut Vec<(usize, usize, Text, Text)>) {
    let token = format!(r"(?:\s|\(\s*f(?:32|64)\s*\)|[-+*/()]|\d+\.\d*f?|\b{IDENT})+");
    let literal = re(r"\d\.\d*f");
    let call = re(&format!(r"\b{IDENT}\s*\("));
    let mut covered = start;
    for at in start..end {
        if clean[at] != '(' || at < covered {
            continue;
        }
        // a cast or an argument list is not a parenthesized value
        let before = rstrip(&clean[..at]);
        if before.last().is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == ')') {
            continue;
        }
        let Some(stop) = close_paren(clean, at) else { continue };
        if stop > end {
            continue;
        }
        let inside = &clean[at + 1..stop - 1];
        if fullmatch(&[&cs(&token)], 0, inside).is_none()
            || literal.search(inside, 0).is_none()
            || !inside.iter().any(|&c| c == '*' || c == '/')
            || call.search(inside, 0).is_some()
        {
            continue;
        }
        found.push((at, stop, t("f32"), clean[at..stop].to_vec()));
        covered = stop;
    }
}

fn open_before(clean: &[char], at: usize, low: usize) -> Option<usize> {
    let (mut depth, mut index) = (0i64, at);
    while index > low {
        index -= 1;
        if clean[index] == '}' {
            depth += 1;
        } else if clean[index] == '{' {
            if depth == 0 {
                return Some(index);
            }
            depth -= 1;
        }
    }
    None
}

/// `_statement_top(clean, at, part)`.
fn statement_top(clean: &[char], at: usize, part: &View) -> Option<usize> {
    let mut outer = None;
    let mut opening = open_before(clean, at, part.opening);
    while let Some(o) = opening {
        outer = Some(o);
        // the function's own brace is not a statement around the loop
        opening = open_before(clean, o, part.opening + 1);
    }
    let outer = outer?;
    let mut back = outer;
    while back > part.opening && py_isspace(clean[back - 1]) {
        back -= 1;
    }
    if back > part.opening && clean[back - 1] == ')' {
        let mut depth = 0i64;
        while back > part.opening {
            back -= 1;
            if clean[back] == ')' {
                depth += 1;
            } else if clean[back] == '(' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
        }
        while back > part.opening && py_isspace(clean[back - 1]) {
            back -= 1;
        }
        let region = slice(clean, part.opening, back);
        let word = re(r"(\w+)$").search(region, 0)?;
        let w = group(region, &word, 1);
        if !["if", "for", "while", "switch"].iter().any(|k| t(k) == w) {
            return None;
        }
        back -= w.len();
    } else {
        return None;
    }
    let mut before = back;
    while before > part.opening && py_isspace(clean[before - 1]) {
        before -= 1;
    }
    if before > part.opening && !";{}".contains(clean[before - 1]) {
        return None;
    }
    Some(back)
}

struct Hoist {
    edits: Vec<Edit>,
}

/// `_hoists(source, part, name)`; `None` for the keep-Python case of `declared_of`.
fn hoists(source: &[char], part: &View) -> Option<Vec<Hoist>> {
    let clean = &part.clean;
    let key = ["key", "key_copy", "key_loop"].iter().find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none());
    let Some(key) = key.map(|k| t(k)) else { return Some(vec![]) };
    let (declared, first) = declared_of(clean, part)?;
    let mut out = vec![];
    let mut seen: Vec<(usize, Text)> = vec![];
    let loop_re = re(r"\b(?:for|while)\s*\(|\bdo\b(?=\s*[{\w])");
    for lp in finditer(&loop_re, clean, part.opening + 1, part.end) {
        let ls = lp[0].unwrap();
        let end = loop_end(clean, ls, part.end);
        let block = block_end(clean, ls, part.opening);
        let (Some(end), Some(block)) = (end, block) else { continue };
        if end == 0 || block == 0 || end > block {
            continue;
        }
        let text = &clean[ls..end];
        let calls: Vec<Text> = calls_in(text).into_iter().filter(|c| !is_pure(c) && !is_integer(c) && !is_kw(c)).collect();
        for (_, _, kind, expression) in candidates(clean, ls, end) {
            let float = kind == t("f32") && re(r"\d\.\d*f").search(&expression, 0).is_some();
            // the casts of a float expression are not names it reads
            let read = if float { sub(&re(r"\(\s*f(?:32|64)\s*\)"), &expression, &[' ']) } else { expression.clone() };
            let tag = (ls, sub(&re(r"\s+"), &expression, &[]));
            if seen.contains(&tag) {
                continue;
            }
            seen.push(tag);
            let Some(names) = names_of(&declared, &read) else { continue };
            if names.is_empty() || writes(&names, text) {
                continue;
            }
            // a float expression's `*` multiplies: it holds no dereference
            let reads_memory = !float && re(r"M2C_FIELD|->|\*|\[").search(&expression, 0).is_some();
            if reads_memory && !calls.is_empty() {
                continue;
            }
            let call_re = re(&format!(r"\b({IDENT})\s*\("));
            if call_re.search(&expression, 0).is_some() && calls_in(&expression).iter().any(|c| !is_pure(c) && !is_kw(c) && !is_integer(c)) {
                continue;
            }
            let stripped = strip(&expression);
            let pieces: Vec<String> = stripped.split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).map(|p| s(&escape(p))).collect();
            let pattern = re(&pieces.join(r"\s*"));
            let spans: Vec<(usize, usize)> = pattern.find_all(text).iter().map(|m| (ls + m[0].unwrap(), ls + m[1].unwrap())).collect();
            if spans.is_empty() {
                continue;
            }
            let assign = re(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)");
            if spans.iter().any(|&(_, b)| assign.match_at(slice(clean, b, clean.len()), 0).is_some()) {
                continue;
            }
            if spans.iter().any(|&(a, _)| strip(slice(clean, a.saturating_sub(1), a)) == ['&']) {
                continue;
            }
            let mut places = vec![ls];
            if let Some(top) = statement_top(clean, ls, part) {
                places.push(top);
            }
            places.push(first);
            let mut uniq: Vec<usize> = vec![];
            for p in places {
                if !uniq.contains(&p) {
                    uniq.push(p);
                }
            }
            for place in uniq {
                let between = slice(clean, place, ls);
                if place != ls {
                    if writes(&names, between) {
                        continue;
                    }
                    let call_between = re(&format!(r"\b({IDENT})\s*\(")).search(between, 0).is_some()
                        && calls_in(between).iter().any(|c| !is_pure(c) && !is_kw(c));
                    let memory_store = re(&format!(
                        r"(?:\*|\]|->\s*\w+|\.\s*\w+|\bM2C_FIELD\s*\((?:[^;()]|\([^;()]*\))*\))\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"
                    ))
                    .search(between, 0)
                    .is_some();
                    if reads_memory && (call_between || memory_store) {
                        continue;
                    }
                }
                let line_start = rfind(clean, '\n', place).map_or(0, |p| p + 1);
                let lead = slice(clean, line_start, place);
                let indent: Text = if strip(lead).is_empty() { lead.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect() } else { t("  ") };
                let mut set_key = key.clone();
                set_key.extend(t(" = "));
                set_key.extend_from_slice(&source[spans[0].0..spans[0].1]);
                set_key.push(';');
                let margin = re(r"\n([ \t]+)\S").search(slice(clean, part.opening, clean.len()), 0);
                let m = match &margin {
                    Some(m) => group(slice(clean, part.opening, clean.len()), m, 1).to_vec(),
                    None => t("  "),
                };
                let mut decl = vec!['\n'];
                decl.extend_from_slice(&m);
                decl.extend_from_slice(&kind);
                decl.push(' ');
                decl.extend_from_slice(&key);
                decl.push(';');
                let mut ins = set_key;
                ins.push('\n');
                ins.extend_from_slice(&indent);
                let mut edits: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, decl), (place, place, ins)];
                for &(a, b) in &spans {
                    edits.push((a, b, key.clone()));
                }
                out.push(Hoist { edits });
            }
        }
    }
    Some(out)
}

/// `unwrap_fences(source, name, only_loops)`.
pub fn unwrap_fences(source: &[char], name: &[char], only_loops: bool) -> Option<Text> {
    let mut text = source.to_vec();
    let mut changed = false;
    let loop_re = re(r"\b(?:for|while)\s*\(|\bdo\b(?=\s*[{\w])");
    let fence_re = re(r"\bdo\s*\{([^{}]*)\}\s*while\s*\(\s*0\s*\)\s*;");
    let decl_re = re(&format!(r"\s*(?:const\s+)?(?:{INTEGER}|struct\s+\w+|void|float|double|f32|f64)\b[\s*]+{IDENT}\s*[;=\[]"));
    for _ in 0..8 {
        let Some(part) = view(&text, name) else { return if changed { Some(text) } else { None } };
        let mut loops = vec![];
        if only_loops {
            for lp in finditer(&loop_re, &part.clean, part.opening + 1, part.end) {
                if let Some(stop) = loop_end(&part.clean, lp[0].unwrap(), part.end) {
                    if stop != 0 {
                        loops.push((lp[0].unwrap(), stop));
                    }
                }
            }
        }
        let mut edits: Vec<Edit> = vec![];
        for fence in finditer(&fence_re, &part.clean, part.opening + 1, part.end) {
            let body = group(&part.clean, &fence, 1);
            let (fs, fe) = (fence[0].unwrap(), fence[1].unwrap());
            if re(r"\b(?:break|continue|goto|return)\b").search(body, 0).is_some() || decl_re.match_at(body, 0).is_some() {
                continue;
            }
            let before = rstrip(&part.clean[..fs]);
            let last = before.last();
            if (last.is_some() && !";{}".contains(*last.unwrap())) || before.ends_with(&[')']) || before.ends_with(&['d', 'o']) {
                continue;
            }
            if only_loops && !loops.iter().any(|&(a, b)| a < fs && fe <= b) {
                continue;
            }
            let (b0, b1) = span(&fence, 1);
            edits.push((fs, fe, strip(&text[b0..b1]).to_vec()));
        }
        if edits.is_empty() {
            break;
        }
        text = edit(&text, &edits);
        changed = true;
    }
    if changed && text != source { Some(text) } else { None }
}

/// `variants(source, name)`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = part.body();
    if re(r"\b(?:asm|__asm__|goto|setjmp|longjmp|volatile)\b").search(body, 0).is_some() || re_m(r"^\s*#").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let mut out: Vec<(&str, Text)> = vec![];
    for h in hoists(source, &part)? {
        let hoisted = edit(source, &h.edits);
        out.push((HOIST, hoisted.clone()));
        if let Some(every) = unwrap_fences(&hoisted, name, false) {
            if !every.is_empty() {
                out.push((BOTH, every));
            }
        }
    }
    for only_loops in [true, false] {
        if let Some(plain) = unwrap_fences(source, name, only_loops) {
            if !plain.is_empty() {
                out.push((UNWRAP, plain));
            }
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for (family, text) in out {
        if text != source && !result.iter().any(|(_, x)| *x == text) {
            result.push((family.to_string(), text));
        }
    }
    let mut ordered: Vec<(String, Text)> = result.iter().filter(|(f, _)| f == BOTH).cloned().collect();
    ordered.extend(result.into_iter().filter(|(f, _)| f != BOTH));
    ordered.truncate(LIMIT);
    Some(ordered)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{boolean, list, opt, s as fs, text, tuple};
    match name {
        "loop_invariant_expression_hoist.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, x)| tuple(&[fs(&t(f)), fs(x)])),
        }),
        "loop_invariant_expression_hoist.unwrap_fences" => Some(opt(unwrap_fences(&text(a[0]), &text(a[1]), boolean(a[2])), |x| fs(&x))),
        _ => None,
    }
}

#[cfg(test)]
mod float_tests {
    use super::*;

    #[test]
    fn hoists_a_float_expression_past_an_anonymous_record() {
        let src = "void f(s32 n, Node *p) {\n    struct { u32 a : 8; u32 b : 24; } rec;\n    f32 x;\n    do {\n        x = p->time / (((2.0f * (f32) n) / 100.0f) + 2.0f);\n        p = p->next;\n    } while (p != NULL);\n}\n";
        let got = variants(&src.chars().collect::<Vec<_>>(), &t("f")).unwrap();
        assert!(got.iter().any(|(_, c)| {
            let c = s(c);
            c.contains("f32 key;") && c.contains("key = (((2.0f * (f32) n) / 100.0f) + 2.0f);\n    do {") && c.contains("p->time / key;")
        }), "{}", got.len());
        // inside a guard, the value can also be written above the `if`
        let guarded = src.replace("    do {", "    if (p != NULL) {\n    do {").replace("p != NULL);\n}", "p != NULL);\n    }\n}");
        let got = variants(&guarded.chars().collect::<Vec<_>>(), &t("f")).unwrap();
        assert!(got.iter().any(|(_, c)| s(c).contains("2.0f);\n    if (p != NULL) {")), "{}", got.len());
    }
}
