//! Rust-only repair: sink a constant local initialization down to the `if` that overrides it.
//!
//! When m2c hoists `var = CONST1;` above several independent stores before `if (cond) { var = CONST2; }`,
//! GCC 2.7.2 emits the `lui`/`ori` for `CONST1` too early. Sinking `var = CONST1;` to immediately
//! before the `if` (or folding into a ternary) restores the original constant-load schedule.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "const_init_sink_to_branch",
    families: &["const_init_sink_to_branch"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "const_init_sink_to_branch";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let init_re = re(&format!(r"([ \t]*)({IDENT})\s*=\s*(0x[0-9a-fA-F]+|-?[0-9]+)\s*;\n"));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for m in finditer(&init_re, clean, part.opening, part.end) {
        let indent = to_string(group(clean, &m, 1));
        let var = to_string(group(clean, &m, 2));
        let val1 = to_string(group(clean, &m, 3));
        let init_start = m[0].unwrap();
        let init_end = m[1].unwrap();

        let if_re = re(&format!(
            r"([ \t]*)if\s*\(([^;{{\}}]+)\)\s*\{{\s*{var}\s*=\s*(0x[0-9a-fA-F]+|-?[0-9]+)\s*;\s*\}}"
        ));
        let if_matches = finditer(&if_re, clean, init_end, part.end);
        let Some(im) = if_matches.first() else {
            continue;
        };
        let if_start = im[0].unwrap();
        let if_end = im[1].unwrap();
        // Only sink if there is actually code between init_end and if_start, and `var` isn't used in between
        let between = to_string(&clean[init_end..if_start]);
        if between.trim().is_empty() {
            continue;
        }
        let var_use = re(&format!(r"\b{var}\b"));
        if !finditer(&var_use, clean, init_end, if_start).is_empty() {
            continue;
        }
        let if_indent = to_string(group(clean, &im, 1));
        let cond = to_string(group(clean, &im, 2));
        let val2 = to_string(group(clean, &im, 3));

        // Variant 1: sink `var = val1;` right before `if`
        push(edit(
            source,
            &[
                (init_start, init_end, cs("")),
                (if_start, if_start, cs(&format!("{if_indent}{var} = {val1};\n"))),
            ],
        ));
        // Variant 2: fold into ternary `var = (cond) ? val2 : val1;`
        push(edit(
            source,
            &[
                (init_start, init_end, cs("")),
                (if_start, if_end, cs(&format!("{if_indent}{var} = ({cond}) ? {val2} : {val1};"))),
            ],
        ));
        let _ = indent;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "const_init_sink_to_branch.variants" => {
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
    fn sinks_const_init_to_if_and_ternary() {
        let src = cs(
            "void func(s32 *p, s32 flag) {\n    s32 v;\n    v = 0x2A6800;\n    *p = 1;\n    if (flag != 0) {\n        v = 0x281000;\n    }\n    p[1] = v;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("*p = 1;\n    v = 0x2A6800;\n    if (flag != 0)")));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("v = (flag != 0) ? 0x281000 : 0x2A6800;")));
    }
}
