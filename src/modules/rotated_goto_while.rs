//! Rust-only repair: m2c's guarded goto loop with its negated exit test at the bottom, written `while`.
//!
//! `if (c != K) { loop: ...; if (c == K) { return 0; } goto loop; }` was `while (c != K) { ... }`. An N64 sequence
//! reader on IDO -O1: 1170 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "rotated_goto_while",
    families: &["rotated_goto_while"],
    needs: &["source", "name"],
    order: 216,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "rotated_goto_while";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| source[part.opening + a..part.opening + b].iter().collect::<String>();
    let head = re_m(r"^([ \t]*)if \(([A-Za-z_]\w*) != (\w+)\) \{[ \t]*\n([A-Za-z_]\w*):[ \t]*\n");
    let Some(h) = head.search(body, 0) else { return vec![] };
    let (indent, value, stop, label) = (text(h[2].unwrap(), h[3].unwrap()), text(h[4].unwrap(), h[5].unwrap()), text(h[6].unwrap(), h[7].unwrap()), text(h[8].unwrap(), h[9].unwrap()));
    let tail = re_m(&format!(r"^[ \t]*if \({value} == {stop}\) \{{[ \t]*\n[ \t]*return ([^;\n]*);[ \t]*\n[ \t]*\}}[ \t]*\n[ \t]*goto {label};[ \t]*\n{indent}\}}[ \t]*\n[ \t]*return \1;"));
    let Some(t) = tail.search(body, h[1].unwrap()) else { return vec![] };
    let mut inner = text(h[1].unwrap(), t[0].unwrap());
    // a `goto` to the label right after its own block goes, with labels nothing names
    let fall = re_m(r"^[ \t]*goto ([A-Za-z_]\w*);[ \t]*\n([ \t]*\}[ \t]*\n)\1:[^\n]*\n");
    loop {
        let chars = cs(&inner);
        let Some(f) = fall.search(&chars, 0) else { break };
        let kept: String = chars[f[4].unwrap()..f[5].unwrap()].iter().collect();
        let mut next: String = chars[..f[0].unwrap()].iter().collect();
        next.push_str(&kept);
        next.extend(&chars[f[1].unwrap()..]);
        inner = next;
    }
    for l in re_m(r"^([A-Za-z_]\w*):;?[ \t]*\n").find_all(&cs(&inner)).iter().rev() {
        let chars = cs(&inner);
        let dead: String = chars[l[2].unwrap()..l[3].unwrap()].iter().collect();
        if !inner.contains(&format!("goto {dead};")) {
            inner = chars[..l[0].unwrap()].iter().chain(&chars[l[1].unwrap()..]).collect();
        }
    }
    let result = text(t[2].unwrap(), t[3].unwrap());
    let written = format!("{indent}while ({value} != {stop}) {{\n{inner}{indent}}}\n{indent}return {result};");
    let mut child = source.to_vec();
    child.splice(part.opening + h[0].unwrap()..part.opening + t[1].unwrap(), written.chars());
    let mut out = vec![(cs(FAMILY), child.clone())];
    // the statements m2c packed on one line, one per line
    let packed = re_m(r"^([ \t]*)([A-Za-z_][^\n;(){}]* = [^\n;{}]*;) (?=[A-Za-z_][^\n;{}]* = [^\n;{}]*;)");
    let mut spread = child;
    while let Some(p) = packed.search(&spread, 0) {
        let lead: String = spread[p[2].unwrap()..p[3].unwrap()].iter().collect();
        let first: String = spread[p[4].unwrap()..p[5].unwrap()].iter().collect();
        spread.splice(p[0].unwrap()..p[1].unwrap(), format!("{lead}{first}\n{lead}").chars());
    }
    if spread != out[0].1 {
        out.push((cs(FAMILY), spread));
    }
    // two counters the loop's end steps, the other way round
    let steps = re_m(r"^([ \t]*[A-Za-z_]\w* \+= \w+;\n)([ \t]*[A-Za-z_]\w* \+= \w+;\n)");
    let first = out[0].1.clone();
    if let Some(m) = steps.search(&first, 0) {
        let (a, b): (Text, Text) = (first[m[2].unwrap()..m[3].unwrap()].to_vec(), first[m[4].unwrap()..m[5].unwrap()].to_vec());
        let mut child = first.clone();
        child.splice(m[0].unwrap()..m[1].unwrap(), b.into_iter().chain(a));
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rotated_goto_while.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guarded_loop_is_a_while() {
        let src = "s32 f(void) {\n    if (c != 8) {\nloop_1:\n        g();\n        if (c == 8) {\n            return 0;\n        }\n        goto loop_1;\n    }\n    return 0;\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "s32 f(void) {\n    while (c != 8) {\n        g();\n    }\n    return 0;\n}\n");
    }
}
