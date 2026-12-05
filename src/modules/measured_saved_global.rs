//! measured_saved_global.py: recover a previous global pointer saved across a replacement.
//! `resolve` is the Python keyword-only callback (name -> address or None); here a closure. `None` for `resolve` answers
//! `[]` as the Python does. Domain: an offset that Python's `int(..., 0)` rejects (a decimal with a leading zero) or that exceeds
//! 2^100 makes `variants` answer `None` (keep the Python), when it is reached.
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, Edit};
use super::wave3_m_util::{grp, int0, span};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "measured_saved_global";

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut in_word = false;
    for &c in t {
        if py_isspace(c) {
            in_word = false;
        } else {
            if !in_word && !out.is_empty() {
                out.push(' ');
            }
            out.push(c);
            in_word = true;
        }
    }
    out
}

fn joined(rows: &[Row], side: usize) -> Text {
    let mut out: Text = vec![];
    let mut first = true;
    for r in rows {
        let t = if side == 0 { &r.1 } else { &r.2 };
        if t.is_empty() {
            continue;
        }
        if !first {
            out.push('\n');
        }
        first = false;
        out.extend(squeeze(t));
    }
    out
}

/// `variants(source, name, header, rows, *, resolve=None)`; `None`: see the domain note at the top.
pub fn variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[Row],
    resolve: Option<&dyn Fn(&[char]) -> Option<i128>>,
) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    let target = joined(rows, 0);
    let candidate = joined(rows, 1);
    let load_re = re(&format!(r"lui \$v1, %hi\((?P<symbol>{IDENT})\)\nlw \$v1, %lo\((?P=symbol)\)\(\$v1\)"));
    let store_re = re(&format!(
        r"lui \$at, %hi\((?P<symbol>{IDENT})\)\nsw \$v0, %lo\((?P=symbol)\)\(\$at\)\nlui \$at, %hi\((?P<saved>{IDENT})\)\nsw \$v1, %lo\((?P=saved)\)\(\$at\)"
    ));
    let (load, store) = (load_re.search(&target, 0), store_re.search(&target, 0));
    let (Some(load), Some(store)) = (load, store) else { return none };
    let load_symbol = grp(&target, &load, 1).unwrap().to_vec();
    if load_symbol != grp(&target, &store, 1).unwrap() || load_re.search(&candidate, 0).is_some() || store_re.search(&candidate, 0).is_none() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let (start, _) = find(source, name)?;
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let sym_esc: String = escape(&load_symbol).iter().collect();
    if re(&format!(r"\b{sym_esc}\b")).search(&both, 0).is_some() {
        return none;
    }
    let pattern = re(&format!(
        r"M2C_FIELD\(\s*&\s*(?P<base>{IDENT})\s*,\s*M2C_UNK\s*\*\*\s*,\s*(?P<offset>0x[0-9a-fA-F]+|\d+)\s*\)\s*=\s*&\s*(?P<new>{IDENT})\s*;\s*(?P<saved>{IDENT})\s*=\s*(?P<temp>{IDENT})\s*;\s*(?P=temp)\s*=\s*M2C_FIELD\(\s*&\s*(?P=base)\s*,\s*M2C_UNK\s*\*\*\s*,\s*(?P=offset)\s*\)\s*;"
    ));
    let body = part.body().to_vec();
    let matches = finditer(&pattern, &body, 0, body.len());
    if matches.len() != 1 {
        return none;
    }
    let m = &matches[0];
    let g = |n: usize| grp(&body, m, n).unwrap().to_vec();
    let (base, offset, new, saved, temp) = (g(1), g(2), g(3), g(4), g(5));
    let temp_esc: String = escape(&temp).iter().collect();
    if saved != grp(&target, &store, 2).unwrap()
        || re(&format!(r"\b{temp_esc}\b")).find_all(&body).len() != 3
        || re(&format!(r"\bM2C_UNK\s*\*\s*{temp_esc}\s*;")).search(&body, 0).is_none()
    {
        return none;
    }
    let (b, sy) = (resolve(&base), resolve(&load_symbol));
    let (Some(b), Some(sy)) = (b, sy) else { return none };
    let off = match int0(&offset) {
        Ok(Some(v)) if v <= 1u128 << 100 => v as i128,
        _ => return None,
    };
    if sy != b + off {
        return none;
    }
    let (ms, me) = span(m, 0);
    if re(r"[/#]").search(&body[ms..me], 0).is_some() {
        return none;
    }
    let (sym, n, sv, t) = (load_symbol.iter().collect::<String>(), new.iter().collect::<String>(), saved.iter().collect::<String>(), temp.iter().collect::<String>());
    let replacement = cs(&format!("{t} = {sym};\n    {sym} = &{n};\n    {sv} = {t};"));
    let edits: Vec<Edit> = vec![
        (start, start, cs(&format!("extern M2C_UNK *{sym};\n"))),
        (part.opening + 1 + ms, part.opening + 1 + me, replacement),
    ];
    Some(vec![(cs(FAMILY), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_saved_global.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            // `resolve` travels as a list of [name, address] pairs (a dict); `none` is no callback.
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none").then(|| {
                items(a[4]).iter().map(|e| { let p = items(e); (text(p[0]), p[1].parse::<i128>().unwrap()) }).collect()
            });
            let f = |n: &[char]| table.as_ref().unwrap().iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, if table.is_some() { Some(&f) } else { None });
            let Some(r) = r else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
