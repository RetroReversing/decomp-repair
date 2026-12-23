//! Rust-only repair: a scalar local that carries a value into one array element, `v = e; ... v ...; A[K] = v;` with
//! nothing reading `v` after the store and nothing touching `A[K]` (nor `A` but at other constant elements) while `v`
//! carries it, written with the element in its place everywhere (`A[K] = e; ... A[K] ...;`), the local and the closing
//! store gone. Only for an array of the function's own, with no call while the element holds the value early.
//!
//! m2c names the register a value lives in while the target computes it in the element's own frame slot. IDO 7.1 NCC
//! gives the local a home of its own (`swc1 $f18, 0x114($sp)` where the target stores to the element at `0x40`),
//! moving the frame. Case: an N64 flight game's part-tilt smoother (IDO 7.1 NCC -O2 -mips2, 153 instructions), a tilt
//! read from a matrix, clamped by a branch and stored into a 3-float position: with `float_literal_local_inline` and
//! `commuted_factor_sites`, 11 -> 0 (alone 11 -> 8). `relay_copy_fold` folds only `v = e; w = v;` with nothing between.
//!
//! Rule capability considered: a rule site could match the closing store, but every mention of `v` before it (any
//! number, in nested blocks) must become `A[K]`, and the stretch they span must be shown free of `A`: a rule has no
//! way to rename all uses of a local nor to check a span it does not match whole.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "array_element_relay_fold",
    families: &["array_element_relay_fold"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "array_element_relay_fold";

fn s(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    let body = &clean[from..to];
    // The closing store, a whole statement: `A[K] = v;`.
    let closing = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*\[[ \t]*(\d+|0[xX][0-9A-Fa-f]+)[ \t]*\][ \t]*=[ \t]*({IDENT})[ \t]*;[ \t]*\r?\n"));
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for c in closing.find_all(body) {
        let (array, index, local) = (s(group(body, &c, 1)), s(group(body, &c, 2)), s(group(body, &c, 3)));
        if array == local {
            continue;
        }
        let (ca, cb) = span(&c, 0);
        let decl = re_m(&format!(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+{local}[ \t]*;[ \t]*\r?\n"));
        let decls = decl.find_all(body);
        if decls.len() != 1 {
            continue;
        }
        let (da, db) = span(&decls[0], 0);
        let mention = re(&format!(r"(?<![\w.>]){local}\b"));
        let uses: Vec<(usize, usize)> = mention
            .find_all(body)
            .iter()
            .map(|h| span(h, 0))
            .filter(|&(a, _)| !(da..db).contains(&a) && !(ca..cb).contains(&a))
            .collect();
        // Every use comes before the closing store, the first is a whole-statement assignment, none takes its address.
        let Some(&(first, _)) = uses.first() else { continue };
        if uses.iter().any(|&(a, _)| a > ca) {
            continue;
        }
        let line_start = body[..first].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
        if body[line_start..first].iter().any(|ch| !ch.is_whitespace())
            || re(r"^\s*=(?!=)").search(&body[uses[0].1..], 0).is_none()
        {
            continue;
        }
        if uses.iter().any(|&(a, _)| body[..a].iter().rev().find(|ch| !ch.is_whitespace()) == Some(&'&')) {
            continue;
        }
        // Between the first assignment and the closing store the array is read only at other constant elements
        // (`p[0] = m[14];` beside `p[1]`), and the store is in the same block as the first assignment (no brace closes
        // in between at a lower depth).
        let value = |t: &str| {
            let t = t.trim();
            match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                Some(h) => i64::from_str_radix(h, 16).ok(),
                None => t.parse::<i64>().ok(),
            }
        };
        let k = value(&index);
        let named = re(&format!(r"\b{array}\b(\s*\[\s*(\d+|0[xX][0-9A-Fa-f]+)\s*\])?"));
        if named.find_all(&body[first..ca]).iter().any(|h| {
            h[2].is_none() || value(&s(group(&body[first..ca], h, 2))) == k
        }) {
            continue;
        }
        // The array is the function's own (a call could not see it), and no call runs while the element holds the
        // value early.
        if re_m(&format!(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+{array}[ \t]*\[")).search(body, 0).is_none()
            || re(r"\b(?!(?:if|while|for|switch|sizeof|return)\b)[A-Za-z_]\w*\s*\(").search(&body[first..ca], 0).is_some()
        {
            continue;
        }
        let mut depth = 0i64;
        let mut lowest = 0i64;
        for &ch in &body[first..ca] {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    lowest = lowest.min(depth);
                }
                _ => {}
            }
        }
        if depth != 0 || lowest < 0 {
            continue;
        }
        let element = format!("{array}[{index}]");
        let mut edits: Vec<Edit> = vec![(from + da, from + db, vec![]), (from + ca, from + cb, vec![])];
        edits.extend(uses.iter().map(|&(a, b)| (from + a, from + b, cs(&element))));
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "array_element_relay_fold.variants" => {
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
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const SRC: &str = "void f(f32 *m, f32 lim) {\n    f32 vx;\n    f32 p[3];\n\n    vx = m[13];\n    p[0] = m[14];\n    if (lim < vx) {\n        vx = -vx * 0.5f;\n    }\n    p[1] = vx;\n    g(p);\n}\n";

    #[test]
    fn the_element_carries_the_value_in_place_of_the_local() {
        assert_eq!(
            run(SRC),
            vec!["void f(f32 *m, f32 lim) {\n    f32 p[3];\n\n    p[1] = m[13];\n    p[0] = m[14];\n    if (lim < p[1]) {\n        p[1] = -p[1] * 0.5f;\n    }\n    g(p);\n}\n".to_string()]
        );
    }

    #[test]
    fn keeps_the_local_when_the_array_is_used_meanwhile_or_the_local_after() {
        assert!(run(&SRC.replace("    p[0] = m[14];\n", "    g(p);\n")).is_empty());
        assert!(run(&SRC.replace("    p[0] = m[14];\n", "    p[1] = m[14];\n")).is_empty());
        assert!(run(&SRC.replace("    g(p);\n}", "    g(p);\n    m[0] = vx;\n}")).is_empty());
        assert!(run(&SRC.replace("        vx = -vx * 0.5f;\n", "        h(&vx);\n")).is_empty());
        assert!(run(&SRC.replace("        vx = -vx * 0.5f;\n", "        vx = h(vx);\n")).is_empty());
    }
}
