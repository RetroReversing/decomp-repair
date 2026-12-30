//! Rust-only repair: an indirect (vtable) call whose argument list m2c over- or mis-guessed.
//!
//! m2c writes `M2C_FIELD(t, M2C_UNK (**)(void *, void *), 0x4C)(M2C_FIELD(t, s16 *, 0x48) + obj, x)` for a call
//! through a table slot and counts every register that held a value as an argument. The target's `jalr` set only
//! `$a0` (this-adjust) or set `$a1` from a different parameter. Two shapes:
//!   - the last argument dropped, and the cast's parameter list one shorter (`(void *)` for `(void *, void *)`);
//!   - the last argument, a bare parameter, replaced by another parameter of the function (m2c's argument swap).
//! Cases: two N64 vtable-forwarding thunks (IDO 7.1 -O2): one dropped `arg0` as a second argument, the other read
//! `arg1` there; both matched (14 -> 0) with this and the scaffolding removed.
//!
//! The first argument (the adjusted `this`) is never touched. Only calls whose callee is an `M2C_FIELD` function
//! pointer cast are rewritten.
use super::aero_text::{match_close, split_top, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "indirect_call_argument_fit",
    families: &["indirect_call_argument_fit"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "indirect_call_argument_fit";

/// Parameter names of the function, from its signature.
fn parameters(clean: &[char], opening: usize, name: &[char]) -> Vec<String> {
    let head = text(clean, 0, opening);
    let Some(at) = head.rfind(&format!("{}(", text(name, 0, name.len()))) else { return vec![] };
    let list = &head[at + name.len() + 1..];
    let list = list.rsplit_once(')').map_or(list, |(l, _)| l);
    list.split(',')
        .filter_map(|p| {
            let n: String = p.trim().chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
            (!n.is_empty()).then_some(n)
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let params = parameters(clean, part.opening, name);
    let mut out = vec![];
    // `M2C_FIELD(table, RET (**)(PARAMS), off)(ARGS)`
    for m in finditer(&re(r"M2C_FIELD\s*\("), clean, part.opening, part.end) {
        let open = m[1].unwrap() - 1;
        let Some(close) = match_close(clean, open) else { continue };
        let parts = split_top(clean, open + 1, close, ",");
        if parts.len() != 3 {
            continue;
        }
        let ty = text(clean, parts[1].0, parts[1].1);
        let Some(star) = ty.find("(**)(") else { continue };
        let call_open = skip(clean, close + 1);
        if clean.get(call_open) != Some(&'(') {
            continue;
        }
        let Some(call_close) = match_close(clean, call_open) else { continue };
        let args = split_top(clean, call_open + 1, call_close, ",");
        if args.len() < 2 {
            continue;
        }
        let (la, lb) = trim_span(clean, args[args.len() - 1].0, args[args.len() - 1].1);
        let last = text(clean, la, lb);
        // the cast's parameter list: between `(**)(` and the `)` that ends the type
        let (ta, tb) = trim_span(clean, parts[1].0, parts[1].1);
        let plist_from = parts[1].0 + star + 5;
        if tb == 0 || clean[tb - 1] != ')' {
            continue;
        }
        let tys = split_top(clean, plist_from, tb - 1, ",");
        // dropping an argument that calls something would drop the call
        if tys.len() == args.len() && !calls(&last) {
            // drop the last argument and the last parameter type
            let prev_arg_end = args[args.len() - 2].1;
            let prev_ty_end = tys[tys.len() - 2].1;
            let edits = vec![(prev_arg_end, lb, vec![]), (prev_ty_end, tys[tys.len() - 1].1, vec![])];
            out.push((cs(FAMILY), edit(source, &edits)));
        }
        if params.contains(&last) {
            for other in params.iter().filter(|p| **p != last) {
                out.push((cs(FAMILY), edit(source, &[(la, lb, cs(other))])));
            }
        }
    }
    out
}

/// Whether the text holds a call: a name or a `)` before `(`, casts and `M2C_FIELD` aside.
fn calls(text: &str) -> bool {
    let t: Vec<char> = text.chars().collect();
    re(r"\b(?!(?:M2C_FIELD|sizeof)\b)[A-Za-z_]\w*\s*\(|\)\s*\(\s*\)").search(&t, 0).is_some()
        || re(r"^M2C_FIELD\s*\(.*\)\s*\(.*\)$").search(&t, 0).is_some()
}

fn skip(t: &[char], mut at: usize) -> usize {
    while at < t.len() && t[at].is_whitespace() {
        at += 1;
    }
    at
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indirect_call_argument_fit.variants" => {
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

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|v| v.1.iter().collect()).collect()
    }

    #[test]
    fn extra_argument_dropped_and_swapped() {
        let src = "void f(u8 *arg0, s32 arg1) {\n    void *t;\n    t = M2C_FIELD(arg0, M2C_UNK **, 0xB0);\n    M2C_FIELD(t, M2C_UNK (**)(void *, void *), 0x4C)(M2C_FIELD(t, s16 *, 0x48) + arg0, arg0);\n}\n";
        let v = all(src);
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].contains("M2C_UNK (**)(void *), 0x4C)(M2C_FIELD(t, s16 *, 0x48) + arg0);"), "{}", v[0]);
        assert!(v[1].contains("0x48) + arg0, arg1);"), "{}", v[1]);
    }
}
