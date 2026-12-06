//! param_copy_swap_guard: a parameter's copy at the top of the function (`c = arg0;`) fenced in a one-shot
//! `do { } while (0)` with a dead initializer of a later-assigned local in front of it (`v = 0; do { c = arg0; } while (0);`),
//! so the parameter keeps its own register and the copy takes the long-lived one.
//!
//! SN GCC 2.7.2 -O1 (a 585-instruction N64 menu draw, `move $s3,$a0; move $s5,$s3`, the parameter read once in the
//! first `if` and reused as the loop counter, the copy read everywhere else): cse_insn's "(set REG0 REG1)" rule turns
//! `p = a0; c = p;` into `c = a0; p = c;` whenever the copy's destination is its quantity's canonical register (it
//! lives longer) and the previous non-note insn set the source. The fence's NOTE_INSN_LOOP_END also ends cse's block,
//! so the parameter read in the first `if` keeps the parameter, but notes are skipped when cse looks for the previous
//! insn: only a real insn between them (a dead `v = 0;` that flow deletes later, at no cost) stops the swap. The
//! fence alone gave `move $s5,$a0; move $s3,$s5` (10 rows); with the dead initializer the two moves were the
//! target's (30 -> 10 together with the other edits of that function).
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "param_copy_swap_guard";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The parameter names of the function whose body opens at `open` (the last `(...)` before it).
fn parameters(clean: &[char], open: usize) -> Vec<String> {
    let head = &clean[..open];
    let Some(close) = head.iter().rposition(|&c| c == ')') else { return vec![] };
    let Some(start) = head[..close].iter().rposition(|&c| c == '(') else { return vec![] };
    let list = st(&head[start + 1..close]);
    list.split(',')
        .filter_map(|p| {
            let p = p.trim();
            let name: String = p.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            let name: String = name.chars().rev().collect();
            (!name.is_empty() && name != "void" && name.len() < p.len()).then_some(name)
        })
        .collect()
}

/// Scalar locals declared at the top of the body: `TYPE name;`.
fn locals(clean: &[char], a: usize, b: usize) -> Vec<String> {
    let rx = re(r"(?:^|[;{}\n])[ \t]*(?:unsigned\s+|signed\s+)?(?:s8|u8|s16|u16|s32|u32|int|short|char|long)\s+([A-Za-z_]\w*)\s*;");
    finditer(&rx, clean, a, b).iter().map(|m| st(group(clean, m, 1))).collect()
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Offsets of the whole-word mentions of `name` in `clean[a..b]`.
fn mentions(clean: &[char], name: &str, a: usize, b: usize) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    let mut out = vec![];
    let mut i = a;
    while i + n.len() <= b {
        if clean[i..i + n.len()] == n[..]
            && (i == 0 || !is_word(clean[i - 1]))
            && (i + n.len() >= clean.len() || !is_word(clean[i + n.len()]))
        {
            out.push(i);
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

/// True when the first mention of `name` after `from` assigns it (`name = ...`, not `==`).
fn assigned_first(clean: &[char], name: &str, from: usize, b: usize) -> bool {
    let Some(&at) = mentions(clean, name, from, b).first() else { return false };
    let mut j = at + name.chars().count();
    while j < b && clean[j].is_whitespace() {
        j += 1;
    }
    j + 1 < b && clean[j] == '=' && clean[j + 1] != '='
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((a, b)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    if clean.len() != source.len() {
        return vec![];
    }
    let Some(open) = (a..b).find(|&i| clean[i] == '{') else { return vec![] };
    let params = parameters(&clean, open);
    if params.is_empty() {
        return vec![];
    }
    let decls = locals(&clean, open, b);
    // The first copy of a parameter into a local, fenced or not.
    let rx = re(r"(do\s*\{\s*)?([A-Za-z_]\w*)[ \t]*=[ \t]*([A-Za-z_]\w*)[ \t]*;(\s*\}\s*while\s*\(\s*0\s*\)\s*;)?");
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for m in finditer(&rx, &clean, open, b) {
        let dest = st(group(&clean, &m, 2));
        let src = st(group(&clean, &m, 3));
        if !params.contains(&src) || !decls.contains(&dest) || params.contains(&dest) {
            continue;
        }
        let fenced = m[2].is_some() && m[8].is_some();
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let copy = format!("{dest} = {src};");
        let fence = format!("do {{ {copy} }} while (0);");
        let indent: String = {
            let line = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            source[line..start].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
        };
        let build = |guard: Option<&str>| -> Vec<char> {
            let mut piece = String::new();
            if let Some(g) = guard {
                piece.push_str(&format!("{g} = 0;\n{indent}"));
            }
            piece.push_str(&fence);
            let mut t = source[..start].to_vec();
            t.extend(piece.chars());
            t.extend_from_slice(&source[end..]);
            t
        };
        if !fenced {
            out.push((cs(FAMILY), build(None)));
        }
        for local in &decls {
            if out.len() >= LIMIT {
                break;
            }
            if *local == dest || params.contains(local) || !assigned_first(&clean, local, end, b) {
                continue;
            }
            // Only a local that nothing reads before it is assigned again: the initializer must be dead.
            out.push((cs(FAMILY), build(Some(local))));
        }
        break;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_copy_swap_guard.variants" => {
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

    #[test]
    fn guards_a_fenced_parameter_copy_with_a_dead_initializer() {
        let src = "void f(s32 arg0) {\n    s32 c;\n    s32 v;\n    do { c = arg0; } while (0);\n    if (g == 1) { h(arg0 + 8); }\n    v = 1;\n    k(v, c);\n}\n";
        let out = all(src);
        assert_eq!(
            out,
            vec!["void f(s32 arg0) {\n    s32 c;\n    s32 v;\n    v = 0;\n    do { c = arg0; } while (0);\n    if (g == 1) { h(arg0 + 8); }\n    v = 1;\n    k(v, c);\n}\n".to_string()]
        );
    }

    #[test]
    fn fences_an_open_copy_and_skips_locals_read_first() {
        let src = "void f(s32 arg0) {\n    s32 c;\n    s32 r;\n    c = arg0;\n    k(r, c);\n}\n";
        let out = all(src);
        assert_eq!(out, vec!["void f(s32 arg0) {\n    s32 c;\n    s32 r;\n    do { c = arg0; } while (0);\n    k(r, c);\n}\n".to_string()]);
    }

    #[test]
    fn ignores_copies_of_non_parameters() {
        assert!(all("void f(s32 arg0) {\n    s32 c;\n    c = g;\n    k(c);\n}\n").is_empty());
    }
}
