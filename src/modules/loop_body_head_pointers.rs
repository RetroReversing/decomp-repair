//! Rust-only repair: a pointer local set at a loop body's head for a frame array, and an invariant pointer moved there.
//!
//! GCC 2.7 orders the loop's movables by where they are set. An N64 function on KMC GCC 2.7.2: 20 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_body_head_pointers",
    families: &["loop_body_head_pointers"],
    needs: &["source", "name"],
    order: 228,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_body_head_pointers";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let Some(declarations) = re_m(r"^[ \t]*\n").search(body, 0) else { return vec![] };
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let Some(loop_head) = re_m(r"^([ \t]*)do \{[ \t]*\n").search(body, 0) else { return vec![] };
    let indent = text(loop_head[2].unwrap(), loop_head[3].unwrap());
    let Some(close) = re_m(&format!(r"^{indent}\}} while")).search(body, loop_head[1].unwrap()) else { return vec![] };
    let inner: String = source[part.opening + loop_head[1].unwrap()..part.opening + close[0].unwrap()].iter().collect();
    let inside = format!("{indent}    ");
    // invariant pointers set before the loop
    let preheader: String = source[part.opening..part.opening + loop_head[0].unwrap()].iter().collect();
    let invariants: Vec<String> = re(r"(?<![\w.>])[A-Za-z_]\w* = \(char \*\)[A-Za-z_]\w* \+ (?:0x[0-9A-Fa-f]+|\d+);").find_all(&cs(&preheader)).iter().map(|m| cs(&preheader)[m[0].unwrap()..m[1].unwrap()].iter().collect()).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for array in re_m(r"^[ \t]+(f32|s32|s16|u8) ([A-Za-z_]\w*)\[\d+\];").find_all(body).iter().take(4) {
        let (kind, frame) = (text(array[2].unwrap(), array[3].unwrap()), text(array[4].unwrap(), array[5].unwrap()));
        let word = re(&format!(r"(?<![\w.>]){frame}\b"));
        if word.find_all(&cs(&inner)).len() < 3 {
            continue;
        }
        let renamed: String = super::csource::sub(&word, &cs(&inner), &cs("head")).iter().collect();
        for moved in [None].into_iter().chain(invariants.iter().take(3).map(Some)) {
            let mut before = preheader.clone();
            let mut sets = format!("{inside}head = {frame};\n");
            if let Some(statement) = moved {
                before = before.replacen(&format!(" {statement}"), "", 1);
                sets.push_str(&format!("{inside}{statement}\n"));
            }
            let mut child = source.to_vec();
            child.splice(part.opening..part.opening + close[0].unwrap(), format!("{before}{}{sets}{renamed}", text(loop_head[0].unwrap(), loop_head[1].unwrap())).chars());
            let at = part.opening + declarations[0].unwrap();
            child.splice(at..at, format!("    {kind} *head;\n").chars());
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_body_head_pointers.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_array_gets_a_pointer() {
        let src = "void f(void *a) {\n    f32 v[3];\n    void *m;\n\n    m = (char *)a + 8;\n    do {\n        v[0] = 1;\n        v[1] = 2;\n        g(v, m);\n    } while (x);\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let text: String = out[1].1.iter().collect();
        assert!(text.contains("f32 *head;") && text.contains("do {\n        head = v;\n        m = (char *)a + 8;\n        head[0] = 1;") && text.contains("g(head, m);"), "{text}");
    }
}
