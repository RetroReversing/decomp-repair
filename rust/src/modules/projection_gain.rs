//! projection_gain.py: use a witnessed saved float holder for a store and two call products.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, left, right]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects and a function nested too deeply for the flow analysis are handed back
//! (`None`, `ni`). A gain with non-ASCII digits is also handed back.
use super::clamp_return_local::field;
use super::integer_repair_support::{edit, integer, Decl, IDENT, NUMBER};
use super::local_flow::Flow;
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

pub const FAMILY: &str = "saved_projection_gain_reuse";
const SAVED: &str = r"\$f(?:20|22|24|26|28|30)";
const LITERAL: &str = r"\d+\.\d+[fF]";

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `(bits, store offset text, first call, second call)` and the register.
type Seq = ((i128, Text, Text, Text), Text);
type Key = (i128, i128, Text, Text);

/// `_sequence(code, index, donor=...)`: outer `None` where Python raises.
fn sequence(code: &[Text], index: usize, donor: bool) -> Option<Option<Seq>> {
    let window = &code[index.min(code.len())..(index + 17).min(code.len())];
    if window.len() < 9 {
        return Some(None);
    }
    let high = full(&format!(r"lui \$at, ({NUMBER})"), &window[0]);
    let low = full(&format!(r"ori \$at, \$at, ({NUMBER})"), &window[1]);
    let mv = full(&format!(r"mtc1 \$at, ({SAVED})"), &window[2]);
    let store = full(&format!(r"swc1 ({SAVED}), ({NUMBER})\(\$\w+\)"), &window[4]);
    let (Some(high), Some(low), Some(mv), Some(store)) = (high, low, mv, store) else { return Some(None) };
    if window[3] != cs("nop") || group(&window[2], &mv, 1) != group(&window[4], &store, 1) {
        return Some(None);
    }
    let register = group(&window[2], &mv, 1).to_vec();
    let r = st(&register);
    let mut calls: Vec<(usize, Text)> = vec![];
    for (offset, op) in window.iter().enumerate().skip(5) {
        if let Some(m) = full(&format!(r"jal ({IDENT})"), op) {
            calls.push((offset, group(op, &m, 1).to_vec()));
        }
    }
    if calls.len() < 2 || calls[0].0 != 5 {
        return Some(None);
    }
    let ((first, a), (second, b)) = (calls[0].clone(), calls[1].clone());
    if a == b {
        return Some(None);
    }
    let before = cs(&if donor { format!("mul.s $f0, {r}, $f0") } else { format!("mul.s $f0, $f0, {r}") });
    let after = if donor { cs(&format!("mul.s {r}, {r}, $f0")) } else { before.clone() };
    let stop = if calls.len() > 2 { calls[2].0 } else { window.len() };
    if !window[first + 1..second].contains(&before) || !window[(second + 1).min(stop)..stop].contains(&after) {
        return Some(None);
    }
    let hi = integer(group(&window[0], &high, 1))?;
    let lo = integer(group(&window[1], &low, 1))?;
    if !(0..(1i128 << 100)).contains(&hi) || lo < 0 {
        return None;
    }
    Some(Some(((hi << 16 | lo, group(&window[4], &store, 2).to_vec(), a, b), register)))
}

/// `_witnesses(rows)`.
fn witnesses(rows: &[[Text; 3]]) -> Option<BTreeSet<Key>> {
    let left: Vec<Text> = rows.iter().map(|r| r[1].clone()).collect();
    let right: Vec<Text> = rows.iter().map(|r| r[2].clone()).collect();
    let (mut needed, mut proven): (BTreeSet<Seq>, BTreeSet<Seq>) = (BTreeSet::new(), BTreeSet::new());
    for (index, op) in left.iter().enumerate() {
        if !op.starts_with(&cs("lui $at, ")) || right[index] != *op {
            continue;
        }
        if let Some(target) = sequence(&left, index, false)? {
            if let Some(candidate) = sequence(&right, index, false)? {
                if candidate.0 == target.0 && candidate.1 != target.1 {
                    needed.insert(target);
                }
            }
        }
        if let Some(donor) = sequence(&left, index, true)? {
            if sequence(&right, index, true)?.as_ref() == Some(&donor) {
                proven.insert(donor);
            }
        }
    }
    let mut out = BTreeSet::new();
    for ((bits, offset, first, second), _) in needed.intersection(&proven) {
        out.insert((*bits, integer(offset)?, first.clone(), second.clone()));
    }
    Some(out)
}

/// `_key(match, prefix)`: outer `None` where Python raises (or the gain is not plain ASCII), inner `None` for no key.
fn key(c: &[char], gain: &[char], fld: &[char], first: &[char], second: &[char], prefix: &[char]) -> Option<Option<Key>> {
    let Some(f) = field(fld, prefix)? else { return Some(None) };
    if !gain.iter().all(|ch| ch.is_ascii()) {
        return None;
    }
    let _ = c;
    let value: f64 = st(&gain[..gain.len() - 1]).parse().ok()?;
    let narrow = value as f32;
    if narrow.is_infinite() && !value.is_infinite() {
        return Some(None);
    }
    Some(Some((narrow.to_bits() as i128, f.1, first.to_vec(), second.to_vec())))
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let evidence = witnesses(rows)?;
    let vis = if !evidence.is_empty() { visible(source, name, header) } else { None };
    let Some((part, context)) = vis else { return Some(vec![]) };
    for m in re(r"\btypedef\s+([^;{}]+?)\s+f32\s*;").find_all(&context) {
        if strip(group(&context, &m, 1)) != cs("float").as_slice() {
            return Some(vec![]);
        }
    }
    let ordinary = typed_locals(&part, r"(?:f32|float)");
    let c = &part.clean;
    let mut declarations: Vec<(Text, Decl)> = vec![];
    for m in finditer(&re(&format!(r"\b(f32|float)\s+({IDENT})\s*;")), c, part.opening + 1, part.end) {
        let n = group(c, &m, 2).to_vec();
        if local(&ordinary, &n).is_some_and(|o| m[0].unwrap() == o.1) {
            let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), type_span: span(&m, 1), name_span: span(&m, 2) };
            match declarations.iter_mut().find(|(k, _)| *k == n) {
                Some(slot) => slot.1 = d,
                None => declarations.push((n, d)),
            }
        }
    }
    let decls: Vec<Decl> = declarations.iter().map(|(_, d)| d.clone()).collect();
    let flow = match Flow::build(part.clone(), &decls) {
        Ok(Some(f)) => f,
        Ok(None) => return Some(vec![]),
        Err(_) => return None,
    };
    let prefix = slice(c, 0, part.opening);
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let clash = |a: usize, b: usize| {
        let w = slice(c, a, b);
        re(IDENT).find_all(w).iter().any(|id| macros.contains(group(w, id, 0)))
    };
    let fld = r"\*[^;={}\n]+?";
    let donor_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({LITERAL})\s*;\s*(?:{IDENT}:\s*)?({fld})\s*=\s*\1\s*;\s*{IDENT}\s*=\s*\1\s*\*\s*({IDENT})\([^;{{}}\n]+\)\s*;\s*\1\s*=\s*\1\s*\*\s*({IDENT})\([^;{{}}\n]+\)\s*;"
    ));
    let mut donors: Vec<(Caps, Key)> = vec![];
    for m in finditer(&donor_re, c, part.opening + 1, part.end) {
        if let Some(k) = key(c, group(c, &m, 2), group(c, &m, 3), group(c, &m, 4), group(c, &m, 5), prefix)? {
            if evidence.contains(&k) && !clash(m[0].unwrap(), m[1].unwrap()) {
                donors.push((m, k));
            }
        }
    }
    let src = re_m(&format!(
        r"^([ \t]*)({fld})\s*=\s*({LITERAL})\s*;\s*({IDENT})\s*=\s*({IDENT})\([^;{{}}\n]+\)\s*\*\s*\3\s*;\s*({IDENT})\s*=\s*({IDENT})\([^;{{}}\n]+\)\s*\*\s*\3\s*;"
    ));
    let mut proposals: Vec<(String, Text)> = vec![];
    for m in finditer(&src, c, part.opening + 1, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let Some(k) = key(c, group(c, &m, 3), group(c, &m, 2), group(c, &m, 5), group(c, &m, 7), prefix)? else { continue };
        if !evidence.contains(&k) || clash(ms, me) {
            continue;
        }
        let before = rstrip(slice(c, part.opening + 1, ms));
        if let Some(l) = before.last() {
            if !";{}:".contains(*l) {
                continue;
            }
        }
        let whole = slice(c, ms, me);
        let gain = group(c, &m, 3);
        let gain_uses = re(&format!(r"(?<![\w.]){}\b", st(&escape(gain)))).find_all(whole);
        if gain_uses.len() != 3 {
            continue;
        }
        for (donor, donor_key) in &donors {
            let holder = group(c, donor, 1);
            if k != *donor_key || !flow.names.contains(holder) || re(&format!(r"\b{}\b", st(holder))).search(whole, 0).is_some() {
                continue;
            }
            if macros.contains(&local(&ordinary, holder)?.0) {
                continue;
            }
            let d = declarations.iter().find(|(n, _)| n == holder).map(|(_, d)| d)?;
            if !in_scope(&part, d.start, ms) || !flow.dead(holder, span(&m, 2).0) {
                continue;
            }
            let mut changes: Vec<Edit> = gain_uses.iter().map(|u| (ms + u[0].unwrap(), ms + u[1].unwrap(), holder.to_vec())).collect();
            let mut ins = group(c, &m, 1).to_vec();
            ins.extend_from_slice(holder);
            ins.extend(cs(" = "));
            ins.extend_from_slice(gain);
            ins.extend(cs(";\n"));
            changes.push((ms, ms, ins));
            let changed = edit(source, &changes);
            if proposals.iter().all(|(_, o)| *o != changed) {
                proposals.push((FAMILY.to_string(), changed));
            }
            if proposals.len() == 4 {
                return Some(proposals);
            }
        }
    }
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "projection_gain.variants" => {
            if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") || !a[2].starts_with('[') {
                return Some("ni".into());
            }
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            let mut rows: Vec<[Text; 3]> = vec![];
            for item in items(a[2]) {
                if !item.starts_with('[') {
                    return Some("ni".into());
                }
                let parts = items(item);
                if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) {
                    return Some("ni".into());
                }
                rows.push([text(parts[0]), text(parts[1]), text(parts[2])]);
            }
            Some(match variants(&text(a[0]), &text(a[1]), &rows, &header) {
                Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
