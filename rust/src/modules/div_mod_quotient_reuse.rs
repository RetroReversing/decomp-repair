//! Rust-only repair: rewrite paired `x % K` + `x /= K` inside a loop into
//! `q = x / K; ... (x - q * K) ...; x = q;` so the quotient stays in one register.
//!
//! Matches `func_8000D6D4` (`itoa` digit loop under `gcc-2.7.2-kmc -O2 -g`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "div_mod_quotient_reuse",
    families: &["div_mod_quotient_reuse"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "div_mod_quotient_reuse";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__dmq_q") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `lhs = (var % K) + rhs; var /= K;`
    let pat = re(&format!(
        r"([^\n;]+?)\s*=\s*\(\s*({IDENT})\s*%\s*(0x[0-9A-Fa-f]+|\d+)\s*\)([^\n;]*);\s*({IDENT})\s*/=\s*(0x[0-9A-Fa-f]+|\d+)\s*;"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let lhs = to_string(group(clean, &m, 1));
        let var1 = to_string(group(clean, &m, 2));
        let k1 = to_string(group(clean, &m, 3));
        let tail = to_string(group(clean, &m, 4));
        let var2 = to_string(group(clean, &m, 5));
        let k2 = to_string(group(clean, &m, 6));
        if var1 != var2 {
            continue;
        }
        let _ = k2;
        let repl = cs(&format!(
            "{{ s32 __dmq_q = {var1} / {k1}; {lhs} = ({var1} - __dmq_q * {k1}){tail}; {var1} = __dmq_q; }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "div_mod_quotient_reuse.variants" => {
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
    fn rewrites_mod_and_div_assign_to_shared_quotient() {
        let src = cs(
            "void func(s8 *p, s32 v) {\n    *p = (v % 10) + 0x30;\n    v /= 0xA;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("s32 __dmq_q = v / 10;")));
    }
}
