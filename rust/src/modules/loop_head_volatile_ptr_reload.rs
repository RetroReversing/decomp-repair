//! Rust-only repair: prevent GCC jump-threading past a loop-head pointer reload.
//!
//! When m2c emits `loop_N: var = *ptr; ... var = *ptr; if (var != NULL) goto loop_N;`,
//! GCC's jump optimizer threads the back-edge past the loop-head reload. Casting the
//! loop-head reload to `*(void * volatile *)ptr` preserves the target's `bnez` target.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_head_volatile_ptr_reload",
    families: &["loop_head_volatile_ptr_reload"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_head_volatile_ptr_reload";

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

    let pat = re(&format!(
        r"(loop_[0-9]+\s*:\s*)({IDENT})\s*=\s*\*({IDENT})\s*;"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let lbl = to_string(group(clean, &m, 1));
        let lhs = to_string(group(clean, &m, 2));
        let ptr = to_string(group(clean, &m, 3));
        let repl = format!("{lbl}{lhs} = *(void * volatile *){ptr};");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_head_volatile_ptr_reload.variants" => {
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
    fn adds_volatile_reload_at_loop_head() {
        let src = cs("void func(void **p) {\n    void *v = *p;\nloop_1:\n    v = *p;\n    if (v != NULL) goto loop_1;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("v = *(void * volatile *)p;")));
    }
}
