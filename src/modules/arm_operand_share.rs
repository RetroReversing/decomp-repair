//! arm_operand_share.py: the byte reads of a word that several arms assemble the same way, held in locals the arms share.
//! `variants(source, name, header)` is complete; `None` (ni) where `c_scan.enclosing_block` would raise.
use super::c_scan;
use super::csource::sub;
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, slice_from};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type Edit = (usize, usize, Text);

const FAMILY: &str = "arm_operand_share";
const POINTER_FAMILY: &str = "arm_operand_share_block_pointer";
const ORDER_FAMILY: &str = "arm_operand_share_arm_order";
const LIMIT: usize = 8;
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

struct Ni;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn read_re() -> crate::pyre::Regex {
    re(&format!(r"\b{IDENT}\s*\[\s*-?\s*{NUMBER}\s*\]"))
}
fn statement_re() -> crate::pyre::Regex {
    re(&format!(r"\b({IDENT})\s*=\s*([^;{{}}=!<>]*(?:(?:<<|>>)[^;{{}}=!<>]*)*);"))
}
fn simple_re() -> crate::pyre::Regex {
    re(&format!(r"(?<=[;{{}}])([ \t]*\n?[ \t]*)({IDENT})\s*=(?!=)([^;{{}}]*);"))
}

/// `_opening(clean, position, floor)`.
fn opening(clean: &[char], position: usize, floor: usize) -> Result<isize, Ni> {
    c_scan::enclosing_block(clean, position as isize, floor as isize + 1).ok_or(Ni)
}

struct Occurrence {
    hit: Caps,
    reads: Vec<Caps>,
    shape: Text,
}

fn occurrences(part: &View) -> Vec<Occurrence> {
    let clean = &part.clean;
    let mut found = vec![];
    for hit in finditer(&statement_re(), clean, part.opening + 1, part.end - 1) {
        let before = rstrip(slice(clean, part.opening + 1, hit[0].unwrap()));
        if let Some(&c) = before.last() {
            if !";{}:".contains(c) {
                continue;
            }
        }
        let reads = finditer(&read_re(), clean, hit[4].unwrap(), hit[5].unwrap());
        if reads.len() < 2 {
            continue;
        }
        let expr = group(clean, &hit, 2);
        let a = sub(&read_re(), expr, &cs("@"));
        let b = sub(&re(NUMBER), &a, &cs("#"));
        let shape = sub(&re(r"\s"), &b, &[]);
        if fullmatch(&[&cs(r"[()@#|+<>]*")], 0, &shape).is_none() || re(r"(?<!<)<(?!<)|(?<!>)>(?!>)").search(&shape, 0).is_some() {
            continue;
        }
        found.push(Occurrence { hit, reads, shape });
    }
    found
}

fn names_for(text: &[char], dst: &[char], count: usize) -> Option<Vec<Text>> {
    for pattern in [0, 1, 2] {
        let names: Vec<Text> = (0..count)
            .map(|i| {
                let d = st(dst);
                cs(&match pattern {
                    0 => format!("{d}{i}"),
                    1 => format!("{d}_op{i}"),
                    _ => format!("{d}_byte{i}"),
                })
            })
            .collect();
        if !names.iter().any(|n| re(&format!(r"\b{}\b", esc(n))).search(text, 0).is_some()) {
            return Some(names);
        }
    }
    None
}

fn set_before(clean: &[char], set_end: usize, ref_start: usize, pointer: &[char]) -> bool {
    if set_end <= ref_start {
        return true;
    }
    let squashed: Text = slice(clean, ref_start, set_end).iter().copied().filter(|&c| c != ' ').collect();
    let mut want = pointer.to_vec();
    want.push('=');
    squashed.starts_with(&want)
}

/// `_block_pointer(part, statement_start)`: the edit declaring the enclosing block's first-statement pointer there.
fn block_pointer(part: &View, statement_start: usize) -> Result<Option<Edit>, Ni> {
    let clean = &part.clean;
    let at = opening(clean, statement_start, part.opening)?;
    let first = if at > part.opening as isize {
        re(&format!(r"\{{\s*({IDENT})\s*=\s*[^;{{}}]+;")).match_at(clean, at as usize)
    } else {
        None
    };
    let Some(first) = first else { return Ok(None) };
    let pointer = group(clean, &first, 1).to_vec();
    let p = esc(&pointer);
    let body = slice(clean, part.opening + 1, part.end);
    let decl = re(&format!(
        r"(?m)^[ \t]*((?:(?:const|volatile|struct|union|unsigned|signed)\s+)*{IDENT})\s*(\*[\s*]*){p}\s*;"
    ))
    .search(body, 0);
    let Some(decl) = decl else { return Ok(None) };
    if address_taken(part.body(), &pointer) || re(&format!(r"[\s*]{p}\s*[;=,\[)]")).find_all(body).is_empty() {
        return Ok(None);
    }
    let declared = (part.opening + 1 + decl[0].unwrap(), part.opening + 1 + decl[1].unwrap());
    let mut sets: Vec<(isize, usize)> = vec![];
    let upto = slice(clean, 0, part.end);
    for hit in re(&format!(r"(?<=[;{{}}])\s*\b{p}\s*=(?!=)")).find_all(upto) {
        if hit[0].unwrap() > part.opening {
            let key = opening(clean, hit[0].unwrap(), part.opening)?;
            if !sets.iter().any(|s| s.0 == key) {
                sets.push((key, hit[1].unwrap()));
            }
        }
    }
    for r in re(&format!(r"\b{p}\b")).find_all(upto) {
        let rs = r[0].unwrap();
        if rs <= part.opening || (declared.0 <= rs && rs < declared.1) {
            continue;
        }
        if (rs >= 2 && slice(clean, rs.saturating_sub(2), rs) == cs("->").as_slice()) || clean[rs - 1] == '.' {
            continue;
        }
        let mut block = opening(clean, rs, part.opening)?;
        while block > part.opening as isize {
            let ok = sets.iter().find(|s| s.0 == block).map_or(false, |s| set_before(clean, s.1, rs, &pointer));
            if ok {
                break;
            }
            block = opening(clean, block as usize, part.opening)?;
        }
        if block <= part.opening as isize {
            return Ok(None);
        }
    }
    let stars: Text = group(body, &decl, 2).iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
    let mut text = group(body, &decl, 1).to_vec();
    text.push(' ');
    text.extend_from_slice(&stars);
    Ok(Some((first[2].unwrap(), first[2].unwrap(), text)))
}

/// `_neighbours(part, hit)`: `{dst: simple-statement match}` of the block holding `hit`.
fn neighbours(part: &View, hit: &Caps) -> Result<Vec<(Text, Caps)>, Ni> {
    let clean = &part.clean;
    let block = opening(clean, hit[0].unwrap(), part.opening)?;
    if block <= part.opening as isize {
        return Ok(vec![]);
    }
    let block = block as usize;
    let closed = c_scan::close(clean, block as isize, &['{'], &['}']).ok_or(Ni)?;
    let stop = if closed > 0 { closed as usize } else { hit[1].unwrap() };
    let mut found: Vec<(Text, Caps)> = vec![];
    let dst = group(clean, hit, 1);
    for other in finditer(&simple_re(), clean, block, stop) {
        let odst = group(clean, &other, 2);
        if odst == dst {
            continue;
        }
        if opening(clean, other[4].unwrap(), part.opening)? != block as isize {
            continue;
        }
        if re(&format!(r"{IDENT}\s*\(|\+\+|--")).search(group(clean, &other, 3), 0).is_some() {
            continue;
        }
        if !found.iter().any(|f| f.0 == odst) {
            found.push((odst.to_vec(), other));
        }
    }
    Ok(found)
}

/// `_moves(part, sites)`.
fn moves(part: &View, sites: &[(Caps, Vec<Caps>)]) -> Result<Vec<Edit>, Ni> {
    let clean = &part.clean;
    let first = neighbours(part, &sites[0].0)?;
    let mut out: Vec<Edit> = vec![];
    for (hit, _) in &sites[1..] {
        let mine = neighbours(part, hit)?;
        for (var, there) in &first {
            let Some((_, here)) = mine.iter().find(|m| &m.0 == var) else { continue };
            let (h_start, h_end) = (here[0].unwrap(), here[1].unwrap());
            if (there[0].unwrap() < sites[0].0[0].unwrap()) == (h_start < hit[0].unwrap()) {
                continue;
            }
            let (lo, hi) = if h_start < hit[0].unwrap() {
                let (a, b) = (h_end, hit[0].unwrap());
                (a.min(b), a.max(b))
            } else {
                (hit[1].unwrap(), h_start)
            };
            let between = slice(clean, lo, hi).to_vec();
            let mut assigned: BTreeSet<Text> = re(&format!(r"\b({IDENT})\s*=(?!=)")).find_all(&between).iter().map(|m| group(&between, m, 1).to_vec()).collect();
            assigned.insert(group(clean, hit, 1).to_vec());
            let mut scan_text = between.clone();
            scan_text.extend_from_slice(group(clean, hit, 2));
            let rhs_names: BTreeSet<Text> = re(IDENT).find_all(group(clean, here, 3)).iter().map(|m| group(group(clean, here, 3), m, 0).to_vec()).collect();
            if re(&format!(r"\b{}\b", esc(var))).search(&scan_text, 0).is_some() || assigned.intersection(&rhs_names).next().is_some() {
                return Ok(vec![]);
            }
            let dst_start = here[4].unwrap();
            let line = clean[..dst_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let mut text: Text = slice(&part.source, dst_start, h_end).to_vec();
            text.push('\n');
            let tail = re(r"[ \t]*\n?").match_at(slice_from(clean, h_end), 0).unwrap();
            out.push((line, h_end + tail[1].unwrap(), vec![]));
            if h_start < hit[0].unwrap() {
                let mut t = vec!['\n'];
                t.extend_from_slice(slice(clean, line, dst_start));
                t.extend_from_slice(rstrip(&text));
                out.push((hit[1].unwrap(), hit[1].unwrap(), t));
            } else {
                let mut t = cs("BEFORE:");
                t.extend_from_slice(&text);
                t.extend_from_slice(slice(clean, line, dst_start));
                out.push((hit[0].unwrap(), hit[0].unwrap(), t));
            }
        }
    }
    Ok(out)
}

struct Group {
    dst: Text,
    shape: Text,
    count: usize,
    sites: Vec<(Caps, Vec<Caps>)>,
}

fn run(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    let jumps = re(r"\bgoto\b").search(part.body(), 0).is_some();
    let mut groups: Vec<Group> = vec![];
    for o in occurrences(&part) {
        let dst = group(&part.clean, &o.hit, 1).to_vec();
        let count = o.reads.len();
        match groups.iter_mut().find(|g| g.dst == dst && g.shape == o.shape && g.count == count) {
            Some(g) => g.sites.push((o.hit, o.reads)),
            None => groups.push(Group { dst, shape: o.shape.clone(), count, sites: vec![(o.hit, o.reads)] }),
        }
    }
    let mut context = header.to_vec();
    context.extend_from_slice(source);
    let integer = if re(r"\bs32\b").search(&context, 0).is_some() { "s32" } else { "int" };
    let top = part.opening + 1;
    let lead = re(r"\n?([ \t]*)").match_at(slice(&part.clean, top, part.end), 0).unwrap();
    let ind = slice(&part.clean, top, part.end)[lead[2].unwrap()..lead[3].unwrap()].to_vec();
    let indent = if ind.is_empty() { cs("    ") } else { ind };
    let mut results: Vec<(String, Text)> = vec![];
    for g in &groups {
        if g.sites.len() < 2 {
            continue;
        }
        let Some(names) = names_for(&context, &g.dst, g.count) else { continue };
        let mut pointers: Vec<Option<Edit>> = vec![];
        for (hit, _) in &g.sites {
            pointers.push(if jumps { None } else { block_pointer(&part, hit[0].unwrap())? });
        }
        for used in [g.count, g.count - 1] {
            if used < 2 {
                continue;
            }
            let mut decl = vec!['\n'];
            decl.extend_from_slice(&indent);
            decl.extend_from_slice(&cs(&format!("{integer} {};", names[..used].iter().map(|n| st(n)).collect::<Vec<_>>().join(", "))));
            let edits0: Vec<Edit> = vec![(top, top, decl)];
            let all_moves = moves(&part, &g.sites)?;
            let mut before: Vec<(usize, Text)> = vec![];
            let mut real_moves: Vec<Edit> = vec![];
            for m in all_moves {
                if m.2.starts_with(&cs("BEFORE:")) {
                    before.push((m.0, m.2[7..].to_vec()));
                } else {
                    real_moves.push(m);
                }
            }
            let (mut plain, mut ordered) = (edits0.clone(), edits0.clone());
            for (hit, reads) in &g.sites {
                let line = part.clean[..hit[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let hl = re(r"[ \t]*").match_at(slice_from(&part.clean, line), 0).unwrap();
                let here = slice_from(&part.clean, line)[..hl[1].unwrap()].to_vec();
                let mut sets: Text = vec![];
                for (i, read) in reads[..used].iter().enumerate() {
                    sets.extend_from_slice(&names[i]);
                    sets.extend_from_slice(&cs(" = "));
                    sets.extend_from_slice(slice(source, read[0].unwrap(), read[1].unwrap()));
                    sets.extend_from_slice(&cs(";\n"));
                    sets.extend_from_slice(&here);
                }
                plain.push((hit[0].unwrap(), hit[0].unwrap(), sets.clone()));
                let mut o = before.iter().find(|b| b.0 == hit[0].unwrap()).map_or(vec![], |b| b.1.clone());
                o.extend_from_slice(&sets);
                ordered.push((hit[0].unwrap(), hit[0].unwrap(), o));
                for (i, read) in reads[..used].iter().enumerate() {
                    plain.push((read[0].unwrap(), read[1].unwrap(), names[i].clone()));
                    ordered.push((read[0].unwrap(), read[1].unwrap(), names[i].clone()));
                }
            }
            ordered.extend(real_moves.iter().cloned());
            let mut choices: Vec<(&str, &Vec<Edit>, Vec<Option<Edit>>)> = vec![(FAMILY, &plain, vec![]), (POINTER_FAMILY, &plain, pointers.clone())];
            if !real_moves.is_empty() {
                choices.push((ORDER_FAMILY, &ordered, pointers.clone()));
                choices.push((ORDER_FAMILY, &ordered, vec![]));
            }
            for (family, base, extra) in choices {
                if extra.iter().any(|e| e.is_none()) {
                    continue;
                }
                let extra: Vec<Edit> = extra.into_iter().flatten().collect();
                let mut uniq = extra.clone();
                uniq.sort();
                uniq.dedup();
                if uniq.len() != extra.len() {
                    continue;
                }
                let mut all = base.clone();
                all.extend(extra);
                let text = edit(source, &all);
                if text != source && !results.iter().any(|(f, t)| f == family && *t == text) {
                    results.push((family.to_string(), text));
                }
                if results.len() >= LIMIT {
                    return Ok(results);
                }
            }
        }
    }
    Ok(results)
}

/// `variants(source, name, header='')`; `None`: keep the Python.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name, header).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_operand_share.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let Some(r) = variants(&text(a[0]), &text(a[1]), &header) else { return Some("ni".to_string()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
