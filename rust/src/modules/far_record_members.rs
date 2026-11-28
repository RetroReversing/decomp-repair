//! far_record_members.py: far symbols read through a base plus a built constant become members of a record.
//! Complete; `variants`/`accesses` answer `None` (ni) where Python raises (`int('01', 0)`, a constant past 100 bits).
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m, slice};
use super::wave3_m_util::{fullmatch, grp, int0};
use super::{cs, escape, rx};
use crate::scan::py_isspace;
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "far_record_members";
const BIG: u128 = 1u128 << 100;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}

fn size_of(kind: &str) -> Option<i128> {
    Some(match kind {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn access_width(op: &str) -> Option<i128> {
    Some(match op {
        "lb" | "lbu" | "sb" => 1,
        "lh" | "lhu" | "sh" => 2,
        "lw" | "sw" | "lwc1" | "swc1" => 4,
        _ => return None,
    })
}

/// `int(text, 0)` for an optionally negative literal; `None`: Python raises or the value passes 100 bits.
fn int_signed(t: &[char]) -> Option<i128> {
    let (neg, body) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    match int0(body) {
        Ok(Some(v)) if v < BIG => Some(if neg { -(v as i128) } else { v as i128 }),
        _ => None,
    }
}

/// `_number(text)`: `Some(Some(v))` a constant, `Some(None)` not a constant, `None` Python raises (ni).
fn number(text: &[char]) -> Option<Option<i128>> {
    let t = strip(text);
    let wrapped = fullmatch(&[&cs(r"\(\s*(-?(?:0x[0-9A-Fa-f]+|\d+))\s*(>>\s*16|&\s*0x[Ff]{4})\s*\)")], 0, t);
    if let Some(hit) = wrapped {
        let value = int_signed(grp(t, &hit, 1).unwrap())?;
        let which = grp(t, &hit, 2).unwrap();
        return Some(Some(if which[0] == '>' { (value >> 16) & 0xFFFF } else { value & 0xFFFF }));
    }
    if fullmatch(&[&cs(r"-?(?:0x[0-9A-Fa-f]+|\d+)")], 0, t).is_some() {
        return Some(Some(int_signed(t)?));
    }
    Some(None)
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Sec {
    Int(i128),
    Str(String),
}

/// A tracked register value `(first, second)`: `('hi', symbol)`, `(symbol or None, constant)`.
type Val = (Option<String>, Sec);

fn splitlines(s: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut cur: Text = vec![];
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            if c == '\r' && s.get(i + 1) == Some(&'\n') {
                i += 1;
            }
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        i += 1;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `accesses(asm)`: `[(base symbol, [(byte offset, width)])]` in first-seen order, `None` where Python raises.
pub fn accesses(asm: &[char]) -> Option<Vec<(String, Vec<(i128, i128)>)>> {
    const CALLER_SAVED: [&str; 17] = ["$at", "$v0", "$v1", "$a0", "$a1", "$a2", "$a3", "$t0", "$t1", "$t2", "$t3", "$t4", "$t5", "$t6", "$t7", "$t8", "$t9"];
    let comment = re(r"/\*.*?\*/");
    let mut known: HashMap<String, Val> = HashMap::new();
    let mut found: Vec<(String, Vec<(i128, i128)>)> = vec![];
    let mut delay_of_call = false;
    for raw in splitlines(asm) {
        let line = {
            let t = sub(&comment, &raw, &[' ']);
            strip(&t).to_vec()
        };
        let ls = st(&line);
        if line.is_empty() || ls.starts_with("glabel") || ls.starts_with("endlabel") || ls.starts_with('#') {
            continue;
        }
        if ls.ends_with(':') {
            known.clear();
            continue;
        }
        let (op, rest) = match ls.find(' ') {
            Some(p) => (&ls[..p], &ls[p + 1..]),
            None => (&ls[..], ""),
        };
        let args: Vec<Text> = rest.split(',').map(|a| strip(&cs(a)).to_vec()).collect();
        let after_call = delay_of_call;
        delay_of_call = op == "jal" || op == "jalr";
        let last = args.last().unwrap();
        let memory = if args.len() == 2 { fullmatch(&[&cs(r"(.*?)\((\$\w+)\)")], 0, last) } else { None };
        if let (Some(width), Some(m)) = (access_width(op), &memory) {
            let reg = st(grp(last, m, 2).unwrap());
            let base = known.get(&reg).cloned();
            let offset = number(grp(last, m, 1).unwrap())?;
            if let (Some((Some(sym), sec)), Some(offset)) = (base, offset) {
                let truthy = match &sec { Sec::Int(v) => *v != 0, Sec::Str(s) => !s.is_empty() };
                if sym != "hi" && truthy {
                    let Sec::Int(b) = sec else { return None };
                    let signed = if (0x8000..=0xFFFF).contains(&offset) { offset - 0x10000 } else { offset };
                    let slot = match found.iter_mut().find(|(k, _)| *k == sym) {
                        Some(s) => s,
                        None => {
                            found.push((sym.clone(), vec![]));
                            found.last_mut().unwrap()
                        }
                    };
                    match slot.1.iter_mut().find(|(o, _)| *o == b + signed) {
                        Some(e) => e.1 = width,
                        None => slot.1.push((b + signed, width)),
                    }
                }
            }
        }
        let mut value: Option<Val> = None;
        let dest = args.first().filter(|a| a.first() == Some(&'$')).map(|a| st(a));
        if op == "lui" && args.len() == 2 {
            let symbol = fullmatch(&[&cs(&format!(r"%hi\(({IDENT})\)"))], 0, &args[1]);
            let n = number(&args[1])?;
            value = match symbol {
                Some(m) => Some((Some("hi".into()), Sec::Str(st(grp(&args[1], &m, 1).unwrap())))),
                None => n.map(|v| (None, Sec::Int(v << 16))),
            };
        } else if (op == "addiu" || op == "ori") && args.len() == 3 {
            let source = known.get(&st(&args[1])).cloned();
            let low = fullmatch(&[&cs(&format!(r"%lo\(({IDENT})\)"))], 0, &args[2]);
            let n = number(&args[2])?;
            let low_sym = low.as_ref().map(|m| st(grp(&args[2], m, 1).unwrap()));
            if low_sym.is_some() && source == low_sym.clone().map(|s| (Some("hi".to_string()), Sec::Str(s))) {
                value = Some((low_sym, Sec::Int(0)));
            } else if let (Some((first, sec)), Some(n)) = (&source, n) {
                if first.as_deref() != Some("hi") {
                    let Sec::Int(b) = sec else { return None };
                    value = Some((first.clone(), Sec::Int(if op == "ori" { b | n } else { b + n })));
                }
            }
        } else if op == "addu" && args.len() == 3 {
            let one = known.get(&st(&args[1])).cloned();
            let two = known.get(&st(&args[2])).cloned();
            if let (Some(o), Some(t)) = (one, two) {
                let hi = |f: &Option<String>| f.as_deref() == Some("hi");
                if !hi(&o.0) && !hi(&t.0) && (o.0.is_none() || t.0.is_none()) {
                    let (Sec::Int(a), Sec::Int(b)) = (&o.1, &t.1) else { return None };
                    value = Some((o.0.clone().or(t.0.clone()), Sec::Int(a + b)));
                }
            }
        }
        if let Some(d) = dest {
            if !matches!(op, "sb" | "sh" | "sw" | "swc1") {
                known.remove(&d);
                if let Some(v) = value {
                    known.insert(d, v);
                }
            }
        }
        if after_call {
            known.retain(|r, _| !CALLER_SAVED.contains(&r.as_str()));
        }
    }
    Some(found)
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() || re(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let address = cs(r"[A-Za-z]\w*?_([0-9A-Fa-f]{8})");
    let mut result = source.to_vec();
    let mut changed = false;
    for (base, offsets) in accesses(asm)? {
        let base_t = cs(&base);
        let Some(m) = fullmatch(&[&address], 0, &base_t) else { continue };
        let start = i128::from_str_radix(&st(grp(&base_t, &m, 1).unwrap()), 16).unwrap();
        let mut sorted = offsets.clone();
        sorted.sort();
        let mut members: Vec<(i128, i128, String, String)> = vec![];
        for (offset, width) in sorted {
            if offset <= 0 {
                continue;
            }
            let symbol = format!("D_{:08X}", start + offset);
            let decl = re_m(&format!(r"^[ \t]*extern\s+({IDENT})\s+{symbol}\s*;[ \t]*\n"));
            if let Some(d) = decl.search(&result, 0) {
                let kind = st(grp(&result, &d, 1).unwrap());
                if size_of(&kind) == Some(width) && offset % width == 0 {
                    members.push((offset, width, kind, symbol));
                }
            }
        }
        if members.is_empty() || members.last().unwrap().0 <= 0x7FFF {
            continue;
        }
        if members.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0) {
            continue;
        }
        let record = format!("Far_{base}");
        if re(&format!(r"\b{record}\b")).search(&result, 0).is_some() {
            continue;
        }
        let own = re_m(&format!(r"^[ \t]*extern\s+[\w \t*]+?\b{base}\s*(?:\[\s*\])?\s*;[ \t]*\n")).search(&result, 0);
        let mut rest: Text = match own {
            Some(o) => {
                let mut t = result[..o[0].unwrap()].to_vec();
                t.extend_from_slice(&result[o[1].unwrap()..]);
                t
            }
            None => result.clone(),
        };
        for (_, _, _, symbol) in &members {
            rest = sub(&re_m(&format!(r"^[ \t]*extern\s+{IDENT}\s+{symbol}\s*;[ \t]*\n")), &rest, &[]);
        }
        if re(&format!(r"\b{base}\b")).search(&rest, 0).is_some() {
            continue;
        }
        let mut fields = String::new();
        let mut at = 0i128;
        for (offset, width, kind, _) in &members {
            if *offset > at {
                fields.push_str(&format!("  unsigned char pad{:X}[0x{:X}];\n", at, offset - at));
            }
            fields.push_str(&format!("  {kind} f{offset:X};\n"));
            at = offset + width;
        }
        let declaration = cs(&format!("typedef struct\n{{\n{fields}}} {record};\nextern {record} {base};\n"));
        for (offset, _, _, symbol) in &members {
            let pat = re(&format!(r"(?<![\w.>]){symbol}\b"));
            rest = sub(&pat, &rest, &cs(&format!("{base}.f{offset:X}")));
        }
        let Some(current) = view(&rest, name) else { continue };
        let before = &rest[..current.opening];
        let Some(idx) = before.windows(name.len().max(1)).rposition(|w| w == name).filter(|_| !name.is_empty()) else { return None };
        let head = before[..idx].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        result = edit(&rest, &[(head, head, declaration)]);
        changed = true;
    }
    let _ = (slice, escape, rx);
    Some(if changed { vec![(FAMILY.to_string(), result)] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "far_record_members.variants" => {
            let r = match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
                Some(r) => r,
                None => return Some("ni".to_string()),
            };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
