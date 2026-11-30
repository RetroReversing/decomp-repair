//! Rust-only repair: unwrap `do { ... } while (0);` around cursor advance + load
//! and hoist `s32 __cursor_val = *p;` before advancing `*arg = p + 1`.
//!
//! Earlier repairs sometimes wrap `*arg1 = p + 1; ...` in `do { ... } while (0);`,
//! hiding it from `cursor_load_before_advance`. This repair unwraps those blocks and
//! ensures the dereference `*p` happens before `*arg1` is updated.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_unwrap_load_before_advance",
    families: &["cursor_unwrap_load_before_advance"],
    needs: &["source", "name"],
    order: 87,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cursor_unwrap_load_before_advance";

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

    // Unwrap `do { *arg = ...; ... } while (0);` and hoist `s32 __cursor_val = *p;`
    let do_wrap_re = re(&format!(
        r"do\s*\{{\s*(\*{IDENT}\s*=\s*(?:\(s8\s*\*\)\s*)?({IDENT})\s*\+\s*(?:1|4)\s*;[^}}]*)\}}\s*while\s*\(\s*0\s*\)\s*;"
    ));
    let ptr_load_re = re(&format!(r"\b({IDENT})\s*=\s*\*({IDENT})\s*;"));

    for dm in finditer(&do_wrap_re, clean, part.opening, part.end) {
        let inner = to_string(group(clean, &dm, 1));
        let ptr_var = to_string(group(clean, &dm, 2));
        let unwrapped = edit(source, &[(dm[0].unwrap(), dm[1].unwrap(), cs(&inner))]);
        push(unwrapped.clone());

        // If `ptr_var = *arg;` appears earlier and `*ptr_var` is read, hoist `__cursor_val = *ptr_var;`
        let body_str = to_string(&unwrapped);
        let deref = format!("*{ptr_var}");
        if body_str.contains(&deref) && !body_str.contains("__cursor_val") {
            for lm in finditer(&ptr_load_re, clean, part.opening, dm[0].unwrap()) {
                if to_string(group(clean, &lm, 1)) == ptr_var {
                    let hoisted = format!(
                        "{} = *{}; {{ s32 __cursor_val = *{ptr_var};",
                        ptr_var,
                        to_string(group(clean, &lm, 2))
                    );
                    let rest_start = lm[1].unwrap();
                    let rest = to_string(&source[rest_start..part.end]);
                    let rest_clean = rest
                        .replace(&to_string(&source[dm[0].unwrap()..dm[1].unwrap()]), &inner)
                        .replace(&deref, "__cursor_val");
                    let mut cand = String::new();
                    cand.push_str(&to_string(&source[..lm[0].unwrap()]));
                    cand.push_str(&hoisted);
                    cand.push_str(&rest_clean);
                    cand.push_str(" }");
                    cand.push_str(&to_string(&source[part.end..]));
                    push(cs(&cand));
                    break;
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_unwrap_load_before_advance.variants" => {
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
    fn unwraps_do_while_and_hoists_cursor_val() {
        let src = cs(
            "s32 func(void *arg0, s32 **arg1) {\n    s32 *temp_v0;\n    u16 key;\n    temp_v0 = *arg1;\n    key = *(u16 *)arg0 & ~*temp_v0;\n    do { *arg1 = temp_v0 + 1; *(u16 *)arg0 = key; } while (0);\n    return 0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("__cursor_val = *temp_v0;")));
    }
}
