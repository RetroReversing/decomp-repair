//! sum_global_operand_stage: a sum whose last operand is a global (`p = (i << 6) + G;`), with the global read into a
//! block-scoped local first (`{ s32 b = G; p = (i << 6) + b; }`).
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 930 -> 910): the target loads the global
//! before the index it is added to; read inside the sum, the index's load came first. The global must be declared as
//! an integer or pointer scalar (`extern s32 G;`), the type the local gets.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sum_global_operand_stage",
    families: &["sum_global_operand_stage"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sum_global_operand_stage";
const LIMIT: usize = 4;
const INTS: &[&str] = &["s32", "u32", "int", "s16", "u16", "s8", "u8", "unsigned int", "long"];

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

fn used(text: &str, n: &str) -> bool {
    let b = text.as_bytes();
    text.match_indices(n).any(|(s, _)| {
        let e = s + n.len();
        (s == 0 || !is_ident_char(b[s - 1] as char)) && (e >= b.len() || !is_ident_char(b[e] as char))
    })
}

/// `extern T G;` with T an integer type or a pointer: G -> T.
fn globals(src: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in src.lines() {
        let Some(t) = line.trim().strip_prefix("extern ").and_then(|t| t.strip_suffix(';')) else { continue };
        if t.contains('(') || t.contains('[') {
            continue;
        }
        let Some(cut) = t.rfind(|c: char| !is_ident_char(c)) else { continue };
        let (ty, name) = (t[..=cut].trim(), &t[cut + 1..]);
        if is_ident(name) && (INTS.contains(&ty) || ty.ends_with('*')) {
            out.push((name.to_string(), ty.to_string()));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let known = globals(&src);
    let local = ["b", "base", "g_val"].into_iter().find(|n| !used(&text, n)).unwrap_or("g_val2");
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let t = line.trim();
        let Some(body) = t.strip_suffix(';') else { continue };
        let Some((lhs, rhs)) = body.split_once(" = ") else { continue };
        let Some(plus) = rhs.rfind(" + ") else { continue };
        let (left, g) = (&rhs[..plus], rhs[plus + 3..].trim());
        let Some((_, ty)) = known.iter().find(|(n, _)| n == g) else { continue };
        if !is_ident(lhs.trim()) || left.trim().is_empty() || used(left, g) {
            continue;
        }
        let ind: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let new = format!("{ind}{{ {ty} {local} = {g}; {lhs} = {left} + {local}; }}\n");
        let mut child = text.clone();
        child.replace_range(start..at, &new);
        let whole = format!("{pre}{child}{post}");
        if whole != src {
            out.push((cs(FAMILY), cs(&whole)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sum_global_operand_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn reads_the_global_into_a_block_local_first() {
        let src = "extern s32 D_80075558;\nvoid f(void) {\n    void *p;\n    p = (D_80072C18 << 6) + D_80075558;\n}\n";
        assert_eq!(kids(src), vec!["extern s32 D_80075558;\nvoid f(void) {\n    void *p;\n    { s32 b = D_80075558; p = (D_80072C18 << 6) + b; }\n}\n".to_string()]);
    }

    #[test]
    fn a_float_or_undeclared_global_is_left_alone() {
        assert!(kids("extern f32 G;\nvoid f(void) {\n    x = y + G;\n}\n").is_empty());
        assert!(kids("void f(void) {\n    x = y + G;\n}\n").is_empty());
    }
}
