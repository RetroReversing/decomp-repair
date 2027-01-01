//! Rust-only repair: a doubled word field that only reaches a narrow value, read as its low halfword.
//!
//! The target reloads `lhu` at the field's low half where the C's read of the whole word is shared with a compare.
//! An N64 fade on SN GCC 2.7.2: 1880 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "low_halfword_reread",
    families: &["low_halfword_reread"],
    needs: &["source", "name", "asm"],
    order: 190,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "low_halfword_reread";

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    if !asm.iter().collect::<String>().contains("lhu") {
        return vec![];
    }
    // a doubled field that is not itself compared
    let doubled = re(r"(?<![\w.>)])([A-Za-z_]\w*(?:->|\.)\w+) \* 2(?! *[<>=!])");
    let found = doubled.find_all(body);
    let mut fields: Vec<String> = vec![];
    for m in &found {
        let field: String = body[m[2].unwrap()..m[3].unwrap()].iter().collect();
        if !fields.contains(&field) {
            fields.push(field);
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for field in fields.into_iter().take(3) {
        let sites: Vec<usize> = found
            .iter()
            .filter(|m| body[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>() == field)
            .map(|m| m[2].unwrap())
            .collect();
        let before = |at: usize| body[..at].iter().rev().take(3).collect::<String>();
        let chosen: [Vec<usize>; 3] = [
            sites.clone(),
            sites.iter().copied().filter(|&s| before(s) == " : ").collect(),
            sites.iter().copied().filter(|&s| before(s) == " = ").collect(),
        ];
        for set in chosen {
            let mut child = source.to_vec();
            for &at in set.iter().rev() {
                child.splice(part.opening + at..part.opening + at, "(u16)".chars());
            }
            if !set.is_empty() && !out.iter().any(|o| o.1 == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    // the local such a value is stored in may hold the whole halfword
    let narrow: Vec<usize> = re_m(r"^[ \t]*u8 [A-Za-z_]\w*;").find_all(body).iter().map(|m| m[0].unwrap()).collect();
    for i in 0..out.len() {
        for &at in narrow.iter().take(3) {
            let mut child = out[i].1.clone();
            let line: String = body[at..].iter().take_while(|&&c| c != '\n').collect();
            let local = line.trim().trim_start_matches("u8 ").trim_end_matches(';');
            // (code after the declaration on the same line is no name, and an unclosed call there panicked)
            if !local.chars().all(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            if re(&format!(r"(?<![\w.>]){local} = [^;\n]* \* 2[^\n]*;")).find_all(body).is_empty() {
                continue;
            }
            let word = part.opening + at + line.find("u8").unwrap_or(0);
            child.splice(word..word + 2, "s16".chars());
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(12);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "low_halfword_reread.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_value_reads_the_half() {
        let out = variants(&cs("void f(O *o) {\n    c = (o->x4 * 2 > 0x80) ? 0x80 : o->x4 * 2;\n}\n"), &cs("f"), &cs("lhu $v0, 6($s0)\n"));
        assert_eq!(out[0].1.iter().collect::<String>(), "void f(O *o) {\n    c = (o->x4 * 2 > 0x80) ? 0x80 : (u16)o->x4 * 2;\n}\n");
    }

    #[test]
    fn code_after_a_declaration_is_no_name() {
        let src = cs("void f(O *o) {\n    u8 a; g(o->x4 * 2,\n        1);\n}\n");
        assert!(!variants(&src, &cs("f"), &cs("lhu $v0, 6($s0)\n")).is_empty());
    }
}
