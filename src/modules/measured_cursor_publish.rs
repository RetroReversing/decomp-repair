//! measured_cursor_publish.py: recover a relocated cursor advance and the order of a guard's equal initializers (and the
//! adjacent word-store order and the captured command cursor). Complete; `None` (`ni`) only where an `int(x, 0)` literal
//! does not fit 128 bits (keep the Python). A row is `(index, target, candidate)`; only the last two are read.
use super::compiler_phase_repairs::fresh;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::loaded_byte_repairs::declarators;
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::wave3_m_util::{fullmatch, int0, sub};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Row = [Text; 3];

const FAMILY: &str = "measured_cursor_publish";
const ZERO_FAMILY: &str = "measured_equal_zero_initializers";
const REG: &str = r"\$\w+";
const IMM: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9][0-9]*)";
const SCALAR: &str = r"(?:s32|u32|int|unsigned\s+int)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn auto(t: &[char]) -> Option<i128> {
    int0(t).ok()?.and_then(|v| i128::try_from(v).ok())
}

/// `fullmatch` of one pattern, as the captures of `pattern`'s groups.
fn full(pattern: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(pattern)], 0, t)
}

fn bad_prefix_end(clean: &[char], at: usize) -> bool {
    !matches!(rstrip(slice(clean, 0, at)).last(), Some(';' | '{' | '}') | None)
}

/// `_cursor_sites(rows)`: `(global, step)` for each missing increment beside the same relocation and store in both builds.
fn cursor_sites(rows: &[Row]) -> Option<BTreeSet<(Text, i128)>> {
    let advance = format!(r"addiu ({REG}), \1, ({IMM})");
    let store = format!(r"sw ({REG}), %lo\(({IDENT})\)\(\$at\)");
    let mut out = BTreeSet::new();
    for k in 0..rows.len().saturating_sub(2) {
        let (first, high, st3) = (&rows[k], &rows[k + 1], &rows[k + 2]);
        let adv = full(&advance, &first[1]);
        let wanted = full(&store, &st3[1]);
        let actual = full(&store, &st3[2]);
        let (Some(adv), Some(wanted), Some(actual)) = (adv, wanted, actual) else { continue };
        if !first[2].is_empty() {
            continue;
        }
        let g = |t: &Text, m: &Vec<Option<usize>>, n: usize| group(t, m, n).to_vec();
        let global = g(&st3[1], &wanted, 2);
        if g(&first[1], &adv, 1) != g(&st3[1], &wanted, 1) || global != g(&st3[2], &actual, 2) || high[1] != high[2] || st(&high[1]) != format!("lui $at, %hi({})", st(&global)) {
            continue;
        }
        out.insert((global, auto(group(&first[1], &adv, 2))?));
    }
    Some(out)
}

fn publish(source: &[char], part: &View, rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let sites = cursor_sites(rows)?;
    if sites.is_empty() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let pattern = re(&format!(
        r"(?<=[;{{}}])\s*(?P<global>{IDENT})\s*=\s*(?P<cursor>{IDENT})\s*;\s*{IDENT}\s*=\s*{IDENT}\s*;\s*(?P=cursor)\s*\+=\s*(?P<step>{IMM})\s*;\s*{IDENT}\s*\([^;{{}}]*\)\s*;"
    ));
    let mut result = vec![];
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let g = |k: &str| group(clean, &m, pattern.names[k]).to_vec();
        let (symbol, cursor, step) = (g("global"), g("cursor"), g("step"));
        let value = auto(&step)?;
        if !sites.contains(&(symbol.clone(), value)) || value == 0 {
            continue;
        }
        let head = &clean[..part.opening];
        if re_m(&format!(r"^\s*extern\s+void\s*\*\s*(?:volatile\s+)?{}\s*;", esc(&symbol))).search(head, 0).is_none() {
            continue;
        }
        if declarators(clean, &symbol).len() != 1
            || declarators(clean, &cursor).len() != 1
            || re(&format!(r"(?<=[;{{}}])\s*void\s*\*\s*{}\s*;", esc(&cursor))).search(slice(clean, part.opening, m[0].unwrap()), 0).is_none()
        {
            continue;
        }
        let (a, b) = span(&m, pattern.names["cursor"]);
        let mut repl = cursor.clone();
        repl.extend(cs(" + "));
        repl.extend(step);
        result.push((FAMILY.to_string(), edit(source, &[(a, b, repl)])));
    }
    result.truncate(4);
    Some(result)
}

fn zero_orders(source: &[char], part: &View, rows: &[Row]) -> Vec<(String, Text)> {
    let zero = r"move (\$a[123]), \$zero";
    let mut pairs: Vec<(Text, Text)> = vec![];
    for r in rows {
        if let (Some(a), Some(b)) = (full(zero, &r[1]), full(zero, &r[2])) {
            let (x, y) = (group(&r[1], &a, 1).to_vec(), group(&r[2], &b, 1).to_vec());
            if x != y {
                pairs.push((x, y));
            }
        }
    }
    if !pairs.iter().any(|(a, b)| pairs.contains(&(b.clone(), a.clone()))) {
        return vec![];
    }
    let clean = &part.clean;
    let initializers = re(&format!(
        r"(?<=[;{{}}])\s*({IDENT})\s*=\s*0\s*;\s*if\s*\(\s*{IDENT}\s*&\s*{IMM}\s*\)\s*\{{\s*({IDENT})\s*=\s*0\s*;(?:\s*{IDENT}\s*=\s*{IMM}\s*;){{0,3}}\s*goto\s+({IDENT})\s*;\s*\}}\s*if\s*\(\s*{IDENT}\s*&\s*{IMM}\s*\)\s*\{{\s*return\s*;\s*\}}\s*\{{"
    ));
    let mut result = vec![];
    for m in finditer(&initializers, clean, part.opening + 1, part.end) {
        let (outer, inner, label) = (group(clean, &m, 1).to_vec(), group(clean, &m, 2).to_vec(), group(clean, &m, 3).to_vec());
        if outer == inner {
            continue;
        }
        let any_ref = re(&format!(r"\b(?:{}|{})\b", esc(&outer), esc(&inner)));
        let guard = slice(clean, m[0].unwrap(), m[1].unwrap());
        if any_ref.find_all(guard).len() != 2 {
            continue;
        }
        let before = slice(clean, part.opening, m[0].unwrap());
        let all_declared = [&outer, &inner].iter().all(|n| re(&format!(r"(?<=[;{{}}])\s*(?:register\s+)?{SCALAR}\s+{}\s*;", esc(n))).search(before, 0).is_some());
        if !all_declared || re(&format!(r"(?&)\s*\(*\s*(?:{}|{})\b", esc(&outer), esc(&inner))).search(part.body(), 0).is_some() {
            continue;
        }
        let after = slice(clean, m[1].unwrap(), part.end);
        let mut needle = label.clone();
        needle.push(':');
        let reset = match (0..after.len()).find(|&i| after[i..].starts_with(&needle[..])) {
            Some(p) => &after[..p],
            None => after,
        };
        if re(r"[{}]|\b(?:goto|return|if|switch|for|while)\b").search(reset, 0).is_some() {
            continue;
        }
        let assigns: Vec<Text> = re(&format!(r"\b({}|{})\s*=\s*{IMM}\s*;", esc(&outer), esc(&inner))).find_all(reset).iter().map(|a| group(reset, a, 1).to_vec()).collect();
        let set: BTreeSet<&Text> = assigns.iter().collect();
        let want: BTreeSet<&Text> = [&outer, &inner].into_iter().collect();
        if set != want || assigns.len() != any_ref.find_all(reset).len() {
            continue;
        }
        let (o, i) = (span(&m, 1), span(&m, 2));
        result.push((ZERO_FAMILY.to_string(), edit(source, &[(o.0, o.1, inner.clone()), (i.0, i.1, outer.clone())])));
    }
    result.truncate(4);
    result
}

fn word_store() -> Regex {
    re(&format!(r"sw (?P<value>{REG}), (?P<offset>{IMM})?\((?P<base>{REG})\)"))
}

fn raw_word(suffix: usize) -> String {
    format!(
        r"\(\s*\*\s*\(\s*s32\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(\s*(?P<base{suffix}>{IDENT})\s*\)\s*\+\s*(?P<offset{suffix}>{IMM})\s*\)\s*\)\s*=\s*(?P<value{suffix}>{IMM})\s*;"
    )
}

fn word_store_orders(source: &[char], part: &View, rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let ws = word_store();
    let fm = |t: &Text| fullmatch(&[&cs(&format!(r"sw (?P<value>{REG}), (?P<offset>{IMM})?\((?P<base>{REG})\)"))], 0, t);
    let get = |t: &Text, m: &Vec<Option<usize>>, k: &str| m[2 * ws.names[k]].map(|_| group(t, m, ws.names[k]).to_vec());
    let mut reversed: BTreeSet<(i128, i128)> = BTreeSet::new();
    for k in 0..rows.len().saturating_sub(1) {
        let (left, right) = (&rows[k], &rows[k + 1]);
        if left[1] != right[2] || right[1] != left[2] {
            continue;
        }
        let (Some(first), Some(second)) = (fm(&left[1]), fm(&right[1])) else { continue };
        if get(&left[1], &first, "base") == get(&right[1], &second, "base")
            && get(&left[1], &first, "value") != Some(cs("$zero"))
            && get(&right[1], &second, "value") == Some(cs("$zero"))
        {
            let off = |t: &Text, m: &Vec<Option<usize>>| -> Option<i128> { match get(t, m, "offset") { Some(o) => auto(&o), None => Some(0) } };
            reversed.insert((off(&left[1], &first)?, off(&right[1], &second)?));
        }
    }
    if reversed.is_empty() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let pattern = re(&format!(r"(?<=[;{{}}])\s*(?P<first>{})\s*(?P<second>{})", raw_word(0), raw_word(1)));
    let mut choices = vec![];
    for m in pattern.find_all(clean) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        if !(part.opening < ms && ms < me && me <= part.end) {
            continue;
        }
        let g = |k: &str| group(clean, &m, pattern.names[k]);
        if g("base0") != g("base1") || auto(g("value0"))? != 0 || auto(g("value1"))? == 0 {
            continue;
        }
        let base = g("base0").to_vec();
        if declarators(clean, &base).len() != 1 || re(&format!(r"\bvoid\s*\*\s*{}\s*;", esc(&base))).search(slice(clean, part.opening, ms), 0).is_none() {
            continue;
        }
        let offsets = (auto(g("offset1"))?, auto(g("offset0"))?);
        if !reversed.contains(&offsets) || (offsets.0 - offsets.1).abs() < 4 || offsets.0 % 4 != 0 || offsets.1 % 4 != 0 {
            continue;
        }
        let (start, end) = span(&m, pattern.names["first"]);
        let (other_start, other_end) = span(&m, pattern.names["second"]);
        let gap = slice(source, end, other_start);
        if gap.is_empty() || !gap.iter().all(|&c| crate::scan::py_isspace(c)) {
            continue;
        }
        let mut swapped = slice(source, other_start, other_end).to_vec();
        swapped.extend_from_slice(gap);
        swapped.extend_from_slice(slice(source, start, end));
        choices.push(("measured_adjacent_word_store_order".to_string(), edit(source, &[(start, other_end, swapped)])));
    }
    Some(if choices.len() == 1 { choices } else { vec![] })
}

type Evidence = BTreeSet<(Text, Vec<(Text, Text)>)>;

/// `_command_cursor_evidence(rows)`.
fn command_cursor_evidence(rows: &[Row]) -> Evidence {
    let ws = word_store();
    let wsf = |t: &Text| fullmatch(&[&cs(&format!(r"sw (?P<value>{REG}), (?P<offset>{IMM})?\((?P<base>{REG})\)"))], 0, t);
    let get = |t: &Text, m: &Vec<Option<usize>>, k: &str| m[2 * ws.names[k]].map(|_| group(t, m, ws.names[k]).to_vec());
    let load = format!(r"(lw|lbu) ({REG}), %lo\(({IDENT})\)\(\2\)");
    let publish_re = format!(r"sb ({REG}), %lo\(({IDENT})\)\(\$at\)");
    let mut out = Evidence::new();
    for i in 0..rows.len() {
        let (a, b) = (wsf(&rows[i][1]), wsf(&rows[i][2]));
        let (Some(a), Some(b)) = (a, b) else { continue };
        let (aoff, boff) = (get(&rows[i][1], &a, "offset"), get(&rows[i][2], &b, "offset"));
        let (abase, bbase) = (get(&rows[i][1], &a, "base").unwrap(), get(&rows[i][2], &b, "base").unwrap());
        if aoff != Some(cs("4")) || boff != Some(cs("4")) || abase == bbase {
            continue;
        }
        let before = &rows[i.saturating_sub(32)..i];
        let reloads: Vec<Option<Vec<Option<usize>>>> = before.iter().filter(|r| r[1].is_empty()).map(|r| full(&load, &r[2])).collect();
        for (k, reload) in reloads.iter().enumerate() {
            let Some(reload) = reload else { continue };
            let src = &before.iter().filter(|r| r[1].is_empty()).nth(k).unwrap()[2];
            if group(src, reload, 1) != cs("lw").as_slice() || group(src, reload, 2) != bbase.as_slice() {
                continue;
            }
            let symbol = group(src, reload, 3).to_vec();
            let base = abase.clone();
            let suffix = cs(&format!(", ({})", st(&base)));
            if !before.iter().any(|r| wsf(&r[1]).is_some() && r[1].ends_with(&suffix[..])) {
                continue;
            }
            let hi = (i + 23).min(rows.len());
            let window: Vec<&Text> = rows[(i + 1).min(rows.len())..hi].iter().map(|r| &r[1]).filter(|l| !l.is_empty()).collect();
            let advance = cs(&format!("addiu {0}, {0}, 8", st(&base)));
            let publish = cs(&format!("sw {}, %lo({})($at)", st(&base), st(&symbol)));
            let (Some(ai), Some(pi)) = (window.iter().position(|l| **l == advance), window.iter().position(|l| **l == publish)) else { continue };
            let mut loads: BTreeMap<Text, Text> = BTreeMap::new();
            for line in &window[..ai] {
                if let Some(m) = full(&load, line) {
                    if group(line, &m, 1) == cs("lbu").as_slice() {
                        loads.insert(group(line, &m, 2).to_vec(), group(line, &m, 3).to_vec());
                    }
                }
            }
            let mut pairs: Vec<(Text, Text)> = vec![];
            for line in &window[pi + 1..] {
                if let Some(m) = full(&publish_re, line) {
                    if let Some(l) = loads.get(group(line, &m, 1)) {
                        pairs.push((group(line, &m, 2).to_vec(), l.clone()));
                    }
                }
            }
            let names: BTreeSet<&Text> = pairs.iter().flat_map(|(x, y)| [x, y]).collect();
            if pairs.len() == 3 && names.len() == 6 {
                out.insert((symbol, pairs));
            }
        }
    }
    out
}

fn command_cursor(source: &[char], part: &View, rows: &[Row]) -> Vec<(String, Text)> {
    let sites = command_cursor_evidence(rows);
    if sites.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let field = |off: &str| format!(r"\*\(\(s32 \*\) \(\(\(char \*\) {off}\) \+ ");
    let _ = field;
    let pattern = re_m(&format!(
        r"^(?P<pad>[ \t]+)(?P<first>\*\(\(s32 \*\) \(\(\(char \*\) (?P<global>{IDENT})\) \+ 0\)\)\s*=\s*{IMM};)(?P<gap>(?:\s*{IDENT}\s*=\s*(?:{IDENT}|{IMM});){{0,5}})\s*(?P<second>\*\(\(s32 \*\) \(\(\(char \*\) (?P=global)\) \+ 4\)\)\s*=\s*[^;{{}}]+;)(?P<tail>(?:\s*{IDENT}\s*=\s*(?:{IDENT}|(?P=global)\s*\+\s*8)\s*;){{4}})"
    ));
    let copy = re(&format!(r"\s*({IDENT})\s*=\s*({IDENT})\s*;"));
    let mut result = vec![];
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let g = |k: &str| group(clean, &m, pattern.names[k]).to_vec();
        let (symbol, tail, pad) = (g("global"), g("tail"), g("pad"));
        let colors: BTreeSet<(Text, Text)> = copy.find_all(&tail).iter().map(|x| (group(&tail, x, 1).to_vec(), group(&tail, x, 2).to_vec())).collect();
        let order: Vec<&Vec<(Text, Text)>> = sites
            .iter()
            .filter(|(cursor, pairs)| *cursor == symbol && pairs.iter().cloned().collect::<BTreeSet<_>>() == colors)
            .map(|(_, p)| p)
            .collect();
        let se = esc(&symbol);
        if order.len() != 1 || re(&format!(r"\b{se}\s*=\s*{se}\s*\+\s*8\s*;")).search(&tail, 0).is_none() {
            continue;
        }
        if re(&format!(r"\bextern\s+void\s*\*\s*{se}\s*;")).search(&clean[..part.opening], 0).is_none() {
            continue;
        }
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let mut joined = g("first");
        joined.extend(g("gap"));
        joined.extend(g("second"));
        if slice(source, ms, me) != slice(clean, ms, me)
            || bad_prefix_end(clean, ms)
            || re(&format!(r"\b{se}\b")).find_all(&joined).len() != 2
            || re_m(r"^\s*#").search(part.body(), 0).is_some()
        {
            continue;
        }
        let local = fresh(source, &[], "repair_command_cursor");
        let mut stores_src = g("first");
        stores_src.extend(g("gap"));
        stores_src.push('\n');
        stores_src.extend_from_slice(&pad);
        stores_src.extend(g("second"));
        let stores = sub(&re(&format!(r"\b{se}\b")), &cs(&local), &stores_src, 0);
        let updates: Vec<String> = order[0].iter().map(|(d, v)| format!("{} = {};", st(d), st(v))).collect();
        let pads = st(&pad);
        let updates = updates.join("\n").replace('\n', &format!("\n{pads}  "));
        let replacement = format!(
            "{pads}{{\n{pads}  void *{local};\n{pads}  {local} = {};\n{pads}  {}\n{pads}  {updates}\n{pads}  {local} += 8;\n{pads}  {} = {local};\n{pads}}}",
            st(&symbol),
            st(&stores),
            st(&symbol)
        );
        result.push(("measured_captured_command_cursor".to_string(), edit(source, &[(ms, me, cs(&replacement))])));
    }
    if result.len() == 1 { result } else { vec![] }
}

/// `variants(source, name, rows)`.
pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    if rows.is_empty() {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut out = publish(source, &part, rows)?;
    out.extend(zero_orders(source, &part, rows));
    out.extend(word_store_orders(source, &part, rows)?);
    out.extend(command_cursor(source, &part, rows));
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_cursor_publish.variants" => {
            let rows: Vec<Row> = items(a[2]).iter().map(|r| {
                let p = items(r);
                [text(p[0]), text(p[1]), text(p[2])]
            }).collect();
            Some(variants(&text(a[0]), &text(a[1]), &rows).map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
