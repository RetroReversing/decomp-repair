//! kmc_cast_repairs.py: KMC casts supported by a measured load or read-modify-write mismatch.
//! Public: [`variants`]`(source, name, header, rows, flags)`, [`float_table_applies`], [`rewrite_float_table`],
//! [`missing_or_literals`], [`load_gaps`]. `Err(())` (answered `ni`) only where the Python raises (`int(x, 0)` on a decimal with a
//! leading zero, `abi_register_names` on a non-ASCII digit) or a number is beyond 128 bits.
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, View, IDENT, NUMBER};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{close_paren, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;
/// `(marker, target text, candidate text)`.
pub type Row = (Text, Text, Text);

const REG: &str = r"\$\w+";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn gr<'a>(t: &'a [char], m: &Caps, k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn go<'a>(t: &'a [char], m: &Caps, k: usize) -> Option<&'a [char]> {
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
/// `int(text, 0)` with an optional leading `-`.
fn int_auto(t: &[char]) -> R<i128> {
    let (neg, rest) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let v = int0(rest)?.ok_or(())?;
    let v = i128::try_from(v).map_err(|_| ())?;
    Ok(if neg { -v } else { v })
}
fn contains(t: &[char], s: &str) -> bool {
    super::pattern_repairs::contains(t, s)
}
fn mem_re() -> String {
    format!(r"(lbu?|lhu?|lw|lwc1|sw)\s+({REG}),\s*((?:-?(?:0x[0-9a-f]+|\d+))?\({REG}\))")
}
fn memory(t: &[char]) -> Option<Caps> {
    full(&mem_re(), t)
}
fn type_kind(t: &str) -> &'static str {
    match t {
        "f32" | "float" => "lwc1",
        _ => "lw",
    }
}

/// `load_gaps(rows)`: `{'lw', 'lwc1'}` found, in the order the Python's set would be tested (`lw`, `lwc1`).
pub fn load_gaps(rows: &[Row]) -> BTreeSet<&'static str> {
    let mut gaps = BTreeSet::new();
    for (i, (marker, target, candidate)) in rows.iter().enumerate() {
        let (want, have) = (memory(target), memory(candidate));
        let (Some(want), Some(have)) = (want, have) else { continue };
        if *marker == [' '] || gr(target, &want, 3) != gr(candidate, &have, 3) || !["lb", "lbu", "lh", "lhu"].contains(&st(gr(candidate, &have, 1)).as_str()) {
            continue;
        }
        let op = st(gr(target, &want, 1));
        if op == "lw" {
            gaps.insert("lw");
        } else if op == "lwc1" {
            let following: Vec<&Text> = rows[i + 1..rows.len().min(i + 6)].iter().map(|r| &r.2).filter(|t| !t.is_empty()).collect();
            let mv = format!(r"mtc1\s+{},\s*({REG})", e(gr(candidate, &have, 2)));
            for j in 0..following.len().saturating_sub(1) {
                if let Some(m) = full(&mv, following[j]) {
                    let reg = e(gr(following[j], &m, 1));
                    if following[j + 1..].iter().any(|op| full(&format!(r"cvt\.s\.w\s+{REG},\s*{reg}"), op).is_some()) {
                        gaps.insert("lwc1");
                        break;
                    }
                }
            }
        }
    }
    gaps
}

fn typed_loads(source: &[char], header: &[char], part: &View, rows: &[Row]) -> Vec<(String, Text)> {
    let gaps = load_gaps(rows);
    if gaps.is_empty() {
        return vec![];
    }
    let mut known = blank(header);
    known.push('\n');
    known.extend_from_slice(&part.clean);
    let assignment = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*(\(\s*(f32|float|s32|u32|int)\s*\)\s*\*\s*({IDENT}))\s*;"));
    let body = part.body();
    let mut by_kind: Vec<(&str, Vec<(Text, Edit)>)> = vec![];
    for m in assignment.find_all(body) {
        let (dest, typ, pointer) = (gr(body, &m, 1), st(gr(body, &m, 3)), gr(body, &m, 4));
        let kind = type_kind(&typ);
        if !gaps.contains(kind) || !has(&format!(r"\b(?:u8|s8|u16|s16|char|short)\s*\*\s*{}\s*;", e(pointer)), body) {
            continue;
        }
        if !has(&format!(r"\b{typ}\s+{}\s*(?=[;=,)])", e(dest)), &known) {
            continue;
        }
        let (start, end) = (part.opening + 1 + m[4].unwrap(), part.opening + 1 + m[5].unwrap());
        let seg = slice(source, start, end);
        if has(r"/[*/]", seg) {
            continue;
        }
        let mut rep = cs(&format!("*({typ} *)"));
        rep.extend_from_slice(pointer);
        rep.extend(std::iter::repeat('\n').take(seg.iter().filter(|&&c| c == '\n').count()));
        match by_kind.iter_mut().find(|(k, _)| *k == kind) {
            Some(x) => x.1.push((pointer.to_vec(), (start, end, rep))),
            None => by_kind.push((kind, vec![(pointer.to_vec(), (start, end, rep))])),
        }
    }
    let eligible: Vec<&(Text, Edit)> = by_kind.iter().filter(|(_, c)| c.len() == 1).map(|(_, c)| &c[0]).collect();
    let mut result: Vec<(String, Text)> = eligible.iter().map(|(_, ch)| ("kmc_typed_load".to_string(), edit(source, &[ch.clone()]))).collect();
    if eligible.len() == 2 && eligible[0].0 == eligible[1].0 {
        let both: Vec<Edit> = eligible.iter().map(|(_, ch)| ch.clone()).collect();
        result.insert(0, ("kmc_typed_load".to_string(), edit(source, &both)));
    }
    result
}

/// `_array_read(part, context, named, relocated)`: `(declaration type span, position of the `*`)`.
fn array_read(part: &View, context: &[char], named: Option<&[char]>, relocated: &BTreeSet<Text>) -> Option<((usize, usize), usize)> {
    let mut hits: Vec<((usize, usize), usize)> = vec![];
    let char_array = re_m(&format!(r"^[ \t]*extern\s+(char)\s+({IDENT})\s*\[\s*\]\s*;"));
    for d in finditer(&char_array, &part.clean, 0, part.opening) {
        let symbol = gr(&part.clean, &d, 2);
        if Some(symbol) != named && (named.is_some_and(|n| !n.is_empty()) || !relocated.contains(symbol)) {
            continue;
        }
        let sy = e(symbol);
        if declarators(context, symbol).len() != 1 || complex_declarator(context, symbol) || re_m(&format!(r"^\s*#\s*define\s+{}\b", st(symbol))).search(context, 0).is_some() {
            continue;
        }
        let token = re(&format!(r"\b{}\b", st(symbol)));
        let _ = sy;
        if token.find_all(context).len() != 2 {
            continue;
        }
        let Some(usage) = token.search(&part.clean[..part.end.min(part.clean.len())], part.opening + 1) else { continue };
        let ustart = usage[0].unwrap();
        let region = slice(&part.clean, part.opening + 1, ustart);
        for load in re(r"\*\s*\(").find_all(region) {
            let opening = part.opening + load[1].unwrap();
            let end = super::pattern_repairs::close(&part.clean, opening, '(', ')');
            if let Some(end) = end.filter(|&x| x != 0) {
                if end > ustart && re(r"\s*(?:=|[+\-*/%&|^]=|\+\+|--)").match_at(&part.clean[end..], 0).is_none() {
                    hits.push(((d[2].unwrap(), d[3].unwrap()), part.opening + 1 + load[0].unwrap()));
                    break;
                }
            }
        }
    }
    if hits.len() == 1 { Some(hits[0]) } else { None }
}

fn byte_immediate_register(wanted: &[char], actual: &[char]) -> Option<String> {
    let imm = full(&format!(r"addiu ({REG}), \$zero, (?:0[xX][fF][fF]|255)"), wanted)?;
    let r = e(gr(wanted, &imm, 1));
    full(&format!(r"addiu {r}, \$zero, -(?:0x1|1)"), actual).map(|_| r)
}

fn unsigned_ff_store(part: &View, context: &[char], rows: &[Row], i: usize) -> R<Option<Edit>> {
    let (_, wanted, actual) = &rows[i];
    let Some(reg) = byte_immediate_register(wanted, actual) else { return Ok(None) };
    let store = format!(r"sb {reg}, %lo\(({IDENT})\)\({REG}\)");
    let mut return_slot = false;
    let mut symbol: Option<Text> = None;
    for (marker, op, previous) in &rows[i + 1..rows.len().min(i + 5)] {
        if *marker == [' '] && op == previous {
            if let Some(h) = full(&store, op) {
                symbol = Some(gr(op, &h, 1).to_vec());
                break;
            }
        }
        if !return_slot && *marker == [' '] && op == previous && *op == cs("jr $ra") {
            return_slot = true;
            continue;
        }
        if return_slot || has_at_start(&format!(r"\w+\s+{reg}(?:,|$)|(?:[bj]\w*)\s"), op) {
            return Ok(None);
        }
    }
    let Some(symbol) = symbol else { return Ok(None) };
    let sy = st(&symbol);
    let decl = re_m(&format!(r"^[ \t]*extern\s+(s8)\s+{sy}\s*;"));
    let m = decl.search(&part.clean[..part.opening], 0);
    let assignment: Vec<Caps> = re(&format!(r"\b{sy}\s*=\s*({NUMBER})\s*;")).find_all(part.body());
    let Some(m) = m else { return Ok(None) };
    if declarators(context, &symbol).len() != 1
        || complex_declarator(context, &symbol)
        || re(&format!(r"\b{sy}\b")).find_all(context).len() != 2
        || assignment.len() != 1
        || integer(gr(part.body(), &assignment[0], 1)).ok_or(())? != 255
    {
        return Ok(None);
    }
    Ok(Some((m[2].unwrap(), m[3].unwrap(), cs("unsigned char"))))
}

fn has_at_start(p: &str, t: &[char]) -> bool {
    re(p).match_at(t, 0).is_some()
}

fn narrow_array_loads(source: &[char], header: &[char], part: &View, rows: &[Row], flags: &[Text]) -> R<Vec<(String, Text)>> {
    if !contains(source, "char") {
        return Ok(vec![]);
    }
    let changes: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.0 != [' ']).map(|(i, _)| i).collect();
    if !(1..=2).contains(&changes.len()) {
        return Ok(vec![]);
    }
    let narrow = format!(r"(lbu|lhu|lb) ({REG}), ((?:%lo\(({IDENT})\)|(?:0x0|0)?)\({REG}\))");
    let mut found: Option<(usize, Caps, Text)> = None;
    for &index in &changes {
        let (Some(w), Some(a)) = (full(&narrow, &rows[index].1), full(&narrow, &rows[index].2)) else { continue };
        let (wt, at_) = (&rows[index].1, &rows[index].2);
        let pair = (st(gr(wt, &w, 1)), st(gr(at_, &a, 1)));
        let ok = [("lbu", "lb"), ("lhu", "lb"), ("lhu", "lbu")].iter().any(|(x, y)| pair.0 == *x && pair.1 == *y);
        if ok && gr(wt, &w, 2) == gr(at_, &a, 2) && gr(wt, &w, 3) == gr(at_, &a, 3) {
            found = Some((index, w, wt.clone()));
            break;
        }
    }
    let Some((index, wanted, wtext)) = found else { return Ok(vec![]) };
    let named = go(&wtext, &wanted, 4);
    let mut relocated: BTreeSet<Text> = BTreeSet::new();
    for (_, target, _) in rows {
        for m in re(&format!(r"%hi\(({IDENT})\)")).find_all(target) {
            relocated.insert(gr(target, &m, 1).to_vec());
        }
    }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let Some((declaration, at)) = array_read(part, &context, named, &relocated) else { return Ok(vec![]) };
    if st(gr(&wtext, &wanted, 1)) == "lhu" {
        if named.map_or(true, |n| n.is_empty()) || changes.len() != 1 || flags.iter().any(|f| st(f) == "-fstrict-aliasing") {
            return Ok(vec![]);
        }
        return Ok(vec![("kmc_unsigned_halfword_array_load".into(), edit(source, &[(at + 1, at + 1, cs("(u16 *)"))]))]);
    }
    let mut edits: Vec<Edit> = vec![(declaration.0, declaration.1, cs("unsigned char"))];
    if changes.len() == 2 {
        let other = *changes.iter().find(|&&i| i != index).unwrap();
        let Some(literal) = unsigned_ff_store(part, &context, rows, other)? else { return Ok(vec![]) };
        edits.push(literal);
        return Ok(vec![("kmc_unsigned_byte_load_and_store".into(), edit(source, &edits))]);
    }
    Ok(vec![("kmc_unsigned_byte_array".into(), edit(source, &edits))])
}

/// `missing_or_literals(rows)`: the high-word constants feeding a missing OR (a value beyond 128 bits is `u128::MAX`).
pub fn missing_or_literals(rows: &[Row]) -> R<Vec<u128>> {
    let target: Vec<&Row> = rows.iter().filter(|r| !r.1.is_empty()).collect();
    let mut out = vec![];
    if target.len() < 3 {
        return Ok(out);
    }
    for i in 1..target.len() - 1 {
        let (marker, instruction, candidate) = target[i];
        if *marker == [' '] || !candidate.is_empty() {
            continue;
        }
        let Some(op) = full(&format!(r"or\s+({REG}),\s*({REG}),\s*({REG})"), instruction) else { continue };
        let (Some(load), Some(store)) = (memory(&target[i - 1].1), memory(&target[i + 1].1)) else { continue };
        let (lt, stt) = (&target[i - 1].1, &target[i + 1].1);
        let (o1, o2, o3) = (gr(instruction, &op, 1), gr(instruction, &op, 2), gr(instruction, &op, 3));
        if !(st(gr(lt, &load, 1)) == "lw" && st(gr(stt, &store, 1)) == "sw" && gr(lt, &load, 3) == gr(stt, &store, 3) && gr(stt, &store, 2) == o1 && (gr(lt, &load, 2) == o2 || gr(lt, &load, 2) == o3)) {
            continue;
        }
        let ld = gr(lt, &load, 2);
        let constant = if ld == o2 { o3 } else { o2 };
        if constant == ld {
            continue;
        }
        let lo = i.saturating_sub(48);
        let hi = i - 1;
        for k in (lo..hi.max(lo)).rev() {
            let previous = &target[k].1;
            if let Some(u) = full(&format!(r"lui\s+({REG}),\s*(0x[0-9a-f]+|\d+)"), previous) {
                if gr(previous, &u, 1) == constant {
                    out.push(match int0(gr(previous, &u, 2))? {
                        Some(v) if v < (1u128 << 100) => v << 16,
                        _ => u128::MAX,
                    });
                    break;
                }
            }
            if has_at_start(&format!(r"\w+\s+{}(?:,|$)", e(constant)), previous) {
                break;
            }
            if (previous.starts_with(&cs("jal ")) || previous.starts_with(&cs("jalr "))) && full(r"\$s[0-7]", constant).is_none() {
                break;
            }
        }
    }
    Ok(out)
}

fn truncated_literal(source: &[char], part: &View, rows: &[Row]) -> R<Vec<(String, Text)>> {
    let literals: BTreeSet<u128> = missing_or_literals(rows)?.into_iter().collect();
    if literals.is_empty() {
        return Ok(vec![]);
    }
    let narrow = r"(?:u8|u16|unsigned\s+(?:char|short))";
    let pattern = re(&format!(r"(?<!\|)\|(?!\|)\s*(\(\s*({narrow})\s*\)\s*)(0[xX][\da-fA-F]+|[1-9]\d*)\b(?=\s*[);])"));
    let body = part.body();
    let mut edits: Vec<Edit> = vec![];
    for m in pattern.find_all(body) {
        let Some(value) = int0(gr(body, &m, 3))? else { continue };
        let ty: Text = gr(body, &m, 2).split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ');
        let width = match st(&ty).as_str() {
            "u8" | "unsigned char" => 8,
            _ => 16,
        };
        if !literals.contains(&value) || !(0 < value && value <= 0xffff_ffff) || value & ((1u128 << width) - 1) != 0 {
            continue;
        }
        let (start, end) = (part.opening + 1 + m[2].unwrap(), part.opening + 1 + m[3].unwrap());
        let seg = slice(source, start, end);
        if has(r"/[*/]", seg) {
            continue;
        }
        edits.push((start, end, std::iter::repeat('\n').take(seg.iter().filter(|&&c| c == '\n').count()).collect()));
    }
    Ok(if edits.len() == 1 { vec![("kmc_truncated_literal".into(), edit(source, &edits))] } else { vec![] })
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Site {
    Name(Text),
    Num(i128),
}

fn byte_store_sites(rows: &[Row]) -> R<BTreeSet<Site>> {
    let operand = format!(r"(%lo\(({IDENT})\)|-?(?:0x[\da-f]+|\d+))\({REG}\)");
    let mut sites = BTreeSet::new();
    for (i, (_, target, candidate)) in rows.iter().enumerate() {
        let Some(register) = byte_immediate_register(target, candidate) else { continue };
        let store = format!(r"sb {register}, {operand}");
        let mut delay_slot = false;
        for (marker, want, have) in &rows[i + 1..rows.len().min(i + 6)] {
            if *marker != [' '] || want != have {
                break;
            }
            if let Some(sink) = full(&store, want) {
                match go(want, &sink, 2) {
                    Some(n) if !n.is_empty() => {
                        sites.insert(Site::Name(n.to_vec()));
                    }
                    _ => {
                        sites.insert(Site::Num(int_auto(gr(want, &sink, 1))?));
                    }
                }
            } else if !(want.starts_with(&cs("lui ")) || want.starts_with(&cs("j "))) || has_at_start(&format!(r"lui {register},"), want) {
                break;
            }
            if delay_slot {
                break;
            }
            delay_slot = want.starts_with(&cs("j "));
        }
    }
    Ok(sites)
}

fn shared_byte_store_sites(rows: &[Row]) -> R<BTreeSet<Site>> {
    let positive = format!(r"addiu ({REG}), \$zero, (?:0[xX][fF][fF]|255)");
    let negative = format!(r"addiu ({REG}), \$zero, -(?:0x1|1)");
    let byte_store = format!(r"sb ({REG}), (-?(?:0x[\da-f]+|\d+))\(({REG})\)");
    let division = format!(r"div (?:\$zero, )?({REG}), {REG}");
    let mut sites = BTreeSet::new();
    for (i, (_, want, have)) in rows.iter().enumerate() {
        let (Some(wanted), Some(actual)) = (full(&positive, want), full(&negative, have)) else { continue };
        let (wr, ar) = (gr(want, &wanted, 1), gr(have, &actual, 1));
        let mut shared: BTreeSet<i128> = BTreeSet::new();
        let mut used = false;
        for (_, target, candidate) in &rows[i + 1..] {
            if let Some(d) = full(&division, target) {
                if gr(target, &d, 1) == wr {
                    used = true;
                }
            }
            if let (Some(a), Some(b)) = (full(&byte_store, target), full(&byte_store, candidate)) {
                if gr(target, &a, 1) == wr && gr(candidate, &b, 1) == ar && int_auto(gr(target, &a, 2))? == int_auto(gr(candidate, &b, 2))? {
                    shared.insert(int_auto(gr(target, &a, 2))?);
                }
            }
        }
        if used && shared.len() >= 2 {
            sites.extend(shared.into_iter().map(Site::Num));
        }
    }
    Ok(sites)
}

fn unsigned_byte_stores(source: &[char], header: &[char], part: &View, rows: &[Row]) -> R<Vec<(String, Text)>> {
    let mut sites = byte_store_sites(rows)?;
    sites.extend(shared_byte_store_sites(rows)?);
    if sites.is_empty() {
        return Ok(vec![]);
    }
    let literal = r"(?:0[xX][fF][fF]|255)\s*;";
    let field = re(&format!(r"\bM2C_FIELD\(\s*{IDENT}\s*,\s*(s8)\s*\*\s*,\s*(-?(?:0[xX][\da-fA-F]+|\d+))\s*\)\s*=\s*{literal}"));
    let raw_field = re(&format!(r"\*\s*\(\s*(s8)\s*\*\s*\)\s*[^;{{}}=\n]+?\+\s*(-?(?:0[xX][\da-fA-F]+|\d+))\s*\)+\s*=\s*{literal}"));
    let body = part.body();
    let mut fields: Vec<(i128, Vec<Edit>)> = vec![];
    let all: Vec<Caps> = field.find_all(body).into_iter().chain(raw_field.find_all(body)).collect();
    for m in all {
        let off = int_auto(gr(body, &m, 2))?;
        let ed = (part.opening + 1 + m[2].unwrap(), part.opening + 1 + m[3].unwrap(), cs("u8"));
        match fields.iter_mut().find(|(o, _)| *o == off) {
            Some(x) => x.1.push(ed),
            None => fields.push((off, vec![ed])),
        }
    }
    let mut changes: Vec<Edit> = fields.iter().filter(|(o, m)| sites.contains(&Site::Num(*o)) && m.len() == 1).map(|(_, m)| m[0].clone()).collect();
    let mut clean_header = blank(header);
    clean_header.push('\n');
    let mut known = clean_header.clone();
    known.extend_from_slice(&part.clean[..part.opening]);
    let mut context = clean_header;
    context.extend_from_slice(&part.clean);
    for site in &sites {
        let Site::Name(symbol) = site else { continue };
        let sy = st(symbol);
        if !has(&format!(r"(?m)^\s*extern\s+s8\s+{sy}\s*;"), &known) || declarators(&context, symbol).len() != 1 {
            continue;
        }
        let assignment = re_m(&format!(r"^[ \t]*({sy})\s*=\s*{literal}"));
        let matches = assignment.find_all(body);
        if matches.len() == 1 {
            changes.push((part.opening + 1 + matches[0][2].unwrap(), part.opening + 1 + matches[0][3].unwrap(), cs(&format!("*(u8 *)&{sy}"))));
        }
    }
    if changes.is_empty() {
        return Ok(vec![]);
    }
    Ok(vec![("kmc_unsigned_byte_store".into(), edit(source, &changes))])
}

/// `variants(source, name, header, rows, flags=())`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], flags: &[Text]) -> R<Vec<(String, Text)>> {
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if has(r"\b(?:asm|__asm__)\b", part.body()) {
        return Ok(vec![]);
    }
    let stores = unsigned_byte_stores(source, header, &part, rows)?;
    if has(r"\bvolatile\b", part.body()) {
        return Ok(stores);
    }
    let strict = flags.iter().any(|f| st(f) == "-fstrict-aliasing");
    let mut result = if strict { vec![] } else { typed_loads(source, header, &part, rows) };
    result.extend(truncated_literal(source, &part, rows)?);
    result.extend(narrow_array_loads(source, header, &part, rows, flags)?);
    result.extend(stores);
    Ok(result)
}

/// `_float_table(asm)`: the `(index, table)` of the direct float lookup, or `None`.
fn float_table(asm: &[char]) -> R<Option<Text>> {
    if !contains(asm, "lwc1") || !contains(asm, "%lo(") {
        return Ok(None);
    }
    let lines = lines_of(asm).ok_or(())?;
    let mut parts: Vec<Text> = vec![];
    for l in &lines {
        if l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel ")) {
            continue;
        }
        parts.push(l.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '));
    }
    let text: Text = parts.join(&'\n');
    let lookup = re_m(&format!(
        r"^sll (?P<index>{REG}), (?P=index), (?:2|0x2)\nlui \$at, %hi\((?P<table>{IDENT})\)\naddu \$at, \$at, (?P=index)\njr \$ra\nlwc1 \$(?:f0|fv0), %lo\((?P=table)\)\(\$at\)$"
    ));
    Ok(lookup.search(&text, 0).map(|m| {
        let k = *lookup.names.get("table").unwrap();
        text[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
    }))
}

/// `float_table_applies(asm)`.
pub fn float_table_applies(asm: &[char]) -> R<bool> {
    Ok(float_table(asm)?.is_some())
}

/// `rewrite_float_table(source, name, asm, header='')`.
pub fn rewrite_float_table(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    if !contains(source, "M2C_UNK") {
        return Ok(None);
    }
    let Some(table) = float_table(asm)? else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let head = &part.clean[..part.opening];
    if !has(&format!(r"\bf32\s+{}\s*\(\s*s32\s+{IDENT}\s*\)\s*$", e(name)), head) {
        return Ok(None);
    }
    let t = st(&table);
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean);
    let Some(declaration) = re(&format!(r"\bextern\s+M2C_UNK\s+{t}\s*;")).search(head, 0) else { return Ok(None) };
    if declarators(&context, &table).len() != 1 || re(&format!(r"\b{t}\b")).find_all(&context).len() != 2 || complex_declarator(&context, &table) {
        return Ok(None);
    }
    let body = part.body();
    let terminal = re(&format!(
        r"\breturn\s*(\*\(&{t}\s*\+\s*\(({IDENT}|\({IDENT} & (?:0xFF|255)\))\s*\*\s*4\)\))\s*;\s*\}}?\s*$"
    ))
    .search(body, 0);
    let Some(terminal) = terminal else { return Ok(None) };
    let (a, b) = (terminal[2].unwrap(), terminal[3].unwrap());
    let at = part.opening + 1;
    let index = gr(body, &terminal, 2);
    let mut rep = cs(&format!("{t}["));
    rep.extend_from_slice(index);
    rep.push(']');
    Ok(Some(edit(source, &[(declaration[0].unwrap(), declaration[1].unwrap(), cs(&format!("extern f32 {t}[];"))), (at + a, at + b, rep)])))
}

fn rows_of(a: &str) -> Vec<Row> {
    use super::fmt::*;
    items(a)
        .iter()
        .map(|r| {
            let p = items(r);
            (text(p[0]), text(p[1]), text(p[2]))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "kmc_cast_repairs.variants" => {
            let flags: Vec<Text> = a.get(4).map_or(vec![], |f| items(f).iter().map(|x| text(x)).collect());
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows_of(a[3]), &flags).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        "kmc_cast_repairs.float_table_applies" => Some(float_table_applies(&text(a[0])).map_or("ni".into(), b)),
        "kmc_cast_repairs.rewrite_float_table" => {
            let header = a.get(3).map_or(vec![], |h| text(h));
            Some(rewrite_float_table(&text(a[0]), &text(a[1]), &text(a[2]), &header).map_or("ni".into(), |r| opt(r, |t| s(&t))))
        }
        _ => None,
    }
}
