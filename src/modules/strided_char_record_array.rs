//! Rust-only repair: a `char` array read as `*(s16 *)(D + S * i + 2 * k)` declared as an array of `s16` records.
//!
//! `D[i].v[k]`, a negative offset included. An N64 table search on KMC GCC 2.7.2: 620 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "strided_char_record_array",
    families: &["strided_char_record_array"],
    needs: &["source", "name"],
    order: 224,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "strided_char_record_array";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let head = &part.clean[..part.opening];
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let mut out: Vec<(Text, Text)> = vec![];
    for d in re_m(r"^extern (?:char|u8|s8) ([A-Za-z_]\w*)\[\];").find_all(head) {
        let array: String = head[d[2].unwrap()..d[3].unwrap()].iter().collect();
        let read = re(&format!(r"\*\(s16 \*\)\({array} \+ (\d+) \* (\w+)(?: (\+|-) (?:(\d+) \* )?(\w+))?\)"));
        let found = read.find_all(body);
        let mut stride = None;
        let mut edits: Vec<(usize, usize, String)> = vec![];
        for m in &found {
            let group = |k: usize| m[2 * k].map(|a| text(a, m[2 * k + 1].unwrap()));
            let size: i64 = group(1).and_then(|s| s.parse().ok()).unwrap_or(0);
            if size < 2 || size % 2 != 0 || stride.is_some_and(|s| s != size) {
                edits.clear();
                break;
            }
            stride = Some(size);
            let index = match (group(3), group(4), group(5)) {
                (None, _, _) => "0".to_string(),
                (Some(sign), Some(scale), Some(k)) if scale == "2" && sign == "+" => k,
                (Some(sign), None, Some(k)) if k.parse::<i64>().is_ok_and(|k| k % 2 == 0) => {
                    let half = k.parse::<i64>().unwrap_or(0) / 2;
                    if sign == "-" { format!("-{half}") } else { half.to_string() }
                }
                _ => {
                    edits.clear();
                    break;
                }
            };
            edits.push((m[0].unwrap(), m[1].unwrap(), format!("{array}[{}].v[{index}]", group(2).unwrap_or_default())));
        }
        let Some(size) = stride else { continue };
        if edits.len() != found.len() || re(&format!(r"(?<![\w.>]){array}\b")).find_all(body).len() != edits.len() {
            continue;
        }
        let mut child = source.to_vec();
        for (a, b, new) in edits.iter().rev() {
            child.splice(part.opening + a..part.opening + b, new.chars());
        }
        let record = format!("typedef struct {{ s16 v[{}]; }} Rec_{array};\nextern Rec_{array} {array}[];", size / 2);
        child.splice(d[0].unwrap()..d[1].unwrap(), record.chars());
        out.push((cs(FAMILY), child));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "strided_char_record_array.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strides_become_records() {
        let out = variants(&cs("extern char D[];\nvoid f(void) {\n    a = *(s16 *)(D + 56 * i - 2) + *(s16 *)(D + 56 * v + 2 * k);\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "typedef struct { s16 v[28]; } Rec_D;\nextern Rec_D D[];\nvoid f(void) {\n    a = D[i].v[-1] + D[v].v[k];\n}\n");
    }
}
