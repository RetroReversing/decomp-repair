//! permuter_initialization.py: rejects new uninitialized reads in generated integer and pointer locals, using the bounded
//! local CFG with its own initialization transfer rules. Ported: `unsafe_temporary`, `_initialization_verdicts` (a dict of
//! name -> True/False/None, on the wire a list of pairs), `_embedded_pointer_copy`. The Python's `lru_cache` on the parent's
//! verdicts only saves work (the verdicts are a pure function of their arguments), so every call here answers on its own.
//! `ni` where the Python raises (a `ValueError` from the flow's statement walk) or where the flow nests deeper than this port
//! follows.
use super::csource::{strip, sub};
use super::integer_repair_support::{view, Decl, View, IDENT, INTEGER, NUMBER};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, span};
use super::pointer_pair_repairs::qualified_types;
use super::permuter_macro_effects::{constant_macros, transparent_macros};
use super::cs;
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

fn type_pattern() -> String {
    format!(r"(?:{INTEGER}(?=\s)|(?:{INTEGER}|void)(?:\s*\*)+)")
}

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn fullmatch(pattern: &str, flags: u32, t: &[char]) -> Option<Vec<Option<usize>>> {
    super::rx(&[&cs(pattern), &cs(r"\Z")], flags).match_at(t, 0)
}

fn member_before(prefix: &[char]) -> bool {
    let t = rstrip(prefix);
    t.last() == Some(&'.') || (t.len() >= 2 && t[t.len() - 2..] == ['-', '>'])
}

/// A `_DECL` match: the plain `Decl` plus the initializer span (`decl['initial']`, `None` without `=`).
struct Dm {
    decl: Decl,
    initial: Option<(usize, usize)>,
}

/// `unsafe_temporary(parent, candidate, name, header="")`.
pub fn unsafe_temporary(parent: &[char], candidate: &[char], name: &[char], header: &[char]) -> R<bool> {
    let Some(original) = view(parent, name) else { return Ok(false) };
    let old_names = idents(&original.clean);
    let verdicts = verdicts(candidate, name, header)?;
    let unsafe_: BTreeSet<Text> = verdicts.iter().filter(|(_, v)| *v == Some(true)).map(|(k, _)| k.clone()).collect();
    if unsafe_.iter().any(|v| !old_names.contains(v)) {
        return Ok(true);
    }
    if unsafe_.is_empty() {
        return Ok(false);
    }
    let previous = verdicts_of(parent, name, header)?;
    Ok(unsafe_.iter().any(|v| previous.iter().any(|(k, x)| k == v && *x == Some(false))))
}

fn verdicts_of(source: &[char], name: &[char], header: &[char]) -> R<Vec<(Text, Option<bool>)>> {
    verdicts(source, name, header)
}

/// `_initialization_verdicts(candidate, name, header)`.
pub fn verdicts(candidate: &[char], name: &[char], header: &[char]) -> R<Vec<(Text, Option<bool>)>> {
    let Some(part) = view(candidate, name) else { return Ok(vec![]) };
    let mut combined = header.to_vec();
    combined.push('\n');
    combined.extend_from_slice(candidate);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"))
        .find_all(&combined)
        .iter()
        .map(|m| group(&combined, m, 1).to_vec())
        .collect();
    let qualified = qualified_types(&sub(&re(r"\bconst\b"), &combined, &cs("volatile")));
    let mut records: Vec<(usize, usize)> = vec![];
    for record in re(&format!(r"\b(?:struct|union)(?:\s+{IDENT})?\s*\{{")).find_all(part.body()) {
        let start = part.opening + 1 + record[1].unwrap() - 1;
        if let Some(end) = close(&part.clean, start, '{', '}') {
            if end != 0 {
                records.push((start, end));
            }
        }
    }
    let decl_re = re(&format!(r"\b({})\s*({IDENT})\s*(?:=([^;{{}}]*))?;", type_pattern()));
    let mut declarations: Vec<Dm> = vec![];
    for m in finditer(&decl_re, &part.clean, part.opening + 1, part.end) {
        let (ds, de) = (m[0].unwrap(), m[1].unwrap());
        let ty = span(&m, 1);
        let nm = span(&m, 2);
        let variable = part.clean[nm.0..nm.1].to_vec();
        if records.iter().any(|&(s, e)| s < ds && ds < e) {
            continue;
        }
        let mut words = idents(&part.clean[ty.0..ty.1]);
        words.insert(variable.clone());
        if words.iter().any(|w| qualified.contains(w) || macros.contains(w)) {
            continue;
        }
        let prefix = rstrip(&part.clean[part.opening + 1..ds]);
        if let Some(last) = prefix.last() {
            if !";{}".contains(*last) {
                continue;
            }
        }
        let v: String = variable.iter().collect();
        let count = re(&format!(r"\b(?:{INTEGER}|void|float|double)(?:\s+|(?:\s*\*)+\s*){v}\s*(?=[;=,\[])")).find_all(part.body()).len();
        if count != 1 {
            continue;
        }
        if re(&format!(r"(?&)\s*(?:\(\s*)*{v}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let initial = if m[6].is_some() { Some((m[6].unwrap(), m[7].unwrap())) } else { None };
        declarations.push(Dm { decl: Decl { start: ds, end: de, type_span: ty, name_span: nm }, initial });
    }
    if declarations.is_empty() || re(r"\bfor\s*\([^;]*;\s*;").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let scrubbed = without_type_only_records(candidate, &part, &macros);
    let tail_end = part.end.min(scrubbed.len());
    let tail = &scrubbed[(part.opening + 1).min(tail_end)..tail_end];
    if re(r"\btypedef\s+(?:struct|union)\b[^;{]*\{").search(tail, 0).is_some() {
        return Ok(vec![]);
    }
    let plain: Vec<Decl> = declarations.iter().map(|d| d.decl.clone()).collect();
    let flow = analyze_checked(&scrubbed, name, Some(&plain), false).map_err(|_| ())?;
    let Some(mut flow) = flow else { return Ok(vec![]) };
    if flow.entry.is_none() {
        return Ok(vec![]);
    }
    let mut one_shot: BTreeSet<usize> = BTreeSet::new();
    for hit in re(r"\bdo\b").find_all(part.body()) {
        let body = flow.skip(part.opening + 1 + hit[1].unwrap(), part.end - 1);
        let end = flow.statement_end_at(body, part.end - 1).map_err(|_| ())?.ok_or(())?;
        let fc = &flow.part.clean;
        let opening = (end..fc.len()).find(|&i| fc[i] == '(').ok_or(())?;
        let stop = close(fc, opening, '(', ')').ok_or(())?;
        if fullmatch(r"\s*0[uUlL]*\s*", 0, &part.clean[opening + 1..stop - 1]).is_some() {
            let starts: Vec<usize> = flow.nodes.iter().map(|n| n.start).collect();
            for index in 0..flow.nodes.len() {
                if flow.nodes[index].start == opening + 1 && flow.nodes[index].end == stop - 1 {
                    let keep: BTreeSet<usize> =
                        flow.nodes[index].successors.iter().copied().filter(|&n| !(body <= starts[n] && starts[n] < end)).collect();
                    flow.nodes[index].successors = keep;
                    one_shot.insert(index);
                }
            }
        }
    }
    let mut out: Vec<(Text, Option<bool>)> = vec![];
    for d in &declarations {
        let verdict = unsafe_binding(&part, candidate, &flow, d, &macros, &combined, &one_shot)?;
        let key = d.decl.name(&part).to_vec();
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1 = verdict,
            None => out.push((key, verdict)),
        }
    }
    Ok(out)
}

/// `_without_type_only_records(candidate, part, macros)`.
fn without_type_only_records(candidate: &[char], part: &View, macros: &BTreeSet<Text>) -> Text {
    let scalar = format!(r"(?:{INTEGER}|float|double|f32|f64)");
    let field = format!(r"{scalar}\s+{IDENT}(?:\s*\[\s*{NUMBER}\s*\])?\s*;");
    let fields_re = format!(r"(?:\s*{field})+\s*");
    let mut result = candidate.to_vec();
    for hit in re(&format!(r"\btypedef\s+struct(?:\s+{IDENT})?\s*\{{")).find_all(part.body()) {
        let start = part.opening + 1 + hit[0].unwrap();
        let opening = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(stop) = close(&part.clean, opening, '{', '}') else { continue };
        if stop == 0 {
            continue;
        }
        let Some(tail) = re(&format!(r"\s*({IDENT})\s*;")).match_at(&part.clean[stop..], 0) else { continue };
        let end = stop + tail[1].unwrap();
        let fields = &part.clean[opening + 1..stop - 1];
        if fullmatch(&fields_re, 0, fields).is_none() || idents(&part.clean[start..end]).iter().any(|w| macros.contains(w)) {
            continue;
        }
        for index in start..end.saturating_sub(1) {
            if result[index] != '\n' {
                result[index] = ' ';
            }
        }
    }
    result
}

/// `_embedded_pointer_copy(text, variable, local_names=())`.
pub fn embedded_pointer_copy(text: &[char], variable: &[char], local_names: &BTreeSet<Text>) -> bool {
    let v: String = variable.iter().collect();
    if re(&format!(r"\b{v}\b")).find_all(text).len() != 1 {
        return false;
    }
    let lead = {
        let mut i = 0;
        while i < text.len() && crate::scan::py_isspace(text[i]) {
            i += 1;
        }
        i
    };
    if text.get(lead) != Some(&'*') {
        let Some(a) = fullmatch(&format!(r"\s*({IDENT})\s*=(?!=)(.*?)\s*;?\s*"), DOTALL, text) else { return false };
        let target = group(text, &a, 1);
        if !local_names.contains(target) || target == variable {
            return false;
        }
        let rhs = group(text, &a, 2);
        if re(r"[,?;]|&&|\|\||\+\+|--|(?:<<|>>|[+*/%&|^\-])=").search(rhs, 0).is_some()
            || re(&format!(r"\b{IDENT}\s*\(")).search(rhs, 0).is_some()
            || re(r"\b(?:sizeof|_Alignof|typeof|__typeof__)\b").search(rhs, 0).is_some()
        {
            return false;
        }
        let Some(c) = re(&format!(r"\(\s*{v}\s*=(?!=)\s*{IDENT}(?:\s*[+\-]\s*(?:{NUMBER}|{IDENT}))?\s*\)")).search(rhs, 0) else {
            return false;
        };
        let mut remaining = rhs[..c[0].unwrap()].to_vec();
        remaining.push('0');
        remaining.extend_from_slice(&rhs[c[1].unwrap()..]);
        return re(r"=(?!=)|->|[\[\].]").search(&remaining, 0).is_none()
            && fullmatch(r"[\s()A-Za-z_0-9+*/%&|^~<>\-]+", 0, &remaining).is_some();
    }
    let mut depth: isize = 0;
    for (pos, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == '='
            && depth == 0
            && text.get(pos + 1) != Some(&'=')
            && pos > 0
            && !"<>!=+-*/%&|^".contains(text[pos - 1])
        {
            let address = &text[..pos];
            return re(&format!(r"\b{IDENT}\s*\(")).search(address, 0).is_none()
                && re(&format!(r"\(\s*{v}\s*=(?!=)\s*{IDENT}\s*\)")).search(address, 0).is_some();
        }
    }
    false
}

/// `_unsafe_binding(...)`: `Some(true)` a possible uninitialized read, `Some(false)` initialized reads, `None` unknown flow.
fn unsafe_binding(
    part: &View,
    candidate: &[char],
    flow: &Flow,
    decl: &Dm,
    macros: &BTreeSet<Text>,
    combined: &[char],
    one_shot: &BTreeSet<usize>,
) -> R<Option<bool>> {
    let var = decl.decl.name(part).to_vec();
    let v: String = var.iter().collect();
    let is_pointer = decl.decl.type_(part).contains(&'*');
    let mut transparent = transparent_macros(combined, &[var.clone()]);
    transparent.extend(constant_macros(combined));
    let opaque: BTreeSet<Text> = macros.difference(&transparent).cloned().collect();
    let local_names = &flow.names;
    let writes = re(&format!(r"\b(?:{v})\s*=(?!=)"));
    let number_re = super::rx(&[&cs(&format!(r"(?<![\w.]){NUMBER}(?![\w.])"))], 0);
    let member_re = re(&format!(r"(\.|->)(\s*)({IDENT})"));
    let macro_call = re(r"\b([A-Z_][A-Z_0-9]*)\s*\(");
    let mut transfers: Vec<(bool, bool, bool)> = vec![];
    for (index, node) in flow.nodes.iter().enumerate() {
        let raw = &part.clean[node.start..node.end];
        let numbers_only = sub(&number_re, raw, &['0']);
        let source_slice = &candidate[node.start..node.end];
        if (!one_shot.contains(&index)
            && re(r"\d").search(raw, 0).is_some()
            && fullmatch(r"[\s0()+*/%<>=!&|^~.-]+", 0, &numbers_only).is_some())
            || (strip(raw).is_empty() && source_slice.contains(&'\''))
            || idents(raw).iter().any(|w| opaque.contains(w))
            || re(r"\b(?:sizeof|_Alignof|typeof|__typeof__|true|false)\b").search(raw, 0).is_some()
        {
            return Ok(None);
        }
        let text = super::csource::sub_with(&member_re, raw, |t, m| {
            let mut s = group(t, m, 1).to_vec();
            s.extend_from_slice(group(t, m, 2));
            s.extend(std::iter::repeat(' ').take(group(t, m, 3).len()));
            s
        });
        if idents(&text).contains(&var)
            && (re(r"\?|&&|\|\||\b(?:sizeof|_Alignof|typeof|__typeof__)\b").search(&text, 0).is_some()
                // a macro call, unless its definition is known to do nothing but read (`M2C_FIELD(p, u8 *, 4)`)
                || macro_call.find_all(&text).iter().any(|m| !transparent.contains(group(&text, m, 1))))
        {
            return Ok(None);
        }
        let mut uses = node.uses.contains(&var);
        let (mut generates, mut kills) = (false, false);
        let contained = node.start <= decl.decl.start && decl.decl.end <= node.end;
        if contained {
            kills = true;
            uses = false;
            if let Some((a, b)) = decl.initial {
                let initializer = &part.clean[a..b];
                if initializer.contains(&',') || writes.search(initializer, 0).is_some() {
                    return Ok(None);
                }
                for h in re(IDENT).find_all(initializer) {
                    if !member_before(&initializer[..h[0].unwrap()]) && initializer[h[0].unwrap()..h[1].unwrap()] == var[..] {
                        uses = true;
                    }
                }
                generates = true;
            }
        }
        let assignment = fullmatch(&format!(r"\s*({IDENT})\s*=(?!=)(.*?);?\s*"), DOTALL, &text);
        let indirect = fullmatch(&format!(r"\s*\*\s*({IDENT})\s*=(?!=)(.*?);?\s*"), DOTALL, &text);
        if indirect.as_ref().is_some_and(|m| is_pointer && group(&text, m, 1) == &var[..]) {
            let m = indirect.unwrap();
            if group(&text, &m, 2).contains(&',') || writes.search(group(&text, &m, 2), 0).is_some() {
                return Ok(None);
            }
            uses = true;
        } else if assignment.as_ref().is_some_and(|m| group(&text, m, 1) == &var[..]) {
            let m = assignment.unwrap();
            if group(&text, &m, 2).contains(&',') || writes.search(group(&text, &m, 2), 0).is_some() {
                return Ok(None);
            }
            generates = true;
        } else if !contained && writes.search(&text, 0).is_some() {
            if !is_pointer || !embedded_pointer_copy(&text, &var, local_names) {
                return Ok(None);
            }
            uses = false;
            generates = true;
        }
        transfers.push((uses, generates, kills));
    }
    let entry = flow.entry.unwrap();
    let mut reachable: BTreeSet<usize> = BTreeSet::new();
    let mut pending = vec![entry];
    while let Some(index) = pending.pop() {
        if reachable.insert(index) {
            pending.extend(flow.nodes[index].successors.iter().copied());
        }
    }
    let mut preds: Vec<Vec<usize>> = vec![vec![]; flow.nodes.len()];
    for &index in &reachable {
        for &s in &flow.nodes[index].successors {
            preds[s].push(index);
        }
    }
    let mut out = vec![true; flow.nodes.len()];
    let incoming = |out: &Vec<bool>, index: usize| index != entry && !preds[index].is_empty() && preds[index].iter().all(|&p| out[p]);
    let mut changed = true;
    while changed {
        changed = false;
        for &index in &reachable {
            let (_, generates, kills) = transfers[index];
            let result = (incoming(&out, index) && !kills) || generates;
            if result != out[index] {
                out[index] = result;
                changed = true;
            }
        }
    }
    for &index in &reachable {
        let (uses, _, kills) = transfers[index];
        if uses && !(incoming(&out, index) && !kills) {
            return Ok(Some(true));
        }
    }
    Ok(Some(false))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "permuter_initialization.unsafe_temporary" => {
            Some(match unsafe_temporary(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])) {
                Ok(v) => b(v),
                Err(()) => "ni".into(),
            })
        }
        "permuter_initialization._initialization_verdicts" => {
            Some(match verdicts(&text(a[0]), &text(a[1]), &text(a[2])) {
                Ok(v) => list(&v, |(k, x)| format!("[{},{}]", s(k), opt(*x, b))),
                Err(()) => "ni".into(),
            })
        }
        "permuter_initialization._embedded_pointer_copy" => {
            let names: BTreeSet<Text> = items(a[2]).iter().map(|x| text(x)).collect();
            Some(b(embedded_pointer_copy(&text(a[0]), &text(a[1]), &names)))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::cs;

    const FIELD: &str = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n";

    fn unsafe_child(parent: &str, child: &str) -> bool {
        let with = |body: &str| cs(&format!("{FIELD}void f(void *arg0) {{\n    u16 *v;\n{body}    if (8 & M2C_FIELD(arg0, u8 *, 0xC)) {{\n        g(v);\n        M2C_FIELD(arg0, s32 *, 0x68) = 0x300;\n    }}\n}}\n"));
        unsafe_temporary(&with(parent), &with(child), &cs("f"), &cs("")).unwrap()
    }

    #[test]
    fn a_field_macro_does_not_hide_a_local_that_lost_its_assignment() {
        let parent = "    v = *(u16 **)0x03003E1C;\n    if (v != NULL) {\n        v = *v + *(s32 *)0x03000000;\n    }\n";
        let lost = "    u16 *temp;\n    temp = *(u16 **)0x03003E1C;\n    if ((temp) != NULL) {\n        v = *v + *(s32 *)0x03000000;\n    }\n";
        assert!(unsafe_child(parent, lost));
        // the same hoist that keeps the local assigned is fine
        assert!(!unsafe_child(parent, &lost.replace("0x03003E1C;\n", "0x03003E1C;\n    v = temp;\n")));
        assert!(!unsafe_child(parent, parent));
    }

    #[test]
    fn the_headers_null_does_not_hide_it_either() {
        let parent = "    v = *(u16 **)0x03003E1C;\n    if (v != NULL) {\n        v = *v + *(s32 *)0x03000000;\n    }\n";
        let lost = "    u16 *temp;\n    temp = *(u16 **)0x03003E1C;\n    if ((temp) != NULL) {\n        v = *v + *(s32 *)0x03000000;\n    }\n";
        let with = |body: &str| cs(&format!("{FIELD}void f(void *arg0) {{\n    u16 *v;\n{body}    if (8 & M2C_FIELD(arg0, u8 *, 0xC)) {{\n        g(v);\n    }}\n}}\n"));
        let verdict = |null: &str, body: &str| unsafe_temporary(&with(parent), &with(body), &cs("f"), &cs(&format!("#define NULL {null}\n"))).unwrap();
        assert!(verdict("((void *)0)", lost) && verdict("0", lost));
        assert!(!verdict("((void *)0)", parent));
        // a macro that is no constant, or not in every definition, still hides the flow
        assert!(!verdict("(v = 0)", lost) && !verdict("0\n#define NULL next()", lost));
    }

    #[test]
    fn a_read_through_the_field_macro_is_a_read() {
        let parent = "    v = h();\n    M2C_FIELD(v, s32 *, 4) = 1;\n";
        assert!(unsafe_child(parent, "    M2C_FIELD(v, s32 *, 4) = 1;\n    v = h();\n"));
        assert!(!unsafe_child(parent, parent));
    }

    #[test]
    fn a_macro_with_an_effect_of_its_own_stays_unknown() {
        let known = |define: &str| transparent_macros(&cs(define), &[cs("v")]).len();
        assert_eq!(known(FIELD), 1);
        assert_eq!(known("#define M2C_BITWISE(type, expr) ((type)(expr))\n"), 1);
        assert_eq!(known("#define F(e, t, o) (*(t)((s8 *)(e) + (e)))\n"), 0);
        assert_eq!(known("#define F(e, t, o) (*(t)((s8 *)(e) + (o)), v = 0)\n"), 0);
        assert_eq!(known("#define F(t, e) (m2c_bits = (t)(e))\n"), 0);
    }
}
