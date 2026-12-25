//! m2c_field_record_view.py: `M2C_FIELD(p, T *, K)` accesses written as members of a record type for `p`.
//! `variants` answers `None` (keep the Python) when an offset is a decimal with leading zeros (Python's `int(x, 0)`
//! raises) or does not fit 128 bits.
use super::pattern_repairs::{close, lstrip, rstrip};
use super::wave3_m_util::fullmatch;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "m2c_field_record_view";
const POINTER: i128 = 4;
const ANY_POINTER: &str = "void *";
const MAX_BASES: usize = 8;

fn field_rx() -> Regex {
    rx(&[&cs(r"\bM2C_FIELD\(\s*((?:&\s*)?[A-Za-z_]\w*)\s*,\s*([A-Za-z_]\w*)\s*(\*+)\s*,\s*(-?(?:0x[0-9A-Fa-f]+|\d+))\s*\)")], 0)
}

fn size_of(t: &str) -> Option<i128> {
    Some(match t {
        "s8" | "u8" | "M2C_UNK8" => 1,
        "s16" | "u16" | "M2C_UNK16" => 2,
        "s32" | "u32" | "f32" | "M2C_UNK" | "M2C_UNK32" => 4,
        "s64" | "u64" | "f64" => 8,
        _ => return None,
    })
}

/// The member an access through `typ` and `stars` stars reads, and its size. `M2C_FIELD(p, u8 **, 0x40)` is a `u8 *`: written
/// `void *` a body that reads through it (`*p->m40`) does not compile, and `p->m40 + 1` steps by the wrong size.
fn member_of(typ: &str, stars: usize) -> (String, Option<i128>) {
    match stars {
        1 => (typ.to_string(), size_of(typ)),
        _ => (format!("{typ} {}", "*".repeat(stars - 1)), Some(POINTER)),
    }
}

/// Two accesses agree on their member; two pointers to different types share an untyped one.
fn merge(held: &mut (String, i128), member: &str, size: i128) -> bool {
    if held.0 != member && held.0.ends_with('*') && member.ends_with('*') {
        held.0 = ANY_POINTER.to_string();
        return true;
    }
    held.0 == member && held.1 == size
}

fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    let (neg, body) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.as_str()),
    };
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()?
    } else {
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') {
            return None;
        }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn strip_ws(t: &[char]) -> &[char] {
    rstrip(lstrip(t))
}

fn key_of(base: &[char]) -> String {
    base.iter().filter(|&&c| c != ' ').collect()
}

fn definition(source: &[char], name: &[char]) -> Option<usize> {
    let r = rx(&[&cs(r"^[^\n#;]*\b"), &escape(name), &cs(r"\s*\([^;{}]*\)\s*\{")], MULTILINE);
    r.search(source, 0).map(|c| c[0].unwrap())
}

type Layout = Vec<(String, Vec<(i128, (String, i128))>)>;

fn layouts(body: &[char], extra: &[(String, i128, String)]) -> Option<Layout> {
    let mut accesses: Vec<(String, i128, String, usize)> = vec![];
    for c in field_rx().find_all(body) {
        accesses.push((key_of(g(body, &c, 1)), int0(g(body, &c, 4))?, g(body, &c, 2).iter().collect(), g(body, &c, 3).len()));
    }
    for (b, o, t) in extra {
        accesses.push((b.clone(), *o, t.clone(), 1));
    }
    let mut seen: Vec<(String, Vec<(i128, (String, i128))>)> = vec![];
    let mut refused: Vec<String> = vec![];
    for (base, offset, typ, stars) in accesses {
        let (member, size) = member_of(&typ, stars);
        let idx = match seen.iter().position(|(b, _)| *b == base) {
            Some(i) => i,
            None => {
                seen.push((base.clone(), vec![]));
                seen.len() - 1
            }
        };
        let bad = match size {
            None => true,
            Some(sz) => {
                if offset < 0 || offset % sz != 0 {
                    true
                } else {
                    let fields = &mut seen[idx].1;
                    match fields.iter_mut().find(|(o, _)| *o == offset) {
                        Some((_, v)) => !merge(v, &member, sz),
                        None => {
                            fields.push((offset, (member.clone(), sz)));
                            false
                        }
                    }
                }
            }
        };
        if bad && !refused.contains(&base) {
            refused.push(base);
        }
    }
    let mut out = vec![];
    for (base, mut fields) in seen {
        fields.sort_by_key(|f| f.0);
        let ok = fields.windows(2).all(|w| w[0].0 + (w[0].1).1 <= w[1].0);
        if !refused.contains(&base) && ok {
            out.push((base, fields));
        }
    }
    Some(out)
}

fn byte_array_rx(symbol: &str) -> Regex {
    rx(&[&cs(r"^[ \t]*extern[ \t]+(?:u8|s8)[ \t]+"), &escape(&cs(symbol)), &cs(r"\[\][ \t]*;[ \t]*\n")], MULTILINE)
}

fn decl_rx(symbol: &str) -> Regex {
    rx(&[&cs(r"^[ \t]*extern[ \t]+([A-Za-z_]\w*)[ \t]+"), &escape(&cs(symbol)), &cs(r"[ \t]*;[ \t]*\n")], MULTILINE)
}

fn unwrap(t: &[char]) -> Vec<char> {
    let mut t = strip_ws(t).to_vec();
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) {
        t = strip_ws(&t[1..t.len() - 1]).to_vec();
    }
    t
}

fn element(base: &[char], symbol: &str) -> Result<Option<(Vec<char>, i128)>, ()> {
    let text = unwrap(base);
    let word: String = escape(&cs(symbol)).iter().collect();
    let p1 = cs(&format!(r"(\(.*\))\s*\+\s*{word}"));
    let p2 = cs(&format!(r"{word}\s*\+\s*(\(.*\))"));
    let Some(found) = fullmatch(&[&p1], 0, &text).or_else(|| fullmatch(&[&p2], 0, &text)) else {
        return Ok(None);
    };
    let product = unwrap(g(&text, &found, 1));
    let sp = cs(r"(.+?)\s*\*\s*(0x[0-9A-Fa-f]+|\d+)");
    let Some(scaled) = fullmatch(&[&sp], 0, &product) else { return Ok(None) };
    let index = strip_ws(g(&product, &scaled, 1)).to_vec();
    let id_ok = fullmatch(&[&cs(r"[A-Za-z_]\w*")], 0, &index).is_some()
        || (index.first() == Some(&'(') && close(&index, 0, '(', ')') == Some(index.len()));
    if !id_ok {
        return Ok(None);
    }
    let stride = int0(g(&product, &scaled, 2)).ok_or(())?;
    Ok(Some((unwrap(&index), stride)))
}

fn held_offset(base: &[char], symbol: &str) -> Option<Vec<char>> {
    let text = unwrap(base);
    let word: String = escape(&cs(symbol)).iter().collect();
    let p1 = cs(&format!(r"([A-Za-z_]\w*)\s*\+\s*{word}"));
    let p2 = cs(&format!(r"{word}\s*\+\s*([A-Za-z_]\w*)"));
    let found = fullmatch(&[&p1], 0, &text).or_else(|| fullmatch(&[&p2], 0, &text))?;
    Some(g(&text, &found, 1).to_vec())
}

fn scaled_local(body: &[char], local: &[char], size: i128, uses: usize) -> Result<Option<Vec<(usize, usize)>>, ()> {
    let esc_l: String = escape(local).iter().collect();
    let word = rx(&[&cs(&format!(r"\b{esc_l}\b"))], 0);
    let declared = rx(&[&cs(&format!(r"^[ \t]*(?:s32|u32|int)[ \t]+{esc_l}[ \t]*;"))], MULTILINE).find_all(body);
    let sets = rx(&[&cs(&format!(r"^[ \t]*{esc_l}[ \t]*=(?!=)[ \t]*([^;\n]+);"))], MULTILINE).find_all(body);
    if declared.len() != 1 || sets.len() != 1 || word.find_all(body).len() != uses + 2 {
        return Ok(None);
    }
    let val_raw = g(body, &sets[0], 1);
    let value = rstrip(val_raw);
    let pp = cs(r"(.+?)(\s*(\*|<<)\s*(0x[0-9A-Fa-f]+|\d+))");
    let Some(product) = fullmatch(&[&pp], 0, value) else { return Ok(None) };
    let index = strip_ws(g(value, &product, 1));
    let by = int0(g(value, &product, 4)).ok_or(())?;
    let op: String = g(value, &product, 3).iter().collect();
    let scale = if op == "*" {
        by
    } else if by < 0 {
        return Err(());
    } else {
        1i128 << by.min(8)
    };
    let whole = fullmatch(&[&cs(r"[A-Za-z_]\w*")], 0, index).is_some()
        || (index.first() == Some(&'(') && close(index, 0, '(', ')') == Some(index.len()));
    if !whole || scale != size || word.search(index, 0).is_some() {
        return Ok(None);
    }
    let start = sets[0][2].unwrap();
    let end = start + value.len();
    let scale_at = end - g(value, &product, 2).len();
    if index.first() != Some(&'(') {
        Ok(Some(vec![(scale_at, end)]))
    } else {
        Ok(Some(vec![(start, start + 1), (start + index.len() - 1, end)]))
    }
}

type ByteAccess = (usize, usize, i128, String, i128, Option<Vec<char>>);

fn byte_accesses(body: &[char], symbol: &str) -> Result<Option<(Vec<ByteAccess>, Vec<(usize, usize)>)>, ()> {
    let mut out: Vec<ByteAccess> = vec![];
    let mut at = 0usize;
    let mut held: Vec<(Vec<char>, Vec<i128>)> = vec![];
    let sym_c = cs(symbol);
    let word = rx(&[&cs(r"\b"), &escape(&sym_c), &cs(r"\b")], 0);
    let macro_rx = rx(&[&cs(r"\bM2C_FIELD\(")], 0);
    let parts_pat = cs(r"(.*),\s*([A-Za-z_]\w*)\s*(\*+)\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*");
    for mc in macro_rx.find_all(body) {
        let ms = mc[0].unwrap();
        let me = mc[1].unwrap();
        if ms < at {
            continue;
        }
        let Some(end) = close(body, me - 1, '(', ')').filter(|&e| e != 0) else {
            return Ok(None);
        };
        let inner = &body[me..end - 1];
        if word.search(inner, 0).is_none() {
            continue;
        }
        let Some(parts) = fullmatch(&[&parts_pat], DOTALL, inner) else {
            return Ok(None);
        };
        let base = g(inner, &parts, 1);
        let typ: String = g(inner, &parts, 2).iter().collect();
        let stars = g(inner, &parts, 3).len();
        let offset = int0(g(inner, &parts, 4)).ok_or(())?;
        let (member, size) = member_of(&typ, stars);
        let Some(size) = size else { return Ok(None) };
        if offset % size != 0 {
            return Ok(None);
        }
        let mut index = None;
        if unwrap(base) != sym_c {
            let elem = element(base, symbol)?;
            let loc = if elem.is_some() { None } else { held_offset(base, symbol) };
            if let Some(l) = loc {
                match held.iter_mut().find(|(k, _)| *k == l) {
                    Some((_, szs)) => szs.push(size),
                    None => held.push((l.clone(), vec![size])),
                }
                index = Some(l);
            } else if let Some((idx, stride)) = elem {
                if stride != size
                    || word.search(&idx, 0).is_some()
                    || super::pattern_repairs::contains(&idx, "M2C_FIELD")
                {
                    return Ok(None);
                }
                index = Some(idx);
            } else {
                return Ok(None);
            }
        }
        out.push((ms, end, offset, member, size, index));
        at = end;
    }
    let covered: usize = out.iter().map(|(a, b, ..)| word.find_all(&body[*a..*b]).len()).sum();
    if out.is_empty() || covered != word.find_all(body).len() {
        return Ok(None);
    }
    let mut del_spans = vec![];
    for (loc, sizes) in held {
        let uniq: BTreeSet<i128> = sizes.iter().copied().collect();
        if uniq.len() != 1 {
            return Ok(None);
        }
        let Some(spans) = scaled_local(body, &loc, sizes[0], sizes.len())? else {
            return Ok(None);
        };
        del_spans.extend(spans);
    }
    Ok(Some((out, del_spans)))
}

fn byte_record(source: &[char], name: &str, start: usize, symbol: &str, header: &[char]) -> Result<Option<Vec<char>>, ()> {
    let (head, body) = (&source[..start], &source[start..]);
    let sym_c = cs(symbol);
    let word = rx(&[&cs(r"\b"), &escape(&sym_c), &cs(r"\b")], 0);
    let tag = format!("Rec_{name}_{symbol}");
    let tag_rx = rx(&[&cs(r"\b"), &escape(&cs(&tag)), &cs(r"\b")], 0);
    let ba = byte_array_rx(symbol);
    if ba.find_all(head).len() != 1
        || word.find_all(head).len() != 1
        || word.search(header, 0).is_some()
        || tag_rx.search(source, 0).is_some()
    {
        return Ok(None);
    }
    let Some((accesses, scales)) = byte_accesses(body, symbol)? else {
        return Ok(None);
    };
    let mut members: BTreeMap<i128, (String, i128)> = BTreeMap::new();
    let mut arrays: BTreeSet<i128> = BTreeSet::new();
    for (_, _, offset, member, size, index) in &accesses {
        let cur = members.entry(*offset).or_insert_with(|| (member.clone(), *size));
        if !merge(cur, member, *size) {
            return Ok(None);
        }
        if index.is_some() {
            arrays.insert(*offset);
        }
    }
    let ordered: Vec<(i128, (String, i128))> = members.into_iter().collect();
    if ordered.windows(2).any(|w| w[0].0 + (w[0].1).1 > w[1].0) {
        return Ok(None);
    }
    let mut lines = vec![];
    let mut at = 0i128;
    for (pos, (offset, (member, size))) in ordered.iter().enumerate() {
        if *offset > at {
            lines.push(format!("    char pad{:X}[0x{:X}];", at, offset - at));
        }
        let space = if member.ends_with('*') { "" } else { " " };
        let mut count = 0i128;
        if arrays.contains(offset) {
            let later = if pos + 1 < ordered.len() { ordered[pos + 1].0 } else { offset + size };
            count = (later - offset) / size;
        }
        let arr_suf = if count != 0 { format!("[{count}]") } else { String::new() };
        lines.push(format!("    {member}{space}m{:X}{arr_suf};", offset));
        at = offset + size * count.max(1);
    }
    let mut edits: Vec<(usize, usize, Vec<char>)> = scales.into_iter().map(|(a, b)| (a, b, vec![])).collect();
    for (a, b, offset, _, _, index) in &accesses {
        let elem = match index {
            Some(idx) => format!("[{}]", idx.iter().collect::<String>()),
            None if arrays.contains(offset) => "[0]".to_string(),
            None => String::new(),
        };
        edits.push((*a, *b, cs(&format!("{symbol}.m{:X}{elem}", offset))));
    }
    edits.sort();
    let mut new_body = body.to_vec();
    for (a, b, rep) in edits.into_iter().rev() {
        let mut n = new_body[..a].to_vec();
        n.extend(rep);
        n.extend_from_slice(&new_body[b..]);
        new_body = n;
    }
    let rec = format!("typedef struct {{\n{}\n}} {tag};\nextern {tag} {symbol};\n", lines.join("\n"));
    let stripped_head = super::csource::sub(&ba, head, &[]);
    let mut out = stripped_head;
    out.extend(rec.chars());
    out.push('\n');
    out.extend(new_body);
    Ok(Some(out))
}

fn global_info(source: &[char], start: usize, symbol: &str, header: &[char]) -> Option<(String, Vec<(usize, usize)>)> {
    let sym_c = cs(symbol);
    let word = rx(&[&cs(r"\b"), &escape(&sym_c), &cs(r"\b")], 0);
    let head = &source[..start];
    let decls = decl_rx(symbol).find_all(head);
    if decls.len() != 1 || word.search(header, 0).is_some() || word.find_all(head).len() != 1 {
        return None;
    }
    let decl_type: String = g(head, &decls[0], 1).iter().collect();
    let body = &source[start..];
    let mut bare = vec![];
    let cast_rx = rx(&[&cs(r"\(\s*[A-Za-z_]\w*[\s*]*\*\s*\)$")], 0);
    let after_arith = rx(&[&cs(r"[-+\[]")], 0);
    let lead_arith = rx(&[&cs(r"[-+]$")], 0);
    for u in word.find_all(body) {
        let (us, ue) = (u[0].unwrap(), u[1].unwrap());
        let before = rstrip(&body[..us]);
        let after = lstrip(&body[ue..]);
        if before.ends_with(&['.']) || before.ends_with(&['-', '>']) {
            return None;
        }
        if before.ends_with(&['&']) && !before.ends_with(&['&', '&']) {
            let lead = rstrip(&before[..before.len() - 1]);
            if lead.ends_with(&cs("M2C_FIELD(")) {
                continue;
            }
            let cast = cast_rx.search(lead, 0).is_some();
            if !cast && (after_arith.match_at(after, 0).is_some() || lead_arith.search(lead, 0).is_some()) {
                return None;
            }
            continue;
        }
        bare.push((us, ue));
    }
    Some((decl_type, bare))
}

fn record(tag: &str, fields: &[(i128, (String, i128))]) -> String {
    let mut lines = vec![];
    let mut at = 0i128;
    for (offset, (member, size)) in fields {
        if *offset > at {
            lines.push(format!("    char pad{:X}[0x{:X}];", at, offset - at));
        }
        let space = if member.ends_with('*') { "" } else { " " };
        lines.push(format!("    {member}{space}m{:X};", offset));
        at = offset + size;
    }
    format!("typedef struct {{\n{}\n}} {tag};\n", lines.join("\n"))
}

fn members(body: &[char], base: &str, tag: &str) -> Option<Vec<char>> {
    let mut out = vec![];
    let mut last = 0;
    let is_amp = base.starts_with('&');
    for c in field_rx().find_all(body) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        out.extend_from_slice(&body[last..s]);
        let raw_b: String = g(body, &c, 1).iter().collect();
        if is_amp && key_of(g(body, &c, 1)) == base {
            let off = int0(g(body, &c, 4))?;
            out.extend(format!("{}.m{:X}", &base[1..], off).chars());
        } else if !is_amp && raw_b == base {
            let off = int0(g(body, &c, 4))?;
            out.extend(format!("((({tag} *) {base})->m{:X})", off).chars());
        } else {
            out.extend_from_slice(&body[s..e]);
        }
        last = e;
    }
    out.extend_from_slice(&body[last..]);
    Some(out)
}

fn child(
    source: &[char],
    name: &str,
    start: usize,
    bases: &[&(String, Vec<(i128, (String, i128))>)],
    bare: &BTreeMap<String, Vec<(usize, usize)>>,
) -> Option<Option<Vec<char>>> {
    let mut head: Vec<char> = source[..start].to_vec();
    let mut body: Vec<char> = source[start..].to_vec();
    let mut spans: Vec<(usize, usize, String)> = vec![];
    for (base, _) in bases {
        if let Some(bs) = bare.get(base) {
            for &(a, b) in bs {
                spans.push((a, b, base[1..].to_string()));
            }
        }
    }
    spans.sort();
    for (a, b, sym) in spans.into_iter().rev() {
        let mut n = body[..a].to_vec();
        n.extend(format!("{sym}.m0").chars());
        n.extend_from_slice(&body[b..]);
        body = n;
    }
    let mut records = String::new();
    for (base, fields) in bases {
        let symbol = base.trim_start_matches('&');
        let tag = format!("Rec_{name}_{symbol}");
        let r = rx(&[&cs(r"\b"), &escape(&cs(&tag)), &cs(r"\b")], 0);
        if r.search(source, 0).is_some() {
            return Some(None);
        }
        let mut rec = record(&tag, fields);
        if base.starts_with('&') {
            head = super::csource::sub(&decl_rx(symbol), &head, &[]);
            rec.push_str(&format!("extern {tag} {symbol};\n"));
        }
        records.push_str(&rec);
        body = members(&body, base, &tag)?;
    }
    let mut out = head;
    out.extend(records.chars());
    out.push('\n');
    out.extend(body);
    Some(Some(out))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let start = match definition(source, name) {
        Some(s) => s,
        None => return Some(vec![]),
    };
    let body = &source[start..];
    if !super::pattern_repairs::contains(body, "M2C_FIELD(") {
        return Some(vec![]);
    }
    let head = &source[..start];
    let nm: String = name.iter().collect();
    let arr_decl = rx(&[&cs(r"^[ \t]*extern[ \t]+(?:u8|s8)[ \t]+([A-Za-z_]\w*)\[\]")], MULTILINE);
    let mut arrays: Vec<String> = vec![];
    for m in arr_decl.find_all(head) {
        let s: String = g(head, &m, 1).iter().collect();
        if !arrays.contains(&s) {
            arrays.push(s);
        }
    }
    arrays.truncate(MAX_BASES);
    let mut records: Vec<Vec<char>> = vec![];
    for sym in &arrays {
        if let Some(c) = byte_record(source, &nm, start, sym, header).ok()? {
            records.push(c);
        }
    }
    let mut base_keys: Vec<String> = vec![];
    for m in field_rx().find_all(body) {
        let k = key_of(g(body, &m, 1));
        if !base_keys.contains(&k) {
            base_keys.push(k);
        }
    }
    let mut globals_ok: BTreeSet<String> = BTreeSet::new();
    let mut extra: Vec<(String, i128, String)> = vec![];
    let mut bare: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for base in &base_keys {
        if !base.starts_with('&') {
            continue;
        }
        if let Some((dtype, bspans)) = global_info(source, start, &base[1..], header) {
            globals_ok.insert(base.clone());
            if !bspans.is_empty() {
                bare.insert(base.clone(), bspans);
                extra.push((base.clone(), 0, dtype));
            }
        }
    }
    let lay: Layout = layouts(body, &extra)?
        .into_iter()
        .filter(|(b, _)| !b.starts_with('&') || globals_ok.contains(b))
        .collect();
    if lay.is_empty() {
        return Some(records.into_iter().filter(|c| c.as_slice() != source).map(|c| (FAMILY.to_string(), c)).collect());
    }
    let mut choices: Vec<Vec<&(String, Vec<(i128, (String, i128))>)>> = vec![lay.iter().collect()];
    if lay.len() > 1 {
        for l in lay.iter().take(MAX_BASES) {
            choices.push(vec![l]);
        }
    }
    let mut out: Vec<(String, Vec<char>)> = records
        .into_iter()
        .filter(|c| c.as_slice() != source)
        .map(|c| (FAMILY.to_string(), c))
        .collect();
    for bases in &choices {
        if let Some(c) = child(source, &nm, start, bases, &bare)? {
            if c.as_slice() != source {
                out.push((FAMILY.to_string(), c));
            }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_field_record_view.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(body: &str) -> Vec<String> {
        let source = format!("void f(void *a, void *b) {{\n{body}}}\n");
        variants(&cs(&source), &cs("f"), &[]).unwrap().into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_pointer_member_has_the_type_the_access_names() {
        let out = children("    M2C_FIELD(b, u8 *, 0x5) = *M2C_FIELD(b, u8 **, 0x8);\n    M2C_FIELD(b, u8 **, 0x8) = M2C_FIELD(b, u8 **, 0x8) + 1;\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    u8 m5;\n    char pad6[0x2];\n    u8 *m8;\n} Rec_f_b;"), "{}", out[0]);
        assert!(out[0].contains("= *(((Rec_f_b *) b)->m8);"), "{}", out[0]);
    }

    #[test]
    fn a_pointer_of_no_one_type_stays_untyped() {
        for (body, member) in [
            ("    g(M2C_FIELD(a, void **, 0x4));\n", "void *m4;"),
            ("    g(M2C_FIELD(a, u8 ***, 0x4));\n", "u8 **m4;"),
            // a table of pointers keeps its second star, so its subscript is of a complete type
            ("    M2C_FIELD(a, void ***, 0x4)[1] = 0;\n", "void **m4;"),
            ("    g(M2C_FIELD(a, u8 **, 0x4));\n    g(M2C_FIELD(a, s32 **, 0x4));\n", "void *m4;"),
            ("    g(M2C_FIELD(a, s32 **, 0x4));\n", "s32 *m4;"),
        ] {
            assert!(children(body)[0].contains(member), "{body}");
        }
        // a word and a pointer at one offset are still no member
        assert!(children("    g(M2C_FIELD(a, u8 **, 0x4));\n    g(M2C_FIELD(a, s32 *, 0x4));\n").is_empty());
    }
}
