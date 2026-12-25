//! join_dead_store: a store to a local nothing reads, after an `if`/`else` chain or `switch` or at the end of each of
//! its branches (`pad = 0;`).
//!
//! IDO's uopt forms a landing block before a join only when the join's predecessor is a real block. A large N64 enemy
//! update had the target reloading a field in such a block, copied into the delay slots of the branches to it, where
//! every faithful spelling reloaded at the join; six dead stores took it from 12971 to 5191 (measured on that one
//! function, so the reason is a hypothesis elsewhere). uopt deletes the store itself: only the block stays. A local
//! nothing reads is used, or a new one is declared.
//!
//! A module and not a JSON rule: the places are the ends of whole chains and of each of their branches, one child per
//! chain and one for all, and a rule whose site must first find an unread local can only make the one child of all.
//! `empty_arm_dead_store` is the SN GCC relative (an arm that is empty); it does not add a block to a filled one.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "join_dead_store";
const LIMIT: usize = 96;
const NEW_LOCAL: &str = "joinPad";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 172,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn skip(t: &[char], mut i: usize) -> usize {
    while i < t.len() && t[i].is_whitespace() {
        i += 1;
    }
    i
}

fn word(t: &[char], i: usize, w: &str) -> bool {
    let n = w.len();
    i + n <= t.len()
        && t[i..i + n].iter().copied().eq(w.chars())
        && (i == 0 || !is_word(t[i - 1]))
        && (i + n == t.len() || !is_word(t[i + n]))
}

/// The bracket closing the one at `open`.
fn close(t: &[char], open: usize) -> Option<usize> {
    let (o, c) = match t.get(open)? {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0i32;
    for (i, &x) in t.iter().enumerate().skip(open) {
        if x == o {
            depth += 1;
        } else if x == c {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// `(...) {...}` after a keyword at `i`: the closing braces of the head's block.
fn headed(t: &[char], i: usize) -> Option<usize> {
    let paren = skip(t, i);
    let brace = skip(t, close(t, paren)? + 1);
    close(t, brace)
}

/// A chain or switch: the closing brace of each branch, the last one being the end of the whole.
fn chain(t: &[char], at: usize) -> Option<Vec<usize>> {
    if word(t, at, "switch") {
        return Some(vec![headed(t, at + 6)?]);
    }
    let mut ends = vec![headed(t, at + 2)?];
    loop {
        let next = skip(t, ends[ends.len() - 1] + 1);
        if !word(t, next, "else") {
            break;
        }
        let after = skip(t, next + 4);
        if word(t, after, "if") {
            ends.push(headed(t, after + 2)?);
        } else {
            ends.push(close(t, after)?);
            break;
        }
    }
    // a lone `if` already leaves its test's block in front of the join
    (ends.len() > 1).then_some(ends)
}

/// An integer local nothing reads: every mention past its declaration is a plain assignment.
fn unread_local(body: &[char]) -> Option<String> {
    let decl = re(r"\b(?:s32|u32|int|s16|u16|s8|u8)\s+([A-Za-z_]\w*)\s*;");
    for m in decl.find_all(body) {
        let (a, b) = span(&m, 1);
        let name: String = body[a..b].iter().collect();
        let unread = (0..body.len()).filter(|&i| i != a && word(body, i, &name)).all(|i| {
            let starts = (0..i).rev().find(|&k| !body[k].is_whitespace()).map_or(true, |k| matches!(body[k], ';' | '{' | '}'));
            let j = skip(body, i + name.len());
            starts && body.get(j) == Some(&'=') && body.get(j + 1) != Some(&'=')
        });
        if unread {
            return Some(name);
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    let base = part.opening + 1;
    // (after the chain, at the end of each branch) as places in the source
    let mut chains: Vec<(usize, Vec<usize>)> = Vec::new();
    for i in 0..body.len() {
        if !(word(body, i, "if") || word(body, i, "switch")) {
            continue;
        }
        let starts = (0..i).rev().find(|&k| !body[k].is_whitespace()).map_or(true, |k| matches!(body[k], ';' | '{' | '}' | ':'));
        if !starts {
            continue;
        }
        if let Some(ends) = chain(body, i) {
            let after = base + ends[ends.len() - 1] + 1;
            let branches = if word(body, i, "switch") { vec![] } else { ends.iter().map(|&e| base + e).collect() };
            chains.push((after, branches));
        }
    }
    if chains.is_empty() {
        return vec![];
    }
    let (local, declare) = match unread_local(body) {
        Some(local) => (local, false),
        None => (NEW_LOCAL.to_string(), true),
    };
    let store: Vec<char> = format!("\n{local} = 0;").chars().collect();
    let make = |places: &[usize]| {
        let mut places = places.to_vec();
        places.sort_unstable();
        places.dedup();
        let mut edits: Vec<(usize, usize, Vec<char>)> = places.iter().map(|&p| (p, p, store.clone())).collect();
        // a store before a branch's `}` keeps the brace on its own line
        for e in edits.iter_mut() {
            if source.get(e.0) == Some(&'}') {
                e.2.push('\n');
            }
        }
        if declare && !source.iter().collect::<String>().contains(NEW_LOCAL) {
            edits.push((base, base, format!("\n    s32 {local};").chars().collect()));
        }
        edit(source, &edits)
    };
    let mut places: Vec<Vec<usize>> = Vec::new();
    places.push(chains.iter().map(|c| c.0).collect());
    places.push(chains.iter().flat_map(|c| c.1.clone()).collect());
    places.push(chains.iter().flat_map(|c| c.1.iter().copied().chain([c.0])).collect());
    for (after, branches) in &chains {
        places.push(vec![*after]);
        places.push(branches.clone());
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for set in places.iter().filter(|s| !s.is_empty()) {
        let next = make(set);
        if !out.iter().any(|(_, t)| *t == next) {
            out.push((cs(FAMILY), next));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_dead_store.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn stores_after_the_chain_and_in_each_branch() {
        let src = "void f(O *o) {\n    s32 pad;\n    if (o->w == 2) {\n        a();\n    } else if (o->w == 1) {\n        b();\n    }\n    c(o->x);\n}\n";
        let out = one(src);
        assert!(out.iter().any(|t| t.contains("    }\npad = 0;\n    c(o->x);")), "{out:?}");
        assert!(out.iter().any(|t| t.contains("a();\n    \npad = 0;\n} else if") && t.contains("b();\n    \npad = 0;\n}\n")), "{out:?}");
    }

    #[test]
    fn declares_a_local_when_every_one_is_read() {
        let src = "s32 f(O *o) {\n    s32 k;\n    k = o->w;\n    switch (k) {\n    case 1:\n        a();\n        break;\n    }\n    return k;\n}\n";
        let out = one(src);
        assert!(out[0].contains("{\n    s32 joinPad;\n    s32 k;") && out[0].contains("}\njoinPad = 0;"), "{out:?}");
    }

    #[test]
    fn a_lone_if_is_left_alone() {
        assert!(one("void f(O *o) {\n    if (o->w) {\n        a();\n    }\n}\n").is_empty());
    }
}
