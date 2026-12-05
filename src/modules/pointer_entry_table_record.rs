//! Recover a header followed by pointer entries from a byte-address expression.
//!
//! A typed entry array and the index's operand order can change IDO's final add
//! without staging a temporary or changing the values used to select an entry.
use super::csource::{blank, strip, sub_with};
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "pointer_entry_table_record";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips", "arm", "thumb", "ppc", "x86"],
    directives: false,
    sdk: false,
};

fn text(x: &[char]) -> String { x.iter().collect() }
fn peel(mut x: &[char]) -> &[char] {
    x = strip(x);
    while x.first() == Some(&'(') && close(x, 0, '(', ')') == Some(x.len()) {
        x = strip(&x[1..x.len()-1]);
    }
    x
}
fn split(x: &[char], op: char) -> Vec<&[char]> {
    let x = peel(x);
    let (mut depth, mut at, mut result) = (0i32, 0, vec![]);
    for (i, c) in x.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if *c == op && depth == 0 => { result.push(strip(&x[at..i])); at = i + 1; }
            _ => {},
        }
    }
    result.push(strip(&x[at..]));
    result
}
fn sums<'a>(x: &'a [char], out: &mut Vec<&'a [char]>) {
    let parts = split(x, '+');
    if parts.len() == 1 { out.push(peel(x)); }
    else { for part in parts { sums(part, out); } }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    if re(r"\b(?:volatile|_Atomic|PointerEntries)\b").search(&clean, 0).is_some() { return vec![]; }
    let assignment = re_m(&format!(r"^[ \t]*{IDENT}\s*=(?!=)\s*\(\s*(void|s32|u32|int)\s*\*\s*\*\s*\)\s*([^;\n]+);"));
    let mut result = vec![];
    for hit in finditer(&assignment, &clean, part.opening + 1, part.end) {
        let mut terms = vec![];
        sums(group(&clean, &hit, 2), &mut terms);
        if terms.len() != 3 { continue; }
        let mut base = None;
        let mut prefix = None;
        let mut index = None;
        for term in terms {
            if let Some(m) = re(&format!(r"^\(\s*(?:s8|u8|char)\s*\*\s*\)\s*({IDENT})$")).search(term, 0) {
                base = Some(group(term, &m, 1).to_vec());
            } else if let Some(number) = integer(term) {
                if term.len() > 1 && term[0] == '0' && term[1].is_ascii_digit() { continue; }
                prefix = Some(number);
            }
            else {
                let factors = split(term, '*');
                if factors.len() == 2 && integer(peel(factors[1])) == Some(4) { index = Some(peel(factors[0]).to_vec()); }
            }
        }
        let (Some(base), Some(prefix), Some(index)) = (base, prefix, index) else { continue };
        if prefix <= 0 || prefix > 256 || prefix % 4 != 0 { continue; }
        // Remove only a literal zero comma wrapper, never an effectful expression.
        let index = sub_with(&re(&format!(r"\(\(\s*0\s*,\s*({IDENT})\s*\)\)")), &index,
            |t, m| group(t, m, 1).to_vec());
        if re(&format!(r"\b{IDENT}\s*\(|\)\s*\(|\+\+|--|[=,;{{}}?:\[\]]")).search(&index, 0).is_some() { continue; }
        let b: String = escape(&base).iter().collect();
        let word = re(&format!(r"\b{b}\b"));
        // Retyping the declaration must not change another use of the global.
        if word.find_all(&clean).len() != 2 { continue; }
        let Some(decl) = re_m(&format!(r"^[ \t]*extern\s+(?:s32|u32|int|(?:void|s8|u8|char)\s*\*)\s*{b}\s*;")).search(&clean, 0) else { continue };
        if decl[1].unwrap() > part.opening { continue; }
        let mut indices = vec![text(&index)];
        let parts = split(&index, '+');
        if parts.len() == 2 { indices.push(format!("{} + {}", text(parts[1]), text(parts[0]))); }
        let (start, end) = (hit[4].unwrap(), hit[5].unwrap());
        let (ds, de) = span(&decl, 0);
        let typ = text(group(&clean, &hit, 1));
        let declaration = format!("struct PointerEntries {{ u8 prefix[{prefix}]; {typ} *entries[1]; }};\nextern struct PointerEntries *{};", text(&base));
        for index in indices {
            let candidate = edit(source, &[(ds, de, cs(&declaration)), (start, end, cs(&format!("&{}->entries[{index}]", text(&base))))]);
            if !result.iter().any(|(_, old)| *old == candidate) { result.push((cs(FAMILY), candidate)); }
        }
        if result.len() >= 12 { break; }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function] = args else { return None };
    if name != "pointer_entry_table_record.variants" { return None; }
    Some(list(&variants(&text(source), &text(function)), |(f, s_)| tuple(&[s(f), s(s_)])))
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "extern s32 table;\nvoid select(Row *r) {\n    void **p;\n    p = (void **)((((s8 *)table) + (((r->row * 6) + ((0, r))->column) * 4)) + 8);\n    use(p);\n}\n";
    #[test]
    fn recovers_the_header_and_combines_both_index_orders() {
        let children = variants(&cs(SOURCE), &cs("select"));
        assert_eq!(children.len(), 2);
        let children: Vec<String> = children.into_iter().map(|(_, s)| text(&s)).collect();
        assert!(children[0].contains("u8 prefix[8]; void *entries[1];"));
        assert!(children[0].contains("&table->entries[(r->row * 6) + r->column]"));
        assert!(children[1].contains("&table->entries[r->column + (r->row * 6)]"));
        assert!(!children[1].contains("(0, r)"));
    }
    #[test]
    fn declines_other_uses_effectful_indices_and_bad_offsets() {
        for source in [SOURCE.replace("use(p);", "use(p, table);"), SOURCE.replace("((0, r))", "((next(), r))"), SOURCE.replace("+ 8)", "+ 7)"), SOURCE.replace("+ 8)", "+ 020)"), SOURCE.replace("* 4)", "* 2)"), SOURCE.replace("extern s32", "extern volatile s32")] {
            assert!(variants(&cs(&source), &cs("select")).is_empty(), "{source}");
        }
        assert!(variants(&cs(&SOURCE.replace("((0, r))->column", "(*next)()")), &cs("select")).is_empty());
    }
}
