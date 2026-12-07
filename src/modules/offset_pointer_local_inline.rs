//! A local set once to a parameter plus a constant (`p = arg0 + 0x70;`), and the locals that only copy it, written as
//! that sum at each use, the locals and their assignments dropped.
//!
//! Why (IDO 7.1 -O2, measured): IDO keeps the sum it computes once (common subexpressions across calls) in a stack
//! slot of its own, the one the target spills it to; a declared local for it costs a slot more (every declared local
//! gets one), so a float local elsewhere in the function pushes the frame 8 bytes past the target's. With the sum
//! written at each use the compiler still computes it once and spills it once, and the frame is the target's.
//!
//! Case: a 27-instruction N64 setter (IDO 7.1 `-O2 -mips2 -G 0`): m2c's `temp_a0 = arg0 + 0x70; sp18 = temp_a0;`
//! passed to three calls, and a float result kept in a local for two stores. Frame 0x28 against the target's 0x20,
//! score 5; `(arg0 + 0x70)` at the three uses: 5 -> 0.
use super::csource::{blank, find};
use super::float_mul_global_array_factor::{occurrences, skip_ws, skip_ws_back};
use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "offset_pointer_local_inline",
    families: &["offset_pointer_local_inline"],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "offset_pointer_local_inline";

/// The type a local named `name` is declared with in `t[from..to]` (`s32 x;`, `u8 *x;`), and the declaration's span
/// including its line end, when it is declared alone.
fn declaration(src: &[char], masked: &[char], name: &str, from: usize, to: usize) -> Option<(String, usize, usize)> {
    let rx = re_m(&format!(r"^[ \t]*([A-Za-z_][A-Za-z0-9_]*(?:[ \t]*\*)*)[ \t]*\b{name}[ \t]*;[ \t]*\n"));
    let m = finditer(&rx, masked, from, to).into_iter().next()?;
    let ty: String = group(src, &m, 1).iter().collect::<String>().trim().to_string();
    if matches!(ty.as_str(), "return" | "goto" | "else") {
        return None;
    }
    Some((ty, m[0].unwrap(), m[1].unwrap()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let masked = blank(source);
    let Some(body) = (fs..fe).find(|&k| masked[k] == '{') else {
        return vec![];
    };
    let params: String = masked[fs..body].iter().collect();
    // `x = base + K;` with `base` a parameter, on its own line.
    let sum_rx = re_m(r"^[ \t]*([A-Za-z_][A-Za-z0-9_]*)[ \t]*=[ \t]*((?:\([A-Za-z_][A-Za-z0-9_ \t\*]*\)[ \t]*)?([A-Za-z_][A-Za-z0-9_]*)[ \t]*\+[ \t]*(?:0x[0-9A-Fa-f]+|[0-9]+))[ \t]*;[ \t]*\n");
    let copy_rx = re_m(r"^[ \t]*([A-Za-z_][A-Za-z0-9_]*)[ \t]*=[ \t]*([A-Za-z_][A-Za-z0-9_]*)[ \t]*;[ \t]*\n");
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for m in finditer(&sum_rx, &masked, body, fe) {
        let local: String = group(source, &m, 1).iter().collect();
        let sum: String = group(source, &m, 2).iter().collect();
        let base: String = group(source, &m, 3).iter().collect();
        let base_chars: Vec<char> = base.chars().collect();
        // The base must be a parameter nobody reassigns.
        if occurrences(&params.chars().collect::<Vec<_>>(), &base_chars, 0, params.len()).is_empty() {
            continue;
        }
        let assigned = |sym: &[char], skip: usize| {
            occurrences(&masked, sym, body, fe).into_iter().any(|u| {
                if u == skip {
                    return false;
                }
                let a = skip_ws(&masked, u + sym.len());
                let b = skip_ws_back(&masked, u);
                let op = a < masked.len() && masked[a] == '=' && masked.get(a + 1) != Some(&'=');
                let compound = a + 1 < masked.len() && matches!(masked[a], '+' | '-' | '*' | '/' | '|' | '&' | '^' | '<' | '>') && masked[a + 1] == '='
                    || a + 1 < masked.len() && (masked[a] == '+' && masked[a + 1] == '+' || masked[a] == '-' && masked[a + 1] == '-')
                    || b >= 2 && (masked[b - 1] == '+' && masked[b - 2] == '+' || masked[b - 1] == '-' && masked[b - 2] == '-');
                let addr = b > 0 && masked[b - 1] == '&' && !(b > 1 && masked[b - 2] == '&');
                op || compound || addr
            })
        };
        if assigned(&base_chars, usize::MAX) {
            continue;
        }
        // The local and its copies: (name, type, declaration span, assignment span).
        let first = m[2].unwrap();
        let mut chain: Vec<(String, String, (usize, usize), (usize, usize))> = Vec::new();
        let Some((ty, ds, de)) = declaration(source, &masked, &local, body, first) else {
            continue;
        };
        chain.push((local.clone(), ty, (ds, de), (m[0].unwrap(), m[1].unwrap())));
        for c in finditer(&copy_rx, &masked, m[1].unwrap(), fe) {
            let to: String = group(source, &c, 1).iter().collect();
            let from: String = group(source, &c, 2).iter().collect();
            if !chain.iter().any(|(n, ..)| *n == from) || chain.iter().any(|(n, ..)| *n == to) {
                continue;
            }
            let Some((ty, ds, de)) = declaration(source, &masked, &to, body, first) else {
                continue;
            };
            chain.push((to, ty, (ds, de), (c[0].unwrap(), c[1].unwrap())));
        }
        // Each local is assigned only where the chain assigns it, and never has its address taken.
        let mut ok = true;
        let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
        for (n, ty, (ds, de), (as_, ae)) in &chain {
            let sym: Vec<char> = n.chars().collect();
            let lhs = occurrences(&masked, &sym, as_.to_owned(), *ae).into_iter().next().unwrap_or(usize::MAX);
            if assigned(&sym, lhs) {
                ok = false;
                break;
            }
            edits.push((*ds, *de, vec![]));
            edits.push((*as_, *ae, vec![]));
            let rep: Vec<char> = format!("(({ty})({sum}))").chars().collect();
            for u in occurrences(&masked, &sym, body, fe) {
                if (u >= *ds && u < *de) || chain.iter().any(|(_, _, _, (s, e))| u >= *s && u < *e) {
                    continue;
                }
                edits.push((u, u + sym.len(), rep.clone()));
            }
        }
        if !ok {
            continue;
        }
        edits.sort_by_key(|e| e.0);
        if edits.windows(2).any(|w| w[0].1 > w[1].0) {
            continue;
        }
        let mut next = source.to_vec();
        for (s, e, rep) in edits.into_iter().rev() {
            next.splice(s..e, rep);
        }
        if next != source && !out.iter().any(|(_, t)| *t == next) {
            out.push((cs(FAMILY), next));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "offset_pointer_local_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void g(s32);\nvoid h(void *, s32, s32);\nf32 k(void *);\n\
void f(u8 *arg0) {\n    s32 sp18;\n    f32 temp_fv0;\n    s32 temp_a0;\n\n    temp_a0 = arg0 + 0x70;\n    sp18 = temp_a0;\n    \
g(temp_a0);\n    h(*(void **)(arg0 + 0x14), sp18, 0);\n    temp_fv0 = k((void *) temp_a0);\n    *(f32 *)(arg0 + 8) = temp_fv0;\n}\n";

    #[test]
    fn the_sum_and_its_copy_written_at_each_use() {
        let out = texts(SRC);
        assert_eq!(out.len(), 1, "{out:?}");
        let t = &out[0];
        assert!(!t.contains("temp_a0") && !t.contains("sp18"), "{t}");
        assert!(t.contains("    f32 temp_fv0;\n\n    g(((s32)(arg0 + 0x70)));"), "{t}");
        assert!(t.contains("h(*(void **)(arg0 + 0x14), ((s32)(arg0 + 0x70)), 0);"), "{t}");
        assert!(t.contains("temp_fv0 = k((void *) ((s32)(arg0 + 0x70)));"), "{t}");
    }

    #[test]
    fn leaves_a_reassigned_local_or_base_alone() {
        let src = SRC.replace("    sp18 = temp_a0;\n", "    sp18 = temp_a0;\n    temp_a0 += 4;\n");
        assert!(texts(&src).is_empty(), "{:?}", texts(&src));
        let src = SRC.replace("    sp18 = temp_a0;\n", "    sp18 = temp_a0;\n    arg0 = 0;\n");
        assert!(texts(&src).is_empty(), "{:?}", texts(&src));
    }
}
