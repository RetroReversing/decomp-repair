//! pointer_run_block_scope: one pointer local that m2c reuses for several short runs (`t = (s32 *)&A; t[1] = 0;
//! t[3] = 0; ... t = (s32 *)&B; t[3] = 0;`), written as a block per run with a pointer of its own
//! (`{ s32 *p = (s32 *)&A; p[1] = 0; p[3] = 0; }`).
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 1365 -> 910): the shared name is one pseudo set
//! twice and live across the calls between the runs, which took a saved register and moved the first run's `addiu`
//! after the load beside it; block pointers are block-local values, as the target's `$v0` shows.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_run_block_scope",
    families: &["pointer_run_block_scope"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_run_block_scope";

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

fn mentions(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    text.match_indices(word)
        .map(|(s, _)| s)
        .filter(|&s| {
            let e = s + word.len();
            (s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char))
        })
        .collect()
}

fn rename(line: &str, from: &str, to: &str) -> String {
    let mut out = line.to_string();
    for p in mentions(line, from).into_iter().rev() {
        out.replace_range(p..p + from.len(), to);
    }
    out
}

/// `P = (T *)&G;` (or `(T *)G`): (P, T).
fn pointer_set(t: &str) -> Option<(String, String)> {
    let (p, rhs) = t.strip_suffix(';')?.split_once(" = ")?;
    let inner = rhs.trim().strip_prefix('(')?;
    let (ty, rest) = inner.split_once(')')?;
    let ty = ty.trim();
    let g = rest.trim().trim_start_matches('&');
    (is_ident(p) && ty.ends_with('*') && is_ident(g)).then(|| (p.to_string(), ty.to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    // runs per pointer: (pointer, type, first line, last line)
    let mut runs: Vec<(String, String, usize, usize)> = vec![];
    let mut n = 0;
    while n < lines.len() {
        let Some((p, ty)) = pointer_set(lines[n].trim()) else {
            n += 1;
            continue;
        };
        let ind = lines[n].len() - lines[n].trim_start().len();
        let mut k = n + 1;
        while k < lines.len() {
            let l = lines[k];
            let t = l.trim();
            if l.len() - l.trim_start().len() != ind || mentions(t, &p).is_empty() || t.starts_with(&format!("{p} =")) || !t.ends_with(';') {
                break;
            }
            k += 1;
        }
        if k > n + 1 {
            runs.push((p, ty, n, k - 1));
        }
        n = k.max(n + 1);
    }
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut done: Vec<String> = vec![];
    for (p, _, _, _) in runs.clone() {
        if done.contains(&p) {
            continue;
        }
        done.push(p.clone());
        let mine: Vec<&(String, String, usize, usize)> = runs.iter().filter(|r| r.0 == p).collect();
        // every mention of the pointer is in its runs (or its declaration)
        let inside: usize = mine.iter().map(|r| (r.2..=r.3).map(|k| mentions(lines[k], &p).len()).sum::<usize>()).sum();
        if mentions(&text, &p).len() != inside + 1 {
            continue;
        }
        let local = ["p", "ptr", "rp"].into_iter().find(|n| mentions(&text, n).is_empty()).unwrap_or("run_p");
        let mut child: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        for (_, ty, a, b) in &mine {
            let ind: String = lines[*a].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let (_, rhs) = lines[*a].trim().split_once(" = ").unwrap();
            child[*a] = format!("{ind}{{\n{ind}    {ty}{local} = {rhs}\n");
            for k in *a + 1..=*b {
                child[k] = format!("    {}", rename(lines[k], &p, local));
            }
            child[*b] = format!("{}{ind}}}\n", child[*b]);
        }
        let whole = format!("{pre}{}{post}", child.concat());
        if whole != src {
            out.push((cs(FAMILY), cs(&whole)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_run_block_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const SRC: &str = "void f(void) {\n    s32 *t;\n    t = (s32 *)&A;\n    t[0x2C1] = 0;\n    t[0x2CF] = 0;\n    g();\n    t = (s32 *)&B;\n    t[3] = 0;\n    t[7] = 0;\n}\n";

    #[test]
    fn each_run_gets_a_block_pointer() {
        let k = kids(SRC);
        assert_eq!(k.len(), 1);
        assert_eq!(k[0], "void f(void) {\n    s32 *t;\n    {\n        s32 *p = (s32 *)&A;\n        p[0x2C1] = 0;\n        p[0x2CF] = 0;\n    }\n    g();\n    {\n        s32 *p = (s32 *)&B;\n        p[3] = 0;\n        p[7] = 0;\n    }\n}\n");
    }

    #[test]
    fn a_pointer_read_outside_its_runs_is_left_alone() {
        assert!(kids(&SRC.replace("    g();\n", "    g();\n    h(t);\n")).is_empty());
    }
}
