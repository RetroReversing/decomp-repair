//! A member of a global record array read by subscript, `G[i].member`, written as `(G + i)->member`.
//!
//! Hypothesis (SN GCC 2.7.2 `-O1`, one function so far): `G[i].member` with a variable index folds the member offset
//! into the symbol (`lui $at; addu $at,$at,idx; lbu %lo(G+off)($at)`), while `(G + i)->member` forms the element's
//! address first, so inside a loop the base `&G` is hoisted to a saved register and the load is `lbu off(reg)`. A draft
//! loop over draw-list entries read `polyVertRows[e->row].style` (758 points: an extra `lui`, the base not hoisted,
//! one more saved register short); `(polyVertRows + e->row)->style` matched. The judge decides every child.

use super::csource::find;
use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_element_arrow_member",
    families: &["global_element_arrow_member"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The global arrays the file declares (`extern T NAME[...];`) before the function.
fn global_arrays(head: &[char]) -> Vec<Vec<char>> {
    let rx = re_m(r"^[ \t]*extern[ \t]+(?:const[ \t]+)?(?:struct[ \t]+)?[A-Za-z_]\w*[ \t]+([A-Za-z_]\w*)[ \t]*\[[^\]\n]*\][ \t]*;");
    let mut out: Vec<Vec<char>> = vec![];
    for m in finditer(&rx, head, 0, head.len()) {
        let n = group(head, &m, 1).to_vec();
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// Every `NAME[IDX].member` in `body[a..b]`: (start of NAME, index of `.`, the index text).
fn sites(t: &[char], a: usize, b: usize, name: &[char]) -> Vec<(usize, usize, Vec<char>)> {
    let mut out = vec![];
    let mut i = a;
    while i + name.len() < b {
        if t[i..i + name.len()] != *name {
            i += 1;
            continue;
        }
        let before = if i > 0 { t[i - 1] } else { ' ' };
        let after = t[i + name.len()];
        let mut j = i + name.len();
        if is_ident(before) || before == '.' || before == '>' || before == '&' || is_ident(after) {
            i += 1;
            continue;
        }
        while j < b && t[j].is_whitespace() {
            j += 1;
        }
        if j >= b || t[j] != '[' {
            i += 1;
            continue;
        }
        let open = j;
        let mut depth = 0i32;
        let mut close = None;
        while j < b {
            match t[j] {
                '[' | '(' => depth += 1,
                ']' | ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(j);
                        break;
                    }
                }
                ';' | '{' | '}' => break,
                _ => {}
            }
            j += 1;
        }
        let Some(close) = close else {
            i += 1;
            continue;
        };
        if t[close] != ']' {
            i += 1;
            continue;
        }
        let mut k = close + 1;
        while k < b && t[k].is_whitespace() {
            k += 1;
        }
        // `.member`, not `.5` and not a further subscript.
        if k + 1 < b && t[k] == '.' && (t[k + 1].is_ascii_alphabetic() || t[k + 1] == '_') {
            let idx: Vec<char> = t[open + 1..close].to_vec();
            let trimmed: String = idx.iter().collect::<String>().trim().to_string();
            // A constant index leaves one fixed address: nothing to stage.
            if !trimmed.is_empty() && !trimmed.chars().all(|c| c.is_ascii_hexdigit() || c == 'x' || c == 'X') {
                out.push((i, k, idx));
            }
        }
        i = close + 1;
    }
    out
}

fn replace(t: &[char], site: &(usize, usize, Vec<char>), name: &[char]) -> Vec<char> {
    let (start, dot, idx) = site;
    let trimmed: String = idx.iter().collect::<String>().trim().to_string();
    // A postfix expression (`i`, `e->row`, `idx[i + 1]`) needs no parentheses as `+`'s right operand.
    let tc: Vec<char> = trimmed.chars().collect();
    let mut depth = 0i32;
    let mut simple = !tc.is_empty() && (is_ident(tc[0]));
    for (q, &c) in tc.iter().enumerate() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            _ if depth > 0 => {}
            '-' if tc.get(q + 1) == Some(&'>') => {}
            '>' if q > 0 && tc[q - 1] == '-' => {}
            c if is_ident(c) || c == '.' => {}
            _ => simple = false,
        }
    }
    let index = if simple { trimmed } else { format!("({trimmed})") };
    let n: String = name.iter().collect();
    let mut out = t[..*start].to_vec();
    out.extend(format!("({n} + {index})->").chars());
    out.extend_from_slice(&t[dot + 1..]);
    out
}

/// `variants(source, name)`: one child per `G[i].member` read, and one with every such read rewritten.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let s1 = s1.min(source.len());
    let Some(open) = source[s0..s1].iter().position(|&c| c == '{').map(|i| s0 + i) else { return vec![] };
    let arrays = global_arrays(&source[..s0]);
    let mut all: Vec<((usize, usize, Vec<char>), Vec<char>)> = vec![];
    for g in &arrays {
        for s in sites(source, open, s1, g) {
            all.push((s, g.clone()));
        }
    }
    all.sort_by_key(|(s, _)| s.0);
    let family = cs("global_element_arrow_member");
    let mut out = vec![];
    for (s, g) in all.iter().take(8) {
        out.push((family.clone(), replace(source, s, g)));
    }
    if all.len() > 1 {
        // Sites nest (`T[G[i].a].b`): rewrite the last one, scan again, until none is left.
        let mut text = source.to_vec();
        for _ in 0..64 {
            let Some((t0, t1)) = find(&text, name) else { break };
            let t1 = t1.min(text.len());
            let Some(o) = text[t0..t1].iter().position(|&c| c == '{').map(|i| t0 + i) else { break };
            let mut found: Vec<((usize, usize, Vec<char>), Vec<char>)> = vec![];
            for g in &arrays {
                for s in sites(&text, o, t1, g) {
                    found.push((s, g.clone()));
                }
            }
            let Some((s, g)) = found.into_iter().max_by_key(|(s, _)| s.0) else { break };
            text = replace(&text, &s, &g);
        }
        out.push((family.clone(), text));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_element_arrow_member.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn loop_member_read_becomes_arrow() {
        let src = "typedef struct { u8 pad[0x15]; u8 style; } Row;\nextern Row rows[];\nextern u8 tab[];\n\
                   void f(s16 *idx, u8 n) {\n    u8 i;\n    for (i = 0; i < n; i++) {\n        if (tab[rows[idx[i]].style] == 0) {\n            g(i);\n        }\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("tab[(rows + idx[i])->style]"), "{}", out[0]);
        assert!(out[0].contains("extern Row rows[];"));
    }

    #[test]
    fn member_chain_index_and_complex_index() {
        let src = "extern Row rows[];\nvoid f(E *e, s32 k) {\n    x = rows[e->row].a;\n    y = rows[k + 1].b;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("x = (rows + e->row)->a;"), "{}", out[0]);
        assert!(out[1].contains("y = (rows + (k + 1))->b;"), "{}", out[1]);
        assert!(out[2].contains("(rows + e->row)->a") && out[2].contains("(rows + (k + 1))->b"));
    }

    #[test]
    fn nested_sites_combine_cleanly() {
        let src = "extern Row rows[];\nextern St sts[];\nvoid f(E *e) {\n    if (sts[rows[e->row].style].hidden == 0) {\n        g();\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("(sts + rows[e->row].style)->hidden"), "{}", out[0]);
        assert!(out[1].contains("sts[(rows + e->row)->style].hidden"), "{}", out[1]);
        assert!(out[2].contains("(sts + ((rows + e->row)->style))->hidden"), "{}", out[2]);
    }

    #[test]
    fn skips_constant_index_locals_and_addresses() {
        let src = "extern Row rows[];\nvoid f(s32 k) {\n    Row loc[2];\n    x = rows[3].a;\n    y = loc[k].a;\n    p = &rows[k].a;\n    z = myrows[k].a;\n}\n";
        assert!(run(src).is_empty());
    }
}
