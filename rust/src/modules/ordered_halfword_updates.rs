//! ordered_halfword_updates.py: recover ordered word snapshots stored as separate relocated halfwords.
//! Public: `applies(asm)` and `rewrite(source, name, asm, header, resolve)`. `resolve` is the Python callable (symbol to address or
//! `None`); here a closure, `None` standing for "no callable given". `None` (`ni`) only where the Python raises (a number beyond
//! `i128`, or `abi_register_names` handing back).
use super::csource::find;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{group, re};
use super::sdk_io_repairs::instructions;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

fn txt(t: &[char]) -> String { t.iter().collect() }

#[derive(Clone, Copy, PartialEq)]
enum Kind { Load, Literal, Store, Return }

const SCHEDULE: [(Kind, usize, &str); 12] = [
    (Kind::Load, 0, "$v0"), (Kind::Store, 0, "$v0"),
    (Kind::Load, 1, "$v0"), (Kind::Store, 1, "$v0"),
    (Kind::Load, 2, "$v1"), (Kind::Literal, 2, "$v0"),
    (Kind::Store, 3, "$v0"), (Kind::Store, 2, "$v1"),
    (Kind::Load, 3, "$v0"), (Kind::Store, 4, "$zero"),
    (Kind::Store, 5, "$zero"), (Kind::Return, 6, "$v0"),
];

fn full(p: &str, t: &[char]) -> Option<Caps> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

type Stores = Vec<(usize, (Text, i128, usize, usize))>;

/// `_target(asm)` as `(loads, stores, literal)`; the outer `None` is `ni`.
fn target(asm: &[char]) -> Option<Option<(Vec<(usize, i128)>, Stores, i128)>> {
    let count_sh = asm.windows(3).filter(|w| w[0] == 's' && w[1] == 'h' && w[2] == ' ').count();
    if count_sh < 7 || !asm.windows(2).any(|w| w[0] == 'l' && w[1] == 'w') { return Some(None); }
    let mut lines: Vec<Text> = vec![];
    for line in lines_of(asm)? {
        if line.starts_with(&cs("glabel ")) || line.starts_with(&cs("endlabel ")) { continue; }
        lines.push(line.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '));
    }
    if lines.len() != 20 { return Some(None); }
    let (mut loads, mut stores, mut cursor, mut literal) = (vec![], vec![], 0usize, None);
    for (kind, slot, register) in SCHEDULE {
        let reg = txt(&escape(&cs(register)));
        match kind {
            Kind::Load => {
                let Some(m) = full(&format!(r"lw {reg}, ({NUMBER})\(\$a0\)"), &lines[cursor]) else { return Some(None) };
                loads.push((slot, integer(group(&lines[cursor], &m, 1))?));
                cursor += 1;
            }
            Kind::Literal => {
                let Some(m) = full(&format!(r"addiu {reg}, \$zero, ({NUMBER})"), &lines[cursor]) else { return Some(None) };
                literal = Some(integer(group(&lines[cursor], &m, 1))?);
                cursor += 1;
            }
            _ => {
                let count = if kind == Kind::Return { 3 } else { 2 };
                let jump = if count == 3 { r"jr \$ra\n" } else { "" };
                let mut joined: Text = vec![];
                for (i, l) in lines[cursor..(cursor + count).min(lines.len())].iter().enumerate() {
                    if i > 0 { joined.push('\n'); }
                    joined.extend_from_slice(l);
                }
                let p = format!(
                    r"lui \$at, %hi\((?P<base>{IDENT}) \+ (?P<offset>{NUMBER})\)\n{jump}sh {reg}, %lo\((?P=base) \+ (?P=offset)\)\(\$at\)"
                );
                let Some(m) = full(&p, &joined) else { return Some(None) };
                stores.push((slot, (group(&joined, &m, 1).to_vec(), integer(group(&joined, &m, 2))?, cursor, cursor + count - 1)));
                cursor += count;
            }
        }
    }
    Some(Some((loads, stores, literal.unwrap())))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    Some(target(asm)?.is_some())
}

/// `rewrite(source, name, asm, header='', resolve=None)`; the outer `None` is `ni`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char], resolve: Option<&dyn Fn(&[char]) -> Option<i128>>) -> Option<Option<Text>> {
    let has = |t: &[char], n: &str| t.windows(n.chars().count()).any(|w| w.iter().copied().eq(n.chars()));
    let Some(resolve) = resolve else { return Some(None) };
    if !has(source, "M2C_FIELD") { return Some(None); }
    let Some((loads, stores, literal)) = target(asm)? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let sig = re(&format!(r"\bvoid\s+{}\(void \*({IDENT})\)\s*$", txt(&escape(name))));
    let Some(signature) = sig.search(&part.clean[..part.opening], 0) else { return Some(None) };
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    if has(&both, "__repair_snapshot") { return Some(None); }
    let arg = group(&part.clean, &signature, 1).to_vec();
    let start = part.opening + 1;
    let Some(end) = part.clean[start..part.end.min(part.clean.len())].iter().rposition(|c| *c == '}').map(|p| p + start) else { return None };
    let statements: Vec<&[char]> = part.clean[start..end].split(|c| *c == ';').collect();
    if statements.len() != 8 || statements[7].iter().any(|c| !py_isspace(*c)) { return Some(None); }
    let mut updates: Vec<(i128, (bool, i128))> = vec![];
    let item_re = format!(
        r"\s*M2C_FIELD\(&({IDENT}), s16 \*, ({NUMBER})\) = (?:({NUMBER})|\(s16\) M2C_FIELD\({}, s32 \*, ({NUMBER})\))\s*",
        txt(&arg)
    );
    for st in &statements[..7] {
        let Some(m) = full(&item_re, st) else { return Some(None) };
        let Some(base) = resolve(group(st, &m, 1)) else { return Some(None) };
        let address = base + integer(group(st, &m, 2))?;
        if updates.iter().any(|(a, _)| *a == address) { return Some(None); }
        let value = if m[8].is_some() { (true, integer(group(st, &m, 4))?) } else { (false, integer(group(st, &m, 3))?) };
        updates.push((address, value));
    }
    let words = instructions(asm);
    if words.len() != 20 { return Some(None); }
    let load = |slot: usize| loads.iter().find(|(s, _)| *s == slot).unwrap().1;
    let expected: [(bool, i128); 7] = [(true, load(0)), (true, load(1)), (true, load(2)), (false, literal), (false, 0), (false, 0), (true, load(3))];
    let mut aliases: Vec<String> = vec![];
    let mut both_nl = source.to_vec();
    both_nl.push('\n');
    both_nl.extend_from_slice(header);
    for (slot, update) in expected.iter().enumerate() {
        let (base_name, offset, high, low) = &stores.iter().find(|(s, _)| *s == slot).unwrap().1;
        let Some(base) = resolve(base_name) else { return Some(None) };
        let (high_word, low_word) = (words[*high] as i128, words[*low] as i128);
        if high_word >> 16 != 0x3C01 || low_word >> 26 != 41 || (low_word >> 21) & 31 != 1 { return Some(None); }
        let displacement = (low_word & 0x7FFF) - (low_word & 0x8000);
        let address = (((high_word & 0xFFFF) << 16) + displacement) & 0xFFFF_FFFF;
        if address != base + offset || address % 2 != 0 { return Some(None); }
        match updates.iter().find(|(a, _)| *a == address) {
            Some((_, v)) if v == update => {}
            _ => return Some(None),
        }
        let alias = format!("D_{address:08X}");
        if resolve(&cs(&alias)) != Some(address) || aliases.contains(&alias) || re(&format!(r"\b{alias}\b")).search(&both_nl, 0).is_some() {
            return Some(None);
        }
        aliases.push(alias);
    }
    let (a, b, c, marker, clear_a, clear_b, d) = (&aliases[0], &aliases[1], &aliases[2], &aliases[3], &aliases[4], &aliases[5], &aliases[6]);
    let declarations: String = aliases.iter().map(|al| format!("extern s16 {al};\n")).collect();
    let ar = txt(&arg);
    let (l0, l1, l2, l3) = (load(0), load(1), load(2), load(3));
    let lines = [
        "".to_string(),
        "    s32 __repair_snapshot0;".to_string(),
        "    s32 __repair_snapshot1;".to_string(),
        "".to_string(),
        format!("    __repair_snapshot0 = *(s32 *)((char *){ar} + 0x{l0:X});"),
        format!("    {a} = (s16) __repair_snapshot0;"),
        format!("    __repair_snapshot0 = *(s32 *)((char *){ar} + 0x{l1:X});"),
        format!("    {b} = (s16) __repair_snapshot0;"),
        format!("    __repair_snapshot1 = *(s32 *)((char *){ar} + 0x{l2:X});"),
        format!("    {marker} = 0x{literal:X};"),
        format!("    {c} = (s16) __repair_snapshot1;"),
        format!("    __repair_snapshot0 = *(s32 *)((char *){ar} + 0x{l3:X});"),
        format!("    {clear_a} = 0;"),
        format!("    {clear_b} = 0;"),
        format!("    {d} = (s16) __repair_snapshot0;"),
        "".to_string(),
    ];
    let body = lines.join("\n");
    let definition = find(source, name)?.0;
    Some(Some(edit(source, &[(definition, definition, cs(&format!("{declarations}\n"))), (start, end, cs(&body))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ordered_halfword_updates.applies" => applies(&text(a[0])).map(b),
        "ordered_halfword_updates.rewrite" => {
            // (source, name, asm, header, table, flag): `table` stands for `resolve` when `flag` is set
            let table: Vec<(Text, i128)> = items(a[4]).iter().map(|p| { let it = items(p); (text(it[0]), it[1].parse().unwrap()) }).collect();
            let f = move |n: &[char]| table.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let (src, nm, asm, hd) = (text(a[0]), text(a[1]), text(a[2]), text(a[3]));
            let r = if a[5] == "1" { rewrite(&src, &nm, &asm, &hd, Some(&f)) } else { rewrite(&src, &nm, &asm, &hd, None) };
            r.map(|x| opt(x, |t| s(&t)))
        }
        _ => None,
    }
}
