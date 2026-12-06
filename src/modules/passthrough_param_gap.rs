//! Rust-only repair: a parameter m2c skipped because the function only passes it on.
//!
//! m2c names parameters by the argument registers a function reads. A function that never reads `$a1` but hands it to
//! a callee unchanged is declared `f(s32 arg0, u16 *arg2)`, the call loses the argument, and the callee's prototype is
//! one short. The target's call sets `$a1` from the function's own `$a1`: `f(s32 arg0, s32 arg1, u16 *arg2)` and the
//! call `g(&D, arg1, arg0 + 1, arg0)`. Case: an N64 list-insert helper (IDO 7.1 -O2) matched from 15 in one step.
//!
//! The gap is the first `argK` missing below the highest named one. Children: `s32 argK` added to the signature and
//! inserted at position K of one call (or of every call) whose callee has a prototype taking as many arguments as the
//! call passes, with the prototype gaining an `s32` at K. The callee's other parameters keep their order.
use super::aero_text::{match_close, split_top, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "passthrough_param_gap",
    families: &["passthrough_param_gap"],
    needs: &["source", "name"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "passthrough_param_gap";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let fname = text(name, 0, name.len());
    let head = text(clean, 0, part.opening);
    let Some(at) = head.rfind(&format!("{fname}(")) else { return vec![] };
    let list_from = at + fname.len() + 1;
    let Some(list_to) = head.rfind(')') else { return vec![] };
    if list_to < list_from {
        return vec![];
    }
    let params = split_top(clean, list_from, list_to, ",");
    // argN of each parameter
    let named: Vec<(i64, usize)> = params
        .iter()
        .enumerate()
        .filter_map(|(i, &(a, b))| {
            let p = text(clean, a, b);
            let n = p.trim().rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_').next()?.to_string();
            n.strip_prefix("arg").and_then(|d| d.parse::<i64>().ok()).map(|k| (k, i))
        })
        .collect();
    let Some(&(top, _)) = named.iter().max() else { return vec![] };
    let Some(gap) = (0..top).find(|k| !named.iter().any(|n| n.0 == *k)) else { return vec![] };
    let k = gap as usize;
    let Some(&(_, after_index)) = named.iter().find(|n| n.0 > gap) else { return vec![] };
    let insert_at = trim_span(clean, params[after_index].0, params[after_index].1).0;
    let arg = format!("arg{gap}");
    // calls with a prototype of the same arity
    let mut sites = vec![];
    for m in finditer(&re(r"\b([A-Za-z_]\w*)\s*\("), clean, part.opening, part.end) {
        let callee = text(clean, m[2].unwrap(), m[3].unwrap());
        if callee == fname || matches!(callee.as_str(), "if" | "while" | "switch" | "for" | "return" | "M2C_FIELD") {
            continue;
        }
        let open = m[1].unwrap() - 1;
        let Some(close) = match_close(clean, open) else { continue };
        let args = split_top(clean, open + 1, close, ",");
        if args.is_empty()
            || args.len() < k
            || (args.len() == 1 && trim_span(clean, args[0].0, args[0].1).0 == trim_span(clean, args[0].0, args[0].1).1)
        {
            continue;
        }
        // its prototype before the function
        let proto = re(&format!(r"\b{callee}\s*\(([^()]*)\)\s*;"));
        let Some(pm) = finditer(&proto, clean, 0, at).first().cloned() else { continue };
        let tys = split_top(clean, pm[2].unwrap(), pm[3].unwrap(), ",");
        if tys.len() != args.len()
            || (tys.len() == 1 && text(clean, tys[0].0, tys[0].1).trim() == "void")
        {
            continue;
        }
        if k < args.len() {
            let arg_at = trim_span(clean, args[k].0, args[k].1).0;
            let ty_at = trim_span(clean, tys[k].0, tys[k].1).0;
            sites.push(vec![(arg_at, arg_at, cs(&format!("{arg}, "))), (ty_at, ty_at, cs("s32, "))]);
        } else if k == args.len() && k > 0 {
            let arg_end = trim_span(clean, args[k - 1].0, args[k - 1].1).1;
            let ty_end = trim_span(clean, tys[k - 1].0, tys[k - 1].1).1;
            sites.push(vec![(arg_end, arg_end, cs(&format!(", {arg}"))), (ty_end, ty_end, cs(", s32"))]);
        }
    }
    let sig = (insert_at, insert_at, cs(&format!("s32 {arg}, ")));
    let mut out = vec![];
    for one in &sites {
        let mut e = one.clone();
        e.push(sig.clone());
        out.push((cs(FAMILY), edit(source, &e)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "passthrough_param_gap.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipped_register_becomes_a_parameter() {
        let src = "M2C_UNK g(M2C_UNK *, s32, s32);\ns32 f(s32 arg0, u16 *arg2) {\n    g(&D, arg0 + 1, arg0);\n    return 0;\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t: String = res[0].1.iter().collect();
        assert!(t.contains("g(M2C_UNK *, s32, s32, s32);") && t.contains("s32 f(s32 arg0, s32 arg1, u16 *arg2)") && t.contains("g(&D, arg1, arg0 + 1, arg0);"), "{t}");
    }

    #[test]
    fn append_when_call_has_exactly_k_arguments() {
        let src = "void g(s32);\ns32 f(s32 arg0, u16 *arg2) {\n    g(arg0);\n    return 0;\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t: String = res[0].1.iter().collect();
        assert!(
            t.contains("void g(s32, s32);")
                && t.contains("s32 f(s32 arg0, s32 arg1, u16 *arg2)")
                && t.contains("g(arg0, arg1);"),
            "{t}"
        );
    }

    #[test]
    fn ignores_void_prototype_and_zero_arg_calls() {
        let src = "void h(void);\ns32 f(s32 arg0, u16 *arg2) {\n    h();\n    return 0;\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert!(res.is_empty());
    }
}
