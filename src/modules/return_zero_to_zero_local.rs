//! Rust-only repair: rewrite `return 0;` to `return var;` when `var` is initialized to `0`.
//!
//! When a function initializes a return local `var_s0 = 0;` at entry and early-returns `return 0;`,
//! GCC emits `move $v0, $zero` instead of `move $v0, $s0`. Returning `var_s0` restores `move $v0, $s0`
//! (improves A Bug's Life `func_80019998` from score 35 to 20).
//!
//! Only a return the variable is known to hold zero at is rewritten: a local of the function, set to 0 by a statement
//! every path to the return passed, with nothing setting it since. A global a branch had set to 0 (and another to -1) once
//! took the place of a menu handler's `return 0;`: a better score for another program.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::rules::{declared_type_text, nearest_before, signature_span};
use super::{cs, escape, rx, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "return_zero_to_zero_local",
    families: &["return_zero_to_zero_local"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "return_zero_to_zero_local";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

/// Whether the local or parameter `name` holds 0 whenever the return at `at` runs.
fn is_zero_at(part: &View, name: &str, at: usize) -> bool {
    let n: String = escape(&cs(name)).iter().collect();
    let from = signature_span(part).map_or(part.opening, |s| s.0);
    if declared_type_text(slice(&part.clean, from, part.end), &cs(name)).is_none() {
        return false;
    }
    let body = slice(&part.clean, part.opening, part.end);
    // another writer the text does not show: its address, or a storage class that outlives the call
    let shared = format!(r"(?:[^&\w)\]\s]|\breturn)\s*&\s*\(?\s*{n}(?!\w)|\b(?:static|extern|volatile)\b[^;]*(?<!\w){n}(?!\w)");
    if rx(&[&cs(&shared)], 0).search(body, 0).is_some() {
        return false;
    }
    // a whole statement or an initializer, not the body of a braceless `if` or `else`
    let set = format!(r"[;{{}}](?!\s*(?:else|do|return|goto)\b)\s*(?:[^;{{}}():]*[\s*,=])?(?<!\w)(?P<v>{n})\s*=\s*0\s*;");
    let Some(hit) = nearest_before(&part.clean, part.opening, at, &rx(&[&cs(&set)], 0)) else { return false };
    // inside a loop that began after it, a later statement runs before the next pass
    let looped = re(r"\b(?:for|while|do)\b").search(slice(&part.clean, hit[1].unwrap(), at), 0).is_some();
    let write = format!(r"(?<![\w.>]){n}\s*(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{n}(?!\w)");
    !looped || rx(&[&cs(&write)], 0).search(slice(&part.clean, at, part.end), 0).is_none()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let init_re = re(&format!(r"\b({IDENT})\s*=\s*0\s*;"));
    let ret0_re = re(r"\breturn\s+0\s*;");

    let ret0s = finditer(&ret0_re, clean, part.opening, part.end);
    if ret0s.is_empty() {
        return vec![];
    }

    let mut zero_vars = vec![];
    let mut seen_vars = std::collections::HashSet::new();
    for m in finditer(&init_re, clean, part.opening, part.end) {
        let v = to_string(group(clean, &m, 1));
        if seen_vars.insert(v.clone()) {
            zero_vars.push(v);
        }
    }

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for v in zero_vars {
        let edits: Vec<_> = ret0s
            .iter()
            .filter(|rm| is_zero_at(&part, &v, rm[0].unwrap()))
            .map(|rm| (rm[0].unwrap(), rm[1].unwrap(), cs(&format!("return {v};"))))
            .collect();
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "return_zero_to_zero_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_return_zero_to_zero_local() {
        let src = cs(
            "s32 func(s32 a) {\n    s32 var_s0;\n    var_s0 = 0;\n    if (a) { return 0; }\n    return var_s0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("if (a) { return var_s0; }")));
    }

    #[test]
    fn a_return_is_rewritten_only_where_the_local_holds_zero() {
        let run = |body: &str| {
            let src = cs(&format!("extern s32 G;\ns32 func(s32 a, Obj *o) {{\n{body}}}\n"));
            variants(&src, &cs("func")).into_iter().map(|(_, t)| to_string(&t)).collect::<Vec<_>>()
        };
        // an initializer, and each return on its own evidence
        assert_eq!(run("    s32 v = 0;\n    if (a) return 0;\n    v = 5;\n    if (o) return 0;\n    return v;\n").len(), 1);
        assert!(run("    s32 v = 0;\n    if (a) return 0;\n    v = 5;\n    if (o) return 0;\n    return v;\n")[0].contains("return v;\n    v = 5;\n    if (o) return 0;"));
        assert_eq!(run("    s32 v;\n    v = 0;\n    while (g(v)) {\n        if (a) return 0;\n    }\n    return 1;\n").len(), 1);
        for body in [
            // a global, a member
            "    if (a) {\n        G = -1;\n    } else {\n        G = 0;\n    }\n    return 0;\n",
            "    G = 0;\n    return 0;\n",
            "    o->v = 0;\n    return 0;\n",
            // set in one arm, as a braceless body, or changed since
            "    s32 v = 1;\n    if (a) {\n        v = 0;\n    }\n    return 0;\n",
            "    s32 v = 1;\n    if (a) v = 0;\n    return 0;\n",
            "    s32 v = 1;\n    if (a) g(); else v = 0;\n    return 0;\n",
            "    s32 v = 0;\n    v++;\n    return 0;\n",
            // the next pass of a loop, a label, an address
            "    s32 v = 0;\n    while (g()) {\n        if (a) return 0;\n        v = 5;\n    }\n    return v;\n",
            "    s32 v;\n    if (a) goto out;\n    v = 0;\nout:\n    return 0;\n",
            "    s32 v = 0;\n    g(&v);\n    return 0;\n",
        ] {
            assert!(run(body).is_empty(), "{body}");
        }
    }
}
