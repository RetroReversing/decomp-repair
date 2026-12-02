//! member_test_local: a member compared with two constants in an `if`/`else` chain, read once into an `s32` local.
//!
//! `if (p->type == 7) { .. } else { r = 1.0f; if (p->type == 6) { .. } }` ->
//! `kind = p->type; if (kind == 7) { .. } else { r = 1.0f; if (kind == 6) { .. } }` (with `s32 kind;` declared).
//!
//! KMC GCC 2.7.2 -O1 (a 1311-instruction N64 car-collision pass): cse starts afresh at the `else` label, so the second
//! test reloads the byte (`lbu` again) where the target compares the register it already holds; a `u8` local adds
//! `andi 0xff` at each test, an `s32` one is the target (525 -> 320 with the reload gone). Each site is offered alone
//! and all sites together.
use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "member_test_local";
const LIMIT: usize = 8;
const NAMES: &[&str] = &["type", "kind", "value", "t"];

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 162,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn indent(l: &str) -> &str {
    &l[..l.len() - l.trim_start().len()]
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_') && !s.chars().next().unwrap().is_ascii_digit()
}

fn is_member(e: &str) -> bool {
    let (a, b) = if let Some(k) = e.find("->") { (&e[..k], &e[k + 2..]) } else if let Some(k) = e.find('.') { (&e[..k], &e[k + 1..]) } else { return false };
    is_ident(a) && is_ident(b)
}

/// `if (E == K) {` (or `} else if (E == K) {`): the member expression E.
fn test_of(line: &str) -> Option<String> {
    let t = line.trim();
    let t = t.strip_prefix("} else ").unwrap_or(t);
    let inner = t.strip_prefix("if (")?.strip_suffix(") {")?;
    let (e, k) = inner.split_once(" == ")?;
    let k = k.trim();
    if !is_member(e.trim()) || k.is_empty() || !k.trim_start_matches('-').chars().all(|c| c.is_alphanumeric()) {
        return None;
    }
    Some(e.trim().to_string())
}

/// (line of the first test, line of the second) for each chain.
fn sites(lines: &[String]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if l.trim().starts_with('}') {
            continue;
        }
        let Some(e) = test_of(l) else { continue };
        let ind = indent(l);
        let Some(c) = (i + 1..lines.len()).find(|&c| indent(&lines[c]) == ind && lines[c].trim().starts_with('}')) else { continue };
        let close = lines[c].trim();
        if close.starts_with("} else if") {
            if test_of(&lines[c]).as_deref() == Some(e.as_str()) {
                out.push((i, c, e));
            }
            continue;
        }
        if close != "} else {" {
            continue;
        }
        let Some(end) = (c + 1..lines.len()).find(|&z| indent(&lines[z]) == ind && lines[z].trim().starts_with('}')) else { continue };
        if let Some(k) = (c + 1..end).find(|&k| !lines[k].trim().starts_with('}') && test_of(&lines[k]).as_deref() == Some(e.as_str())) {
            out.push((i, k, e));
        }
    }
    out
}

fn word_in(text: &str, w: &str) -> bool {
    let b: Vec<char> = text.chars().collect();
    let wc: Vec<char> = w.chars().collect();
    (0..b.len()).any(|i| {
        b[i..].starts_with(&wc)
            && (i == 0 || !(b[i - 1].is_alphanumeric() || b[i - 1] == '_' || b[i - 1] == '.' || b[i - 1] == '>'))
            && b.get(i + wc.len()).map_or(true, |c| !(c.is_alphanumeric() || *c == '_'))
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let body: String = source[s..e].iter().collect();
    if !body.contains(" == ") {
        return vec![];
    }
    let Some((lines, _a, b)) = declaration_block(&body) else { return vec![] };
    let Some(v) = NAMES.iter().find(|n| !word_in(&body, n)) else { return vec![] };
    let found = sites(&lines);
    let mut groups: Vec<Vec<&(usize, usize, String)>> = found.iter().map(|x| vec![x]).collect();
    if found.len() > 1 {
        groups.insert(0, found.iter().collect());
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for g in groups {
        if out.len() >= LIMIT {
            break;
        }
        let mut ls = lines.clone();
        let mut before: Vec<Vec<String>> = vec![vec![]; ls.len()];
        for (i, k, e) in &g {
            let ind = indent(&lines[*i]).to_string();
            before[*i].push(format!("{ind}{v} = {e};\n"));
            for j in [*i, *k] {
                ls[j] = ls[j].replacen(&format!("({e} =="), &format!("({v} =="), 1);
            }
        }
        let decl_ind = indent(&lines[b - 1]).to_string();
        let mut text = String::new();
        for (j, l) in ls.iter().enumerate() {
            for x in &before[j] {
                text.push_str(x);
            }
            text.push_str(l);
            if j + 1 == b {
                text.push_str(&format!("{decl_ind}s32 {v};\n"));
            }
        }
        let mut t: Vec<char> = source[..s].to_vec();
        t.extend(text.chars());
        t.extend_from_slice(&source[e..]);
        if t != source && !out.iter().any(|(_, o)| *o == t) {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "member_test_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void f(Car *carA)\n{\n    f32 ri;\n\n    if (carA->type == 7) {\n        ri = 3.0f;\n    } else {\n        ri = 1.0f;\n        if (carA->type == 6) {\n            ri = 2.0f;\n        }\n    }\n    g(ri);\n}\n";

    #[test]
    fn reads_the_member_once_into_an_s32_local() {
        let out = all(SRC);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    f32 ri;\n    s32 type;\n"));
        assert!(out[0].contains("    type = carA->type;\n    if (type == 7) {"));
        assert!(out[0].contains("        if (type == 6) {"));
    }

    #[test]
    fn else_if_chain_and_both_sites() {
        let src = "void f(Car *a, Car *b)\n{\n    f32 r;\n\n    if (a->type == 7) {\n        r = 3.0f;\n    } else if (a->type == 6) {\n        r = 2.0f;\n    }\n    if (b->type == 7) {\n        r = 3.0f;\n    } else if (b->type == 6) {\n        r = 2.0f;\n    }\n}\n";
        let out = all(src);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("type = a->type;") && out[0].contains("type = b->type;"));
    }

    #[test]
    fn needs_two_tests_of_one_member() {
        let src = "void f(Car *a)\n{\n    f32 r;\n\n    if (a->type == 7) {\n        r = 3.0f;\n    } else {\n        r = 1.0f;\n    }\n}\n";
        assert!(all(src).is_empty());
    }
}
