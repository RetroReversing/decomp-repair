//! Rust-only repair: the elements a counted loop reads by its counter, held in pointer locals at the body's head.
//!
//! `G1[i].m` and `G2[i]` become `p1 = &G1[i]; p2 = &G2[i];` then `p1->m` and `*p2`, in first-use order. An N64 pad loop
//! on SN GCC 2.7.2: 80 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "counted_loop_element_pointers",
    families: &["counted_loop_element_pointers"],
    needs: &["source", "name", "header"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "counted_loop_element_pointers";

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let Some(declarations) = re_m(r"^[ \t]*\n").search(body, 0) else { return vec![] };
    let mut declared = header.to_vec();
    declared.push('\n');
    declared.extend_from_slice(&part.clean[..part.opening]);
    let mut out: Vec<(Text, Text)> = vec![];
    for m in re_m(r"^([ \t]*)for \(([A-Za-z_]\w*) = [^\n]*\) \{[ \t]*\n").find_all(body).iter().take(8) {
        let group = |k: usize| body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
        let (indent, counter) = (group(1), group(2));
        let Some(close) = re_m(&format!(r"^{indent}\}}")).search(body, m[1].unwrap()) else { continue };
        let inner = &body[m[1].unwrap()..close[0].unwrap()];
        let reads = re(&format!(r"(?<![\w.>&])([A-Za-z_]\w*)\[{counter}\](\.?)(?! *=[^=])"));
        // (array, element type) in first-use order
        let mut arrays: Vec<(String, String)> = vec![];
        for r in reads.find_all(inner) {
            let array: String = inner[r[2].unwrap()..r[3].unwrap()].iter().collect();
            let stored = re_m(&format!(r"^[ \t]*{array}\[{counter}\][.\w]* = ")).search(inner, 0).is_some();
            if stored || arrays.iter().any(|a| a.0 == array) {
                continue;
            }
            let declaration = re(&format!(r"extern (?:struct )?([A-Za-z_]\w*) {array}\[[^\]]*\];"));
            let Some(d) = declaration.search(&declared, 0) else { continue };
            arrays.push((array, declared[d[2].unwrap()..d[3].unwrap()].iter().collect()));
        }
        if arrays.is_empty() || arrays.len() > 4 {
            continue;
        }
        let mut text: String = source[part.opening + m[1].unwrap()..part.opening + close[0].unwrap()].iter().collect();
        for (i, (array, _)) in arrays.iter().enumerate() {
            text = text.replace(&format!("&{array}[{counter}]"), &format!("element{i}"));
            text = text.replace(&format!("{array}[{counter}]."), &format!("element{i}->"));
            text = text.replace(&format!("{array}[{counter}]"), &format!("(*element{i})"));
        }
        let inside = format!("{indent}    ");
        let sets: String = arrays.iter().enumerate().map(|(i, (a, _))| format!("{inside}element{i} = &{a}[{counter}];\n")).collect();
        let mut child = source.to_vec();
        child.splice(part.opening + m[1].unwrap()..part.opening + close[0].unwrap(), format!("{sets}{text}").chars());
        let locals: String = arrays.iter().enumerate().map(|(i, (_, t))| format!("    {t} *element{i};\n")).collect();
        let at = part.opening + declarations[0].unwrap();
        child.splice(at..at, locals.chars());
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counted_loop_element_pointers.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_elements_get_pointers() {
        let src = "void f(void) {\n    s32 i;\n\n    for (i = 0; i < 4; i++) {\n        if (A[i].e) {\n            C[i] = B[i];\n        }\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"), &cs("extern S A[];\nextern P B[];\nextern P C[];\n"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("element0 = &A[i];\n        element1 = &B[i];") && text.contains("if (element0->e)") && text.contains("C[i] = (*element1);"), "{text}");
    }
}
