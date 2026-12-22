//! Rust-only repair: floats a call wrote through `&w`, copied into locals before the loop that reads them.
//!
//! Their address is taken, so a loop that stores through a pointer reloads them each pass; the target loads each once.
//! An N64 keyframe interpolator on KMC GCC 2.7.2: 500 -> 60.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "out_parameter_loop_copies",
    families: &["out_parameter_loop_copies"],
    needs: &["source", "name"],
    order: 194,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "out_parameter_loop_copies";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let Some(declarations) = re_m(r"^[ \t]*\n").search(body, 0) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    for m in re_m(r"^([ \t]*)for \([^\n]*\) \{[ \t]*\n|^([ \t]*)do \{[ \t]*\n").find_all(body).iter().take(6) {
        let group = if m[2].is_some() { 2 } else { 4 };
        let indent: String = body[m[group].unwrap()..m[group + 1].unwrap()].iter().collect();
        let Some(close) = re_m(&format!(r"^{indent}\}}")).search(body, m[1].unwrap()) else { continue };
        let inner: Text = body[m[1].unwrap()..close[0].unwrap()].to_vec();
        let mut held: Vec<String> = vec![];
        for r in re(r"&([A-Za-z_]\w*)\s*[,)]").find_all(&body[..m[0].unwrap()]) {
            let local: String = body[r[2].unwrap()..r[3].unwrap()].iter().collect();
            let is_float = !re(&format!(r"\bf32 {local};")).find_all(body).is_empty();
            let read = !re(&format!(r"(?<![\w.>&]){local}\b(?! *=[^=])")).find_all(&inner).is_empty();
            if is_float && read && !held.contains(&local) {
                held.push(local);
            }
        }
        if held.is_empty() {
            continue;
        }
        let mut text: String = source[part.opening + m[0].unwrap()..part.opening + close[0].unwrap()].iter().collect();
        for local in &held {
            text = super::csource::sub(&re(&format!(r"(?<![\w.>&]){local}\b")), &cs(&text), &cs(&format!("{local}_read"))).iter().collect();
        }
        let copies: String = held.iter().map(|l| format!("{indent}{l}_read = {l};\n")).collect();
        let mut child = source.to_vec();
        child.splice(part.opening + m[0].unwrap()..part.opening + close[0].unwrap(), format!("{copies}{text}").chars());
        let locals: String = held.iter().map(|l| format!("    f32 {l}_read;\n")).collect();
        let at = part.opening + declarations[0].unwrap();
        child.splice(at..at, locals.chars());
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "out_parameter_loop_copies.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_reads_copies() {
        let src = "void f(f32 *o) {\n    f32 w;\n    s32 i;\n\n    g(&w);\n    for (i = 0; i < 3; i++) {\n        *o++ = w;\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("f32 w_read;") && text.contains("w_read = w;\n    for") && text.contains("*o++ = w_read;") && text.contains("g(&w);"), "{text}");
    }
}
