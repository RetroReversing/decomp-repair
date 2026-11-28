//! measured_kmc_pointer_table_guard.py: recover an indexed pointer store and signed masked comparison in KMC output.
//! `None` (keep the Python): `mips::normalized_integer_lines` hands over (a non-ASCII hexadecimal digit in a row).
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, slice};
use super::{cs, escape};

type S = Vec<char>;

fn esc(x: &[char]) -> String { escape(x).iter().collect() }
fn joined(lines: &[S]) -> S { lines.join(&'\n') }

/// `variants(source, name, header, rows)`; `rows` are `(marker, target, candidate)` triples.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[(S, S, S)]) -> Option<Vec<(S, S)>> {
    if !(40..=80).contains(&rows.len()) {
        return Some(vec![]);
    }
    let lefts: Vec<S> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = joined(&normalized_integer_lines(&lefts)?);
    let mut pairs: Vec<Vec<S>> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        pairs.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
    }
    let want = |a: &str, b: &str| pairs.iter().any(|p| p[0] == cs(a) && p[1] == cs(b));
    if !want("slti $v0, $v0, 5", "sltiu $v0, $v0, 5")
        || !want("sll $v0, $v0, 2", "sll $v0, $v0, 4")
        || re(r"andi \$v0, \$v1, 7\nslti \$v0, \$v0, 5").search(&target, 0).is_none()
    {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    part.end = end;
    let body = part.body().to_vec();
    let store_re = re(&format!(
        r"\*\(&(?P<global>{IDENT})\s*\+\s*\(\((?P<index>{IDENT})\s*&\s*0xFFFF\)\s*\*\s*0x64\)\)\s*=\s*(?P<value>{IDENT})\s*;"
    ));
    let cond_re = re(&format!(r"\(\((?P<local>{IDENT})\s*&\s*7\)\s*<\s*5\)"));
    let (Some(condition), Some(store)) = (cond_re.search(&body, 0), store_re.search(&body, 0)) else { return Some(vec![]) };
    if condition[0].unwrap() >= store[0].unwrap() {
        return Some(vec![]);
    }
    let local = group(&body, &condition, cond_re.names["local"]).to_vec();
    let symbol = group(&body, &store, store_re.names["global"]).to_vec();
    let value = group(&body, &store, store_re.names["value"]).to_vec();
    let index = group(&body, &store, store_re.names["index"]).to_vec();
    let (l, sy, n, v) = (esc(&local), esc(&symbol), esc(name), esc(&value));
    let before = slice(&part.clean, 0, part.opening);
    let inside = slice(&part.clean, part.opening, part.end);
    if re(&format!(r"\bu16\s+{l}\s*;")).search(&body, 0).is_none()
        || re(&format!(r"\b{l}\s*=\s*M2C_FIELD\([^;]*\bu16\s*\*\s*,")).search(&body, 0).is_none()
        || re(&format!(r"\bextern\s+M2C_UNK\s+{sy}\s*;")).search(before, 0).is_none()
        || re(&format!(r"\bvoid {n}\(void \*{v}\)\s*$")).search(before, 0).is_none()
        || re(r"\bvolatile\b").search(inside, 0).is_some()
        || re(&format!(
            r"sll \$v0, \$v0, 2\nlui \$at, %hi\({sy}\)\naddu \$at, \$at, \$v0\nsw \$s0, %lo\({sy}\)\(\$at\)"
        ))
        .search(&target, 0)
        .is_none()
    {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let ls: String = local.iter().collect();
    let compare = cs(&format!("(((s16){ls} & 7) < 5)"));
    let address = cs(&format!(
        "*(void **)((char *)&{} + (({} & 0xFFFF) * 0x64)) = {};",
        symbol.iter().collect::<String>(),
        index.iter().collect::<String>(),
        value.iter().collect::<String>()
    ));
    let fixed = edit(
        source,
        &[
            (start + condition[0].unwrap(), start + condition[1].unwrap(), compare),
            (start + store[0].unwrap(), start + store[1].unwrap(), address),
        ],
    );
    Some(vec![(cs("measured_signed_guard_pointer_stride"), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_pointer_table_guard.variants" => {
            let rows: Vec<(S, S, S)> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
