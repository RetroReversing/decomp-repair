//! Rust-only repair: a global array read several times behind one `if` is read through a local pointer to it, and what the block
//! starts with is set above the guard.
//!
//! `u32 v = 0; if (n != 0) { s32 on = 0; SHOW(T[0]) SHOW(T[1]) .. }` is
//! `s32 on; u32 v; T **t; v = 0; t = T; if (n != 0) { on = 0; SHOW(t[0]) SHOW(t[1]) .. }`. GCC loads the address of a global again
//! after each call and join; a local's stays in its register, and set above the guard it is ready when the block starts.
//!
//! The reads are counted through the source's own macros, which a rule's sites do not see, and the declaration gives the type.
use super::c_tree::{lex, T};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "array_base_in_block",
    families: &["array_base_in_block"],
    needs: &["source", "name"],
    order: 191,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Tokens = Vec<(T, usize, usize)>;

/// Reads of the array behind one `if` that make a pointer of its own worth it.
const READS: usize = 3;
const MOST: usize = 6;

fn is(t: &Tokens, k: usize, w: &str) -> bool {
    matches!(t.get(k), Some((T::P(p), ..)) if *p == w)
}

fn word(t: &Tokens, k: usize) -> Option<&str> {
    match t.get(k) {
        Some((T::Id(w), ..)) => Some(w),
        _ => None,
    }
}

/// The token that closes the bracket at `k`.
fn close(t: &Tokens, k: usize) -> Option<usize> {
    let mut depth = 0;
    for j in k..t.len() {
        match &t[j].0 {
            T::P("(" | "{" | "[") => depth += 1,
            T::P(")" | "}" | "]") => {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
            }
            _ => {}
        }
    }
    None
}

/// `#define NAME(..) body` on one line or several: the name, and where the body is in the source.
fn macros(source: &[char]) -> Vec<(String, usize, usize)> {
    let mut out = vec![];
    let mut at = 0;
    while at < source.len() {
        let mut end = at;
        while end < source.len() && source[end] != '\n' {
            end += if source[end] == '\\' { 2 } else { 1 };
        }
        let end = end.min(source.len());
        let line: String = source[at..end].iter().collect();
        if let Some(rest) = line.trim_start().strip_prefix("#define ") {
            let name: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let from = at + line.chars().count() - rest.trim_start().chars().count() + name.len();
            out.push((name, from, end));
        }
        at = end + 1;
    }
    out
}

/// Where `array[` stands in a token list, as offsets into the source.
fn reads(t: &Tokens, shift: usize, array: &str) -> Vec<(usize, usize)> {
    (0..t.len()).filter(|&k| word(t, k) == Some(array) && is(t, k + 1, "[")).map(|k| (t[k].1 + shift, t[k].2 + shift)).collect()
}

/// `T *NAME[];` or `T NAME[6];` after `extern`: how a pointer to its first element is declared.
fn pointer(source: &[char], t: &Tokens, array: &str) -> Option<Box<dyn Fn(&str) -> String>> {
    let k = (0..t.len()).find(|&k| word(t, k) == Some("extern") && (k + 1..t.len().min(k + 8)).any(|j| word(t, j) == Some(array) && is(t, j + 1, "[")))?;
    let j = (k + 1..k + 8).find(|&j| word(t, j) == Some(array))?;
    let shut = close(t, j + 1)?;
    // one dimension, and no function pointer
    if !(is(t, shut + 1, ";") || is(t, shut + 1, ",")) || (k + 1..j).any(|i| is(t, i, "(") || is(t, i, ",")) {
        return None;
    }
    let base: String = source[t[k + 1].1..t[j].1].iter().collect::<String>().trim().to_string();
    Some(Box::new(move |n| format!("{base}{}*{n};", if base.ends_with('*') { "" } else { " " })))
}

/// `T a = 0;` at the start of a block that opens at token `open`: the declarations, and those with a value as `(from, to, name, value)`.
fn starts(source: &[char], t: &Tokens, open: usize) -> (usize, Vec<(usize, usize, String, String, String)>) {
    let mut out = vec![];
    let mut k = open + 1;
    loop {
        // `u16 *`* name `;` or `= constant ;`
        let mut j = k;
        while word(t, j).is_some() || is(t, j, "*") {
            j += 1;
        }
        if j < k + 2 || word(t, j - 1).is_none() || matches!(word(t, k), Some("return" | "goto" | "static" | "extern" | "register")) {
            return (k, out);
        }
        let name = word(t, j - 1).unwrap().to_string();
        let ty: String = source[t[k].1..t[j - 1].1].iter().collect::<String>().trim().to_string();
        if is(t, j, ";") {
            k = j + 1;
        } else if is(t, j, "=") && matches!(t.get(j + 1), Some((T::Num(_), ..))) && is(t, j + 2, ";") {
            let value = source[t[j + 1].1..t[j + 1].2].iter().collect();
            out.push((t[k].1, t[j + 2].2, ty, name, value));
            k = j + 3;
        } else {
            return (k, out);
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    let Some(t) = lex(source) else { return out };
    let mut depth = 0;
    let mut body = None;
    for k in 0..t.len() {
        if depth == 0 && word(&t, k) == Some(&name) && is(&t, k + 1, "(") {
            if let Some(shut) = close(&t, k + 1).filter(|&s| is(&t, s + 1, "{")) {
                body = close(&t, shut + 1).map(|e| (shut + 1, e));
                break;
            }
        }
        depth += is(&t, k, "{") as i32 - is(&t, k, "}") as i32;
    }
    let Some((open, end)) = body else { return out };
    let defs = macros(source);
    let texts: BTreeMap<&str, (usize, Tokens)> = defs.iter().filter_map(|(n, a, b)| Some((n.as_str(), (*a, lex(&source[*a..*b])?)))).collect();
    // a macro defined twice, or used by another, is not ours to change
    let twice = |n: &str| defs.iter().filter(|d| d.0 == n).count() > 1;
    let arrays: BTreeSet<&str> = t.iter().chain(texts.values().flat_map(|x| x.1.iter())).filter_map(|x| if let T::Id(w) = &x.0 { Some(w.as_str()) } else { None }).collect();
    let taken = arrays.clone();
    let arrays: Vec<&str> = arrays.into_iter().filter(|a| pointer(source, &t, a).is_some()).collect();
    let own = (0..).map(|k| if k == 0 { "tbl".to_string() } else { format!("tbl{k}") }).find(|n| !taken.contains(n.as_str())).unwrap();
    for array in arrays.into_iter().take(8) {
        let declared = pointer(source, &t, array).unwrap()(&own);
        for k in open..end {
            // `if (..) {`
            if word(&t, k) != Some("if") || !is(&t, k + 1, "(") {
                continue;
            }
            let Some(block) = close(&t, k + 1).map(|s| s + 1).filter(|&b| is(&t, b, "{")) else { continue };
            let Some(shut) = close(&t, block) else { continue };
            let inside: Tokens = t[block..shut].to_vec();
            let mut edits: Vec<(usize, usize, String)> = reads(&inside, 0, array).into_iter().map(|(a, b)| (a, b, own.clone())).collect();
            let mut count = edits.len();
            for (n, (from, body)) in &texts {
                let called = |a: usize, b: usize| (a..b).filter(|&j| word(&t, j) == Some(n)).count();
                let here = called(block, shut);
                let sites = reads(body, *from, array);
                if here == 0 || sites.is_empty() {
                    continue;
                }
                if twice(n) || called(0, t.len()) != here || texts.values().any(|x| (0..x.1.len()).any(|j| word(&x.1, j) == Some(n))) {
                    count = 0;
                    break;
                }
                count += sites.len() * here;
                edits.extend(sites.into_iter().map(|(a, b)| (a, b, own.clone())));
            }
            if count < READS {
                continue;
            }
            // the innermost block that holds them all
            let deeper = (block + 1..shut).any(|j| word(&t, j) == Some("if") && {
                let b = close(&t, j + 1).map(|s| s + 1).filter(|&b| is(&t, b, "{"));
                b.and_then(|b| Some((b, close(&t, b)?))).map_or(false, |(b, s)| edits.iter().all(|e| e.0 < t[block].1 || e.0 > t[b].1 && e.0 < t[s].1) && edits.iter().any(|e| e.0 > t[b].1 && e.0 < t[s].1))
            });
            if deeper {
                continue;
            }
            let mut make = |edits: Vec<(usize, usize, String)>| {
                let mut edits = edits;
                edits.sort();
                let mut text: Text = vec![];
                let mut at = 0;
                for (a, b, new) in edits {
                    if a < at {
                        return;
                    }
                    text.extend(&source[at..a]);
                    text.extend(new.chars());
                    at = b;
                }
                text.extend(&source[at..]);
                if out.len() < MOST && !out.iter().any(|x| x.1 == text) {
                    out.push((cs("array_base_in_block"), text));
                }
            };
            // the block the guard stands in, when only declarations come before it there
            let outer = (open..k).rev().find(|&j| is(&t, j, "{") && close(&t, j).map_or(false, |s| s > shut));
            if let Some((o, vars)) = outer.map(|o| (o, starts(source, &t, o))).filter(|(_, v)| v.0 == k) {
                let (_, inner) = starts(source, &t, block);
                let around: Vec<&str> = (o..block).filter_map(|j| word(&t, j)).collect();
                let hoisted: Vec<_> = inner.iter().filter(|v| !around.contains(&v.3.as_str())).collect();
                let mut new = edits.clone();
                let mut top = String::new();
                for (a, b, ty, n, v) in &hoisted {
                    top.push_str(&format!("{ty} {n};\n"));
                    new.push((*a, *b, format!("{n} = {v};")));
                }
                let mut sets = String::new();
                for (a, b, ty, n, v) in &vars.1 {
                    new.push((*a, *b, format!("{ty} {n};")));
                    sets.push_str(&format!("{n} = {v};\n"));
                }
                new.push((t[o].2, t[o].2, format!("\n{top}{declared}")));
                new.push((t[k].1, t[k].1, format!("{sets}{own} = {array};\n")));
                make(new);
            }
            // in the block itself
            let mut new = edits;
            new.push((t[block].2, t[block].2, format!("\n{} = {array};", declared.trim_end_matches(';'))));
            make(new);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "array_base_in_block.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|x| x.1.into_iter().collect()).collect()
    }

    const HEAD: &str = "extern u16 *D_1[];\nextern s32 D_2;\nvoid g(u16 *, u32);\n#define ONE(k) g(D_1[k], v); v++;\n";

    #[test]
    fn the_base_and_the_blocks_values_stand_above_the_guard() {
        let all = children(&format!("{HEAD}void f(void) {{\n{{\nu32 v = 0;\nif (D_2 != 0) {{\ns32 on = 1;\nONE(0)\nONE(1)\ng(D_1[2], on);\n}}\n}}\n}}\n"));
        assert_eq!(all.len(), 2);
        assert!(all[0].contains("s32 on;\nu16 **tbl;"), "{}", all[0]);
        assert!(all[0].contains("u32 v;\nv = 0;\ntbl = D_1;\nif (D_2 != 0) {\non = 1;"), "{}", all[0]);
        assert!(all[0].contains("#define ONE(k) g(tbl[k], v);") && all[0].contains("g(tbl[2], on);"));
        assert!(all[1].contains("if (D_2 != 0) {\nu16 **tbl = D_1;\ns32 on = 1;"), "{}", all[1]);
    }

    #[test]
    fn a_macro_used_outside_the_block_keeps_the_array() {
        assert!(children(&format!("{HEAD}void f(void) {{\nu32 v = 0;\nONE(3)\nif (D_2 != 0) {{\nONE(0)\nONE(1)\nONE(2)\n}}\n}}\n")).is_empty());
    }

    #[test]
    fn two_reads_are_too_few() {
        assert!(children(&format!("{HEAD}void f(void) {{\nu32 v = 0;\nif (D_2 != 0) {{\ng(D_1[0], v);\ng(D_1[1], v);\n}}\n}}\n")).is_empty());
    }
}
