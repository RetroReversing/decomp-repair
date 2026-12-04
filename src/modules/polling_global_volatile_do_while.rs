//! Rust-only repair: add `volatile` to a read-only global polled in a `goto` back-edge loop.
//!
//! When m2c emits `extern s32 D_800606D4;` and a `goto` loop checks `if (D_800606D4 >= 0) { goto loop_1; }`
//! without ever writing `D_800606D4` inside the function, GCC hoists the load out of the loop.
//! Marking the extern `volatile` forces the reload on every iteration.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "polling_global_volatile_do_while",
    families: &["polling_global_volatile_do_while"],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "polling_global_volatile_do_while";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if !body.contains("goto ") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let ext_re = re(&format!(
        r"\bextern\s+(s8|u8|s16|u16|s32|u32|int|short|char)\s+({IDENT})\s*;"
    ));
    let poll_re = re(&format!(
        r"\bif\s*\(\s*({IDENT})\s*(?:>=|<=|==|!=|<|>)\s*[^)]+\)\s*\{{\s*goto\s+{IDENT}\s*;\s*\}}"
    ));

    let mut polled = std::collections::HashSet::new();
    for pm in finditer(&poll_re, clean, part.opening, part.end) {
        polled.insert(to_string(group(clean, &pm, 1)));
    }
    if polled.is_empty() {
        return vec![];
    }

    for em in finditer(&ext_re, clean, 0, part.opening) {
        let ty = to_string(group(clean, &em, 1));
        let sym = to_string(group(clean, &em, 2));
        if !polled.contains(&sym) {
            continue;
        }
        // Skip if the function writes to `sym =`
        let write_re = re(&format!(r"\b{sym}\s*(?:=|\+=|-=|\|=|&=)[^=]"));
        if !finditer(&write_re, clean, part.opening, part.end).is_empty() {
            continue;
        }
        let repl = cs(&format!("extern volatile {ty} {sym};"));
        push(edit(source, &[(em[0].unwrap(), em[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "polling_global_volatile_do_while.variants" => {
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
    fn marks_polled_goto_global_volatile() {
        let src = cs(
            "extern s32 D_800606D4;\ns32 func(void) {\nloop_1:\n    if (D_800606D4 >= 0) {\n        goto loop_1;\n    }\n    return 0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("extern volatile s32 D_800606D4;")));
    }
}
