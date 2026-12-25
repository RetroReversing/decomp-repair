//! unksp_narrow_read_chain: two m2c shapes around a narrow read of a wider stack local.
//!
//! m2c names a byte or halfword read from inside a `spYY` word local as an unwritten `unkspXX` (XX = YY + 3 for the
//! low byte of a big-endian word, YY + 2 for its low halfword). And it writes a chained assignment of that value
//! (`a = b = c = v;` into u8 fields) as a ladder of masked temporaries. Each is proposed alone, then both together.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unksp_narrow_read_chain",
    families: &["unksp_narrow_read_chain"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "unksp_narrow_read_chain";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn mentions(body: &str, word: &str) -> usize {
    re(&format!(r"\b{word}\b")).find_all(&cs(body)).len()
}

/// `body` without the declaration of `name`, when nothing else names it.
fn drop_unused(body: &mut String, name: &str) {
    if mentions(body, name) != 1 {
        return;
    }
    let text = cs(body);
    let declaration = re_m(&format!(r"^[ \t]*(?:s8|u8|s16|u16|s32|u32)[ \t]+{name}[ \t]*;[ \t]*\n"));
    if let Some(m) = declaration.search(&text, 0) {
        let (a, b) = span(&m, 0);
        *body = st(&edit(&text, &[(a, b, vec![])]));
    }
}

/// Every `unkspXX` that is declared, read and never written, replaced by the word local whose home holds it.
fn narrow_reads(body: &str) -> Option<String> {
    let text = cs(body);
    let declared = re_m(r"^[ \t]*(?:s32|u32)[ \t]+unksp([0-9A-F]+)[ \t]*;[ \t]*\n");
    let mut out = body.to_string();
    for m in declared.find_all(&text) {
        let offset = st(group(&text, &m, 1));
        let Ok(at) = u32::from_str_radix(&offset, 16) else { continue };
        let name = format!("unksp{offset}");
        // Written, stepped or addressed: a real local, not m2c's name for part of another.
        let written = format!(r"(?:\b{name}\b[ \t]*(?:[-+*/&|^]|<<|>>)?=(?!=)|(?:\+\+|--|(?<!&)&)[ \t]*{name}\b|\b{name}\b[ \t]*(?:\+\+|--))");
        if re(&written).search(&cs(&out), 0).is_some() {
            continue;
        }
        for (back, cast) in [(3, "u8"), (2, "u16")] {
            let Some(home) = at.checked_sub(back) else { continue };
            let wide = format!("sp{home:X}");
            let word = re_m(&format!(r"^[ \t]*(?:s32|u32)[ \t]+{wide}[ \t]*;"));
            if home % 4 != 0 || word.search(&cs(&out), 0).is_none() {
                continue;
            }
            if let Some(d) = re_m(&format!(r"^[ \t]*(?:s32|u32)[ \t]+{name}[ \t]*;[ \t]*\n")).search(&cs(&out), 0) {
                let (a, b) = span(&d, 0);
                out = st(&edit(&cs(&out), &[(a, b, vec![])]));
            }
            // A store to a narrow field converts by itself; only other reads need the cast.
            let stored = re_m(&format!(r"(\]->\w+[ \t]*=[ \t]*){name}([ \t]*;)"));
            for hit in finditer(&stored, &cs(&out), 0, cs(&out).len()).iter().rev() {
                let now = cs(&out);
                let new = format!("{}{wide}{}", st(group(&now, hit, 1)), st(group(&now, hit, 2)));
                let (a, b) = span(hit, 0);
                out = st(&edit(&now, &[(a, b, cs(&new))]));
            }
            for hit in re(&format!(r"\b{name}\b")).find_all(&cs(&out)).iter().rev() {
                let (a, b) = span(hit, 0);
                out = st(&edit(&cs(&out), &[(a, b, cs(&format!("(({cast}) {wide})")))]));
            }
            break;
        }
    }
    (out != body).then_some(out)
}

/// `a = v; t = v & 0xFF; b = t; c = t;` as `c = b = a = v;`, for runs with at least one masked temporary.
fn chains(body: &str) -> Option<String> {
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let statement = re(r"([ \t]*)([^;{}=\n]+?)[ \t]*=[ \t]*([^;{}=\n]+?)[ \t]*;[ \t]*\n\Z");
    let parse = |line: &str| -> Option<(String, String, String)> {
        let text = cs(line);
        let m = statement.match_at(&text, 0)?;
        Some((st(group(&text, &m, 1)), st(group(&text, &m, 2)), st(group(&text, &m, 3))))
    };
    let mut out = String::new();
    let mut temps: Vec<String> = vec![];
    let mut i = 0;
    while i < lines.len() {
        let head = parse(lines[i]).filter(|(_, left, value)| left.contains("->") && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        if let Some((indent, first, value)) = head {
            let mut stores = vec![first];
            let mut masked: Vec<String> = vec![];
            let mut current = value.clone();
            let mut j = i + 1;
            while j < lines.len() {
                let Some((_, left, right)) = parse(lines[j]) else { break };
                let temp = left.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                let converted = [("u8", "0xFF"), ("u16", "0xFFFF")];
                if temp && converted.iter().any(|(cast, mask)| right == format!("{current} & {mask}") || right == format!("(({cast}) {current}) & {mask}")) {
                    masked.push(left.clone());
                    current = left;
                } else if left.contains("->") && right == current {
                    stores.push(left);
                } else {
                    break;
                }
                j += 1;
            }
            if !masked.is_empty() && stores.len() > 1 {
                stores.reverse();
                out.push_str(&format!("{indent}{} = {value};\n", stores.join(" = ")));
                temps.extend(masked);
                i = j;
                continue;
            }
        }
        out.push_str(lines[i]);
        i += 1;
    }
    if temps.is_empty() {
        return None;
    }
    for name in &temps {
        drop_unused(&mut out, name);
    }
    Some(out)
}

/// `variants(source, name)`: at most three children (the reads, the chain, both).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = st(&source[part.opening..part.end]);
    let reads = narrow_reads(&body);
    let both = reads.as_deref().and_then(chains);
    [reads, chains(&body), both]
        .into_iter()
        .flatten()
        .map(|new| (cs(FAMILY), edit(source, &[(part.opening, part.end, cs(&new))])))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unksp_narrow_read_chain.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        n if n.starts_with("unksp_narrow_read_chain.") => Some("ni".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    u32 sp2C;\n    s8 t0;\n    s8 t1;\n    s32 unksp2F;\n\n    sp2C = g();\n    A[0]->x = unksp2F;\n    t1 = unksp2F & 0xFF;\n    B[0]->x = t1;\n    t0 = t1 & 0xFF;\n    C[0]->x = t0;\n    D[0]->x = t0;\n}\n";

    #[test]
    fn reads_chain_and_both() {
        let out = variants(&cs(SRC), &cs("f"));
        assert_eq!(out.len(), 3);
        let both = st(&out[2].1);
        assert_eq!(both, "void f(void) {\n    u32 sp2C;\n\n    sp2C = g();\n    D[0]->x = C[0]->x = B[0]->x = A[0]->x = sp2C;\n}\n");
    }

    #[test]
    fn nothing_for_a_written_local_or_unrelated_stores() {
        let src = "void f(void) {\n    s32 sp2C;\n    s32 unksp2F;\n    unksp2F = 1;\n    A[0]->x = unksp2F;\n    B[0]->x = 0;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
