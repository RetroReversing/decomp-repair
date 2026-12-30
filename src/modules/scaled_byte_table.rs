//! scaled_byte_table.py: a byte array indexed by `i * 2` or `i * 4` retyped as the table of that element.
//! `variants` answers `None` ("keep the Python") where Python would raise: an `_element` whose first alternative matches
//! with an empty group 1 (`None.strip()` in Python).
use super::csource::blank;
use super::pattern_repairs::{close, close_paren, group, re, re_m, rstrip, slice, span};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;
use crate::pyre::DOTALL;
use crate::scan::py_isalnum;

type Text = Vec<char>;

const FAMILY: &str = "scaled_byte_table_element";
const LIMIT: usize = 6;

/// `_group(text)`: the whole text is one bracket group.
fn is_group(text: &[char]) -> bool {
    text.first() == Some(&'(') && close_paren(text, 0) == Some(text.len())
}

/// `_primary(text)`: one operand with its casts, members, calls and subscripts.
fn primary(text: &[char]) -> bool {
    if is_group(text) {
        return true;
    }
    let head = re(r"(?:\([A-Za-z_][\w \t*]*\)\s*)?\w+").match_at(text, 0);
    let Some(head) = head else { return false };
    let member = re(r"\s*(?:\.|->)\s*\w+");
    let mut at = head[1].unwrap();
    while at < text.len() {
        if let Some(step) = member.match_at(text, at) {
            at = step[1].unwrap();
        } else if text[at] == '(' || text[at] == '[' {
            at = close(text, at, text[at], if text[at] == '(' { ')' } else { ']' }).unwrap_or(text.len() + 1);
        } else {
            return false;
        }
    }
    at == text.len()
}

/// `_element(inner, table)`: `(index, size)`; `Err` where Python raises.
fn element(inner: &[char], table: &str) -> Result<Option<(Text, u32)>, ()> {
    let inner = strip(inner);
    let pat = format!(r"(?:{table}[ \t]*\+(.*)|(.*)\+[ \t]*{table})");
    let Some(other) = fullmatch(&[&cs(&pat)], DOTALL, inner) else { return Ok(None) };
    let product: Text = if other[2].is_some() {
        let g = group(inner, &other, 1);
        if g.is_empty() {
            return Err(());
        }
        g.to_vec()
    } else {
        group(inner, &other, 2).to_vec()
    };
    let product = strip(&product).to_vec();
    if !is_group(&product) {
        return Ok(None);
    }
    let inside = strip(slice(&product, 1, product.len() - 1)).to_vec();
    let Some(scaled) = fullmatch(&[&cs(r"(.*\S)\s*\*\s*([24])")], DOTALL, &inside) else { return Ok(None) };
    let first = group(&inside, &scaled, 1);
    if !primary(first) {
        return Ok(None);
    }
    let index = if is_group(first) { strip(slice(first, 1, first.len() - 1)).to_vec() } else { first.to_vec() };
    let size = group(&inside, &scaled, 2)[0].to_digit(10).unwrap();
    Ok(Some((index, size)))
}

/// `_uses(body, table)`: `(start, end, index, size)` for every use, `Ok(None)` when one use is of another form.
fn uses(body: &[char], table: &str) -> Result<Option<Vec<(usize, usize, Text, u32)>>, ()> {
    let clean = blank(body);
    let word = re(&format!(r"\b{table}\b"));
    let mut found = vec![];
    for opening in re(r"\*[ \t]*\(").find_all(&clean) {
        let (os, oe) = span(&opening, 0);
        let before = rstrip(&clean[..os]);
        if let Some(&last) = before.last() {
            if py_isalnum(last) || "_)]".contains(last) {
                continue;
            }
        }
        let start = oe - 1;
        let Some(end) = close_paren(&clean, start) else { continue };
        if word.search(&clean[start..end], 0).is_none() {
            continue;
        }
        if let Some((index, size)) = element(slice(body, start + 1, end - 1), table)? {
            found.push((os, end, index, size));
        }
    }
    let sizes: std::collections::BTreeSet<u32> = found.iter().map(|f| f.3).collect();
    if found.len() != word.find_all(&clean).len() || sizes.len() != 1 {
        return Ok(None);
    }
    Ok(Some(found))
}

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: "scaled_byte_table",
    families: &["scaled_byte_table_element"],
    needs: &["source", "name", "header", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// Whether the listing loads or stores `table` `size` bytes at a time, and no other width: an index alone does not say
/// the element is that wide. A register given the table's address carries it through `addu` and `move`.
fn loads(asm: &[char], table: &str, size: u32) -> bool {
    let listing: String = asm.iter().collect();
    let (lo, plus) = (format!("%lo({table})"), format!("%lo({table} "));
    let mut held: Vec<String> = vec![];
    let mut widths: Vec<u32> = vec![];
    for line in listing.lines() {
        let code = line.rsplit("*/").next().unwrap_or("").trim();
        let words: Vec<&str> = code.split([' ', ',', '\t']).filter(|w| !w.is_empty()).collect();
        let (Some(&op), Some(&to)) = (words.first(), words.get(1)) else { continue };
        let width = match op {
            "lb" | "lbu" | "sb" => Some(1),
            "lh" | "lhu" | "sh" => Some(2),
            "lw" | "sw" | "lwc1" | "swc1" => Some(4),
            _ => None,
        };
        let symbol = code.contains(&lo) || code.contains(&plus);
        let through = words.get(2).and_then(|w| w.split_once('(')).map(|(_, r)| r.trim_end_matches(')'));
        if let Some(width) = width {
            if symbol || through.is_some_and(|r| held.iter().any(|h| h == r)) {
                widths.push(width);
            }
        }
        let carries = matches!(op, "addu" | "daddu" | "move" | "or") && words[2..].iter().any(|w| held.iter().any(|h| h == w));
        if op.starts_with('s') && width.is_some() || op.starts_with('b') || op.starts_with('j') {
            continue;
        }
        held.retain(|h| h != to);
        if carries || symbol && matches!(op, "addiu" | "daddiu" | "ori") {
            held.push(to.to_string());
        }
    }
    !widths.is_empty() && widths.iter().all(|&w| w == size)
}

/// `variants(source, name, header='', asm='')`; `None`: keep the Python.
pub fn variants(source: &[char], _name: &[char], header: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let mut result = vec![];
    let declared_re = re_m(
        r"^extern[ \t]+(?:(?:unsigned|signed)[ \t]+char|char|u8|s8)[ \t]+([A-Za-z_]\w*)[ \t]*\[[ \t]*\][ \t]*;",
    );
    for declared in declared_re.find_all(source) {
        let table: String = group(source, &declared, 1).iter().collect();
        let (ds, de) = span(&declared, 0);
        if !header.is_empty() && re(&format!(r"\b{table}\b")).search(header, 0).is_some() {
            continue;
        }
        let body = &source[de..];
        let Some(found) = uses(body, &table).ok()? else { continue };
        if !loads(asm, &table, found[0].3) {
            continue;
        }
        let mut rewritten: Text = vec![];
        let mut last = 0;
        for (start, end, index, _) in &found {
            rewritten.extend_from_slice(&body[last..*start]);
            rewritten.extend(table.chars());
            rewritten.push('[');
            rewritten.extend_from_slice(index);
            rewritten.push(']');
            last = *end;
        }
        rewritten.extend_from_slice(&body[last..]);
        let kinds: &[&str] = if found[0].3 == 2 { &["u16", "s16"] } else { &["s32"] };
        for kind in kinds {
            let mut t = source[..ds].to_vec();
            t.extend(format!("extern {kind} {table}[];").chars());
            t.extend_from_slice(&rewritten);
            result.push((FAMILY.to_string(), t));
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_byte_table.variants" => match variants(&text(a[0]), &text(a[1]), &text(a[2]), &if a.len() > 3 { text(a[3]) } else { vec![] }) {
            None => Some("ni".into()),
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listing_says_how_wide_the_table_is() {
        let src = cs("extern char D_1[];\nvoid f(s32 i) {\n    g(*(D_1 + (i * 4)));\n}\n");
        let made = |asm: &str| variants(&src, &cs("f"), &[], &cs(asm)).unwrap().len();
        assert_eq!((made("lw $t0, %lo(D_1)($at)\n"), made("lbu $t0, %lo(D_1)($at)\n"), made("")), (1, 0, 0));
        assert_eq!(made("sw $t0, %lo(D_1)($at)\n"), 1);
        assert_eq!(made("addiu $v1, $v1, %lo(D_1)\naddu $t1, $t0, $v1\nlw $t2, 0x0($t1)\n"), 1);
        assert_eq!(made("addiu $v1, $v1, %lo(D_1)\nlbu $t2, 0x0($v1)\n"), 0);
        assert_eq!(made("addiu $v1, $v1, %lo(D_1)\nlui $v1, 0x8000\nlw $t2, 0x0($v1)\n"), 0);
    }
}
