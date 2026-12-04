//! Rust-only repair: two locals of one type, zeroed side by side at the top of the function, with their roles
//! exchanged: each takes the other's declaration and the other's place in the initialisations.
//!
//! ```text
//! s32 a;                     s32 b;
//! ...                        ...
//! s32 b;               ->    s32 a;
//! a = 0;                     b = 0;
//! b = 0;                     a = 0;
//! ```
//!
//! The program is the same, but GCC numbers a function's pseudo registers in declaration order and the global
//! allocator breaks ties between equally weighted pseudos by that number, so which of two look-alike flags (two pad
//! direction latches, say) gets `$fp` and which `$s7` follows the order the source declared them in. In a
//! 5,800-instruction N64 menu handler (SN GCC 2.8.1) exchanging two such flags took the judge from 3140 to 3120: both
//! the latches' `addiu $fp/$s7, $zero, 1` and the later `beql $s7/$fp` tests lined up with the game's.
//!
//! The two initialisations are consecutive top-level statements `a = K;` and `b = K;` with the same literal, and both
//! names are declared at the top of the function as `TYPE name;` with the same type text. Each such pair gives one
//! child.
use super::arm_flow_kit::{matching, units};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "init_pair_role_swap",
    families: &["init_pair_role_swap"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "init_pair_role_swap";
const LIMIT: usize = 16;

fn ident(s: &str) -> bool {
    let mut it = s.chars();
    matches!(it.next(), Some(c) if c.is_alphabetic() || c == '_') && it.all(|c| c.is_alphanumeric() || c == '_')
}

/// `TYPE name;` with plain type words: (type, name, offset of the name in the unit).
fn plain_decl(text: &str) -> Option<(String, String)> {
    let t = text.trim().strip_suffix(';')?.trim();
    if t.contains(|c: char| "=*[](),".contains(c)) {
        return None;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.len() < 2 || !words.iter().all(|w| ident(w)) {
        return None;
    }
    if words.iter().any(|w| matches!(*w, "return" | "goto" | "case" | "extern" | "static" | "else" | "do")) {
        return None;
    }
    let name = words[words.len() - 1].to_string();
    Some((words[..words.len() - 1].join(" "), name))
}

/// `name = LITERAL;`: (name, literal).
fn literal_init(text: &str) -> Option<(String, String)> {
    let t = text.trim().strip_suffix(';')?;
    let (l, r) = t.split_once('=')?;
    let (l, r) = (l.trim(), r.trim());
    if r.starts_with('=') || !ident(l) || r.is_empty() || !r.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    if !r.trim_start_matches('-').starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    Some((l.to_string(), r.to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(body_end) = matching(clean, part.opening) else { return vec![] };
    let Some(top) = units(clean, part.opening + 1, body_end) else { return vec![] };
    let texts: Vec<String> = top.iter().map(|&(a, b)| clean[a..b].iter().collect()).collect();
    let decls: Vec<Option<(String, String)>> = texts.iter().map(|t| plain_decl(t)).collect();
    let find_decl = |n: &str| -> Option<usize> {
        let hits: Vec<usize> = decls.iter().enumerate().filter(|(_, d)| d.as_ref().map(|d| d.1 == n).unwrap_or(false)).map(|(i, _)| i).collect();
        if hits.len() == 1 { Some(hits[0]) } else { None }
    };
    let mut out = vec![];
    for i in 0..top.len().saturating_sub(1) {
        let (Some((x, kx)), Some((y, ky))) = (literal_init(&texts[i]), literal_init(&texts[i + 1])) else { continue };
        if x == y || kx != ky {
            continue;
        }
        let (Some(dx), Some(dy)) = (find_decl(&x), find_decl(&y)) else { continue };
        let (tx, ty) = (&decls[dx].as_ref().unwrap().0, &decls[dy].as_ref().unwrap().0);
        if tx != ty || dx > i || dy > i {
            continue;
        }
        let src = |k: usize| -> String { source[top[k].0..top[k].1].iter().collect() };
        let edits: Vec<Edit> = vec![
            (top[dx].0, top[dx].1, cs(&src(dy))),
            (top[dy].0, top[dy].1, cs(&src(dx))),
            (top[i].0, top[i].1, cs(&src(i + 1))),
            (top[i + 1].0, top[i + 1].1, cs(&src(i))),
        ];
        let child = edit(source, &edits);
        if child != source {
            out.push((cs(FAMILY), child));
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "init_pair_role_swap.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_two_locals_exchange_roles() {
        let out = texts("void f(void) {\n    s32 up;\n    u8 *p;\n    s32 down;\n    up = 0;\n    down = 0;\n    if (g) up = 1;\n    if (h) down = 1;\n    use(up, down);\n}\n");
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "void f(void) {\n    s32 down;\n    u8 *p;\n    s32 up;\n    down = 0;\n    up = 0;\n    if (g) up = 1;\n    if (h) down = 1;\n    use(up, down);\n}\n"
        );
    }

    #[test]
    fn other_shapes_stay() {
        // different types, different literals, or not side by side
        assert!(texts("void f(void) {\n    s32 a;\n    u32 b;\n    a = 0;\n    b = 0;\n}\n").is_empty());
        assert!(texts("void f(void) {\n    s32 a;\n    s32 b;\n    a = 0;\n    b = 1;\n}\n").is_empty());
        assert!(texts("void f(void) {\n    s32 a;\n    s32 b;\n    a = 0;\n    g = 2;\n    b = 0;\n}\n").is_empty());
    }
}
