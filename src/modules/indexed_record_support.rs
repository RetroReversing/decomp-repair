//! indexed_record_support.py: declared indexed records and raw MIPS base evidence for bounded copy hypotheses.
//! `Records::new(source, name, header)` is the Python class's `__init__` (`Err(())`: Python raises, e.g. an `int` too large for `i128`, ni);
//! `Records::access` is its `access`. `part` and `indexed_bases` are the module's two functions. The dispatch exposes
//! `Records` (a wrapper returning the model's state), `part`, `access` (build the model, then `access(expression)`) and `indexed_bases`.
use super::csource::{blank, find, strip};
use super::integer_abi::scalar;
use super::integer_repair_support::{integer, view, View};
use super::pattern_repairs::{slice, slice_from};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::BTreeSet;

pub const IDENT: &str = r"[A-Za-z_]\w*";
/// `INDEX`.
pub const INDEX: &str = r"(?:@I|[0-9]+|0[xX][0-9a-fA-F]+)(?:\s*\+\s*(?:@I|[0-9]+))?";

type Text = Vec<char>;
type R<T> = Result<T, ()>;

/// `SCALARS`: (name, size, align).
const SCALARS: [(&str, i128, i128); 11] = [("char", 1, 1), ("s8", 1, 1), ("u8", 1, 1), ("short", 2, 2), ("s16", 2, 2), ("u16", 2, 2), ("int", 4, 4),
    ("s32", 4, 4), ("u32", 4, 4), ("float", 4, 4), ("f32", 4, 4)];

fn pat(p: &str, flags: u32) -> Regex { rx(&[&cs(&p.replace("@I", IDENT).replace("@X", INDEX).replace("@I", IDENT))], flags) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn t(s: &str) -> Text { cs(s) }
fn cap<'a>(text: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (m.get(2 * n).copied().flatten(), m.get(2 * n + 1).copied().flatten()) { (Some(a), Some(b)) => Some(&text[a..b]), _ => None }
}
fn capr(m: &[Option<usize>], n: usize) -> Option<(usize, usize)> { m.get(2 * n).copied().flatten().zip(m.get(2 * n + 1).copied().flatten()) }
fn full(p: &str, text: &[char]) -> Option<Vec<Option<usize>>> { pat(&format!("(?:{p})\\Z"), 0).match_at(text, 0) }
fn int_of(s: &[char]) -> R<i128> { integer(s).ok_or(()) }

/// `Value`.
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub typ: String,
    pub size: i128,
    pub align: i128,
    pub dims: Vec<i128>,
    pub pointer: bool,
    pub volatile: bool,
    pub offset: i128,
    pub declaration: Option<(usize, usize)>,
}

/// A record type: (members in declaration order, size, alignment).
pub type Record = (Vec<(String, Value)>, i128, i128);

/// `Records`.
pub struct Records {
    pub part: Option<View>,
    pub types: Vec<(String, Record)>,
    pub roots: Vec<(String, Value)>,
    pub macros: BTreeSet<String>,
}

fn prod(v: &[i128]) -> R<i128> { v.iter().try_fold(1i128, |a, &b| a.checked_mul(b)).ok_or(()) }
fn put<V>(m: &mut Vec<(String, V)>, k: String, v: V) {
    match m.iter_mut().find(|(a, _)| *a == k) { Some(e) => e.1 = v, None => m.push((k, v)) }
}
fn pop<V>(m: &mut Vec<(String, V)>, k: &str) { m.retain(|(a, _)| a != k); }
fn has<V>(m: &[(String, V)], k: &str) -> bool { m.iter().any(|(a, _)| a == k) }

impl Records {
    /// `Records.size(typ)`: (size, alignment) of a scalar or a declared record.
    pub fn size(&self, typ: &str) -> Option<(i128, i128)> {
        if let Some((_, s, a)) = SCALARS.iter().find(|(n, _, _)| *n == typ) { return Some((*s, *a)); }
        self.types.iter().find(|(n, _)| n == typ).map(|(_, r)| (r.1, r.2))
    }

    pub fn new(source: &[char], name: &[char], header: &[char]) -> R<Records> {
        let mut me = Records { part: view(source, name), types: vec![], roots: vec![], macros: BTreeSet::new() };
        let context = cat(&[&blank(header), &t("\n"), &blank(source)]);
        for m in pat(r"^\s*#\s*define\s+(@I)\b", MULTILINE).find_all(&context) { me.macros.insert(st(cap(&context, &m, 1).unwrap())); }
        let bad = match &me.part {
            None => true,
            Some(p) => pat(r"\b(?:asm|__asm__|union|restrict|__restrict)\b", 0).search(p.body(), 0).is_some()
                || pat(r"\b__LINE__\b|^\s*#\s*(?:line\b|[0-9])", MULTILINE).search(&context, 0).is_some(),
        };
        if bad { me.part = None; return Ok(me); }
        let clean = blank(source);
        let mut checked: Vec<String> = vec![];
        for m in pat(r"\b[su](?:8|16|32)\b", 0).find_all(&clean) {
            let typ = st(&clean[m[0].unwrap()..m[1].unwrap()]);
            if checked.contains(&typ) { continue; }
            let want = (typ[1..].parse::<u32>().unwrap(), typ.starts_with('s'));
            if scalar(&t(&typ), &context, Some(&t("mips")), &[]) != Some(want) { me.part = None; return Ok(me); }
            checked.push(typ);
        }
        if pat(r"\bf32\b", 0).search(&clean, 0).is_some() {
            let floats = pat(r"\btypedef\s+([^;{}]+?)\bf32\s*;", 0).find_all(&context);
            if floats.is_empty() || floats.iter().any(|m| strip(cap(&context, m, 1).unwrap()) != t("float").as_slice()) { me.part = None; return Ok(me); }
        }
        let mut spans: Vec<(usize, usize)> = vec![];
        let mut seen_types: Vec<String> = vec![];
        let field_re = pat(r"(?:(volatile\s+)?(@I)\s+(\*?)(\s*@I)((?:\s*\[\s*(?:0x[0-9a-fA-F]+|[0-9]+)\s*\])*))\Z", 0);
        let dim_re = pat(r"\[\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\]", 0);
        for mt in pat(r"\btypedef\s+struct(?:\s+@I)?\s*\{([^{}]*)\}\s*(@I)\s*;", 0).find_all(&clean) {
            spans.push((mt[0].unwrap(), mt[1].unwrap()));
            let tname = st(cap(&clean, &mt, 2).unwrap());
            if seen_types.contains(&tname) { pop(&mut me.types, &tname); continue; }
            seen_types.push(tname.clone());
            let (b0, b1) = capr(&mt, 1).unwrap();
            let body = &clean[b0..b1];
            let (mut members, mut offset, mut alignment): (Vec<(String, Value)>, i128, i128) = (vec![], 0, 1);
            let mut broke = false;
            for d in pat(r"([^;]+);", 0).find_all(body) {
                let (d0, d1) = capr(&d, 1).unwrap();
                let decl = &body[d0..d1];
                let text = strip(decl);
                let Some(f) = field_re.match_at(text, 0) else { broke = true; break };
                let member = st(strip(cap(text, &f, 4).unwrap()));
                if has(&members, &member) { broke = true; break; }
                let typ = st(cap(text, &f, 2).unwrap());
                let pointer = !cap(text, &f, 3).unwrap().is_empty();
                let qualified = cap(text, &f, 1).is_some();
                let suffix = cap(text, &f, 5).unwrap();
                let Some((size, align)) = (if pointer { Some((4, 4)) } else { me.size(&typ) }) else { broke = true; break };
                let mut dims = vec![];
                for dm in dim_re.find_all(suffix) { dims.push(int_of(cap(suffix, &dm, 1).unwrap())?); }
                if dims.iter().any(|&n| n < 1 || n > 65536) { broke = true; break; }
                offset = (offset + align - 1) / align * align;
                let start = b0 + d0;
                let total = size.checked_mul(prod(&dims)?).ok_or(())?;
                members.push((member, Value { typ, size: total, align, dims, pointer, volatile: qualified, offset, declaration: Some((start, start + (d1 - d0))) }));
                offset += total;
                alignment = alignment.max(align);
            }
            if !broke && !members.is_empty() && !has(&me.types, &tname) {
                me.types.push((tname, (members, (offset + alignment - 1) / alignment * alignment, alignment)));
            }
        }
        let mut masked = clean.clone();
        for &(a, b) in spans.iter().rev() {
            let mut v = masked[..a].to_vec();
            v.extend(std::iter::repeat(' ').take(b - a));
            v.extend_from_slice(&masked[b..]);
            masked = v;
        }
        let mut kinds: Vec<String> = SCALARS.iter().map(|s| s.0.to_string()).collect();
        for (n, _) in &me.types { if !kinds.contains(n) { kinds.push(n.clone()); } }
        kinds.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()));
        let decl = pat(&format!(r"\b(?:extern\s+)?(volatile\s+)?({})\s+(\*?)\s*(@I)((?:\s*\[\s*(?:0x[0-9a-fA-F]+|[0-9]*)\s*\])*)\s*(?=[;=,)])", kinds.join("|")), 0);
        let dim2 = pat(r"\[\s*(0x[0-9a-fA-F]+|[0-9]*)\s*\]", 0);
        let mut seen: Vec<String> = vec![];
        for hit in decl.find_all(&masked) {
            let root = st(cap(&masked, &hit, 4).unwrap());
            if seen.contains(&root) { pop(&mut me.roots, &root); continue; }
            seen.push(root.clone());
            let typ = st(cap(&masked, &hit, 2).unwrap());
            let suffix = cap(&masked, &hit, 5).unwrap();
            let mut dims = vec![];
            for dm in dim2.find_all(suffix) {
                let n = cap(suffix, &dm, 1).unwrap();
                dims.push(if n.is_empty() { 0 } else { int_of(n)? });
            }
            let pointer = !cap(&masked, &hit, 3).unwrap().is_empty();
            let (size, align) = if pointer { (4, 4) } else { me.size(&typ).ok_or(())? };
            put(&mut me.roots, root, Value { typ, size, align, dims, pointer, volatile: cap(&masked, &hit, 1).is_some(), offset: 0, declaration: Some((hit[0].unwrap(), hit[1].unwrap())) });
        }
        for hit in pat(r"\b(u8|s8|u16|s16|u32|s32)\s+(@I(?:\s*,\s*@I)+)\s*;", 0).find_all(&masked) {
            let typ = st(cap(&masked, &hit, 1).unwrap());
            let list = cap(&masked, &hit, 2).unwrap();
            for r in pat("@I", 0).find_all(list) {
                let root = st(&list[r[0].unwrap()..r[1].unwrap()]);
                if !seen.contains(&root) {
                    let (size, align) = me.size(&typ).ok_or(())?;
                    put(&mut me.roots, root, Value { typ: typ.clone(), size, align, dims: vec![], pointer: false, volatile: false, offset: 0, declaration: None });
                }
            }
        }
        Ok(me)
    }

    /// `Records.access(expression)`: the value an access expression names, `Ok(None)` when it declines.
    pub fn access(&self, expression: &[char]) -> R<Option<Value>> {
        for m in pat("@I", 0).find_all(expression) {
            if self.macros.contains(&st(&expression[m[0].unwrap()..m[1].unwrap()])) { return Ok(None); }
        }
        // The commuted form is only emitted for a pure index and member array.
        let swapped = super::csource::sub_with(&pat(r"\b(@I)\[(@I->@I)\]", 0), expression, |s, m| {
            let mut v = cap(s, m, 2).unwrap().to_vec();
            v.push('[');
            v.extend_from_slice(cap(s, m, 1).unwrap());
            v.push(']');
            v
        });
        let expr = super::csource::sub(&pat(r"\s+", 0), &swapped, &[]);
        let Some(first) = pat("@I", 0).match_at(&expr, 0) else { return Ok(None) };
        let root = st(&expr[..first[1].unwrap()]);
        let Some(mut value) = self.roots.iter().find(|(a, _)| *a == root).map(|(_, v)| v.clone()) else { return Ok(None) };
        let mut pos = first[1].unwrap();
        let sub_re = pat(r"\[(@X)\]", 0);
        let field_re = pat(r"(->|\.)(@I)", 0);
        while pos < expr.len() {
            let tail = slice_from(&expr, pos);
            if let Some(s) = sub_re.match_at(tail, 0) {
                if value.dims.is_empty() && !value.pointer { return Ok(None); }
                let dims: Vec<i128> = if value.dims.is_empty() { vec![] } else { value.dims[1..].to_vec() };
                let (size, align) = self.size(&value.typ).ok_or(())?;
                value = Value { typ: value.typ.clone(), size: size.checked_mul(prod(&dims)?).ok_or(())?, align, dims, pointer: false, volatile: value.volatile,
                    offset: value.offset, declaration: value.declaration };
                pos += s[1].unwrap();
                continue;
            }
            let Some(f) = field_re.match_at(tail, 0) else { return Ok(None) };
            let arrow = cap(tail, &f, 1).unwrap() == t("->").as_slice();
            if !value.dims.is_empty() || value.pointer != arrow { return Ok(None); }
            let Some((members, _, _)) = self.types.iter().find(|(n, _)| *n == value.typ).map(|(_, r)| r) else { return Ok(None) };
            let fname = st(cap(tail, &f, 2).unwrap());
            let Some(member) = members.iter().find(|(n, _)| *n == fname).map(|(_, v)| v) else { return Ok(None) };
            value = Value { typ: member.typ.clone(), size: member.size, align: member.align, dims: member.dims.clone(), pointer: member.pointer,
                volatile: value.volatile || member.volatile, offset: member.offset, declaration: member.declaration };
            pos += f[1].unwrap();
        }
        Ok(Some(value))
    }
}

fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `part(source, name, header='')`: the model, or `None` when it declines.
pub fn part(source: &[char], name: &[char], header: &[char]) -> R<Option<Records>> {
    let model = Records::new(source, name, header)?;
    if model.part.is_none() || source.len() + header.len() > 128000 || find(source, name).is_none() { return Ok(None); }
    Ok(Some(model))
}

/// `indexed_bases(asm, memory=False)`: raw base + dynamic-index anchors; the set of addresses and the list of accesses.
pub fn indexed_bases(asm: &[char]) -> (BTreeSet<i64>, Vec<(i64, i64, i64, i64)>) {
    let re = rx(&[&cs(r"/\*\s*[0-9a-fA-F]+\s+([0-9a-fA-F]{8})\s+([0-9a-fA-F]{8})\s*\*/")], 0);
    let mut registers: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    let (mut found, mut accesses, mut previous, mut epoch) = (BTreeSet::new(), vec![], None::<i64>, 0i64);
    for m in re.find_all(asm) {
        let pc = i64::from_str_radix(&st(cap(asm, &m, 1).unwrap()), 16).unwrap();
        let word = i64::from_str_radix(&st(cap(asm, &m, 2).unwrap()), 16).unwrap();
        if let Some(p) = previous { if pc != p + 4 { registers.clear(); epoch += 1; } }
        previous = Some(pc);
        let (op, rs, rt, rd) = (word >> 26, word >> 21 & 31, word >> 16 & 31, word >> 11 & 31);
        let mut low = word & 65535;
        if low >= 32768 { low -= 65536; }
        if op == 15 {
            registers.insert(rt, (word & 65535) << 16);
        } else if op == 0 && matches!(word & 63, 33 | 45) && rs != rt {
            let (a, b) = (registers.get(&rs).copied(), registers.get(&rt).copied());
            registers.remove(&rd);
            if a.is_none() != b.is_none() { registers.insert(rd, a.or(b).unwrap()); }
        } else if matches!(op, 9 | 13 | 32 | 33 | 35 | 36 | 37 | 40 | 41 | 43 | 49 | 53 | 57 | 61) {
            let base = registers.get(&rs).copied();
            let address = base.map(|b| (if op == 13 { b | (word & 65535) } else { b + low }) & 0xffffffff);
            if let Some(a) = address {
                found.insert(a);
                if op != 9 && op != 13 { accesses.push((epoch, pc, op, a)); }
            }
            if op == 9 || op == 13 {
                registers.remove(&rt);
                if let Some(a) = address { registers.insert(rt, a); }
            } else if matches!(op, 32 | 33 | 35 | 36 | 37) {
                registers.remove(&rt);
            }
        } else if op == 0 && !matches!(word & 63, 8 | 9 | 12 | 13) {
            if word != 0 { registers.remove(&rd); }
        } else {
            registers.clear();
            epoch += 1;
        }
    }
    (found, accesses)
}

fn fmt_value(v: &Value) -> String {
    use super::fmt::{b, s};
    let dims = format!("[{}]", v.dims.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(","));
    let decl = match v.declaration { Some((a, z)) => format!("({a},{z})"), None => "()".to_string() };
    format!("({},{},{},{},{},{},{},{})", s(&t(&v.typ)), v.size, v.align, dims.replace('[', "(").replace(']', ")"), b(v.pointer), b(v.volatile), v.offset, decl)
}

fn fmt_state(r: &Records) -> String {
    use super::fmt::{b, s};
    let members = |m: &[(String, Value)]| format!("[{}]", m.iter().map(|(k, v)| format!("[{},{}]", s(&t(k)), fmt_value(v))).collect::<Vec<_>>().join(","));
    let types = r.types.iter().map(|(n, (m, sz, al))| format!("[{},({},{},{})]", s(&t(n)), members(m), sz, al)).collect::<Vec<_>>().join(",");
    format!("({},[{}],{})", b(r.part.is_some()), types, members(&r.roots))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indexed_record_support.Records" => Some(Records::new(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| fmt_state(&r))),
        "indexed_record_support.part" => Some(part(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| opt(r, |m| fmt_state(&m)))),
        "indexed_record_support.access" => {
            let r = Records::new(&text(a[0]), &text(a[1]), &text(a[2])).and_then(|m| m.access(&text(a[3])));
            Some(r.map_or("ni".into(), |v| opt(v, |x| fmt_value(&x))))
        }
        "indexed_record_support.indexed_bases" => {
            let (found, accesses) = indexed_bases(&text(a[0]));
            if boolean(a[1]) {
                Some(list(&accesses, |(e, p, o, ad)| format!("({e},{p},{o},{ad})")))
            } else {
                Some(format!("[{}]", found.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")))
            }
        }
        _ => None,
    }
}
