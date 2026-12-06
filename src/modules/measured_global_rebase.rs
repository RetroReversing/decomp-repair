//! measured_global_rebase.py: retain a separately relocated record base in KMC GCC's address register.
//! `resolve` (the Python callable giving a symbol's measured address) is a closure; `rows` are the `row[1]` texts only
//! (the module reads nothing else of a row). Integers beyond 127 bits: `None` (keep the Python).
use super::csource::{blank, find};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, slice_from, span};
use super::wave3_m_util::int0;
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "measured_global_rebase";
const BYTE: &str = r"(?:char|[su]8|(?:un)?signed\s+char)";

type Text = Vec<char>;

fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&x| x == c).count()
}

fn int_(t: &[char]) -> Option<i128> {
    i128::try_from(int0(t).ok()??).ok()
}

/// `_carriers(before)`: locals definitely assigned before the rebase, with ordinary scalar reads.
fn carriers(before: &[char]) -> Vec<Text> {
    let declarations = re(&format!(r"(?<=[;{{}}])\s*(?:s32|u32|int)\s+({IDENT})\s*;"));
    let mut out = vec![];
    for decl in declarations.find_all(before).iter().rev() {
        let name = group(before, decl, 1);
        let prefix = slice(before, 0, decl[0].unwrap());
        if count(prefix, '{') != count(prefix, '}') + 1 {
            continue;
        }
        let n: String = name.iter().collect();
        let pattern = re(&format!(r"(?:\s*[^{{}};]+;)*?\s*{n}\s*=\s*[01]\s*;"));
        if pattern.match_at(slice_from(before, decl[1].unwrap()), 0).is_some() {
            out.push(name.to_vec());
        }
    }
    out
}

fn is_global(symbol: &[char], declarations: &[char], definition: &[char]) -> bool {
    let s: String = symbol.iter().collect();
    re(&format!(r"(?m)^\s*extern\s+{IDENT}\s+{s}\s*;")).search(declarations, 0).is_some()
        && re(&format!(r"(?m)^\s*#\s*define\s+{s}\b")).search(declarations, 0).is_none()
        && re(&format!(r"\b{IDENT}(?:\s+|\s*\*+\s*){s}\s*(?=[;,)=\[])")).search(definition, 0).is_none()
}

/// `variants(source, name, header, rows, *, resolve)`; `resolve = None` is the Python's `resolve=None`.
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[Text],
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
) -> Option<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = vec![];
    let hi = cs("%hi(");
    let Some(resolve) = resolve else { return Some(result) };
    if !rows.iter().any(|r| r.windows(4).any(|w| w == &hi[..])) {
        return Some(result);
    }
    let Some(part) = view(source, name) else { return Some(result) };
    if re(r"\b(?:goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(result);
    }
    let (start, _) = find(source, name)?;
    let definition = slice(&part.clean, start, part.end);
    let mut globals_text = slice(&part.clean, 0, start).to_vec();
    globals_text.push('\n');
    globals_text.extend(blank(header));
    let mut target: Text = vec![];
    let mut first = true;
    for row in rows.iter().filter(|r| !r.is_empty()) {
        if !first {
            target.push('\n');
        }
        first = false;
        let words: Vec<&[char]> = row.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
        target.extend(words.join(&' '));
    }
    let base_pair = re(&format!(
        r"lui (\$\w+),\s*%hi\(({IDENT})\)\naddiu \1,\s*\1,\s*%lo\(\2\)\nlb[u]? \$\w+,\s*-(0x[0-9a-fA-F]+|[1-9][0-9]*)\(\1\)"
    ));
    let assign = re(&format!(
        r"(?<=[;{{}}])\s*({IDENT})\s*=\s*(\((?:s32|u32|int)\s*\*\)\s*\(\s*({IDENT})\s*\+\s*(0x[0-9a-fA-F]+|[1-9][0-9]*)\s*\))\s*;"
    ));
    let decl_end = |t: &[char]| t.to_vec();
    let _ = decl_end;
    for evidence in base_pair.find_all(&target) {
        let symbol = group(&target, &evidence, 2);
        if !is_global(symbol, &globals_text, definition) {
            continue;
        }
        let Some(address) = resolve(symbol) else { continue };
        let distance = int_(group(&target, &evidence, 3))?;
        for hit in finditer(&assign, &part.clean, part.opening + 1, part.end) {
            if int_(group(&part.clean, &hit, 4))? != distance {
                continue;
            }
            let before = slice(&part.clean, part.opening, hit[0].unwrap());
            if count(before, '{') != count(before, '}') + 1 {
                continue;
            }
            let base = group(&part.clean, &hit, 3);
            let b: String = escape(base).iter().collect();
            let decl = re(&format!(r"(?<=[;{{}}])\s*{BYTE}\s*\*\s*{b}\s*;")).search(before, 0);
            let init = re(&format!(r"(?<=[;{{}}])\s*{b}\s*=\s*&\s*({IDENT})\s*;")).find_all(before);
            let Some(decl) = decl else { continue };
            if init.len() != 1 || init[0][0].unwrap() <= decl[0].unwrap() {
                continue;
            }
            let after_init = slice_from(before, init[0][1].unwrap());
            let upto = slice(before, 0, init[0][0].unwrap());
            let reads = re(&format!(r"\b{b}\b")).find_all(after_init).len();
            let derefs = re(&format!(r"\(\s*\*\s*{b}\s*\)")).find_all(after_init).len();
            if count(upto, '{') != count(upto, '}') + 1 || reads != derefs {
                continue;
            }
            let origin_symbol = group(before, &init[0], 1);
            if !is_global(origin_symbol, &globals_text, definition) {
                continue;
            }
            let Some(original) = resolve(origin_symbol) else { continue };
            if address - original != distance {
                continue;
            }
            for carrier in carriers(before) {
                // Unsigned cancellation preserves the address even if the scalar is negative.
                let mut value = cs("(s32 *)((((u32)&");
                value.extend_from_slice(symbol);
                value.extend(cs(") + "));
                value.extend_from_slice(&carrier);
                value.extend(cs(") - "));
                value.extend_from_slice(&carrier);
                value.extend(cs(")"));
                let (rs, re_) = span(&hit, 2);
                result.push((FAMILY.into(), edit(source, &[(rs, re_, value)])));
                if result.len() == 4 {
                    return Some(result);
                }
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_global_rebase.variants" => {
            // The corpus's shape ends `table, present flag`; the app's sends the Python signature's `resolve` alone (`none`, or the table).
            let shaped = a.len() > 5;
            if a.len() < 5 || a[..4].iter().any(|x| *x == "none") || (shaped && a[4] == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Text> = items(a[3]).into_iter().map(|row| text(items(row)[1])).collect();
            let table: Vec<(Text, i128)> = if a[4] == "none" { vec![] } else { items(a[4]) }
                .into_iter()
                .map(|p| {
                    let it = items(p);
                    (text(it[0]), it[1].parse::<i128>().unwrap())
                })
                .collect();
            let resolver = |sym: &[char]| table.iter().find(|(k, _)| k == sym).map(|(_, v)| *v);
            let present = if shaped { a[5] == "1" } else { a[4] != "none" };
            let resolve: Option<&dyn Fn(&[char]) -> Option<i128>> = if present { Some(&resolver) } else { None };
            Some(
                variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, resolve)
                    .map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            )
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::fmt::wire;
    use super::dispatch;

    /// The app sends the Python signature's `resolve` alone: `none` is `resolve=None`, as the corpus's `[]` table with flag 0 is.
    #[test]
    fn the_apps_shape_without_a_symbol_table_is_answered() {
        let (src, name, header) = (wire("void f(void) {}"), wire("f"), wire(""));
        let app = dispatch("measured_global_rebase.variants", &[&src, &name, &header, "[]", "none"]).unwrap();
        let corpus = dispatch("measured_global_rebase.variants", &[&src, &name, &header, "[]", "[]", "0"]).unwrap();
        assert_ne!(app, "ni");
        assert_eq!(app, corpus);
    }
}
