//! Rust-only repair: a relational test written the other way round, `if (A < B)` as `if (B > A)`.
//!
//! GCC 2.8 expands a comparison's operands left to right, so which side comes first decides which `lui` the first
//! scheduler sees first and which pseudo gets the lower number. `equality_operand_swap` turns `==`/`!=` between two
//! plain names; this takes any `<`, `<=`, `>`, `>=` with one comparison at the top of an `if` or `while` test, whatever
//! the operands (casts, sums, calls), and mirrors the operator. In a 5,800-instruction N64 menu handler (SN GCC 2.8.1
//! `-O2`) one menu wrap test `if ((u32) (D_2 - 1) < (u32) sel)` written `if ((u32) sel > (u32) (D_2 - 1))` put the
//! selection's `lui` first as in the target: 810 -> 650. Each site is its own child: the other six identical tests in
//! that function wanted to stay as they were.
use super::integer_repair_support::{edit, view};
use super::label_if_goto_copy::close_of;
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "relational_operand_mirror",
    families: &["relational_operand_mirror"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "relational_operand_mirror";
const LIMIT: usize = 160;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The one top-level relational operator of `cond`: (start, length, mirrored), `None` when there is none, several, or
/// a top-level `&&`, `||`, `?`, `,` or assignment.
fn relation(cond: &[char]) -> Option<(usize, usize, &'static str)> {
    let mut depth = 0i64;
    let mut found: Option<(usize, usize, &'static str)> = None;
    let mut i = 0;
    while i < cond.len() {
        let c = cond[i];
        let next = cond.get(i + 1).copied();
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth != 0 => {}
            '&' if next == Some('&') => return None,
            '|' if next == Some('|') => return None,
            '?' | ',' => return None,
            '-' if next == Some('>') => {
                i += 2;
                continue;
            }
            '<' | '>' => {
                if next == Some(c) {
                    i += 2; // a shift
                    if cond.get(i) == Some(&'=') {
                        return None;
                    }
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                let eq = next == Some('=');
                let mirrored = match (c, eq) {
                    ('<', false) => ">",
                    ('<', true) => ">=",
                    ('>', false) => "<",
                    _ => "<=",
                };
                found = Some((i, if eq { 2 } else { 1 }, mirrored));
                i += if eq { 2 } else { 1 };
                continue;
            }
            '=' if next != Some('=') && i > 0 && !matches!(cond[i - 1], '=' | '!' | '<' | '>') => return None,
            _ => {}
        }
        i += 1;
    }
    found
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let test = re(r"\b(?:if|while)\s*\(");
    let mut out: Vec<(Text, Text)> = vec![];
    let mut at = part.opening;
    while let Some(m) = test.search(&clean[..part.end], at) {
        let open = m[1].unwrap() - 1;
        at = m[1].unwrap();
        let Some(close) = close_of(clean, open) else { continue };
        let cond = &clean[open + 1..close];
        let Some((op, len, mirrored)) = relation(cond) else { continue };
        let left = s(&cond[..op]);
        let right = s(&cond[op + len..]);
        let (l, r) = (left.trim(), right.trim());
        if l.is_empty() || r.is_empty() {
            continue;
        }
        let child = edit(source, &[(open + 1, close, cs(&format!("{r} {mirrored} {l}")))]);
        if child != source {
            out.push((cs(FAMILY), child));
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
        "relational_operand_mirror.variants" => {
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
    fn mirrors_each_top_level_relation() {
        let src = "void f(void) {\n    if ((u32) (D_2 - 1) < (u32) sel) {\n        sel = 1;\n    }\n    while (a->b >= g(1, 2)) {\n        h();\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 2, "{res:?}");
        assert!(s(&res[0].1).contains("if ((u32) sel > (u32) (D_2 - 1)) {"), "{}", s(&res[0].1));
        assert!(s(&res[1].1).contains("while (g(1, 2) <= a->b) {"), "{}", s(&res[1].1));
    }

    #[test]
    fn leaves_compound_tests_and_shifts() {
        let src = "void f(void) {\n    if (a < b && c) {\n        h();\n    }\n    if ((a << 2) == b) {\n        h();\n    }\n    if (a < b < c) {\n        h();\n    }\n    if ((a = b) < c) {\n        h();\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(s(&res[0].1).contains("if (c > (a = b)) {"), "{}", s(&res[0].1));
    }
}
