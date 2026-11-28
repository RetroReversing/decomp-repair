//! outer_cursor_entry_copy_repairs.py: an inner loop that reads the outer loop's cursor through a copy taken when
//! the inner loop is entered. `variants(source, name, header='')` (`header` is unused by the Python too).
use super::csource::{find_char, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, lstrip, slice, slice_from, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "outer_cursor_entry_copy";
const LIMIT: usize = 8;
const PREFIX: &str = "__repair_entry_";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_written(x, text)`.
fn written(x: &[char], text: &[char]) -> bool {
    let x = st(&escape(x));
    re(&format!(
        r"(?<![\w.>]){x}\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)|\+\+\s*{x}\b|\b{x}\s*(?:\+\+|--)|--\s*{x}\b|&\s*{x}\b"
    ))
    .search(text, 0)
    .is_some()
}

/// `_kind(clean, opening, x)`.
fn kind(clean: &[char], opening: usize, x: &[char]) -> Option<Text> {
    let rest = slice_from(clean, opening);
    let hit = re_m(&format!(
        r"^[ \t]*((?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*[ \t]*\**)[ \t]*{}[ \t]*;",
        st(&escape(x))
    ))
    .search(rest, 0)?;
    // `' '.join(s.replace('*', ' * ').split()).replace(' * ', ' *')`
    let mut spaced = vec![];
    for &c in group(rest, &hit, 1) {
        if c == '*' {
            spaced.extend([' ', '*', ' ']);
        } else {
            spaced.push(c);
        }
    }
    let mut words: Vec<Text> = vec![];
    let mut cur: Text = vec![];
    for c in spaced {
        if crate::scan::py_isspace(c) {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    let joined = words.iter().map(|w| st(w)).collect::<Vec<_>>().join(" ");
    let k = joined.replace(" * ", " *");
    if re(r"\b(?:volatile|struct|union|enum|register)\b").search(&cs(&k), 0).is_some() || k.contains('[') {
        return None;
    }
    Some(cs(&k))
}

/// `_block_head(clean, at)`: just after the `{` of the innermost block that holds `at`.
fn block_head(clean: &[char], at: usize) -> Option<usize> {
    let mut depth = 0;
    for pos in (0..at.min(clean.len())).rev() {
        if clean[pos] == '}' {
            depth += 1;
        } else if clean[pos] == '{' {
            if depth == 0 {
                return Some(pos + 1);
            }
            depth -= 1;
        }
    }
    None
}

fn leading_blank(t: &[char]) -> Text {
    t.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if super::pattern_repairs::contains(&part.clean, PREFIX) {
        return vec![];
    }
    let clean = &part.clean;
    let spans = loops_of(clean, part.opening, part.end);
    let mut pairs = vec![];
    for &o in &spans {
        for &i in &spans {
            if o.0 < i.0 && i.1 <= o.1 {
                pairs.push((o, i));
            }
        }
    }
    let ident = re(IDENT);
    let mut out: Vec<Text> = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    for (outer, inner) in pairs {
        let mut outside = slice(clean, outer.0, inner.0).to_vec();
        outside.extend_from_slice(slice(clean, inner.1, outer.1));
        let inside = slice(clean, inner.0, inner.1);
        let mut names: Vec<Text> = vec![];
        for m in ident.find_all(inside) {
            let w = inside[m[0].unwrap()..m[1].unwrap()].to_vec();
            if !names.contains(&w) {
                names.push(w);
            }
        }
        for x in names {
            if seen.contains(&x) || !written(&x, &outside) || written(&x, inside) {
                continue;
            }
            let Some(k) = kind(clean, part.opening, &x) else { continue };
            let xs = st(&escape(&x));
            let reads = re(&format!(r"(?<![\w.>]){xs}\b"));
            if reads.search(inside, 0).is_none() {
                continue;
            }
            let mut local = cs(PREFIX);
            local.extend_from_slice(&x);
            let replaced = sub(&reads, slice(source, inner.0, inner.1), &local);
            let mut dtext = cs("\n  ");
            dtext.extend_from_slice(&k);
            if !k.ends_with(&['*']) {
                dtext.push(' ');
            }
            dtext.extend_from_slice(&local);
            dtext.push(';');
            let decl: Edit = (part.opening + 1, part.opening + 1, dtext);
            let head = block_head(clean, inner.0);
            let line = (clean[..inner.0.min(clean.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)) as usize;
            let between = slice(clean, line, inner.0);
            let alone = lstrip(rstrip(between)).is_empty();
            let indent = if alone { leading_blank(between) } else { cs("  ") };
            let mut places: Vec<(usize, Text)> = vec![];
            if let Some(h) = head {
                if h > outer.0 {
                    let at = (find_char(clean, '\n', h) + 1) as usize;
                    let lead = leading_blank(slice_from(clean, at));
                    places.push((at, if lead.is_empty() { indent.clone() } else { lead }));
                }
            }
            places.push((if alone { line } else { inner.0 }, indent.clone()));
            for (at, pad) in places {
                let mut ins = pad;
                ins.extend_from_slice(&local);
                ins.extend(cs(" = "));
                ins.extend_from_slice(&x);
                ins.extend(cs(";\n"));
                out.push(edit(source, &[decl.clone(), (at, at, ins), (inner.0, inner.1, replaced.clone())]));
            }
            seen.insert(x);
        }
    }
    let mut result: Vec<Text> = vec![];
    for t in out {
        if t != source && !result.contains(&t) {
            result.push(t);
        }
    }
    let _ = finditer;
    result.into_iter().take(LIMIT).map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "outer_cursor_entry_copy_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
