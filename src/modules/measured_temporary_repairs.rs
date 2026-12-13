//! measured_temporary_repairs.py: change a local's lifetime only at a matching MIPS load or return boundary.
//! `None` (keep the Python) only where Python's `integer` would raise: a literal too large for an `i128`.
use super::escape;
use super::integer_repair_support::{edit, integer, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use crate::pyre::Regex;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
/// A row: (mark, target text, candidate text).
pub type Row = (Text, Text, Text);

const REG: &str = r"\$\w+";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const ALIAS: &str = "__repair_subobject";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn cs(s: &str) -> Text {
    s.chars().collect()
}

fn full(p: &str) -> Regex {
    re(&format!(r"\A(?:{p})\Z"))
}

fn int(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}

fn opt_group(t: &[char], m: &[Option<usize>], k: usize) -> Option<Text> {
    m[2 * k].map(|s| t[s..m[2 * k + 1].unwrap()].to_vec())
}

fn load_re() -> Regex {
    full(&format!(r"lw\s+({REG}),\s*({NUMBER})?\(({REG})\)"))
}

fn sp(t: &str) -> bool {
    t == " "
}

/// `return_load(rows)`.
fn return_load(rows: &[Row]) -> R<Option<i128>> {
    let n = rows.len();
    if n < 3 || !(sp(&rows[n - 2].0.iter().collect::<String>()) && rows[n - 2].1 == cs("jr $ra") && rows[n - 2].2 == cs("jr $ra")) {
        return Ok(None);
    }
    let (mark, target, candidate) = &rows[n - 1];
    let move_ = full(&format!(r"move\s+\$v0,\s*({REG})")).match_at(candidate, 0);
    let load = load_re();
    let a = load.match_at(&rows[n - 3].1, 0);
    let b = load.match_at(&rows[n - 3].2, 0);
    if let (Some(a), Some(b), Some(mv)) = (&a, &b, &move_) {
        let (ta, tb) = (&rows[n - 3].1, &rows[n - 3].2);
        let (a1, b1) = (group(ta, a, 1), group(tb, b, 1));
        let mv1 = group(candidate, mv, 1);
        let (a2, b2) = (opt_group(ta, a, 2), opt_group(tb, b, 2));
        if *mark != cs(" ") && *target == cs("nop") && a1 == cs("$v0") && b1 != a1 && b1 == mv1 && a2 == b2 {
            return Ok(Some(int(&a2.unwrap_or_else(|| cs("0")))?));
        }
    }
    Ok(None)
}

fn direct_load_return(source: &[char], name: &[char], part: &View, rows: &[Row]) -> R<Option<Text>> {
    let Some(offset) = return_load(rows)? else { return Ok(None) };
    let head = slice(&part.clean, 0, part.opening);
    let Some(result) = re(&format!(r"\b(s32|int)\s+{}\s*\([^;{{}}]*\)\s*$", esc(name))).search(head, 0) else { return Ok(None) };
    let typ = group(head, &result, 1).to_vec();
    let body = part.body();
    let Some(tail) = re(&format!(r"\breturn\s+({IDENT})\s*;\s*}}?\s*$")).search(body, 0) else { return Ok(None) };
    let local = group(body, &tail, 1).to_vec();
    let le = esc(&local);
    let uses = re(&format!(r"\b{le}\b")).find_all(body).len();
    let te = esc(&typ);
    if uses != 3 || re(&format!(r"\b{te}\s+{le}\s*=\s*0\s*;")).search(body, 0).is_none() {
        return Ok(None);
    }
    let guarded = re(&format!(
        r"\bif\s*\(\s*({IDENT})\s*\)\s*({le}\s*=)\s*\*\s*\(\s*{te}\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\1\s*\+\s*({NUMBER})\s*\)\s*;(?=[\s}}]*return\s+{le}\s*;)"
    ));
    let Some(hit) = guarded.search(body, 0) else { return Ok(None) };
    if int(group(body, &hit, 3))? != offset {
        return Ok(None);
    }
    let start = part.opening + 1;
    let (a, b) = (hit[4].unwrap(), hit[5].unwrap());
    let (c, d) = (tail[2].unwrap(), tail[3].unwrap());
    if re(r"/[*/]").search(slice(source, start + a, start + b), 0).is_some() {
        return Ok(None);
    }
    Ok(Some(edit(source, &[(start + a, start + b, cs("return")), (start + c, start + d, cs("0"))])))
}

fn alias_gap(rows: &[Row]) -> R<Option<(i128, i128)>> {
    let changes: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.0 != cs(" ")).map(|(i, _)| i).collect();
    if changes.len() != 3 {
        return Ok(None);
    }
    let (i, j, k) = (changes[0], changes[1], changes[2]);
    if (j, k) != (i + 1, i + 2) || k + 1 >= rows.len() {
        return Ok(None);
    }
    let load = load_re();
    let branch = full(&format!(r"beqz\s+({REG}),\s*(\S+)"));
    let (ta, tb) = (&rows[i].1, &rows[i].2);
    let (a, b) = (load.match_at(ta, 0), load.match_at(tb, 0));
    let (tl, tr) = (&rows[j].1, &rows[j].2);
    let (left, right) = (branch.match_at(tl, 0), branch.match_at(tr, 0));
    let td = &rows[k + 1].1;
    let downstream = load.match_at(td, 0);
    let (Some(a), Some(b), Some(left), Some(right), Some(downstream)) = (a, b, left, right, downstream) else { return Ok(None) };
    let (a1, b1) = (group(ta, &a, 1), group(tb, &b, 1));
    let (a2, b2) = (opt_group(ta, &a, 2), opt_group(tb, &b, 2));
    let (a3, b3) = (group(ta, &a, 3), group(tb, &b, 3));
    let (l1, l2) = (group(tl, &left, 1), group(tl, &left, 2));
    let (r1, r2) = (group(tr, &right, 1), group(tr, &right, 2));
    let moved = {
        let mut m = cs("move $a0, ");
        m.extend_from_slice(a1);
        m
    };
    if a1 == cs("$a0")
        || b1 != cs("$a0")
        || a2 != b2
        || a3 != b3
        || l1 != a1
        || l2 != r2
        || r1 != cs("$a0")
        || rows[k].1 != moved
        || rows[k].2 != cs("nop")
        || group(td, &downstream, 3) != cs("$a0")
        || rows[k + 1].1 != rows[k + 1].2
    {
        return Ok(None);
    }
    let first = int(&a2.unwrap_or_else(|| cs("0")))?;
    let second = int(&opt_group(td, &downstream, 2).unwrap_or_else(|| cs("0")))?;
    Ok(Some((first, second)))
}

fn null_guard_alias(source: &[char], part: &View, rows: &[Row]) -> R<Option<Text>> {
    let Some(gap) = alias_gap(rows)? else { return Ok(None) };
    if re(&esc(&cs(ALIAS))).search(&part.clean, 0).is_some() {
        return Ok(None);
    }
    let clean = &part.clean;
    let guard = re(&format!(
        r"\b({IDENT})\s*=\s*M2C_FIELD\s*\(\s*{IDENT}\s*,\s*void\s*\*\s*\*\s*,\s*({NUMBER})\s*\)\s*;\s*if\s*\(\s*\1\s*!=\s*NULL\s*\)\s*\{{"
    ));
    for hit in finditer(&guard, clean, part.opening + 1, part.end) {
        let temp = group(clean, &hit, 1).to_vec();
        let hit_end = hit[1].unwrap();
        if int(group(clean, &hit, 2))? != gap.0 || re(&format!(r"\bvoid\s*\*\s*{}\s*;", esc(&temp))).search(part.body(), 0).is_none() {
            continue;
        }
        let Some(end) = close(clean, hit_end - 1, '{', '}').filter(|&e| e != 0) else { continue };
        let te = esc(&temp);
        let uses = finditer(&re(&format!(r"\b{te}\b")), clean, hit_end, end - 1);
        let bases = finditer(&re(&format!(r"\bM2C_FIELD\s*\(\s*({te})\s*,\s*[^,();]+,\s*({NUMBER})\s*\)")), clean, hit_end, end - 1);
        if !(1 <= uses.len() && uses.len() == bases.len() && bases.len() <= 6) || int(group(clean, &bases[0], 2))? != gap.1 {
            continue;
        }
        let mut insert = cs("\nvoid *");
        insert.extend(cs(ALIAS));
        insert.extend(cs(" = "));
        insert.extend_from_slice(&temp);
        insert.push(';');
        let mut edits: Vec<Edit> = vec![(hit_end, hit_end, insert)];
        for m in &bases {
            edits.push((m[2].unwrap(), m[3].unwrap(), cs(ALIAS)));
        }
        return Ok(Some(edit(source, &edits)));
    }
    Ok(None)
}

/// `_shift_carrier(rows)`: `(amount, call_result)`.
fn shift_carrier(rows: &[Row]) -> R<Option<(i128, bool)>> {
    let changes: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.0 != cs(" ")).map(|(i, _)| i).collect();
    if changes.len() != 2 || !(changes[1] - changes[0] == 1 || changes[1] - changes[0] == 3) {
        return Ok(None);
    }
    let (first, second) = (changes[0], changes[1]);
    let shift = full(&format!(r"srl ({REG}), ({REG}), ({NUMBER})"));
    let mask = full(&format!(r"andi ({REG}), ({REG}), (?:0x1|1)"));
    let (tw, th) = (&rows[first].1, &rows[first].2);
    let (tmw, tmh) = (&rows[second].1, &rows[second].2);
    let (want, have) = (shift.match_at(tw, 0), shift.match_at(th, 0));
    let (want_mask, have_mask) = (mask.match_at(tmw, 0), mask.match_at(tmh, 0));
    let (Some(want), Some(have), Some(want_mask), Some(have_mask)) = (want, have, want_mask, have_mask) else { return Ok(None) };
    let (w1, w2, w3) = (group(tw, &want, 1), group(tw, &want, 2), group(tw, &want, 3));
    let (h1, h2, h3) = (group(th, &have, 1), group(th, &have, 2), group(th, &have, 3));
    let (wm1, wm2) = (group(tmw, &want_mask, 1), group(tmw, &want_mask, 2));
    let (hm1, hm2) = (group(tmh, &have_mask, 1), group(tmh, &have_mask, 2));
    if w1 == h1 || w2 != h2 {
        return Ok(None);
    }
    if int(w3)? != int(h3)? || wm1 != hm1 || wm2 != w1 || hm2 != h1 {
        return Ok(None);
    }
    if second == first + 3 {
        let (test, branch) = (&rows[first + 1].1, &rows[first + 2].1);
        let origin = esc(w2);
        if w2 == w1 || w2 == h1 || full(&format!(r"andi {origin}, {origin}, {NUMBER}")).match_at(test, 0).is_none() || full(&format!(r"beqz {origin}, \S+")).match_at(branch, 0).is_none() {
            return Ok(None);
        }
    }
    if w1 == cs("$v0") && w2 == cs("$v0") {
        return Ok(Some((int(w3)?, true)));
    }
    if w1 == wm1 {
        return Ok(Some((int(w3)?, false)));
    }
    Ok(None)
}

fn staged_getter(source: &[char], part: &View, amount: i128) -> R<Option<Text>> {
    if !(0 < amount && amount < 8) {
        return Ok(None);
    }
    let clean = &part.clean;
    let Some(last) = (part.opening..part.end.min(clean.len())).rev().find(|&i| clean[i] == '}') else { return Ok(None) };
    let region = slice(clean, part.opening + 1, last);
    let pattern = full(&format!(
        r"\s*(s32) ({IDENT});\s*\2 = 0;\s*if \([^{{}};]+\) \{{\s*(\2 = \(({IDENT})\(\) >> ({NUMBER})\) & 1;)\s*\}}\s*return \2( & (?:0xFF|255));\s*"
    ));
    let Some(hit) = pattern.match_at(region, 0) else { return Ok(None) };
    if int(group(region, &hit, 5))? != amount {
        return Ok(None);
    }
    let fnn = group(region, &hit, 4).to_vec();
    if re(&format!(r"\bu32\s+{}\s*\(\s*\)\s*;", esc(&fnn))).search(slice(clean, 0, part.opening), 0).is_none() {
        return Ok(None);
    }
    let result = group(region, &hit, 2).to_vec();
    let start = part.opening + 1;
    let (a, b) = (hit[6].unwrap(), hit[7].unwrap());
    let before = slice(clean, 0, start + a);
    let indent = re(r"[^\n]*$").search(before, 0).map(|m| before[m[0].unwrap()..m[1].unwrap()].to_vec()).unwrap();
    let amt = group(region, &hit, 5);
    let mut r = result.clone();
    r.extend(cs(" = "));
    r.extend_from_slice(&fnn);
    r.extend(cs("();\n"));
    r.extend_from_slice(&indent);
    r.extend_from_slice(&result);
    r.extend(cs(" >>= "));
    r.extend_from_slice(amt);
    r.extend(cs(";\n"));
    r.extend_from_slice(&indent);
    r.extend_from_slice(&result);
    r.extend(cs(" &= 1;"));
    Ok(Some(edit(
        source,
        &[(start + a, start + b, r), (start + hit[2].unwrap(), start + hit[3].unwrap(), cs("u8")), (start + hit[12].unwrap(), start + hit[13].unwrap(), vec![])],
    )))
}

fn staged_shift_mask(source: &[char], part: &View, rows: &[Row]) -> R<Option<Text>> {
    let Some((amount, call_result)) = shift_carrier(rows)? else { return Ok(None) };
    if call_result {
        return staged_getter(source, part, amount);
    }
    let clean = &part.clean;
    let body = part.body();
    let pattern = re_m(&format!(r"^([ \t]*)({IDENT}) = \(({IDENT}) >> ({NUMBER})\) & 1;"));
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (indent, result, status, amt) = (group(clean, &hit, 1), group(clean, &hit, 2), group(clean, &hit, 3), group(clean, &hit, 4));
        if int(amt)? != amount || result == status {
            continue;
        }
        let re_ = esc(result);
        let Some(decl) = re(&format!(r"\b(s32)\s+{re_}\s*;")).search(body, 0) else { continue };
        if re(&format!(r"\bu32\s+{}\s*;", esc(status))).search(body, 0).is_none() {
            continue;
        }
        if re(&format!(r"\b{re_}\s*=(?!=)")).find_all(body).len() != 1 || re(&format!(r"(?&)\s*{re_}\b")).search(body, 0).is_some() {
            continue;
        }
        let mut r = indent.to_vec();
        r.extend_from_slice(result);
        r.extend(cs(" = "));
        r.extend_from_slice(status);
        r.extend(cs(" >> "));
        r.extend_from_slice(amt);
        r.extend(cs(";\n"));
        r.extend_from_slice(indent);
        r.extend_from_slice(result);
        r.extend(cs(" &= 1;"));
        let at = part.opening + 1;
        return Ok(Some(edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), r), (at + decl[2].unwrap(), at + decl[3].unwrap(), cs("u32"))])));
    }
    Ok(None)
}

/// `variants(source, name, rows)`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let go = || -> R<Vec<(String, Text)>> {
        if let Some(c) = direct_load_return(source, name, &part, rows)?.filter(|t| !t.is_empty()) {
            return Ok(vec![("measured_direct_load_return".into(), c)]);
        }
        if let Some(c) = null_guard_alias(source, &part, rows)?.filter(|t| !t.is_empty()) {
            return Ok(vec![("measured_null_guard_alias".into(), c)]);
        }
        if let Some(c) = staged_shift_mask(source, &part, rows)?.filter(|t| !t.is_empty()) {
            return Ok(vec![("measured_staged_shift_mask".into(), c)]);
        }
        Ok(vec![])
    };
    go().ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_temporary_repairs.variants" => {
            let rows: Vec<Row> = items(a[2]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(variants(&text(a[0]), &text(a[1]), &rows).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
