//! Rust-only repair: two word members stored from an `s64` result's halves are one `s64` member.
//!
//! The typedef, the local and each pair of stores change together. An N64 timer table on SN GCC 2.7.2.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "adjacent_words_one_s64",
    families: &["adjacent_words_one_s64"],
    needs: &["source", "name"],
    order: 217,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "adjacent_words_one_s64";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let split = re_m(r"^([ \t]*)([A-Za-z_]\w*)\.t = ([^;\n]+);[ \t]*\n[ \t]*([A-Za-z_]\w*) = \2\.w\.hi;[ \t]*\n[ \t]*([A-Za-z_]\w*) = \2\.w\.lo;[ \t]*\n");
    let Some(s) = split.search(body, 0) else { return vec![] };
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let group = |k: usize| text(s[2 * k].unwrap(), s[2 * k + 1].unwrap());
    let (indent, whole, value, high, low) = (group(1), group(2), group(3), group(4), group(5));
    let pairs = re_m(&format!(r"^([ \t]*)([^\n=]+?(?:\.|->))([A-Za-z_]\w*) = {high};([ \t]*)\n[ \t]*\2([A-Za-z_]\w*) = {low};"));
    let stores = pairs.find_all(body);
    let Some(first) = stores.first() else { return vec![] };
    let member = |m: &[Option<usize>], k: usize| text(m[2 * k].unwrap(), m[2 * k + 1].unwrap());
    let (upper, lower) = (member(first, 3), member(first, 5));
    let mut edits: Vec<(usize, usize, String)> = stores
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), format!("{}{}{upper} = {whole};", member(m, 1), member(m, 2))))
        .collect();
    edits.push((s[0].unwrap(), s[1].unwrap(), format!("{indent}{whole} = {value};\n")));
    for local in [&high, &low] {
        let declaration = re_m(&format!(r"^[ \t]*s32 {local};[ \t]*\n"));
        edits.extend(declaration.search(body, 0).map(|d| (d[0].unwrap(), d[1].unwrap(), String::new())));
    }
    let Some(own) = re_m(&format!(r"^[ \t]*([A-Za-z_]\w*) {whole};")).search(body, 0) else { return vec![] };
    let union = text(own[2].unwrap(), own[3].unwrap());
    edits.push((own[2].unwrap(), own[3].unwrap(), "s64".to_string()));
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut child = source.to_vec();
    for (a, b, new) in edits {
        child.splice(part.opening + a..part.opening + b, new.chars());
    }
    // the union's typedef goes, the record's two words become one
    let head: Text = part.clean[..part.opening].to_vec();
    let record = re_m(&format!(r"^([ \t]+)s32 {upper};[ \t]*\n[ \t]+s32 {lower};[ \t]*\n"));
    let typedef = re_m(&format!(r"^typedef union \{{[^}}]*\{{[^}}]*\}}[^}}]*\}} {union};[ \t]*\n\n?"));
    let mut above: Vec<(usize, usize, String)> = vec![];
    if let Some(r) = record.search(&head, 0) {
        let lead: String = head[r[2].unwrap()..r[3].unwrap()].iter().collect();
        above.push((r[0].unwrap(), r[1].unwrap(), format!("{lead}s64 {upper};\n")));
    } else {
        return vec![];
    }
    above.extend(typedef.search(&head, 0).map(|t| (t[0].unwrap(), t[1].unwrap(), String::new())));
    above.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (a, b, new) in above {
        child.splice(a..b, new.chars());
    }
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "adjacent_words_one_s64.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_halves_join() {
        let src = "typedef struct {\n    s32 t0;\n    s32 t1;\n} R;\ntypedef union {\n    s64 t;\n    struct {\n        s32 hi;\n        s32 lo;\n    } w;\n} T;\nvoid f(void) {\n    T t;\n    s32 hi;\n    s32 lo;\n\n    t.t = g();\n    hi = t.w.hi;\n    lo = t.w.lo;\n    D[i].t0 = hi;\n    D[i].t1 = lo;\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "typedef struct {\n    s64 t0;\n} R;\nvoid f(void) {\n    s64 t;\n\n    t = g();\n    D[i].t0 = t;\n}\n");
    }
}
