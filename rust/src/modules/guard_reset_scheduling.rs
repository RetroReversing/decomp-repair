//! guard_reset_scheduling.py: recover the order of a volatile loop-bound read and an unconditional reset.
//! Complete for every argument (no keep-Python domain). `rows` are `(kind, target, candidate)` tuples.
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::loaded_byte_repairs::declarators;
use super::pattern_repairs::{close, finditer, re, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
pub type Row = (Text, Text, Text);

const FAMILY: &str = "guard_reset_scheduling";
const DELAY_SLOT_FAMILY: &str = "guard_reset_delay_slot";
const REG: &str = r"\$\w+";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_sites(rows)`: the set of `((reset, bound), delay_slot)` witnesses.
fn sites(rows: &[Row]) -> BTreeSet<((Text, Text), bool)> {
    let target: Vec<&Text> = rows.iter().map(|r| &r.1).filter(|t| !t.is_empty()).collect();
    let candidate: Vec<&Text> = rows.iter().map(|r| &r.2).filter(|t| !t.is_empty()).collect();
    let mut out = BTreeSet::new();
    let load_p = cs(&format!(r"lw (?P<reg>{REG}), %lo\((?P<symbol>{IDENT})\)\((?P=reg)\)"));
    let reset_p = cs(&format!(r"sw \$zero, %lo\((?P<symbol>{IDENT})\)\((?P<base>{REG})\)"));
    let zero_p = cs(r"move \$s[0-7], \$zero");
    for offset in 0..target.len().saturating_sub(4) {
        let (upper, load, address, store, branch) = (target[offset], target[offset + 1], target[offset + 2], target[offset + 3], target[offset + 4]);
        let (Some(bound), Some(reset)) = (fullmatch(&[&load_p], 0, load), fullmatch(&[&reset_p], 0, store)) else { continue };
        let (b_reg, b_sym) = (grp(load, &bound, 1).unwrap(), grp(load, &bound, 2).unwrap());
        let (r_sym, r_base) = (grp(store, &reset, 1).unwrap(), grp(store, &reset, 2).unwrap());
        if st(upper) != format!("lui {}, %hi({})", st(b_reg), st(b_sym))
            || st(address) != format!("lui {}, %hi({})", st(r_base), st(r_sym))
            || !st(branch).starts_with(&format!("blez {}, ", st(b_reg)))
            || candidate.iter().filter(|c| **c == store).count() != 1
            || candidate.iter().filter(|c| **c == load).count() != 1
        {
            continue;
        }
        let si = candidate.iter().position(|c| *c == store).unwrap();
        let li = candidate.iter().position(|c| *c == load).unwrap();
        if si >= li {
            continue;
        }
        let key = (r_sym.to_vec(), b_sym.to_vec());
        let empty: Text = vec![];
        let slot = if offset + 5 < target.len() { target[offset + 5] } else { &empty };
        out.insert((key.clone(), false));
        if fullmatch(&[&zero_p], 0, slot).is_some() && candidate[..si].iter().any(|c| *c == slot) {
            out.insert((key, true));
        }
    }
    out
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Vec<(String, Text)> {
    let found = sites(rows);
    if found.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let locals: Vec<_> = locals_for(&part).into_iter().map(|d| (d.name(&part).to_vec(), d.start)).collect();
    let local_start = |n: &[char]| locals.iter().rev().find(|(x, _)| x == n).map(|(_, s)| *s);
    let mut new_name = String::from("initial_bound");
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    while re(&format!(r"\b{new_name}\b")).search(&both, 0).is_some() {
        new_name.push('_');
    }
    let prefix_re = re(&format!(
        r"(?<=[;{{}}])\s*do\s*{{\s*{{(?P<copies>\s*s32\s+(?P<first>{IDENT})\s*=\s*{IDENT}\s*;\s*s32\s+(?P<second>{IDENT})\s*=\s*{IDENT}\s*;\s*{IDENT}\s*=\s*(?P=first)\s*;\s*{IDENT}\s*=\s*(?P=second)\s*;)\s*}}(?P<resets>\s*(?P<reset>{IDENT})\s*=\s*0\s*;\s*(?P<index_reset>(?P<index>{IDENT})\s*=\s*0\s*;))\s*}}\s*while\s*\(\s*0\s*\)\s*;(?P<guard>\s*if\s*\(\s*(?P<bound>{IDENT})\s*>\s*0\s*\)\s*{{)"
    ));
    let mut result: Vec<(String, Text)> = vec![];
    for m in finditer(&prefix_re, &part.clean, part.opening + 1, part.end) {
        let g = |n: usize| grp(&part.clean, &m, n).unwrap().to_vec();
        let (copies_s, resets_s, reset_s, ir_s, index_s, guard_s, bound_s) =
            (super::wave3_m_util::span(&m, 1), super::wave3_m_util::span(&m, 4), 5usize, 6usize, 7usize, 8usize, 9usize);
        let (reset, index, bound) = (g(reset_s), g(index_s), g(bound_s));
        let (mstart, mend) = (m[0].unwrap(), m[1].unwrap());
        let distinct: BTreeSet<&Text> = [&reset, &bound, &index].into_iter().collect();
        if !found.contains(&((reset.clone(), bound.clone()), false)) || distinct.len() != 3 {
            continue;
        }
        match local_start(&index) {
            Some(s) if s <= mstart => {}
            _ => continue,
        }
        let before = slice(&part.clean, 0, part.opening);
        let ok = [&reset, &bound].iter().all(|sym| re(&format!(r"\bextern\s+volatile\s+s32\s+{}\s*;", e(sym))).search(before, 0).is_some());
        if !ok || [&reset, &bound].iter().any(|sym| declarators(&part.clean, sym).len() != 1) {
            continue;
        }
        let Some(end) = close(&part.clean, mend - 1, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(slice_from(&part.clean, end), 0).is_some() {
            continue;
        }
        if re(&format!(r"\bwhile\s*\([^;{{}}]*<\s*{}\s*\)\s*;", e(&bound))).search(slice(&part.clean, mend, end), 0).is_none() {
            continue;
        }
        let copies = slice(source, copies_s.0, copies_s.1);
        let resets = slice(source, resets_s.0, resets_s.1);
        let (gs, _ge) = super::wave3_m_util::span(&m, guard_s);
        let (bs, be) = super::wave3_m_util::span(&m, bound_s);
        let mut guard: Text = slice(source, gs, bs).to_vec();
        guard.extend(new_name.chars());
        guard.extend_from_slice(slice(source, be, mend));
        let tail = slice_from(source, mstart);
        let ws = re(r"\s*").match_at(tail, 0).unwrap()[1].unwrap();
        let lead = &tail[..ws];
        let indent: Text = match lead.iter().rposition(|&c| c == '\n') {
            Some(p) => lead[p + 1..].to_vec(),
            None => lead.to_vec(),
        };
        let ind = st(&indent);
        let prefix: Text = cs(&format!("\n{ind}do {{{} }} while (0);\n{ind}{{ s32 {new_name} = {};", st(copies), st(&bound)));
        let scope_end: Edit = (end, end, cs(&format!("\n{ind}}}")));
        if found.contains(&((reset.clone(), bound.clone()), true)) {
            let (irs, ire) = super::wave3_m_util::span(&m, ir_s);
            let clear = slice(source, resets_s.0, irs);
            let zero = slice(source, irs, ire);
            let mut wrapped = prefix.clone();
            wrapped.extend_from_slice(clear);
            wrapped.extend(cs("do { "));
            wrapped.extend_from_slice(zero);
            wrapped.extend(cs(" } while (0);"));
            wrapped.extend_from_slice(&guard);
            result.push((DELAY_SLOT_FAMILY.into(), edit(source, &[(mstart, mend, wrapped), scope_end.clone()])));
        }
        let mut plain = prefix;
        plain.extend_from_slice(resets);
        plain.extend_from_slice(&guard);
        result.push((FAMILY.into(), edit(source, &[(mstart, mend, plain), scope_end])));
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_reset_scheduling.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
