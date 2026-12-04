//! counted_switch_advance.py: place a witnessed byte threshold's reset before its advancing arm.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, target, candidate]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects (or that overflows an `i128`), or a statement list `goto_structure_repairs`
//! rejects (Python raises `ValueError`) is handed back (`None`).
use super::goto_structure_repairs::Arena;
use super::integer_repair_support::{edit, integer, locals_for, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, visible};
use super::pattern_repairs::{group, re, re_m, slice, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "counted_switch_advance";
const ADVANCE: &str = "repair_advance_state";
const REG: &str = r"\$\w+";
const WORD: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

type Caps = Vec<Option<usize>>;

fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn read_p() -> String { format!(r"lbu ({REG}), ({WORD})\(({REG})\)") }
fn add_p() -> String { format!(r"addiu ({REG}), ({REG}), ({WORD})") }
fn test_p() -> String { format!(r"slti ({REG}), ({REG}), ({WORD})") }
fn store_p() -> String { format!(r"sb ({REG}), ({WORD})\(({REG})\)") }

fn starts(t: &[char], s: &str) -> bool {
    t.starts_with(&cs(s))
}

/// `_targets(rows)`; `None` where Python raises.
fn targets(rows: &[[Text; 3]]) -> Option<BTreeSet<(i128, i128, i128, i128)>> {
    let target: Vec<(bool, &Text)> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| (r[0] != cs(" "), &r[1])).collect();
    let old: Vec<&Text> = rows.iter().filter(|r| !r[2].is_empty()).map(|r| &r[2]).collect();
    let mut reversed_exits: BTreeSet<(i128, i128)> = BTreeSet::new();
    for i in 0..old.len().saturating_sub(5) {
        let (Some(read), Some(compare)) = (full(&read_p(), old[i]), full(&test_p(), old[i + 4])) else { continue };
        if group(old[i + 4], &compare, 2) != group(old[i], &read, 1) { continue; }
        let mut want = cs("beqz ");
        want.extend_from_slice(group(old[i + 4], &compare, 1));
        want.extend(cs(", "));
        if old[i + 5].starts_with(&want) {
            reversed_exits.insert((integer(group(old[i], &read, 2))?, integer(group(old[i + 4], &compare, 3))?));
        }
    }
    let mut out = BTreeSet::new();
    if reversed_exits.is_empty() { return Some(out); }
    for i in 0..target.len().saturating_sub(9) {
        let w = &target[i..i + 10];
        let l: Vec<&Text> = w.iter().map(|x| x.1).collect();
        let (read, inc, limit, store, constant, default) = (
            full(&read_p(), l[0]), full(&add_p(), l[1]), full(&test_p(), l[4]), full(&store_p(), l[6]), full(&add_p(), l[7]), full(&store_p(), l[9]),
        );
        let (Some(read), Some(inc), Some(limit), Some(store), Some(constant), Some(default)) = (read, inc, limit, store, constant, default) else { continue };
        let (byte, offset, base) = (group(l[0], &read, 1), group(l[0], &read, 2), group(l[0], &read, 3));
        if group(l[1], &inc, 2) != byte || integer(group(l[1], &inc, 3))? != 1 { continue; }
        if [group(l[6], &store, 1), group(l[6], &store, 2), group(l[6], &store, 3)] != [group(l[1], &inc, 1), offset, base] { continue; }
        if group(l[4], &limit, 2) != byte || group(l[7], &constant, 2) != &cs("$zero")[..] || group(l[9], &default, 1) != group(l[7], &constant, 1)
            || group(l[9], &default, 3) != base || integer(group(l[9], &default, 2))? == integer(offset)? { continue; }
        let b: String = byte.iter().collect();
        let ext = |op: &str| [format!("{op} {b}, {b}, 24"), format!("{op} {b}, {b}, 0x18")];
        if !(ext("sll").iter().any(|e| *l[2] == cs(e)) && ext("sra").iter().any(|e| *l[3] == cs(e))) { continue; }
        let mut want = cs("bnez ");
        want.extend_from_slice(group(l[4], &limit, 1));
        want.extend(cs(", "));
        if !(l[5].starts_with(&want) && starts(l[8], "j ") && (w[5].0 || w[6].0)) { continue; }
        if !reversed_exits.contains(&(integer(offset)?, integer(group(l[4], &limit, 3))?)) { continue; }
        out.insert((integer(offset)?, integer(group(l[4], &limit, 3))?, integer(group(l[9], &default, 2))?, integer(group(l[7], &constant, 3))?));
    }
    Some(out)
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let targets = targets(rows)?;
    let vis = if targets.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(&format!(r"\b{ADVANCE}\b|typedef[^;\n]*\bvolatile\b[^;\n]*\b[us]8\b")).search(&context, 0).is_some() { return Some(vec![]); }
    let byte_locals: BTreeSet<Text> = locals_for(&part).iter().filter(|d| d.type_(&part) == &cs("u8")[..]).map(|d| d.name(&part).to_vec()).collect();
    let clean = &part.clean;
    let guard_p = format!(r"\s*\(\s*\(\s*s8\s*\)\s*({IDENT})\s*\)\s*>=\s*({NUMBER})\s*");
    let assign_p = r"\s*([^=;]+?)\s*=\s*([^;]+?)\s*;\s*";
    let lvalue_p = format!(r"\*\(\(([us]8)\*\)\(\(\(char\*\)({IDENT})\)\+({NUMBER})\)\)");
    let esc_re = re_m(r"\b(?:goto|break|continue|return|case|default)\b|^[ \t]*\w+\s*:");
    let ws = re(r"\s+");
    let mut options: Vec<Text> = vec![];
    for hit in re_m(r"^([ \t]*)if\s*\(").find_all(part.body()) {
        let start = part.opening + 1 + hit[0].unwrap();
        let pad = group(part.body(), &hit, 1);
        if re(&format!(r"\(\s*s8\s*\)\s*{IDENT}\s*\)\s*>=")).search(slice(clean, start, start + 540), 0).is_none() { continue; }
        // `_source_shape(part, start, targets)`
        let mut a = Arena::empty();
        let text = |a: &Arena, s: usize| -> Text { slice(clean, a.sts[s].start, a.sts[s].end).to_vec() };
        let Some(outer) = a.statement(clean, start, part.end).ok()? else { continue };
        if a.sts[outer].kind != "if" { continue; }
        let (Some(then), Some(other)) = (a.sts[outer].then.clone(), a.sts[outer].other.clone()) else { continue };
        if !then.block || !other.block { continue; }
        let (one, two) = (a.lists[then.list].clone(), a.lists[other.list].clone());
        if one.len() != 4 || two.len() != 2 || a.sts[one[2]].kind != "if" || a.sts[two[0]].kind != "label" { continue; }
        let (load, increment, guard, advance) = (one[0], one[1], one[2], one[3]);
        let (label, reset) = (two[0], two[1]);
        let gthen = a.sts[guard].then.clone().unwrap();
        let tested = a.lists[gthen.list].clone();
        if a.sts[guard].other.is_some() || tested.len() != 1 || a.sts[tested[0]].kind != "goto" { continue; }
        let lname = a.name(label).to_vec();
        if a.sts[tested[0]].target.as_deref() != Some(&lname[..]) { continue; }
        let ln: String = escape(&lname).iter().collect();
        if re(&format!(r"\bgoto\s+{ln}\s*;")).find_all(part.body()).len() != 1 { continue; }
        let (cs0, ce0) = a.sts[guard].cond.unwrap();
        let cond_text = slice(clean, cs0, ce0);
        let Some(limit) = full(&guard_p, cond_text) else { continue };
        let (old, bound) = (group(cond_text, &limit, 1).to_vec(), group(cond_text, &limit, 2).to_vec());
        let texts: Vec<Text> = [load, increment, reset].iter().map(|&n| text(&a, n)).collect();
        let m3: Vec<Option<Caps>> = texts.iter().map(|t| full(assign_p, t)).collect();
        let [Some(ma), Some(mb), Some(mc)] = [&m3[0], &m3[1], &m3[2]] else { continue };
        let (a_lhs, a_rhs) = (group(&texts[0], ma, 1), group(&texts[0], ma, 2));
        let (b_lhs, b_rhs) = (group(&texts[1], mb, 1), group(&texts[1], mb, 2));
        let (c_lhs, c_rhs) = (group(&texts[2], mc, 1), group(&texts[2], mc, 2));
        if a_lhs != &old[..] || full(NUMBER, c_rhs).is_none() { continue; }
        let strip = |e: &[char]| super::csource::sub(&ws, e, &[]);
        let (ra, rb, rc) = (strip(a_rhs), strip(b_lhs), strip(c_lhs));
        let (Some(rd), Some(tg), Some(df)) = (full(&lvalue_p, &ra), full(&lvalue_p, &rb), full(&lvalue_p, &rc)) else { continue };
        let gs = |t: &Text, m: &Caps| [group(t, m, 1).to_vec(), group(t, m, 2).to_vec(), group(t, m, 3).to_vec()];
        let (rg, tgg, dfg) = (gs(&ra, &rd), gs(&rb, &tg), gs(&rc, &df));
        if rg != tgg || rg[0] != cs("u8") || dfg[1] != rg[1] { continue; }
        let o: String = old.iter().collect();
        if full(&format!(r"\(\s*u8\s*\)\s*\(\s*{o}\s*\+\s*1\s*\)"), b_rhs).is_none() { continue; }
        let witness = (integer(&rg[2])?, integer(&bound)?, integer(&dfg[2])?, integer(c_rhs)?);
        if !targets.contains(&witness) || a.sts[advance].kind != "simple" || esc_re.search(&text(&a, advance), 0).is_some() { continue; }
        let Some(tail) = a.statement(clean, a.sts[outer].end, part.end).ok()? else { continue };
        if text(&a, tail) != cs("break;") { continue; }
        // variants' own checks
        if !byte_locals.contains(&old) || escaped(part.body(), &old) { continue; }
        let segment = slice(source, a.sts[outer].start, a.sts[tail].end);
        if re(r"/[*/]|#").search(segment, 0).is_some() { continue; }
        let b: String = rg[1].iter().collect();
        if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{o}|{b}|u8|s8)\b|\bvolatile\b[^;\n]*\b(?:{o}|{b})\b")).search(&context, 0).is_some() { continue; }
        let (oc0, oc1) = a.sts[outer].cond.unwrap();
        let condition = &source[oc0..oc1];
        let inner: Text = pad.iter().copied().chain(cs("  ")).collect();
        let (sa, sb, sc, sd) = (slice(source, a.sts[load].start, a.sts[load].end), slice(source, a.sts[increment].start, a.sts[increment].end),
            slice(source, a.sts[reset].start, a.sts[reset].end), slice(source, a.sts[advance].start, a.sts[advance].end));
        let mut rep = cs("if (");
        for p in [condition, &cs(") {\n"), &inner, sa, &cs("\n"), &inner, sb, &cs("\n"), &inner, &cs(&format!("if (((s8) {o}) < ")), &bound,
                  &cs(&format!(") goto {ADVANCE};\n")), pad, &cs("}\n"), pad, sc, &cs("\n"), pad, &cs(&format!("break;\n{ADVANCE}:\n")), pad, sd, &cs("\n"), pad, &cs("break;")] {
            rep.extend_from_slice(p);
        }
        let e: Vec<Edit> = vec![(a.sts[outer].start, a.sts[tail].end, rep)];
        options.push(edit(source, &e));
    }
    Some(if options.len() == 1 { vec![(FAMILY.to_string(), options.remove(0))] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "counted_switch_advance.variants" => {
            if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") || !a[2].starts_with('[') { return Some("ni".into()); }
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            let mut rows: Vec<[Text; 3]> = vec![];
            for item in items(a[2]) {
                if !item.starts_with('[') { return Some("ni".into()); }
                let parts = items(item);
                if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) { return Some("ni".into()); }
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
