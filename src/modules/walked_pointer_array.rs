//! Rust-only repair: a counted loop over `p[i]->f` walks the pointer array: `(*p)->f` with `p++` in the step.
//!
//! The target loads the array's base before the loop's constants. An N64 function on SN GCC 2.7.2: 120 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "walked_pointer_array",
    families: &["walked_pointer_array"],
    needs: &["source", "name"],
    order: 201,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "walked_pointer_array";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    // (loop start, loop end, array, rewritten loop)
    let mut loops: Vec<(usize, usize, String, String)> = vec![];
    for m in re_m(r"^([ \t]*)for \(([A-Za-z_]\w*) = 0; \2 < [^;\n]+; \2\+\+\) \{[ \t]*\n").find_all(body).iter().take(8) {
        let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
        let (indent, counter) = (text(m[2].unwrap(), m[3].unwrap()), text(m[4].unwrap(), m[5].unwrap()));
        let Some(close) = re_m(&format!(r"^{indent}\}}")).search(body, m[1].unwrap()) else { continue };
        let inner = text(m[1].unwrap(), close[0].unwrap());
        let Some(first) = re(&format!(r"(?<![\w.>])([A-Za-z_]\w*)\[{counter}\]->")).search(&cs(&inner), 0) else { continue };
        let array: String = cs(&inner)[first[2].unwrap()..first[3].unwrap()].iter().collect();
        let element = format!("{array}[{counter}]->");
        // the array is read no other way in the loop
        if inner.matches(&format!("{array}[")).count() != inner.matches(&element).count() {
            continue;
        }
        let head: String = source[part.opening + m[0].unwrap()..part.opening + m[1].unwrap()].iter().collect();
        let head = head.replacen(&format!("{counter}++)"), &format!("{counter}++, {array}++)"), 1);
        let rest: String = source[part.opening + m[1].unwrap()..part.opening + close[0].unwrap()].iter().collect();
        loops.push((m[0].unwrap(), close[0].unwrap(), array.clone(), head + &rest.replace(&element, &format!("(*{array})->"))));
    }
    let written = |chosen: &[&(usize, usize, String, String)]| {
        let mut child = source.to_vec();
        for l in chosen.iter().rev() {
            child.splice(part.opening + l.0..part.opening + l.1, l.3.chars());
        }
        (cs(FAMILY), child)
    };
    let mut out: Vec<(Text, Text)> = vec![];
    if loops.len() > 1 {
        out.push(written(&loops.iter().collect::<Vec<_>>()));
    }
    out.extend(loops.iter().map(|l| written(&[l])));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "walked_pointer_array.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_array_is_walked() {
        let out = variants(&cs("void f(void) {\n    for (i = 0; i < 4; i++) {\n        sp[i]->x = 0;\n    }\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(void) {\n    for (i = 0; i < 4; i++, sp++) {\n        (*sp)->x = 0;\n    }\n}\n");
    }
}
