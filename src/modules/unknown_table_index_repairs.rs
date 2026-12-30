//! unknown_table_index_repairs.py: a table of unknown type indexed by bytes (`*(t + &D)`, `t = i * 2`) as the array it is.
//! A symbol the target loads as a float (`lwc1`/`ldc1`) is `f32`/`f64` here too: with no entry for them the module
//! answered `ni`, and the old Python's `KeyError` stopped every other family on the source. Temporaries are dropped in sorted order (the Python walks a set); they only differ when
//! one temporary's index expression names another.
use super::csource::{blank, find, strip};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::loop_address_hoist_repairs::straight_path;
use super::symbol_width_repairs::accesses;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "unknown_table_index";

fn size(t: &str) -> Option<usize> {
    match t { "f64" => Some(8), "f32" | "s32" | "u32" => Some(4), "s16" | "u16" => Some(2), "s8" | "u8" => Some(1), _ => None }
}

/// `_drop_unread(text, name, used)`; `None` where the Python raises.
fn drop_unread(mut text: Text, name: &[char], used: &BTreeSet<Text>) -> Option<Text> {
    for var in used {
        let v: String = var.iter().collect();
        let clean2 = blank(&text);
        let span2 = find(&text, name)?;
        let o2 = (span2.0..span2.1.min(clean2.len())).find(|&i| clean2[i] == '{')?;
        let e2 = close(&clean2, o2, '{', '}')?;
        let region = slice(&clean2, o2, e2);
        if re(&format!(r"(?<![\w.>]){v}\b")).find_all(region).len() != 2 { continue; }
        let line = re_m(&format!(r"^[ \t]*{v}\s*=(?!=)[^;]*;[ \t]*\n")).search(region, 0);
        let decl = re_m(&format!(r"^[ \t]*[\w ]+?\s+{v}\s*;[ \t]*\n")).search(region, 0);
        if let (Some(line), Some(decl)) = (line, decl) {
            let mut found = vec![(line[0].unwrap(), line[1].unwrap()), (decl[0].unwrap(), decl[1].unwrap())];
            found.sort_by_key(|f| std::cmp::Reverse(f.0));
            for (s, e) in found {
                let mut out = text[..o2 + s].to_vec();
                out.extend_from_slice(slice_from(&text, o2 + e));
                text = out;
            }
        }
    }
    Some(text)
}

/// Whether `index`, computed at `from`, reads the same at `to`: nothing between writes a name in it, and a name the
/// function does not declare crosses no call.
fn still(head: &[char], body: &[char], index: &[char], from: usize, to: usize) -> bool {
    if !straight_path(body, from, to) {
        return false;
    }
    let between = &body[from..to];
    re(IDENT).find_all(index).iter().all(|m| {
        let n: String = group(index, m, 0).iter().collect();
        if size(&n).is_some() {
            return true;
        }
        let written = re(&format!(r"(?<![\w.>]){n}\s*(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{n}\b"));
        let declared = re(&format!(r"\b(?!return\b)[A-Za-z_]\w*[\s*]+{n}\s*[;,)=\[]"));
        written.search(between, 0).is_none()
            && (declared.search(head, 0).is_some() || declared.search(body, 0).is_some()
                || re(&format!(r"\b(?!(?:if|while|for|switch|sizeof)\b){IDENT}\s*\(")).search(between, 0).is_none())
    })
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() { return Some(vec![]); }
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|&e| e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let mut outside = slice(&clean, 0, span.0).to_vec();
    outside.extend_from_slice(slice_from(&clean, span.1));
    let unknown: BTreeSet<Text> = finditer(&re_m(&format!(r"^[ \t]*extern\s+M2C_UNK\s+({IDENT})\s*;")), &outside, 0, outside.len())
        .iter().map(|m| group(&outside, m, 1).to_vec()).collect();
    let body = slice(&clean, opening, end);
    let mut scaled: Vec<(Text, (Text, usize))> = vec![];
    let mut ends: Vec<(Text, usize)> = vec![];
    let scale_re = re_m(&format!(r"^[ \t]*(?P<t>{IDENT})\s*=(?!=)\s*(?P<e>[^;{{}}]+?)\s*\*\s*(?P<k>[124])\s*;"));
    for m in finditer(&scale_re, body, 0, body.len()) {
        let t = group(body, &m, 1).to_vec();
        let ts: String = t.iter().collect();
        if re(&format!(r"(?<![\w.>]){ts}\s*=(?!=)")).find_all(body).len() == 1 {
            let e = strip(slice(source, opening + m[4].unwrap(), opening + m[5].unwrap())).to_vec();
            let k: usize = group(body, &m, 3).iter().collect::<String>().parse().ok()?;
            scaled.retain(|(n, _)| *n != t);
            scaled.push((t, (e, k)));
            ends.retain(|(n, _)| *n != scaled.last().unwrap().0);
            ends.push((scaled.last().unwrap().0.clone(), m[1].unwrap()));
        }
    }
    let hit_re = re(&format!(
        r"\*\s*\(\s*(?:(?P<t1>{IDENT})\s*\+\s*&\s*(?P<s1>{IDENT})|(?&)\s*(?P<s2>{IDENT})\s*\+\s*(?P<t2>{IDENT}))\s*\)"
    ));
    let mut hits = vec![];
    for hit in finditer(&hit_re, body, 0, body.len()) {
        let (var, symbol) = if hit[2].is_some() {
            (group(body, &hit, 1).to_vec(), group(body, &hit, 2).to_vec())
        } else {
            (group(body, &hit, 4).to_vec(), group(body, &hit, 3).to_vec())
        };
        if !unknown.contains(&symbol) { continue; }
        let Some((_, (index, _))) = scaled.iter().find(|(n, _)| *n == var) else { continue };
        let from = ends.iter().find(|(n, _)| *n == var).map_or(body.len(), |e| e.1);
        if still(&clean[span.0..opening], body, index, from, hit[0].unwrap()) { hits.push((hit, var, symbol)); }
    }
    if hits.is_empty() { return Some(vec![]); }
    let mut result: Vec<(String, Text)> = vec![];
    for sign in ['u', 's'] {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut used: BTreeSet<Text> = BTreeSet::new();
        for (hit, var, symbol) in &hits {
            let (index, k) = &scaled.iter().find(|(n, _)| n == var).unwrap().1;
            let named = accesses(asm, &symbol.iter().collect::<String>());
            let mut kinds: Vec<&str> = vec![];
            for t in &named {
                let sz = size(t)?;
                if sz == *k && !kinds.contains(t) { kinds.push(t); }
            }
            if !named.is_empty() && kinds.is_empty() { continue; }
            let kind: String = if kinds.is_empty() {
                format!("{sign}{}", 8 * k)
            } else {
                kinds.iter().find(|t| t.starts_with(sign)).or(kinds.first()).unwrap().to_string()
            };
            let sym: String = symbol.iter().collect();
            let idx: String = index.iter().collect();
            edits.push((opening + hit[0].unwrap(), opening + hit[1].unwrap(), cs(&format!("(({kind} *) &{sym})[{idx}]"))));
            used.insert(var.clone());
        }
        if edits.is_empty() { continue; }
        let mut text = source.to_vec();
        edits.sort();
        for (a, b, new) in edits.into_iter().rev() {
            let mut o = slice(&text, 0, a).to_vec();
            o.extend(new);
            o.extend_from_slice(slice_from(&text, b));
            text = o;
        }
        let text = drop_unread(text, name, &used)?;
        if !result.iter().any(|(_, t)| *t == text) { result.push((FAMILY.to_string(), text)); }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "unknown_table_index_repairs.variants" => {
            let ffi = is_ffi(a);
            if a.len() != 3 { return Some("ni".into()); }
            let (Some(source), Some(fname), Some(asm)) = (str_arg(a[0], ffi), str_arg(a[1], ffi), str_arg(a[2], ffi)) else { return Some("ni".into()) };
            Some(variants(&source, &fname, &asm).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_float_loaded_symbol_is_answered_not_refused() {
        let source = cs("extern M2C_UNK D;\nf32 f(s32 a) {\n    s32 t;\n    t = a * 2;\n    return *(&D + t);\n}\n");
        let asm = cs("lui $at, %hi(D)\nlwc1 $f2, %lo(D)($at)\n");
        assert_eq!(variants(&source, &cs("f"), &asm), Some(vec![]));
        let source = cs("extern M2C_UNK D;\nf32 f(s32 a) {\n    s32 t;\n    t = a * 4;\n    return *(&D + t);\n}\n");
        let made = variants(&source, &cs("f"), &asm).unwrap();
        assert!(made[0].1.iter().collect::<String>().contains("return ((f32 *) &D)[a];"));
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn an_index_that_changed_is_not_read_again() {
        let src = "extern M2C_UNK T;\nvoid f(void) {\n    s32 t;\n\n    t = D * 4;\n    *(&T + t) = 0;\n}\n";
        let kids = |s: &str| variants(&cs(s), &cs("f"), &cs("nop\n")).unwrap().len();
        assert!(kids(src) > 0);
        assert_eq!(kids(&src.replace("    *(&T", "    D += 1;\n    *(&T")), 0);
        assert_eq!(kids(&src.replace("    *(&T", "    g();\n    *(&T")), 0);
    }
}
