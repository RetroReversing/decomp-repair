//! Rust-only repair: rewrite mutated N64 Gfx packet writes (`*arg0 += 8; ...`)
//! into a clean post-increment packet write `u32 *__pkt = (u32 *)(*arg0); *arg0 = (s8 *)*arg0 + 8; __pkt[0] = w0; __pkt[1] = w1;`.
//!
//! Matches `func_8002F734` where earlier repairs wrapped `*arg0 += 8` and `0xE200001C` in `do { ... } while (0);`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "gfx_packet_postinc_cursor",
    families: &["gfx_packet_postinc_cursor"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "gfx_packet_postinc_cursor";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if !body.contains("+= 8;") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `*arg += 8;` followed by two 32-bit writes to `(*arg) + 0` and `(*arg) + 4`
    let pkt_re = re(&format!(
        r"\*({IDENT})\s*\+=\s*8\s*;\s*\(\*\(s32\s*\*\)\(\(s8\s*\*\)\(\*\1\)\s*\+\s*0\)\)\s*=\s*([^;\n]+);\s*(?:\}}\s*while\s*\(\s*0\s*\)\s*;\s*)*\(\*\(s32\s*\*\)\(\(s8\s*\*\)\(\*\1\)\s*\+\s*4\)\)\s*=\s*([^;\n]+);"
    ));
    for m in finditer(&pkt_re, clean, part.opening, part.end) {
        let arg = to_string(group(clean, &m, 1));
        let w0 = to_string(group(clean, &m, 2)).trim().to_string();
        let w1 = to_string(group(clean, &m, 3)).trim().to_string();
        let repl = cs(&format!(
            "{{ u32 *__pkt = (u32 *)(*{arg}); *{arg} = (s8 *)(*{arg}) + 8; __pkt[0] = {w0}; __pkt[1] = {w1}; }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gfx_packet_postinc_cursor.variants" => {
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
    fn rewrites_gfx_packet_cursor_write() {
        let src = cs(
            "void func(void **arg0, s32 w1) {\n    *arg0 += 8;\n    (*(s32 *)((s8 *)(*arg0) + 0)) = 0xE200001C;\n    (*(s32 *)((s8 *)(*arg0) + 4)) = w1;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("__pkt[0] = 0xE200001C;")));
    }
}
