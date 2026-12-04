//! Rust-only repair: sink a 0-arg void call `func();` past 1–3 consecutive constant global stores.
//!
//! When m2c emits `func_80014D54(); D_801C4694 = 1; D_800846CC = 1;` in the opposite order of the
//! original source, sinking the call past the following constant global stores restores the exact
//! `jal` position (exact 0-score match on A Bug's Life `func_80014758`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_call_sink_past_const_stores",
    families: &["void_call_sink_past_const_stores"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "void_call_sink_past_const_stores";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let call_re = re(&format!(r"([ \t]*)({IDENT})\s*\(\s*\)\s*;\n"));
    let store_re = re(&format!(r"([ \t]*{IDENT}\s*=\s*(?:0x[0-9A-Fa-f]+|-?[0-9]+)\s*;\n)"));

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for m in finditer(&call_re, clean, part.opening, part.end) {
        let call_start = m[0].unwrap();
        let call_end = m[1].unwrap();
        let call_text = to_string(&source[call_start..call_end]);

        let mut cursor = call_end;
        let mut stores = vec![];
        for _ in 0..3 {
            let matches = finditer(&store_re, clean, cursor, part.end);
            let Some(sm) = matches.first() else {
                break;
            };
            if sm[0].unwrap() != cursor {
                break;
            }
            let st_end = sm[1].unwrap();
            stores.push(to_string(group(clean, sm, 1)));
            cursor = st_end;
            let mut repl = stores.join("");
            repl.push_str(&call_text);
            push(edit(source, &[(call_start, cursor, cs(&repl))]));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_call_sink_past_const_stores.variants" => {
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
    fn sinks_void_call_past_const_stores() {
        let src = cs(
            "void func(void) {\n    foo();\n    D_1 = 1;\n    D_2 = 1;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("D_1 = 1;\n    D_2 = 1;\n    foo();")));
    }
}
