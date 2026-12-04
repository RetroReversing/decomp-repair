//! balanced_inline_writeback.py: pair a signed-byte countdown with an inline field-sum writeback.
//! Public Python-named function: `variants(source, name, rows, header, max_bytes)`, `rows` being `(mark, target, actual)` triples.
//! The Python's `_DECREMENT` (balanced_selector_zero) and `_HELPER` (balanced_signed_selector_increment) patterns are copied
//! here verbatim. `None` (`ni`) where Python's `integer` raises or the literal passes 128 bits.
use super::balanced_sign_field_clamp::rows_of;
use super::compiler_phase_repairs::fresh;
use super::csource::find;
use super::integer_repair_support::{edit, integer, locals_for, refs, View, IDENT, NUMBER};
use super::operand_lifetime_repairs::{in_scope, local, typed_locals, visible};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "balanced_inline_field_writeback";
const FREG: &str = r"\$f\d+";
const REG: &str = r"\$[a-z][a-z0-9]*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn full(p: &str) -> crate::pyre::Regex {
    re(&format!(r"(?:{p})\Z"))
}

fn field() -> String {
    format!(r"\(f32\s*\*\)\s*\(\(\(char\s*\*\)\s*({IDENT})\)\s*\+\s*({NUMBER})\)")
}

/// `_SUM`: groups 1 pad, 2 local, 3 address, 4 base, 5 offset, 6 delta.
fn sum_re() -> crate::pyre::Regex {
    let f = field();
    re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*\(f32\)\s*\(\(\*\(({f})\)\)\s*\+\s*({IDENT}(?:\s*\.\s*{IDENT})?)\s*\)\s*;[ \t]*\n"
    ))
}

/// `_PUT`: groups 1 base, 2 offset, 3 local.
fn put_re() -> crate::pyre::Regex {
    let f = field();
    re_m(&format!(r"^[ \t]*\*\({f}\)\s*=\s*({IDENT})\s*;[ \t]*\n"))
}

type Linked = (Text, Text, usize);

fn countdowns(linked: &[Linked]) -> Option<Vec<(usize, i128)>> {
    let signed = full(&format!(r"lb \$v0, ({NUMBER})\(({REG})\)"));
    let mut out = vec![];
    for index in 0..linked.len().saturating_sub(5) {
        let (target, actual, _) = &linked[index];
        let Some(load) = signed.match_at(target, 0) else { continue };
        if target != actual || !linked[index + 1].0.starts_with(&cs("beqz $v0, ")) {
            continue;
        }
        let pair = |k: usize| (linked[k].0.clone(), linked[k].1.clone());
        if pair(index + 2) != (cs("move $v1, $v0"), vec![]) || pair(index + 3) != (cs("addiu $v0, $v1, -1"), cs("addiu $v0, $v0, -1")) || !linked[index + 4].0.starts_with(&cs("j ")) {
            continue;
        }
        let store = cs(&format!("sb $v0, {}({})", st(grp(target, &load, 1).unwrap()), st(grp(target, &load, 2).unwrap())));
        if linked[index + 5].0 == store && linked[index + 5].1 == store {
            out.push((index, integer(grp(target, &load, 1).unwrap())?));
        }
    }
    Some(out)
}

type Witness = (i128, Vec<i128>);

fn witnesses(rows: &[[Text; 3]]) -> Option<Vec<Witness>> {
    let linked: Vec<Linked> = rows.iter().enumerate().filter(|(_, r)| !r[1].is_empty()).map(|(i, r)| (r[1].clone(), r[2].clone(), i)).collect();
    let mtc = full(&format!(r"mtc1 {REG}, \$f16"));
    let store_re = full(&format!(r"swc1 {FREG}, ({NUMBER})\(({REG})\)"));
    let load_re = full(&format!(r"lwc1 {FREG}, ({NUMBER})\(({REG})\)"));
    let add = full(&format!(r"add\.s {FREG}, {FREG}, \$f16"));
    let mut out: Vec<Witness> = vec![];
    for (count, offset) in countdowns(&linked)? {
        let hi = (linked.len().saturating_sub(12)).min(count + 140);
        for index in count + 35..hi {
            let (target, actual, original) = &linked[index];
            if mtc.match_at(target, 0).is_none() || mtc.match_at(actual, 0).is_none() {
                continue;
            }
            let stores: Vec<Option<Caps>> = linked[index + 1..(index + 3).min(linked.len())].iter().map(|l| store_re.match_at(&l.0, 0)).collect();
            if !stores.iter().all(|s| s.is_some()) || add.match_at(&linked[index + 3].0, 0).is_none() {
                continue;
            }
            let upcoming: Vec<&Text> = rows[(original + 1).min(rows.len())..(original + 9).min(rows.len())].iter().map(|r| &r[2]).filter(|l| !l.is_empty()).collect();
            if upcoming.len() < 2 || *upcoming[0] != cs("nop") || add.match_at(upcoming[1], 0).is_none() {
                continue;
            }
            let s0 = stores[0].as_ref().unwrap();
            let s1 = stores[1].as_ref().unwrap();
            let base = grp(&linked[index + 1].0, s0, 2).unwrap().to_vec();
            if base == cs("$sp") || grp(&linked[index + 2].0, s1, 2).unwrap() != base.as_slice() {
                continue;
            }
            let mut loads: Vec<i128> = vec![];
            for l in &linked[index - 19..index] {
                if let Some(op) = load_re.match_at(&l.0, 0) {
                    if grp(&l.0, &op, 2).unwrap() == base.as_slice() {
                        let v = integer(grp(&l.0, &op, 1).unwrap())?;
                        if !loads.contains(&v) {
                            loads.push(v);
                        }
                    }
                }
            }
            let mut written: Vec<i128> = vec![];
            for l in &linked[index + 1..(index + 9).min(linked.len())] {
                if let Some(op) = store_re.match_at(&l.0, 0) {
                    if grp(&l.0, &op, 2).unwrap() == base.as_slice() {
                        let v = integer(grp(&l.0, &op, 1).unwrap())?;
                        if !written.contains(&v) {
                            written.push(v);
                        }
                    }
                }
            }
            loads.sort();
            written.sort();
            if loads.len() == 6 && loads == written {
                let w = (offset, loads);
                if !out.contains(&w) {
                    out.push(w);
                }
            }
        }
    }
    Some(out)
}

fn run(pattern: &crate::pyre::Regex, source: &[char], mut position: usize, count: usize) -> Vec<Caps> {
    let mut items = vec![];
    for _ in 0..count {
        match pattern.match_at(source, position) {
            Some(m) => {
                position = m[1].unwrap();
                items.push(m);
            }
            None => return vec![],
        }
    }
    items
}

fn float_delta(part: &View, operation: &Caps, floats: &[(Text, (Text, usize))], context: &[char]) -> bool {
    let clean = &part.clean;
    let delta = grp(clean, operation, 6).unwrap();
    let ostart = operation[0].unwrap();
    if !delta.contains(&'.') {
        if let Some((_, decl)) = floats.iter().find(|(k, _)| k == delta) {
            return in_scope(part, decl.1, ostart);
        }
        let d = esc(delta);
        let declaration = re(&format!(r"\bextern\s+(?:volatile\s+)?(?:f32|float)\s+{d}\s*;"));
        let conflicting = re(&format!(r"\b(?:int|short|char|double|void|u\d+|s\d+)\s*\**\s*{d}\b"));
        return declaration.search(context, 0).is_some() && conflicting.search(part.body(), 0).is_none();
    }
    let dot = delta.iter().position(|&c| c == '.').unwrap();
    let owner = super::wave3_m_util::strip(&delta[..dot]).to_vec();
    let member = super::wave3_m_util::strip(&delta[dot + 1..]).to_vec();
    let mut candidates = 0;
    let owner_re = re(&format!(r"\s*{}\s*;", st(&owner)));
    let member_re = re(&format!(r"\b(?:f32|float)\s+{}\s*;", st(&member)));
    for record in re(r"\b(?:struct|union)\s*\{").find_all(slice(clean, part.opening, ostart)) {
        let opening = part.opening + record[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        if !in_scope(part, opening, ostart) || owner_re.match_at(slice_from(clean, end), 0).is_none() {
            continue;
        }
        let inner = slice(clean, opening + 1, end.saturating_sub(1));
        for m in member_re.find_all(inner) {
            let prefix = &inner[..m[0].unwrap()];
            if prefix.iter().filter(|&&c| c == '{').count() == prefix.iter().filter(|&&c| c == '}').count() {
                candidates += 1;
            }
        }
    }
    candidates == 1
}

fn words(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn writeback(part: &View, count_end: usize, offsets: &[i128], floats: &[(Text, (Text, usize))], macros: &[Text], context: &[char]) -> Option<Vec<Vec<Caps>>> {
    let clean = &part.clean;
    let limit = part.end.min(count_end + 7000);
    let (sum, put) = (sum_re(), put_re());
    let mut out = vec![];
    for start in finditer(&sum, clean, count_end, limit) {
        let sums = run(&sum, clean, start[0].unwrap(), offsets.len());
        if sums.is_empty() {
            continue;
        }
        let stores = run(&put, clean, sums.last().unwrap()[1].unwrap(), offsets.len());
        if stores.is_empty() {
            continue;
        }
        let mut source_values: Vec<(Text, i128, Text)> = vec![];
        for m in &sums {
            let v = (grp(clean, m, 4).unwrap().to_vec(), integer(grp(clean, m, 5).unwrap())?, grp(clean, m, 2).unwrap().to_vec());
            if !source_values.contains(&v) {
                source_values.push(v);
            }
        }
        let mut stored_values: Vec<(Text, i128, Text)> = vec![];
        for m in &stores {
            let v = (grp(clean, m, 1).unwrap().to_vec(), integer(grp(clean, m, 2).unwrap())?, grp(clean, m, 3).unwrap().to_vec());
            if !stored_values.contains(&v) {
                stored_values.push(v);
            }
        }
        source_values.sort();
        stored_values.sort();
        let mut offs: Vec<i128> = source_values.iter().map(|e| e.1).collect();
        offs.sort();
        offs.dedup();
        let uniq = |f: fn(&(Text, i128, Text)) -> Text| {
            let mut v: Vec<Text> = source_values.iter().map(f).collect();
            v.sort();
            v.dedup();
            v.len()
        };
        if source_values != stored_values || offs != offsets || uniq(|e| e.0.clone()) != 1 || uniq(|e| e.2.clone()) != 6 {
            continue;
        }
        let mut bad = false;
        for (m, is_sum) in sums.iter().map(|m| (m, true)).chain(stores.iter().map(|m| (m, false))) {
            let local_name = grp(clean, m, if is_sum { 2 } else { 3 }).unwrap();
            let decl = floats.iter().find(|(k, _)| k == local_name);
            let whole = slice(clean, m[0].unwrap(), m[1].unwrap());
            if decl.map_or(true, |(_, d)| !in_scope(part, d.1, m[0].unwrap())) || words(whole).iter().any(|w| macros.contains(w)) {
                bad = true;
                break;
            }
        }
        if bad || !sums.iter().all(|m| float_delta(part, m, floats, context)) {
            continue;
        }
        out.push(sums);
    }
    Some(out)
}

/// `variants(source, name, rows, *, header='', max_bytes=65536)`; `None` answers `ni`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char], max_bytes: usize) -> Option<Vec<(String, Text)>> {
    let wits = witnesses(rows)?;
    let vis = if wits.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    let Some(definition) = find(source, name) else { return Some(vec![]) };
    let macro_re = re_m(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})"));
    let macros: Vec<Text> = macro_re.find_all(&context).iter().map(|m| grp(&context, m, 1).unwrap().to_vec()).collect();
    let has_macro = |n: &str| macros.iter().any(|m| *m == cs(n));
    if has_macro("f32") || has_macro("s8") || has_macro("u8") || re_m(r"^\s*#\s*pragma\s+STDC\s+FENV_ACCESS\s+ON").search(&context, 0).is_some() {
        return Some(vec![]);
    }
    for t in re(r"\btypedef\s+([^;{}]+?)\s+(f32|s8|u8)\s*;").find_all(&context) {
        let (typ, alias) = (grp(&context, &t, 1).unwrap(), st(grp(&context, &t, 2).unwrap()));
        let norm: String = typ.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| st(w)).collect::<Vec<_>>().join(" ");
        let ok = match alias.as_str() {
            "f32" => norm == "float",
            "s8" => norm == "signed char",
            _ => norm == "unsigned char",
        };
        if !ok {
            return Some(vec![]);
        }
    }
    let mut ints: Vec<(Text, super::integer_repair_support::Decl)> = vec![];
    for d in locals_for(&part) {
        let n = d.name(&part).to_vec();
        if let Some(s) = ints.iter_mut().find(|(k, _)| *k == n) {
            s.1 = d;
        } else {
            ints.push((n, d));
        }
    }
    let floats = typed_locals(&part, r"(?:f32|float)");
    let helper_re = re(&format!(
        r"\b(?:static\s+inline|inline\s+static)\s+s8\s+({IDENT})\s*\(\s*char\s*\*\s*({IDENT})\s*,\s*int\s+({IDENT})\s*\)\s*\{{\s*return\s+\*\(\(s8\s*\*\)\s*\(\s*\2\s*\+\s*\3\s*\)\s*\);\s*\}}"
    ));
    let helpers: Vec<Text> = helper_re.find_all(&context).iter().map(|m| grp(&context, m, 1).unwrap().to_vec()).collect();
    let helper = fresh(source, header, "repair_shifted_float");
    let pointer = fresh(source, header, "repair_field");
    let value = fresh(source, header, "repair_delta");
    let decrement_re = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\(\s*\(char\s*\*\)\s*({IDENT})\s*,\s*({NUMBER})\s*\)\s*;\s*if\s*\(\s*\2\s*!=\s*0\s*\)\s*\{{\s*(\*\(\(s8\s*\*\)\s*\(\(\(char\s*\*\)\s*\4\)\s*\+\s*({NUMBER})\s*\)\s*\))\s*=\s*\(s8\)\s*\(\s*\2\s*-\s*1\s*\)\s*;\s*\}}"
    ));
    let clean = &part.clean;
    let mut trials: Vec<(String, Text)> = vec![];
    for cd in finditer(&decrement_re, clean, part.opening + 1, part.end) {
        let old = grp(clean, &cd, 2).unwrap();
        let Some((_, decl)) = ints.iter().find(|(k, _)| k == old) else { continue };
        let ty = st(decl.type_(&part));
        if !["s8", "signed char", "u8", "unsigned char"].contains(&ty.as_str())
            || !helpers.iter().any(|h| h == grp(clean, &cd, 3).unwrap())
            || refs(&part, decl).len() != 3
        {
            continue;
        }
        let whole = slice(clean, cd[0].unwrap(), cd[1].unwrap());
        if words(whole).iter().any(|w| macros.contains(w)) {
            continue;
        }
        let byte_offset = integer(grp(clean, &cd, 5).unwrap())?;
        if byte_offset != integer(grp(clean, &cd, 7).unwrap())? {
            continue;
        }
        for (offset, offsets) in &wits {
            if *offset != byte_offset {
                continue;
            }
            for sums in writeback(&part, cd[1].unwrap(), offsets, &floats, &macros, &context)? {
                let pad = grp(clean, &cd, 1).unwrap();
                let fld = grp(clean, &cd, 6).unwrap();
                let mut dec = pad.to_vec();
                dec.extend(cs("if ("));
                dec.extend_from_slice(fld);
                dec.extend(cs(" != 0)\n"));
                dec.extend_from_slice(pad);
                dec.extend(cs("{\n"));
                dec.extend_from_slice(pad);
                dec.extend(cs("  ("));
                dec.extend_from_slice(fld);
                dec.extend(cs(")--;\n"));
                dec.extend_from_slice(pad);
                dec.push('}');
                let declaration = cs(&format!("inline static f32 {helper}(f32 *{pointer}, f32 {value})\n{{\n  return *{pointer} + {value};\n}}\n\n"));
                let start = definition.0;
                let mut changes = vec![(cd[0].unwrap(), cd[1].unwrap(), dec), (start, start, declaration)];
                for m in &sums {
                    let mut t = grp(clean, m, 1).unwrap().to_vec();
                    t.extend_from_slice(grp(clean, m, 2).unwrap());
                    t.extend(cs(&format!(" = {helper}(")));
                    t.extend_from_slice(grp(clean, m, 3).unwrap());
                    t.extend(cs(", "));
                    t.extend_from_slice(grp(clean, m, 6).unwrap());
                    t.extend(cs(");\n"));
                    changes.push((m[0].unwrap(), m[1].unwrap(), t));
                }
                let trial = edit(source, &changes);
                if trial.iter().map(|c| c.len_utf8()).sum::<usize>() <= max_bytes {
                    trials.push((FAMILY.to_string(), trial));
                }
            }
        }
    }
    let _ = local;
    Some(if trials.len() == 1 { trials } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "balanced_inline_writeback.variants" {
        return None;
    }
    if a.len() < 3 || a.len() > 5 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    let Some(rows) = rows_of(a[2]) else { return Some("ni".into()) };
    let header = if a.len() >= 4 { text(a[3]) } else { vec![] };
    let max_bytes = if a.len() == 5 {
        match a[4].parse::<i128>() {
            Ok(v) if v >= 0 => v as usize,
            Ok(_) => 0,
            Err(_) => return Some("ni".into()),
        }
    } else {
        65536
    };
    match variants(&text(a[0]), &text(a[1]), &rows, &header, max_bytes) {
        Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        None => Some("ni".into()),
    }
}
