//! Rust-only repair: m2c's hidden result pointer written back as a call that returns a record.
//!
//! ```text
//! U4 *f(U4 *, u8);                          ->    H4 f(u8);
//! f((U4 *)&sp60, x); use(sp60, (s16) sp62);  ->    sp60 = f(x); use(sp60.a, sp60.b);
//! f((U4 *)&sp3C, x); h(*(U4 *)&sp3C);        ->    h(f(x));
//! ```
//!
//! An O32 function returning a record takes the record's address as a hidden `$a0`, so m2c writes the caller with an
//! out pointer. IDO passes an assigned local's own address and gives a nested call's result a temporary below the
//! declared locals, which no out-pointer spelling places (an N64 function of 174 instructions, ido-5.3 -O1: 34 -> 0).
//! Every call of a callee changes with its prototype, so it is one child. A result read as two halfwords (`sp60` and
//! `sp62`, merged from their homes) takes a record of two `s16`, which the by-value parameters it feeds take too.
use super::escape;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "hidden_result_record_call";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn esc(s: &str) -> String {
    escape(&cs(s)).iter().collect()
}

struct Call {
    span: (usize, usize),
    callee: String,
    out: String,
    rest: String,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let top = slice(clean, 0, part.opening);
    let statement = re_m(r"(?<=[;{}])[ \t\n]*?([ \t]*)([A-Za-z_]\w*)\s*\(\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*&\s*(sp[0-9A-F]+)\s*(?:,\s*((?:[^;()]|\([^;()]*\))*?))?\s*\)\s*;");
    let mut calls: Vec<Call> = vec![];
    let mut record: Option<String> = None;
    for m in finditer(&statement, clean, part.opening, part.end) {
        let group = |k: usize| m[2 * k].map(|a| text(&clean[a..m[2 * k + 1].unwrap()])).unwrap_or_default();
        let (callee, kind, out) = (group(2), group(3), group(4));
        let (c, k) = (esc(&callee), esc(&kind));
        if re(&format!(r"\b{k}\s*\*\s*{c}\s*\(\s*{k}\s*\*")).search(top, 0).is_none() || record.as_ref().is_some_and(|r| *r != kind) {
            continue;
        }
        record = Some(kind);
        calls.push(Call { span: (m[4].unwrap(), m[1].unwrap()), callee, out, rest: group(5) });
    }
    let Some(kind) = record else { return vec![] };
    let k = esc(&kind);
    // every mention of each callee in the body is one of these statements
    for call in &calls {
        let mentions = finditer(&re(&format!(r"\b{}\b", esc(&call.callee))), clean, part.opening, part.end).len();
        if mentions != calls.iter().filter(|c| c.callee == call.callee).count() {
            return vec![];
        }
    }
    let mut outs: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, call) in calls.iter().enumerate() {
        outs.entry(call.out.clone()).or_default().push(i);
    }
    let body_from = part.opening;
    let inside_call = |at: usize| calls.iter().any(|c| c.span.0 <= at && at < c.span.1);
    let declaration = |v: &str| {
        let pattern = re_m(&format!(r"^[ \t]*(s16|u16|s32|u32)\s+{v}\s*;[ \t]*\n"));
        finditer(&pattern, clean, body_from, part.end).first().cloned()
    };
    let mentions = |v: &str| {
        let d = declaration(v);
        finditer(&re(&format!(r"(?<![\w.>]){v}\b")), clean, body_from, part.end)
            .iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(a, _)| !inside_call(a) && !d.as_ref().is_some_and(|d| d[0].unwrap() <= a && a < d[1].unwrap()))
            .collect::<Vec<_>>()
    };
    let mut edits: Vec<Edit> = vec![];
    let mut nested: Vec<usize> = vec![];
    let mut split = false;
    let record_name = format!("Ret_{kind}");
    for (out, made) in &outs {
        let whole = finditer(&re(&format!(r"\*\s*\(\s*{k}\s*\*\s*\)\s*&\s*{out}\b")), clean, body_from, part.end);
        let used = mentions(out);
        let Some(d) = declaration(out) else { return vec![] };
        if made.len() == 1 && whole.len() == 1 && used.len() == 1 && calls[made[0]].span.1 <= whole[0][0].unwrap() {
            // passed whole, once: the call stands where its result was
            let call = &calls[made[0]];
            edits.push((whole[0][0].unwrap(), whole[0][1].unwrap(), cs(&format!("{}({})", call.callee, call.rest))));
            edits.push((call.span.0, call.span.1, vec![]));
            edits.push((d[0].unwrap(), d[1].unwrap(), vec![]));
            nested.push(made[0]);
            continue;
        }
        // read as two halfwords at the local's home and two bytes on
        let Ok(home) = usize::from_str_radix(&out[2..], 16) else { return vec![] };
        let high = format!("sp{:X}", home + 2);
        let Some(h) = declaration(&high) else { return vec![] };
        if !["s16", "u16"].contains(&text(&clean[d[2].unwrap()..d[3].unwrap()]).as_str()) || !whole.is_empty() {
            return vec![];
        }
        split = true;
        edits.push((d[2].unwrap(), d[3].unwrap(), cs(&record_name)));
        edits.push((h[0].unwrap(), h[1].unwrap(), vec![]));
        for &i in made {
            edits.push((calls[i].span.0, calls[i].span.1, cs(&format!("{out} = {}({});", calls[i].callee, calls[i].rest))));
        }
        for (a, b) in used {
            edits.push((a, b, cs(&format!("{out}.a"))));
        }
        let cast = re(&format!(r"(?:\(\s*s16\s*\)\s*)?(?<![\w.>]){high}\b"));
        for m in finditer(&cast, clean, body_from, part.end) {
            if !(h[0].unwrap() <= m[0].unwrap() && m[0].unwrap() < h[1].unwrap()) {
                edits.push((m[0].unwrap(), m[1].unwrap(), cs(&format!("{out}.b"))));
            }
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let result = if split { record_name.clone() } else { kind.clone() };
    let mut callees: Vec<&str> = calls.iter().map(|c| c.callee.as_str()).collect();
    callees.sort();
    callees.dedup();
    for callee in &callees {
        let c = esc(callee);
        let pattern = re(&format!(r"\b{k}\s*\*\s*{c}\s*\(\s*{k}\s*\*\s*(?:[A-Za-z_]\w*)?\s*(,\s*)?"));
        let Some(m) = finditer(&pattern, clean, 0, part.opening).first().cloned() else { return vec![] };
        edits.push((m[0].unwrap(), m[1].unwrap(), cs(&format!("{result} {callee}("))));
    }
    if split {
        // the outer callees that take these results by value take the same record
        let mut outer: Vec<String> = vec![];
        for &i in &nested {
            let Some(at) = edits.iter().find(|e| e.2.starts_with(&cs(&format!("{}(", calls[i].callee))) && e.0 > part.opening).map(|e| e.0) else { continue };
            let before = text(&clean[part.opening..at]);
            let statement = before.rsplit(|c| c == ';' || c == '{' || c == '}').next().unwrap_or("");
            if let Some(f) = statement.trim_start().split('(').next() {
                if !outer.contains(&f.trim().to_string()) {
                    outer.push(f.trim().to_string());
                }
            }
        }
        for f in outer {
            let proto = re(&format!(r"\b{}\s*\([^()]*\)\s*;", esc(&f)));
            let Some(p) = finditer(&proto, clean, 0, part.opening).first().cloned() else { continue };
            for m in finditer(&re(&format!(r"\b{k}\b(?!\s*\*)")), clean, p[0].unwrap(), p[1].unwrap()) {
                edits.push((m[0].unwrap(), m[1].unwrap(), cs(&record_name)));
            }
        }
        let first = re_m(&format!(r"^{k}\s*\*"));
        let Some(at) = finditer(&first, clean, 0, part.opening).first().map(|m| m[0].unwrap()) else { return vec![] };
        edits.push((at, at, cs(&format!("typedef struct {{ s16 a, b; }} {record_name};\n"))));
    }
    edits.sort_by_key(|e| (e.0, e.1));
    if edits.windows(2).any(|w| w[0].1 > w[1].0) {
        return vec![];
    }
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hidden_result_record_call.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "U4 *g(U4 *, u8);\nvoid h(u8 *, U4, U4);\nvoid f(u8 *s, u8 a) {\n    s32 sp62;\n    s16 sp60;\n    s32 sp3C;\n\n    g((U4 *)&sp60, a);\n    s[0] = (sp60 >> 8);\n    s[1] = (((s16) sp62) >> 8);\n    g((U4 *)&sp3C, a);\n    h(s, *(U4 *)&sp3C, *(U4 *)s);\n}\n";

    #[test]
    fn writes_the_calls_as_record_returns() {
        let out: Vec<String> = variants(&cs(SOURCE), &cs("f")).iter().map(|(_, t)| text(t)).collect();
        assert_eq!(out.len(), 1, "{out:?}");
        let out = &out[0];
        assert!(out.contains("typedef struct { s16 a, b; } Ret_U4;\nRet_U4 g(u8);\nvoid h(u8 *, Ret_U4, Ret_U4);"), "{out}");
        assert!(out.contains("Ret_U4 sp60;") && !out.contains("sp62") && !out.contains("sp3C"), "{out}");
        assert!(out.contains("sp60 = g(a);") && out.contains("(sp60.a >> 8)") && out.contains("((sp60.b) >> 8)"), "{out}");
        assert!(out.contains("h(s, g(a), *(U4 *)s);"), "{out}");
    }

    #[test]
    fn leaves_a_callee_that_is_also_used_another_way() {
        assert!(variants(&cs(&SOURCE.replace("    h(s,", "    use(g);\n    h(s,")), &cs("f")).is_empty());
    }
}
