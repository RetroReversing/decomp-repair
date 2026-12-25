//! neighbour_symbol_rebase.py: scalar globals declared as unsized arrays, and their near neighbours addressed from them.
//! `variants` is complete for every argument the Python accepts.
//!
//! Since then (Rust only): neighbouring byte globals read by the function, scalars (`extern unsigned char D_80150B2C;`)
//! and bytes read off one of them (`M2C_FIELD(&D_80150B2C, u8 *, -2)`), as elements of one array at the lowest declared
//! one, in one child. A scalar global's address is a constant of its own; an array element's goes through a register,
//! and cse then writes its neighbours' addresses off that register (`lbu $v0, 0($a3)` .. `lbu $v1, -2($a3)`). KMC GCC
//! 2.7.2 -O2, an N64 function reading three bytes of a settings block: 505 -> 0.
use super::csource::blank;
use super::integer_repair_support::{view, View};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use crate::pyre::Regex;

const UNSIZED: &str = "unsized_extern_array";
const REBASE: &str = "neighbour_symbol_rebase";
const REACH: i64 = 0x40;
const LIMIT: usize = 90;
const RUN: usize = 3;
const WORD: i64 = 4;
const SCALAR: &str = r"(?:(?:volatile|unsigned|signed)\s+)*(?:char|short|int|long|float|double|[su](?:8|16|32|64)|f(?:32|64))";
type Text = Vec<char>;

struct Decl {
    ty: Text,
    name: Text,
    at: i64,
    array: Option<Text>,
    name_end: usize,
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn declarations(source: &[char], rx: &Regex) -> Vec<Decl> {
    let clean = blank(source);
    let (gt, gn, ga, gr) = (rx.names["type"], rx.names["name"], rx.names["at"], rx.names["array"]);
    let mut out: Vec<Decl> = vec![];
    for hit in finditer(rx, &clean, 0, clean.len()) {
        let d = Decl {
            ty: group(&clean, &hit, gt).to_vec(),
            name: group(&clean, &hit, gn).to_vec(),
            at: i64::from_str_radix(&group(&clean, &hit, ga).iter().collect::<String>(), 16).unwrap(),
            array: hit[2 * gr].map(|_| group(&clean, &hit, gr).to_vec()),
            name_end: span(&hit, gn).1,
        };
        // a dict keeps the first position and the last value of a repeated key
        match out.iter().position(|x| x.name == d.name) {
            Some(i) => out[i] = d,
            None => out.push(d),
        }
    }
    out
}

fn references(part: &View, name: &[char]) -> Vec<(usize, usize)> {
    let r = re(&format!(r"(?<![\w.>])(?<![\w\]\)]&)(?<!&){}\b", esc(name)));
    let body = part.body();
    finditer(&r, body, 0, body.len()).iter().map(|h| (part.opening + 1 + h[0].unwrap(), part.opening + 1 + h[1].unwrap())).collect()
}

type Edits = Vec<(usize, usize, Text)>;

/// `_edit`: last edit first.
fn apply(source: &[char], edits: &Edits) -> Text {
    let mut sorted = edits.clone();
    sorted.sort();
    let mut text = source.to_vec();
    for (a, b, rep) in sorted.into_iter().rev() {
        let mut out = slice(&text, 0, a).to_vec();
        out.extend(rep);
        out.extend_from_slice(super::pattern_repairs::slice_from(&text, b));
        text = out;
    }
    text
}

fn count_words(text: &[char], symbol: &[char]) -> usize {
    let r = re(&format!(r"\b{}\b", esc(symbol)));
    finditer(&r, text, 0, text.len()).len()
}

fn unsized_arrays(source: &[char], part: &View, declared: &[&Decl]) -> Vec<(&'static str, Text)> {
    let (mut singles, mut addresses): (Vec<Edits>, Vec<i64>) = (vec![], vec![]);
    let clean = blank(source);
    for hit in declared {
        if hit.array.is_some() {
            continue;
        }
        let symbol = &hit.name;
        let places = references(part, symbol);
        let amp = re(&format!(r"(?&)\s*{}\b", esc(symbol)));
        if places.is_empty() || amp.search(part.body(), 0).is_some() || places.len() != count_words(part.body(), symbol) {
            continue;
        }
        if count_words(&clean, symbol) != places.len() + 1 {
            continue;
        }
        let mut edits: Edits = vec![(hit.name_end, hit.name_end, cs("[]"))];
        for &(s, e) in &places {
            let mut t = symbol.clone();
            t.extend(cs("[0]"));
            edits.push((s, e, t));
        }
        singles.push(edits);
        addresses.push(hit.at);
    }
    let mut children: Vec<Text> = singles.iter().map(|e| apply(source, e)).collect();
    let mut order: Vec<usize> = (0..singles.len()).collect();
    order.sort_by_key(|&i| addresses[i]);
    let mut runs: Vec<Vec<usize>> = vec![];
    for i in order {
        match runs.last_mut() {
            Some(run) if addresses[i] - addresses[*run.last().unwrap()] == WORD => run.push(i),
            _ => runs.push(vec![i]),
        }
    }
    for run in &runs {
        if run.len() > 1 && run.len() < singles.len() {
            let all: Edits = run.iter().flat_map(|&i| singles[i].clone()).collect();
            children.push(apply(source, &all));
        }
    }
    if singles.len() > 1 {
        let all: Edits = singles.iter().flatten().cloned().collect();
        children.push(apply(source, &all));
    }
    children.into_iter().map(|c| (UNSIZED, c)).collect()
}

/// `u8`, `unsigned char`, ..: `Some(signed)` for a type one byte wide.
fn byte_type(ty: &[char]) -> Option<bool> {
    let words: Vec<String> = ty.iter().collect::<String>().split_whitespace().filter(|w| *w != "volatile").map(str::to_string).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["u8"] | ["unsigned", "char"] => Some(false),
        ["s8"] | ["char"] | ["signed", "char"] => Some(true),
        _ => None,
    }
}

/// One child: the byte scalars the function reads within a few bytes of each other, and the bytes it reads off them
/// with `M2C_FIELD(&X, u8 *, K)`, as elements of one array declared at the lowest of the scalars.
fn byte_run(source: &[char], part: &View, declared: &[Decl]) -> Vec<(&'static str, Text)> {
    const GAP: i64 = 8;
    let clean = blank(source);
    let body = part.body();
    let base_of = |at: usize| part.opening + 1 + at;
    let field = re(r"M2C_FIELD\(\s*&\s*(D_[0-9A-Fa-f]{8})\s*,\s*((?:(?:unsigned|signed)\s+)?(?:char|[su]8))\s*\*\s*,\s*(-?)\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)");
    // (address, signed, start, end) of every byte read, and the scalars that are read whole
    let mut reads: Vec<(i64, bool, usize, usize)> = vec![];
    let mut scalars: Vec<&Decl> = vec![];
    for hit in finditer(&field, body, 0, body.len()) {
        let Some(owner) = declared.iter().find(|d| d.name == group(body, &hit, 1) && d.array.is_none()) else { return vec![] };
        let digits: String = group(body, &hit, 4).iter().collect();
        let parsed = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
            Some(h) => i64::from_str_radix(h, 16),
            None => digits.parse(),
        };
        let (Ok(k), Some(signed)) = (parsed, byte_type(group(body, &hit, 2))) else { return vec![] };
        let k = if group(body, &hit, 3).is_empty() { k } else { -k };
        reads.push((owner.at + k, signed, base_of(hit[0].unwrap()), base_of(hit[1].unwrap())));
    }
    for d in declared.iter().filter(|d| d.array.is_none()) {
        let Some(signed) = byte_type(&d.ty) else { continue };
        let places = references(part, &d.name);
        let inside = finditer(&field, body, 0, body.len()).iter().filter(|h| group(body, h, 1) == &d.name[..]).count();
        // every mention is a plain read or write, or the owner of a field read: no other `&X`
        if places.is_empty() || places.len() + inside != count_words(body, &d.name) {
            continue;
        }
        reads.extend(places.iter().map(|&(a, b)| (d.at, signed, a, b)));
        scalars.push(d);
    }
    // the reads fall into runs of near addresses; each run of two or more is one child
    let mut addresses: Vec<i64> = reads.iter().map(|r| r.0).collect();
    addresses.sort();
    addresses.dedup();
    let mut runs: Vec<(i64, i64)> = vec![];
    for at in addresses {
        match runs.last_mut() {
            Some(run) if at - run.1 <= GAP => run.1 = at,
            _ => runs.push((at, at)),
        }
    }
    let mut out = vec![];
    for (first, last) in runs.into_iter().filter(|(first, last)| last > first && last - first <= REACH).take(3) {
        // the array is declared at the run's lowest address, which must be a scalar's: a name to declare it by
        let Some(base) = scalars.iter().find(|d| d.at == first) else { continue };
        let Some(signed) = byte_type(&base.ty) else { continue };
        let taken: Vec<&(i64, bool, usize, usize)> = reads.iter().filter(|r| first <= r.0 && r.0 <= last).collect();
        // one signed and one unsigned would change a load; and the base's declaration changes, so the function must
        // hold its every mention
        if taken.iter().any(|r| r.1 != signed) || count_words(&clean, &base.name) != count_words(body, &base.name) + 1 {
            continue;
        }
        let mut edits: Edits = vec![(base.name_end, base.name_end, cs("[]"))];
        for &&(at, _, a, b) in &taken {
            let mut text = base.name.clone();
            text.extend(cs(&format!("[{}]", at - first)));
            edits.push((a, b, text));
        }
        let mut child = apply(source, &edits);
        // a neighbour nothing names any more loses its declaration
        for d in scalars.iter().filter(|d| first < d.at && d.at <= last) {
            let now = blank(&child);
            if count_words(&now, &d.name) != 1 {
                continue;
            }
            let line = re_m(&format!(r"^[ \t]*extern[ \t]+{SCALAR}[ \t]+{}[ \t]*;[ \t]*\n", esc(&d.name)));
            if let Some(hit) = finditer(&line, &now, 0, now.len()).first() {
                child = apply(&child, &vec![(hit[0].unwrap(), hit[1].unwrap(), vec![])]);
            }
        }
        out.push((REBASE, child));
    }
    out
}

fn rebased(source: &[char], part: &View, declared: &[Decl]) -> Vec<(&'static str, Text)> {
    let mut arrays: Vec<&Decl> = vec![];
    for h in declared {
        if h.array.is_some() && re(&format!(r"\b{}\b", esc(&h.name))).search(part.body(), 0).is_some() {
            arrays.push(h);
        }
    }
    let (mut results, mut runs) = (vec![], vec![]);
    for hit in declared {
        if let Some(a) = &hit.array {
            if !a.iter().all(|c| matches!(c, '[' | ']' | ' ' | '\t')) {
                continue;
            }
        }
        let places: Vec<(usize, usize)> = if hit.array.is_some() {
            let r = re(&format!(r"(?<![\w.>&]){}\s*\[\s*0\s*\]", esc(&hit.name)));
            let body = part.body();
            finditer(&r, body, 0, body.len()).iter().map(|m| (part.opening + 1 + m[0].unwrap(), part.opening + 1 + m[1].unwrap())).collect()
        } else {
            references(part, &hit.name)
        };
        if places.is_empty() {
            continue;
        }
        let mut near: Vec<&&Decl> = arrays.iter().filter(|o| o.name != hit.name && (o.at - hit.at).abs() > 0 && (o.at - hit.at).abs() <= REACH).collect();
        near.sort_by_key(|o| (o.at - hit.at).abs());
        for other in near {
            let distance = hit.at - other.at;
            let sign = if distance > 0 { '+' } else { '-' };
            let mut text = cs("(*(");
            text.extend_from_slice(&hit.ty);
            text.extend(cs(" *)((char *)"));
            text.extend_from_slice(&other.name);
            text.extend(cs(&format!(" {sign} {:#x}))", distance.abs())));
            for &(s, e) in &places {
                results.push((REBASE, apply(source, &vec![(s, e, text.clone())])));
            }
            if places.len() > 1 {
                results.push((REBASE, apply(source, &places.iter().map(|&(s, e)| (s, e, text.clone())).collect())));
            }
            for size in 2..places.len().min(RUN + 1) {
                for first in 0..=(places.len() - size) {
                    runs.push((REBASE, apply(source, &places[first..first + size].iter().map(|&(s, e)| (s, e, text.clone())).collect())));
                }
            }
        }
    }
    results.extend(runs);
    results
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let decl_rx = re_m(&format!(
        r"^[ \t]*extern[ \t]+(?P<type>{SCALAR})[ \t]+(?P<name>D_(?P<at>[0-9A-Fa-f]{{8}}))[ \t]*(?P<array>\[[^\]\n]*\])?[ \t]*;"
    ));
    let ptr_rx = re_m(
        r"^[ \t]*extern[ \t]+(?P<type>(?:(?:const|volatile|struct|union|unsigned|signed)[ \t]+)*[A-Za-z_]\w*[ \t]*\*[ \t*]*?)[ \t]*(?P<name>D_(?P<at>[0-9A-Fa-f]{8}))[ \t]*(?P<array>\[[^\]\n]*\])?[ \t]*;",
    );
    let declared = declarations(source, &decl_rx);
    let pointers = declarations(source, &ptr_rx);
    let mut merged: Vec<&Decl> = declared.iter().collect();
    for p in &pointers {
        match merged.iter().position(|d| d.name == p.name) {
            Some(i) => merged[i] = p,
            None => merged.push(p),
        }
    }
    let mut results = unsized_arrays(source, &part, &merged);
    results.extend(byte_run(source, &part, &declared));
    results.extend(rebased(source, &part, &declared));
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut out: Vec<(String, Text)> = vec![];
    for (family, text) in results {
        if !seen.contains(&text) {
            seen.push(text.clone());
            out.push((family.to_string(), text));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "neighbour_symbol_rebase.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        let part = view(&cs(source), &cs("f")).unwrap();
        let rx = re_m(&format!(r"^[ \t]*extern[ \t]+(?P<type>{SCALAR})[ \t]+(?P<name>D_(?P<at>[0-9A-Fa-f]{{8}}))[ \t]*(?P<array>\[[^\]\n]*\])?[ \t]*;"));
        byte_run(&cs(source), &part, &declarations(&cs(source), &rx)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn neighbouring_byte_globals_become_one_array() {
        let source = "extern unsigned char D_8000102C;\nextern s32 D_80002000;\nextern u8 D_80001029;\n\nvoid f(s32 a) {\n    D_80002000 = D_8000102C;\n    if (a) {\n        D_80002000 = D_80001029;\n    }\n    D_80002000 += M2C_FIELD(&D_8000102C, u8 *, -2);\n}\n";
        let out = run(source);
        assert_eq!(out, vec!["extern s32 D_80002000;\nextern u8 D_80001029[];\n\nvoid f(s32 a) {\n    D_80002000 = D_80001029[3];\n    if (a) {\n        D_80002000 = D_80001029[0];\n    }\n    D_80002000 += D_80001029[1];\n}\n"]);
        assert!(variants(&cs(source), &cs("f")).iter().any(|(family, text)| family == REBASE && text.iter().collect::<String>() == out[0]));
        // a lone byte far below is no part of the run
        let far = source.replace("extern s32 D_80002000;", "extern u8 D_80000F00;\nextern s32 D_80002000;").replace("    if (a) {", "    g(D_80000F00);\n    if (a) {");
        let out = run(&far);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("g(D_80000F00);") && out[0].contains("extern u8 D_80000F00;") && out[0].contains("D_80002000 += D_80001029[1];"), "{}", out[0]);
    }

    #[test]
    fn a_lone_byte_a_far_one_or_a_base_used_elsewhere_is_left() {
        assert!(run("extern u8 D_80001029;\n\nvoid f(void) {\n    g(D_80001029);\n}\n").is_empty());
        assert!(run("extern u8 D_80001029;\nextern u8 D_80001099;\n\nvoid f(void) {\n    g(D_80001029, D_80001099);\n}\n").is_empty());
        assert!(run("extern u8 D_80001029;\nextern u8 D_8000102A;\n\nvoid h(void) {\n    g(D_80001029, 0);\n}\n\nvoid f(void) {\n    g(D_80001029, D_8000102A);\n}\n").is_empty());
        // one signed, one unsigned: the loads would change
        assert!(run("extern u8 D_80001029;\nextern s8 D_8000102A;\n\nvoid f(void) {\n    g(D_80001029, D_8000102A);\n}\n").is_empty());
    }

    #[test]
    fn a_neighbour_another_function_reads_keeps_its_declaration() {
        let out = run("extern u8 D_80001029;\nextern u8 D_8000102A;\n\nvoid h(void) {\n    g(D_8000102A, 0);\n}\n\nvoid f(void) {\n    g(D_80001029, D_8000102A);\n}\n");
        assert_eq!(out, vec!["extern u8 D_80001029[];\nextern u8 D_8000102A;\n\nvoid h(void) {\n    g(D_8000102A, 0);\n}\n\nvoid f(void) {\n    g(D_80001029[0], D_80001029[1]);\n}\n"]);
    }
}
