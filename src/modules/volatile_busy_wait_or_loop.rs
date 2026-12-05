//! Rust-only repair: mark polled globals `volatile` and fold busy-wait loops into `do {} while (A || B)`.
//!
//! When a busy-wait loop polls two non-volatile globals (`for (;;) { if (A) continue; break; } if (B) goto loop;`),
//! GCC hoists the loads of `A` out of the inner loop, turning the back-edge into a self-loop instead of
//! jumping back to the reload. Marking the polled externs `volatile` and folding into `do { } while ((A) || (B));`
//! restores the exact reload-and-branch loop.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "volatile_busy_wait_or_loop",
    families: &["volatile_busy_wait_or_loop"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "volatile_busy_wait_or_loop";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Find `label: { for (;;) { if (A) { continue; } break; } } [optional stmt] if (B) { goto label; }`
    let wait_re = re(&format!(
        r"(?s)([ \t]*)({IDENT}):\s*\{{\s*for\s*\(\s*;\s*;\s*\)\s*\{{\s*if\s*\(([^\n]+)\)\s*\{{\s*continue\s*;\s*\}}\s*break\s*;\s*\}}\s*\}}(.*?)if\s*\(([^\n]+)\)\s*\{{\s*goto\s+\2\s*;\s*\}}"
    ));

    let ext_re = re(&format!(r"\bextern\s+(?!volatile\b)(s8|u8|s16|u16|s32|u32|int|unsigned int)\s+({IDENT})\s*;"));

    for m in finditer(&wait_re, clean, part.opening, part.end) {
        let indent = to_string(group(clean, &m, 1));
        let cond_a = to_string(group(clean, &m, 3)).trim().to_string();
        let middle = to_string(group(clean, &m, 4)).trim().to_string();
        let cond_b = to_string(group(clean, &m, 5)).trim().to_string();
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());

        // If `middle` only assigns a temp like `do { mode = D_800606D8; } while (0);`, inline it into `cond_b`
        // or keep it in the `do { ... }` body.
        let combined = format!("{indent}do {{\n{indent}}} while (({cond_a}) || ({cond_b}));");
        let with_middle = if middle.is_empty() {
            None
        } else {
            Some(format!("{indent}do {{\n{indent}    {middle}\n{indent}}} while (({cond_a}) || ({cond_b}));"))
        };

        // Mark externs referenced in cond_a / cond_b / middle as `volatile`.
        let mut vol_edits: Vec<(usize, usize, Vec<char>)> = vec![];
        for em in finditer(&ext_re, clean, 0, part.opening) {
            let sym = to_string(group(clean, &em, 2));
            if cond_a.contains(&sym) || cond_b.contains(&sym) || middle.contains(&sym) {
                let (ts, te) = (em[2].unwrap(), em[3].unwrap());
                let ty = to_string(group(clean, &em, 1));
                vol_edits.push((ts, te, cs(&format!("volatile {ty}"))));
            }
        }

        if let Some(wm) = with_middle {
            let mut edits = vol_edits.clone();
            edits.push((ms, me, cs(&wm)));
            push(edit(source, &edits));
        }
        if middle.is_empty() {
            let mut edits = vol_edits.clone();
            edits.push((ms, me, cs(&combined)));
            push(edit(source, &edits));
        } else if !vol_edits.is_empty() {
            // Also try just marking the polled globals `volatile` while keeping the loop structure.
            push(edit(source, &vol_edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_busy_wait_or_loop.variants" => {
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
    fn folds_busy_wait_and_marks_polled_externs_volatile() {
        let src = cs(
            "extern s32 D_800606B4;\n\
             extern s32 D_800606D8;\n\
             extern s32 D_800606E4;\n\
             s32 func(void) {\n\
                 s32 mode;\n\
             loop_1:\n\
                 {\n\
                     for (;;) {\n\
                         if (D_800606E4 < D_800606B4) {\n\
                             continue;\n\
                         }\n\
                         break;\n\
                     }\n\
                 }\n\
                 mode = D_800606D8;\n\
                 if (mode != -1) {\n\
                     goto loop_1;\n\
                 }\n\
                 return 0;\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("extern volatile s32 D_800606E4;") && s.contains("while ((D_800606E4 < D_800606B4) || (mode != -1));")
        }));
    }
}
