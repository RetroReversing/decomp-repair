//! Rust-only repair: a parameter only ever read through a local initialised from it, `Obj *obj = objIn;`, written as
//! the parameter itself under the local's name.
//!
//! KMC GCC 2.7.2 (`-O2 -g`) gives the copy its own pseudo, and the entry block then moves the parameter's register
//! after the other parameters' saves: a 303-instruction N64 display-list builder's prologue had `move $t0,$a0` one
//! place late and its `$s1` save one place early until the copy went (90 -> 20). `param_copy_local_elim` and
//! `late_param_copy_drop` cover m2c's `local = argN;` statements; neither reads a declaration's initialiser, and the
//! first only knows parameters named `argN`. Families:
//! * `param_init_copy_drop`: the declaration removed and the parameter renamed to the local.
//!
//! Same program only when the local and the parameter have one type, the parameter is mentioned nowhere else in the
//! body, the declaration declares only that local, sits at the body's top level, and no other parameter already has
//! the local's name.
use super::integer_repair_support::{edit, view, IDENT};
use super::parameter_copy_drop_repairs::{norm, parameters, TYPE};
use super::pattern_repairs::{finditer, group, re_m, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_init_copy_drop",
    families: &["param_init_copy_drop"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 4;

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The offsets in `t[lo..hi]` where the whole word `w` occurs, members (`a.w`, `a->w`) left out.
fn words(t: &[char], lo: usize, hi: usize, w: &[char]) -> Vec<usize> {
    let mut out = vec![];
    let mut i = lo;
    while i + w.len() <= hi {
        if t[i..i + w.len()] == w[..] && (i == 0 || !is_word(t[i - 1])) && t.get(i + w.len()).is_none_or(|c| !is_word(*c)) {
            let mut b = i;
            while b > 0 && t[b - 1] == ' ' {
                b -= 1;
            }
            if !(b > 0 && (t[b - 1] == '.' || (b > 1 && t[b - 1] == '>' && t[b - 2] == '-'))) {
                out.push(i);
            }
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

/// The brace depth at `at`, counted from `lo` (the body's first character).
fn depth(t: &[char], lo: usize, at: usize) -> i64 {
    t[lo..at].iter().map(|&c| (c == '{') as i64 - (c == '}') as i64).sum()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let params = parameters(&part);
    if params.is_empty() {
        return vec![];
    }
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let decl = re_m(&format!(r"^[ \t]*(?:register\s+)?({TYPE})((?:\s*\*)*)\s*\b({IDENT})\s*=\s*({IDENT})\s*;[ \t]*\n"));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&decl, clean, lo, hi) {
        if out.len() >= LIMIT {
            break;
        }
        let (ds, de) = (m[0].unwrap(), m[1].unwrap());
        if depth(clean, lo, ds) != 0 {
            continue;
        }
        let local = group(clean, &m, 3).to_vec();
        let param = group(clean, &m, 4).to_vec();
        if local == param || params.iter().any(|(k, _)| *k == local) {
            continue;
        }
        let Some(ptype) = params.iter().find(|(k, _)| *k == param).map(|(_, v)| v.clone()) else { continue };
        let stars = group(clean, &m, 2);
        let mut kind = norm(group(clean, &m, 1));
        let st: Text = stars.iter().copied().filter(|c| !c.is_whitespace()).collect();
        if !st.is_empty() {
            kind.push(' ');
            kind.extend_from_slice(&st);
        }
        if kind != ptype {
            continue;
        }
        // the parameter is read only here (the initialiser itself is its one mention)
        if words(clean, lo, hi, &param).len() != 1 {
            continue;
        }
        // rename the parameter in the signature: its last mention before the body
        let head_params = words(clean, 0, part.opening, &param);
        let Some(&at) = head_params.last() else { continue };
        let edits: Vec<Edit> = vec![(at, at + param.len(), local.clone()), (ds, de, vec![])];
        let child = edit(source, &edits);
        if child != source {
            out.push((cs("param_init_copy_drop"), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_init_copy_drop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    // the display-list builder's entry (90 -> 20)
    const ENTRY: &str = "void f(Obj *objIn, Tri *tri, void **dl) {\n    Obj *obj = objIn;\n    u32 i;\n    if (obj->count < 0x21) {\n        obj->flags |= 2;\n    }\n    g(dl, tri);\n}\n";

    #[test]
    fn the_parameter_takes_the_locals_name() {
        let out = run(ENTRY);
        assert_eq!(out, vec!["void f(Obj *obj, Tri *tri, void **dl) {\n    u32 i;\n    if (obj->count < 0x21) {\n        obj->flags |= 2;\n    }\n    g(dl, tri);\n}\n".to_string()]);
    }

    #[test]
    fn a_parameter_read_again_is_left() {
        let src = ENTRY.replace("g(dl, tri);", "g(dl, objIn);");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn another_type_is_left() {
        let src = ENTRY.replace("Obj *obj = objIn;", "Tri *obj = objIn;");
        assert!(run(&src).is_empty());
    }

    #[test]
    fn a_copy_inside_a_block_is_left() {
        let src = "void f(s32 a) {\n    if (h()) {\n        s32 b = a;\n        g(b);\n    }\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn a_scalar_copy_is_renamed_too() {
        let src = "s32 f(s32 a, s32 c) {\n    s32 b = a;\n    b += c;\n    return b;\n}\n";
        assert_eq!(run(src), vec!["s32 f(s32 b, s32 c) {\n    b += c;\n    return b;\n}\n".to_string()]);
    }
}
