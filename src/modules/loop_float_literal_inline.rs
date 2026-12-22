//! loop_float_literal_inline.py: a float literal m2c held in a local set before a loop, written where the loop reads it.
//! Complete for every argument (`ni` only if the brace pairing kernel declines its range).
use super::arm_block_support::{brace_pairs, IDENT};
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::cs;
use std::collections::HashMap;

type Text = Vec<char>;
type Pairs = HashMap<usize, usize>;

const FAMILY: &str = "loop_float_literal_inline";
const LITERAL: &str = r"-?(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?[fF]?";

fn txt(t: &[char]) -> String { t.iter().collect() }

/// `_closing_paren(clean, opening, end)`.
fn closing_paren(clean: &[char], opening: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in opening..end.min(clean.len()) {
        depth += (clean[i] == '(') as i64 - (clean[i] == ')') as i64;
        if depth == 0 { return Some(i); }
    }
    None
}

type GotoLoop = (usize, (usize, usize), usize, usize, (usize, usize));

/// `_goto_loops(part, pairs)`.
fn goto_loops(part: &View, pairs: &Pairs) -> Vec<GotoLoop> {
    let clean = &part.clean;
    let mut found = vec![];
    let goto_loop = re_m(&format!(r"^([ \t]*)({IDENT}):[ \t]*\n[ \t]*if[ \t]*\("));
    for hit in finditer(&goto_loop, clean, part.opening, part.end) {
        let label = txt(group(clean, &hit, 2));
        let opening = hit[1].unwrap() - 1;
        let Some(closing) = closing_paren(clean, opening, part.end) else { continue };
        let Some(brace) = re(r"\s*\{").match_at(clean, closing + 1) else { continue };
        let body = brace[1].unwrap() - 1;
        let Some(&last) = pairs.get(&body) else { continue };
        if re(r"\s*else\b").match_at(clean, last + 1).is_some() { continue; }
        let inner = slice(clean, body + 1, last);
        let back = re(&format!(r"[ \t]*\bgoto\s+{label}\s*;[ \t]*\n?(?=\s*\Z)")).search(inner, 0);
        let gotos = re(&format!(r"\bgoto\s+{label}\b")).find_all(slice(clean, part.opening, part.end)).len();
        let Some(back) = back else { continue };
        if gotos != 1 { continue; }
        if re(r"\b(?:break|continue)\b").search(inner, 0).is_some() { continue; }
        found.push((hit[0].unwrap(), (opening + 1, closing), body, last, (body + 1 + back[0].unwrap(), body + 1 + back[1].unwrap())));
    }
    found
}

/// m2c's endless loop, `label: ... goto label;` with the label not opening an `if`: the span from
/// the label to its only `goto` (an IDO display loop kept its four literals in m2c locals before it).
fn endless_goto_loops(part: &View) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let mut spans = vec![];
    let label = re_m(&format!(r"^[ \t]*({IDENT}):[ \t]*\n"));
    for hit in finditer(&label, clean, part.opening, part.end) {
        let name = txt(group(clean, &hit, 1));
        let end = hit[1].unwrap();
        // `label: if (...) { ... goto label; }` is goto_loops' while-shaped loop, rewritten there.
        if re(r"[ \t]*if[ \t]*\(").match_at(clean, end).is_some() { continue; }
        let gotos = re(&format!(r"\bgoto\s+{name}\s*;")).find_all(slice(clean, part.opening, part.end));
        if gotos.len() != 1 { continue; }
        let at = part.opening + gotos[0][0].unwrap();
        if at > end { spans.push((hit[0].unwrap(), at)); }
    }
    spans
}

/// `_real_loops(part, pairs)`.
fn real_loops(part: &View, pairs: &Pairs) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let mut spans = vec![];
    let real = re(r"\b(?:for|while)\s*\(|\bdo\s*\{");
    for hit in finditer(&real, clean, part.opening, part.end) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        let brace_end = clean[e - 1] == '{';
        let brace = if brace_end { e - 1 } else {
            let Some(closing) = closing_paren(clean, e - 1, part.end) else { continue };
            let Some(m) = re(r"\s*\{").match_at(clean, closing + 1) else { continue };
            m[1].unwrap() - 1
        };
        if let Some(&p) = pairs.get(&brace) {
            if !(brace_end && re(r"\s*while\s*\(\s*0\s*\)").match_at(clean, p + 1).is_some()) { spans.push((s, p)); }
        }
    }
    spans
}

struct Literal { name: Text, value: Text, declared: (usize, usize), assigned: (usize, usize), reads: Vec<usize> }

/// `_literals(source, part)`.
fn literals(source: &[char], part: &View) -> Vec<Literal> {
    let clean = &part.clean;
    let mut out = vec![];
    let decl = re_m(&format!(r"^[ \t]*(?:register[ \t]+)?(?:f32|f64|float|double)[ \t]+({IDENT})[ \t]*;[ \t]*\n"));
    for declared in finditer(&decl, clean, part.opening, part.end) {
        let name = group(clean, &declared, 1).to_vec();
        let n = txt(&name);
        let uses: Vec<usize> = re(&format!(r"(?<![\w.>]){n}\b")).find_all(&clean[..part.end.min(clean.len())]).iter()
            .map(|m| m[0].unwrap()).filter(|&s| s + 1 > declared[1].unwrap() && s >= part.opening).collect();
        if uses.len() < 2 { continue; }
        let line = clean[..uses[0]].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let Some(assigned) = re(&format!(r"[ \t]*{n}[ \t]*=[ \t]*({LITERAL})[ \t]*;[ \t]*\n")).match_at(clean, line) else { continue };
        let reads: Vec<usize> = uses[1..].to_vec();
        let write = re(&format!(r"{n}\s*(?:(?:[-+*/]|<<|>>)?=(?!=)|\+\+|--)"));
        let amp = re(r"(?:&|\+\+|--)\s*\Z");
        let notamp = re(r"(?:[\w)\]]|&&)\s*&\s*\Z");
        let written = reads.iter().any(|&at| {
            write.match_at(clean, at).is_some() || {
                let before = &clean[part.opening..at];
                amp.search(before, 0).is_some() && notamp.search(before, 0).is_none()
            }
        });
        if written { continue; }
        let value = source[assigned[2].unwrap()..assigned[3].unwrap()].to_vec();
        out.push(Literal { name, value, declared: (declared[0].unwrap(), declared[1].unwrap()), assigned: (line, assigned[1].unwrap()), reads });
    }
    out
}

type Edit = (usize, usize, Text);

/// `variants(source, name)`; `None` when the brace kernel declines.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let pairs = match brace_pairs(&part.clean, part.opening as isize, part.end as isize) {
        None => return None,
        Some(None) => return Some(vec![]),
        Some(Some(p)) => p.into_iter().collect::<Pairs>(),
    };
    let lits = literals(source, &part);
    if lits.is_empty() { return Some(vec![]); }
    let inline = |spans: &[(usize, usize)]| -> Vec<Edit> {
        let mut edits: Vec<Edit> = vec![];
        for l in &lits {
            if !l.reads.iter().any(|&at| spans.iter().any(|&(low, high)| low < at && at < high && l.assigned.1 <= low)) { continue; }
            edits.push((l.declared.0, l.declared.1, vec![]));
            edits.push((l.assigned.0, l.assigned.1, vec![]));
            for &at in &l.reads { edits.push((at, at + l.name.len(), l.value.clone())); }
        }
        edits
    };
    let mut out = vec![];
    for (start, (low, high), body, last, back) in goto_loops(&part, &pairs) {
        let edits = inline(&[(start, last)]);
        if edits.is_empty() { continue; }
        let lead_end = source[start..].iter().position(|&c| c != ' ' && c != '\t').unwrap_or(source.len() - start);
        let lead = txt(&source[start..start + lead_end]);
        let mut condition: Text = source[low..high].to_vec();
        for l in &lits {
            let pat = re(&format!(r"(?<![\w.>]){}\b", txt(&l.name)));
            let hit = pat.find_all(&part.clean[..high]).iter().map(|m| m[0].unwrap()).filter(|&s| s >= low)
                .any(|at| edits.contains(&(at, at + l.name.len(), l.value.clone())));
            if hit { condition = super::wave3_m_util::sub(&pat, &l.value, &condition, 0); }
        }
        let head = format!("{lead}while (1) {{\n{lead}    if (!({})) {{\n{lead}        break;\n{lead}    }}", txt(&condition));
        let mut edits: Vec<Edit> = edits.into_iter().filter(|e| !(start <= e.0 && e.0 < body + 1)).collect();
        edits.push((start, body + 1, cs(&head)));
        edits.push((back.0, back.1, vec![]));
        out.push((cs(&format!("{FAMILY}_break")), edit(source, &edits)));
    }
    let mut loops = real_loops(&part, &pairs);
    loops.extend(endless_goto_loops(&part));
    let edits = inline(&loops);
    if !edits.is_empty() { out.push((cs(FAMILY), edit(source, &edits))); }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_float_literal_inline.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod endless_loop_tests {
    use super::*;

    #[test]
    fn literals_held_before_an_endless_goto_loop_are_inlined() {
        let src = cs("void f(void) {\n    f32 lo;\n    f32 step;\n    f32 v;\n    v = 0.0f;\n    lo = -3.1415927f;\n    step = 0.06283186f;\nloop_1:\n    v += step;\n    if (v < lo) {\n        v = 1.0f;\n    }\n    g(v);\n    goto loop_1;\n}\n");
        let res = variants(&src, &cs("f")).unwrap();
        let got: String = res.iter().find(|(f, _)| txt(f) == FAMILY).map(|(_, t)| txt(t)).expect("a child");
        assert!(got.contains("v += 0.06283186f;"), "{got}");
        assert!(got.contains("if (v < -3.1415927f)"), "{got}");
        assert!(!got.contains("f32 lo;") && !got.contains("step ="), "{got}");
    }

    /// m2c declares the constants IDO hoisted `register f64`, and writes them unsuffixed.
    #[test]
    fn register_double_locals_are_inlined_together() {
        let src = cs("void f(s32 n) {\n    register f64 k1;\n    register f64 k2;\n    k1 = 0.0038399999999999997;\n    k2 = 46875000.0;\n    do {\n        g(n * k1, n / k2);\n    } while (--n);\n}\n");
        let res = variants(&src, &cs("f")).unwrap();
        let got = txt(&res[0].1);
        assert!(got.contains("g(n * 0.0038399999999999997, n / 46875000.0);") && !got.contains("f64"), "{got}");
    }
}
