//! frame_locals_tightened: two changes to a function's stack locals in one child: a `float`/`double` local that only
//! holds a literal is written as the literal, and a record local is declared before the narrower scalars above it.
//!
//! IDO gives every declared local a home in the frame and lays them out in declaration order, padding a record that
//! follows halfwords. An IDO 5.3 function's frame was 16 bytes too large: each change alone took 8 off and left the
//! score at 152 (every stack offset still wrong), so no search kept either; together they scored 0.
//!
//! What keeps the meaning: the order of declarations without initialisers has none. The literal replaces a local that is
//! assigned once, by a top-level statement above every use, from a literal of the local's own type (`0.8` into `f64`,
//! `0.8f` into `f32`), and whose address is never taken.
use super::arm_block_support::statements;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{finditer, re, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_locals_tightened",
    families: &["frame_locals_tightened"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "frame_locals_tightened";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn hit(pattern: &str, text: &str) -> bool {
    re(pattern).search(&cs(text), 0).is_some()
}

/// `variants(source, name)`: both changes together, then each alone.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    let Some(spans) = statements(clean, part.opening as isize + 1, part.end as isize - 1) else { return vec![] };
    let texts: Vec<String> = spans.iter().map(|&(a, b)| st(&clean[a..b])).collect();
    let declaration = re(&format!(r"^(?P<type>(?:struct\s+)?{IDENT})\s+(?P<name>{IDENT})(?:\[\w+\])?\s*;$"));
    // (statement, type, name)
    let mut declared: Vec<(usize, String, String)> = vec![];
    for (n, text) in texts.iter().enumerate() {
        let chars = cs(text);
        match declaration.search(&chars, 0) {
            Some(m) => {
                let ((a, b), (c, d)) = (span(&m, 1), span(&m, 2));
                let kind = st(&chars[a..b]);
                if kind == "return" || kind == "goto" {
                    break;
                }
                declared.push((n, kind, st(&chars[c..d])));
            }
            // A pointer or a list of names: still a declaration.
            None if hit(&format!(r"^(?:(?:struct|unsigned|signed|register)\s+)*{IDENT}[\s*]+{IDENT}(?:\s*,\s*\**\s*{IDENT})*\s*;$"), text) && !hit(r"^(?:return|goto)\b", text) => {}
            None => break,
        }
    }
    let line_of = |at: usize| clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let line_end = |at: usize| clean[at..].iter().position(|&c| c == '\n').map_or(clean.len(), |p| at + p + 1);
    let alone = |n: usize| {
        let (a, b) = spans[n];
        clean[line_of(a)..a].iter().all(|c| c.is_whitespace()) && clean[b..line_end(b)].iter().all(|c| c.is_whitespace())
    };

    let mut literals: Vec<Edit> = vec![];
    for (at, kind, local) in &declared {
        let number = match kind.as_str() {
            "f64" | "double" => r"(?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?",
            "f32" | "float" => r"(?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?[fF]",
            _ => continue,
        };
        let word = format!(r"(?<![\w.>]){}\b", st(&escape(&cs(local))));
        let used: Vec<usize> = (0..texts.len()).filter(|n| n != at && hit(&word, &texts[*n])).collect();
        let Some((&set, rest)) = used.split_first() else { continue };
        let Some(value) = texts[set].strip_prefix(&format!("{local} = ")).and_then(|r| r.strip_suffix(';')) else { continue };
        let written = format!(r"{word}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{word}");
        if rest.is_empty()
            || !hit(&format!("^{number}$"), value)
            || rest.iter().any(|&n| hit(&written, &texts[n]))
            || address_taken(body, &cs(local))
            || !alone(*at)
            || !alone(set)
        {
            continue;
        }
        for n in [*at, set] {
            literals.push((line_of(spans[n].0), line_end(spans[n].1), vec![]));
        }
        for &n in rest {
            for m in finditer(&re(&word), clean, spans[n].0, spans[n].1) {
                let (a, b) = span(&m, 0);
                literals.push((a, b, cs(value)));
            }
        }
    }

    let mut records: Vec<Edit> = vec![];
    let narrow = declared.iter().find(|d| matches!(d.1.as_str(), "s8" | "u8" | "s16" | "u16" | "char" | "short"));
    if let Some((first, _, _)) = narrow {
        let mut moved = String::new();
        for (n, kind, _) in declared.iter().filter(|d| d.0 > *first) {
            let record = kind.starts_with("struct") || kind.starts_with(|c: char| c.is_ascii_uppercase()) && !kind.starts_with("M2C_");
            if record && alone(*n) && alone(*first) {
                let (a, b) = (line_of(spans[*n].0), line_end(spans[*n].1));
                moved.push_str(&st(&source[a..b]));
                records.push((a, b, vec![]));
            }
        }
        if !moved.is_empty() {
            let at = line_of(spans[*first].0);
            records.push((at, at, cs(&moved)));
        }
    }

    let mut out: Vec<(Text, Text)> = vec![];
    if !literals.is_empty() && !records.is_empty() {
        let mut both = literals.clone();
        both.extend(records.iter().cloned());
        out.push((cs(FAMILY), edit(source, &both)));
    }
    for edits in [literals, records] {
        if !edits.is_empty() {
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_locals_tightened.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(f64 x) {\n    f64 scale;\n    s16 i;\n    Offsets o;\n\n    scale = 0.8;\n    for (i = 0; i < 5; i++) {\n        g(&o, x * scale);\n    }\n}\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn both_together_then_each() {
        let k = kids(SRC);
        assert_eq!(k.len(), 3, "{k:?}");
        assert_eq!(k[0], "void f(f64 x) {\n    Offsets o;\n    s16 i;\n\n    for (i = 0; i < 5; i++) {\n        g(&o, x * 0.8);\n    }\n}\n");
    }

    #[test]
    fn left_alone() {
        // another type than the literal's, written again, its address taken: only the record moves
        for changed in [SRC.replace("0.8;", "0.8f;"), SRC.replace("g(&o, x * scale);", "scale += x;"), SRC.replace("x * scale", "&scale")] {
            let k = kids(&changed);
            assert_eq!(k.len(), 1, "{k:?}");
            assert!(k[0].contains("scale = 0.8"));
        }
    }
}
