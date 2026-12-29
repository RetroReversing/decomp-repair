//! interleaved_halfword_tables: two halfword tables two bytes apart, read at one doubled index, as the halves of one word
//! table: `extern s16 cos[]; extern s16 sin[]; i = (a) * 2; .. sin[i] .. cos[i] ..` becomes
//! `extern s32 cos[]; i = (a); .. (s16)cos[i] .. (s16)(cos[i] >> 16) ..`.
//!
//! GCC 2.7.2 reads the halves with the same two `lh`, but allocates the word-table source differently (KMC `-O2`, 544 -> 0).
//! It means the same only for a big-endian target whose tables are two bytes apart and word aligned, so both addresses
//! are worked out from the listing's own `lui` and load words; a little-endian listing prints its words the other way round
//! and shows no `lui` there.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 82,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "interleaved_halfword_tables";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The groups of every match of `pattern` in `text`: where each match starts and ends, and each group's text.
fn matches(pattern: &str, text: &str) -> Vec<(usize, usize, Vec<String>)> {
    let t = cs(text);
    re_m(pattern)
        .find_all(&t)
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|n| st(group(&t, m, n))).collect()))
        .collect()
}

/// The address the target's halfword loads of `symbol` read, from the two instruction words of each.
fn address(asm: &str, symbol: &str) -> Option<i64> {
    let immediates = |part: &str, opcodes: &[u32]| {
        let line = format!(r"/\*\s*[0-9A-Fa-f]+\s+[0-9A-Fa-f]{{8}}\s+([0-9A-F]{{8}})\s*\*/.*%{part}\({symbol}\)");
        let mut found: Vec<i64> = vec![];
        for (_, _, g) in matches(&line, asm) {
            let word = u32::from_str_radix(&g[0], 16).ok()?;
            if !opcodes.contains(&(word >> 26)) {
                return None;
            }
            found.push((word & 0xFFFF) as i64);
        }
        found.dedup();
        (found.len() == 1).then(|| found[0])
    };
    let high = immediates("hi", &[0x0F])?;
    let low = immediates("lo", &[0x21, 0x25])?; // lh, lhu
    Some((high << 16) + low as u16 as i16 as i64)
}

/// `e` of `e * 2` (or `e << 1`), where `e` is a name or one parenthesised group.
fn halved(value: &str) -> Option<String> {
    let found = matches(r"^\s*(.*?)\s*(?:\*\s*2|<<\s*1)\s*$", value);
    let e = found.first()?.2[0].clone();
    let t = cs(&e);
    let one = !matches(&format!(r"^{IDENT}$"), &e).is_empty() || (t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()));
    one.then_some(e)
}

/// The function's reads of the tables at a doubled index, and the edits that halve the index. `None` when a table is
/// used any other way.
struct Uses {
    reads: Vec<(usize, usize, usize, String)>, // start, end, table, index
    edits: Vec<Edit>,
}

fn uses(body: &str, base: usize, tables: [&str; 2]) -> Option<Uses> {
    let [a, b] = tables;
    let text = cs(body);
    let subscript = format!(r"(?<![\w.>])({a}|{b})\s*\[");
    let mut found = Uses { reads: vec![], edits: vec![] };
    let mut indexes: Vec<(String, usize, usize)> = vec![]; // name, scope start, scope end
    let declaration = format!(r"^[ \t]*(?:s32|u32|int|unsigned int)[ \t]+({IDENT})[ \t]*=[ \t]*([^;,{{}}]+);");
    for (start, end, g) in matches(&declaration, body) {
        let Some(e) = halved(&g[1]) else { continue };
        // to the brace that closes the declaration's block
        let mut depth = 0i32;
        let stop = (end..text.len()).find(|&i| {
            depth += (text[i] == '{') as i32 - (text[i] == '}') as i32;
            depth < 0
        })?;
        let scope = st(&text[end..stop]);
        let name = &g[0];
        let mentions = matches(&format!(r"(?<![\w.>]){name}\b"), &scope).len();
        let subscripts = matches(&format!(r"(?<![\w.>])(?:{a}|{b})\s*\[\s*{name}\s*\]"), &scope).len();
        if subscripts == 0 {
            continue;
        }
        if mentions != subscripts {
            return None;
        }
        let at = start + st(&text[start..end]).find('=')?;
        found.edits.push((base + at + 1, base + end - 1, cs(&format!(" {e}"))));
        indexes.push((name.clone(), end, stop));
    }
    for (start, end, g) in matches(&subscript, body) {
        let open = end - 1;
        let stop = close(&text, open, '[', ']')?;
        let inside = st(&text[open + 1..stop - 1]).trim().to_string();
        let index = match indexes.iter().find(|(n, from, to)| *n == inside && start >= *from && start < *to) {
            Some(_) => inside,
            None => halved(&inside)?,
        };
        let before = st(&text[..start]);
        let after = st(&text[stop..]);
        // a value only: not written, stepped or pointed at
        if !matches(r"(?:(?<![\w)\]&])(?&)|\+\+|--)\s*\Z", &before).is_empty()
            || !matches(r"\A\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--|\[|\.|->)", &after).is_empty()
        {
            return None;
        }
        found.reads.push((base + start, base + stop, (g[0] == b) as usize, index));
    }
    Some(found)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let listing = st(asm);
    let clean = st(&part.clean);
    let body = st(&part.clean[part.opening..part.end]);
    let externs = matches(&format!(r"^[ \t]*extern[ \t]+(s16|u16|short|unsigned short)[ \t]+({IDENT})[ \t]*\[[ \t]*\][ \t]*;[ \t]*\n?"), &clean);
    let mut out = vec![];
    for low in &externs {
        for high in &externs {
            let (kind, l, h) = (&low.2[0], &low.2[1], &high.2[1]);
            if l == h || *kind != high.2[0] || out.len() >= 2 {
                continue;
            }
            let (Some(x), Some(y)) = (address(&listing, l), address(&listing, h)) else { continue };
            if x % 4 != 0 || y - x != 2 {
                continue;
            }
            let Some(found) = uses(&body, part.opening, [l, h]) else { continue };
            if ![0, 1].iter().all(|t| found.reads.iter().any(|r| r.2 == *t)) {
                continue;
            }
            // nothing else in the file may name either table
            if [l, h].iter().enumerate().any(|(t, n)| {
                matches(&format!(r"(?<![\w.>]){n}\b"), &clean).len() != 1 + found.reads.iter().filter(|r| r.2 == t).count()
            }) {
                continue;
            }
            let half = if kind.starts_with('u') { "u16" } else { "s16" };
            let mut edits = found.edits;
            for (start, end, table, index) in found.reads {
                let read = if table == 0 { format!("({half})({l}[{index}] >> 16)") } else { format!("({half}){l}[{index}]") };
                edits.push((start, end, cs(&read)));
            }
            edits.push((low.0, low.1, cs(&format!("extern s32 {l}[];\n"))));
            edits.push((high.0, high.1, vec![]));
            let child = edit(source, &edits);
            if child != source {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "interleaved_halfword_tables.variants" => Some(list(&variants(&text(a.first()?), &text(a.get(1)?), &text(a.get(2)?)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "/* 0 80000000 3C058006 */  lui $a1, %hi(gS)\n/* 4 80000004 84A5BB52 */  lh $a1, %lo(gS)($a1)\n\
/* 8 80000008 3C068006 */  lui $a2, %hi(gC)\n/* C 8000000C 84C6BB50 */  lh $a2, %lo(gC)($a2)\n";
    const HEAD: &str = "extern s16 gS[];\nextern s16 gC[];\n\n";

    fn kids(body: &str, asm: &str) -> Vec<String> {
        variants(&cs(&format!("{HEAD}{body}")), &cs("f"), &cs(asm)).iter().map(|(_, t)| st(t)).collect()
    }

    #[test]
    fn halves_two_bytes_apart_become_one_word() {
        let body = "void f(s32 a) {\n    {\n        s32 i = (a & 0xFFF) * 2;\n        x = gS[i];\n        z = gC[i];\n    }\n    w = gS[a * 2];\n}\n";
        let k = kids(body, ASM);
        assert_eq!(k.len(), 1, "{k:?}");
        assert_eq!(
            k[0],
            "extern s32 gC[];\n\nvoid f(s32 a) {\n    {\n        s32 i = (a & 0xFFF);\n        x = (s16)gC[i];\n        z = (s16)(gC[i] >> 16);\n    }\n    w = (s16)gC[a];\n}\n"
        );
    }

    #[test]
    fn declined_without_the_evidence() {
        let body = "void f(s32 a) {\n    x = gS[a * 2];\n    z = gC[a * 2];\n}\n";
        assert_eq!(kids(body, ASM).len(), 1);
        assert!(kids(body, "").is_empty());
        // four bytes apart
        assert!(kids(body, &ASM.replace("BB52", "BB54")).is_empty());
        // a little-endian listing
        assert!(kids(body, &ASM.replace("3C058006", "0680053C")).is_empty());
        // an index that is not doubled, a write, and another use of the index or a table
        assert!(kids("void f(s32 a) {\n    x = gS[a];\n    z = gC[a];\n}\n", ASM).is_empty());
        assert!(kids("void f(s32 a) {\n    gS[a * 2] = 1;\n    z = gC[a * 2];\n}\n", ASM).is_empty());
        assert!(kids("void f(s32 a) {\n    s32 i = a * 2;\n    x = gS[i] + i;\n    z = gC[i];\n}\n", ASM).is_empty());
        assert!(kids("void f(s32 a) {\n    x = gS[a * 2];\n    z = gC[a * 2];\n    keep(gC);\n}\n", ASM).is_empty());
    }
}
