//! Rust-only repair: two `s16` cursors into one global, stepped beside a counter, written as one record array.
//!
//! `a = &G; b = (s8 *)&G + 2; ... a += 3; b += 3;` was `G[i].x`, `G[i].y` with a 6-byte record. An N64 voice stopper on
//! KMC GCC 2.7.2: 1427 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "field_cursors_record_array",
    families: &["field_cursors_record_array"],
    needs: &["source", "name"],
    order: 229,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "field_cursors_record_array";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let head = &part.clean[..part.opening];
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let Some(first) = re_m(r"^[ \t]*([A-Za-z_]\w*) = &([A-Za-z_]\w*);[ \t]*\n").search(body, 0) else { return vec![] };
    let (one, global) = (text(first[2].unwrap(), first[3].unwrap()), text(first[4].unwrap(), first[5].unwrap()));
    let Some(second) = re_m(&format!(r"^[ \t]*([A-Za-z_]\w*) = \(\(s8 \*\)&{global} \+ (\d+)\);[ \t]*\n")).search(body, 0) else { return vec![] };
    let other = text(second[2].unwrap(), second[3].unwrap());
    let offset: u64 = text(second[4].unwrap(), second[5].unwrap()).parse().unwrap_or(0);
    let Some(loop_head) = re_m(r"^([ \t]*)do \{[ \t]*\n").search(body, 0) else { return vec![] };
    let indent = text(loop_head[2].unwrap(), loop_head[3].unwrap());
    let Some(close) = re_m(&format!(r"^{indent}\}} while \(([A-Za-z_]\w*) < (\w+)\);")).search(body, loop_head[1].unwrap()) else { return vec![] };
    let (counter, bound) = (text(close[2].unwrap(), close[3].unwrap()), text(close[4].unwrap(), close[5].unwrap()));
    let step = |local: &str| re_m(&format!(r"^[ \t]*{local} \+= (\d+);[ \t]*\n")).search(body, loop_head[1].unwrap());
    let (Some(a), Some(b)) = (step(&one), step(&other)) else { return vec![] };
    let stride: u64 = text(a[2].unwrap(), a[3].unwrap()).parse::<u64>().unwrap_or(0) * 2;
    if text(a[2].unwrap(), a[3].unwrap()) != text(b[2].unwrap(), b[3].unwrap()) || offset % 2 != 0 || offset == 0 || stride < offset + 2 {
        return vec![];
    }
    let Some(d) = re_m(&format!(r"^extern s16 {global};")).search(head, 0) else { return vec![] };
    let mut inner: String = source[part.opening + loop_head[1].unwrap()..part.opening + close[0].unwrap()].iter().collect();
    for (cursor, field) in [(&one, "m0".to_string()), (&other, format!("m{offset:X}"))] {
        inner = inner.replace(&format!("{cursor} += {};", stride / 2), "@gone@").replace(&format!("*{cursor}"), &format!("{global}[{counter}].{field}"));
    }
    inner = inner.replace(&format!("{counter} += 1;"), "@gone@");
    let inner: String = inner.lines().filter(|l| !l.contains("@gone@")).map(|l| format!("{l}\n")).collect();
    let loop_text = format!("{indent}for ({counter} = 0; {counter} < {bound}; {counter}++) {{\n{inner}{indent}}}");
    let mut before: String = source[part.opening..part.opening + loop_head[0].unwrap()].iter().collect();
    for set in [(first[0].unwrap(), first[1].unwrap()), (second[0].unwrap(), second[1].unwrap())] {
        before = before.replacen(&source[part.opening + set.0..part.opening + set.1].iter().collect::<String>(), "", 1);
    }
    before = before.replacen(&format!("{indent}{counter} = 0;\n"), "", 1);
    for local in [&one, &other] {
        before = before.replacen(&format!("    s16 *{local};\n"), "", 1);
    }
    let mut child = source.to_vec();
    child.splice(part.opening..part.opening + close[1].unwrap(), format!("{before}{loop_text}").chars());
    let pads = |from: u64, to: u64| if to > from { format!(" s16 pad{from:X}[{}];", (to - from) / 2) } else { String::new() };
    let record = format!(
        "typedef struct {{ s16 m0;{} s16 m{offset:X};{} }} Rec_{global};\nextern Rec_{global} {global}[];",
        pads(2, offset),
        pads(offset + 2, stride)
    );
    child.splice(d[0].unwrap()..d[1].unwrap(), record.chars());
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_cursors_record_array.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursors_become_records() {
        let src = "extern s16 G;\nvoid f(void) {\n    s16 *a;\n    s16 *b;\n    s32 i;\n\n    i = 0;\n    a = &G;\n    b = ((s8 *)&G + 2);\n    do {\n        if (*a && *b) {\n            *b = 0;\n        }\n        a += 3;\n        i += 1;\n        b += 3;\n    } while (i < 0xC);\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("typedef struct { s16 m0; s16 m2; s16 pad4[1]; } Rec_G;") && text.contains("for (i = 0; i < 0xC; i++) {\n        if (G[i].m0 && G[i].m2) {\n            G[i].m2 = 0;\n        }\n    }"), "{text}");
    }
}
