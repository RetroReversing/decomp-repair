//! array_declaration_depth: a local array (`s32 sp54[17];`) moved to another place among the function's top-level
//! declarations, one position per child.
//!
//! IDO 7.1 gives a function's locals frame room in declaration order, the first declared highest, and scalars kept in
//! registers still take their place in that order (measured below; hypothesis, IDO has no source). m2c declares its
//! `spXX` array first, so it lands at the top of the frame: on a C++ N64 game's 75-instruction proximity test
//! (`-O2 -mips2 -G 0`), the matrix buffer passed to two calls sat at 0x5C where the target has 0x54 (score 1, one
//! `addiu $s2, $sp, ...` row). With any two scalar declarations moved above the array, the buffer moved down eight
//! bytes and the function matched (1 -> 0, all 20 orders of two scalars). The byte and word declaration families
//! only exchange scalars, so nothing moved the array.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "array_declaration_depth";
const LIMIT: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 159,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// `Some(true)` for a plain `TYPE name[N];` array, `Some(false)` for another plain declaration.
fn declaration(line: &str) -> Option<bool> {
    let t = line.trim();
    let body = t.strip_suffix(';')?;
    if body.contains(['=', ',', '(', '{', '}']) || body.starts_with("return") || body.starts_with("static") {
        return None;
    }
    if body.split_whitespace().count() < 2 && !body.contains('*') {
        return None;
    }
    let open = body.find('[');
    match open {
        Some(p) => {
            let rest = &body[p..];
            if !rest.ends_with(']') || rest.matches('[').count() != rest.matches(']').count() {
                return None;
            }
            Some(true)
        }
        None => Some(false),
    }
}

/// `(family, child)`: each array declaration of the opening block moved before or after each other declaration there,
/// nearest first, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some(head) = text.find(&format!("{name}(")) else { return vec![] };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return vec![] };
    let mut found: Vec<(usize, usize, bool)> = vec![];
    let mut at = text[open..].find('\n').map_or(text.len(), |p| open + p + 1);
    while at < text.len() {
        let end = text[at..].find('\n').map_or(text.len(), |p| at + p + 1);
        let line = &text[at..end];
        if line.trim().is_empty() {
            at = end;
            continue;
        }
        let Some(kind) = declaration(line) else { break };
        found.push((at, end, kind));
        at = end;
    }
    if found.len() < 2 {
        return vec![];
    }
    let mut moves: Vec<(usize, usize)> = vec![];
    for (i, f) in found.iter().enumerate() {
        if !f.2 {
            continue;
        }
        // slot k: the array goes before the k-th of the other declarations (k == len - 1: last)
        for k in 0..found.len() {
            if k != i {
                moves.push((i, k));
            }
        }
    }
    moves.sort_by_key(|&(i, k)| (i.abs_diff(k), k));
    let mut out = vec![];
    for (i, k) in moves.into_iter().take(LIMIT) {
        let lines: Vec<&str> = found.iter().map(|&(a, b, _)| &text[a..b]).collect();
        let mut order: Vec<&str> = lines.iter().enumerate().filter(|&(j, _)| j != i).map(|(_, l)| *l).collect();
        order.insert(k, lines[i]);
        let first = found[0].0;
        let last = found[found.len() - 1].1;
        // keep blank lines inside the block out of the reordering: rebuild only when the block is contiguous
        let joined: String = lines.concat();
        if text[first..last] != joined {
            continue;
        }
        let child = format!("{}{}{}", &text[..first], order.concat(), &text[last..]);
        out.push((cs(FAMILY), cs(&child)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "array_declaration_depth.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn moves_the_array_below_two_scalars() {
        let src = "void *f(u8 *arg0, s32 arg1) {\n    s32 sp54[17];\n    s32 var_s0;\n    u8 var_v1;\n    void *temp_a0;\n\n    g(sp54);\n}\n";
        let out = one(src);
        assert!(out.contains(
            &"void *f(u8 *arg0, s32 arg1) {\n    s32 var_s0;\n    u8 var_v1;\n    s32 sp54[17];\n    void *temp_a0;\n\n    g(sp54);\n}\n"
                .to_string()
        ));
        assert!(out.contains(
            &"void *f(u8 *arg0, s32 arg1) {\n    s32 var_s0;\n    s32 sp54[17];\n    u8 var_v1;\n    void *temp_a0;\n\n    g(sp54);\n}\n"
                .to_string()
        ));
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn needs_an_array_and_another_declaration() {
        assert!(one("void f(void) {\n    s32 i;\n    Mesh *mesh;\n    g();\n}\n").is_empty());
        assert!(one("void f(void) {\n    s32 sp[4];\n    g(sp);\n}\n").is_empty());
        assert!(one("void f(void) {\n    s32 sp[4] = {0};\n    s32 i;\n    g(sp);\n}\n").is_empty());
    }
}
