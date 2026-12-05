//! scratch_frame_records.py: block copies into m2c's scratch frame array, written as the local records the game copied into.
//! Complete. `None` (keep the Python) where Python raises (`int(x, 0)` on a leading-zero decimal) or a number needs more
//! than 64 bits, or where the block-move twin hands its text back.
use super::block_move_struct_assign;
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, int0, span, strip};
use super::cs;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Ni = ();

const FAMILY: &str = "scratch_frame_records";

fn st(t: &[char]) -> String { t.iter().collect() }

/// `int(text, 0)` as a value below 2**64.
fn num(t: &[char]) -> Result<u64, Ni> {
    let v = int0(t)?.ok_or(())?;
    u64::try_from(v).map_err(|_| ())
}

fn size_of(kind: &str) -> Option<u64> {
    match kind { "s8" | "u8" => Some(1), "s16" | "u16" => Some(2), "s32" | "u32" | "f32" => Some(4), _ => None }
}

const ARRAY: &str = r"^[ \t]*(?:u8|s8|char|unsigned char)\s+sp\s*\[\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\]\s*;[ \t]*\n";
const SLOT: &str = r"^#define[ \t]+(\w+)[ \t]+\((\*)?\((\w+)[ \t]*\*\)[ \t]*\(sp[ \t]*\+[ \t]*(0[xX][0-9A-Fa-f]+|\d+)\)\)[ \t]*\n";
const COPY: &str = r"^([ \t]*)\*\((__repair_block([0-9A-F]+)w?) \*\)\(([^;\n]*?)\) = \*\(\2 \*\)\(([^;\n]*)\);\n";

/// `_copies(source, name)`.
fn copies(mut source: Text, name: &[char]) -> Result<Text, Ni> {
    let words = re(r"__repair_block[0-9A-F]+w \*");
    for _ in 0..8 {
        let children = block_move_struct_assign::variants(&source, name)?;
        if children.is_empty() { break; }
        let pick = children.iter().find(|(_, t)| words.search(t, 0).is_some()).unwrap_or(&children[0]);
        source = pick.1.clone();
    }
    Ok(source)
}

fn variants_inner(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let array = re_m(ARRAY);
    if array.search(source, 0).is_none() || find(source, name).is_none() { return Ok(vec![]); }
    let text = copies(source.to_vec(), name)?;
    let Some(sp) = find(&text, name) else { return Ok(vec![]) };
    let mut slots: Vec<(Text, (u64, String, bool))> = vec![];
    for m in finditer(&re_m(SLOT), &text, 0, text.len()) {
        let item = (grp(&text, &m, 1).unwrap().to_vec(), (num(grp(&text, &m, 4).unwrap())?, st(grp(&text, &m, 3).unwrap()), m[4].is_some()));
        match slots.iter_mut().find(|(k, _)| *k == item.0) { Some(slot) => slot.1 = item.1, None => slots.push(item) }
    }
    if slots.iter().any(|(_, (_, kind, _))| size_of(kind).is_none()) { return Ok(vec![]); }
    // at -> (size, record, indent, src)
    let mut records: BTreeMap<u64, (u64, Text, Text, Text)> = BTreeMap::new();
    let dest_re = re(r"(?:&?\(?\s*(\w+)(?:\s*\[\s*0\s*\])?\s*\)?)\Z");
    let copy_re = re_m(COPY);
    for c in finditer(&copy_re, &text, sp.0, sp.1) {
        let dest = strip(grp(&text, &c, 4).unwrap()).to_vec();
        let Some(slot) = dest_re.match_at(&dest, 0) else { return Ok(vec![]) };
        let Some((_, (at, _, _))) = slots.iter().find(|(k, _)| k == grp(&dest, &slot, 1).unwrap()) else { return Ok(vec![]) };
        if records.contains_key(at) { return Ok(vec![]); }
        let size = u64::from_str_radix(&st(grp(&text, &c, 3).unwrap()), 16).map_err(|_| ())?;
        records.insert(*at, (size, grp(&text, &c, 2).unwrap().to_vec(), grp(&text, &c, 1).unwrap().to_vec(), grp(&text, &c, 5).unwrap().to_vec()));
    }
    let ordered: Vec<u64> = records.keys().copied().collect();
    if ordered.is_empty() || ordered.windows(2).any(|w| w[0].checked_add(records[&w[0]].0).map_or(true, |e| e > w[1])) { return Ok(vec![]); }
    let owner = |at: u64, size: u64| -> Option<u64> {
        ordered.iter().copied().find(|&s| s <= at && at.checked_add(size).map_or(false, |e| s.checked_add(records[&s].0).map_or(true, |t| e <= t)))
    };
    let head = slice(&text, 0, sp.0).to_vec();
    let mut body = slice(&text, sp.0, sp.1).to_vec();
    let tail = slice_from(&text, sp.1).to_vec();
    let Some(decl) = array.search(&body, 0) else { return Ok(vec![]) };
    let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
    let indent: Text = body[ds..de].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    let locals: String = ordered.iter().map(|s| format!("{}{} __repair_stack{:X};\n", st(&indent), st(&records[s].1), s)).collect();
    body = [slice(&body, 0, ds), &cs(&locals), slice_from(&body, de)].concat();
    // `_COPY.sub`: the first record whose own copy has the same source
    let mut sub_err = false;
    let mut out = vec![];
    let mut last = 0;
    for m in copy_re.find_all(&body) {
        let (a, b) = span(&m, 0);
        out.extend_from_slice(&body[last..a]);
        let src = grp(&body, &m, 5).unwrap();
        match ordered.iter().find(|s| records[s].3 == src) {
            Some(s) => out.extend(cs(&format!("{}__repair_stack{:X} = *({} *)({});\n", st(grp(&body, &m, 1).unwrap()), s, st(&records[s].1), st(src)))),
            None => { sub_err = true; break; }
        }
        last = b;
    }
    if sub_err { return Err(()); }
    out.extend_from_slice(&body[last..]);
    body = out;
    let mut by_len: Vec<&(Text, (u64, String, bool))> = slots.iter().collect();
    by_len.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    for (slot, (at, kind, value)) in by_len {
        let pat = re(&format!(r"\b{}\b", st(slot)));
        if pat.search(&blank(&body), 0).is_none() { continue; }
        let size = size_of(kind).unwrap();
        let Some(start) = owner(*at, size) else { return Ok(vec![]) };
        let record = &records[&start].1;
        let offset = at - start;
        let word = record.last() == Some(&'w') && size == 4 && kind != "f32" && offset % 4 == 0;
        let (element, pointer);
        if word {
            element = format!("__repair_stack{:X}.data[{}]", start, offset / 4);
            pointer = if offset == 0 { format!("__repair_stack{:X}.data", start) } else { format!("(&{element})") };
        } else {
            pointer = format!("(({kind} *)((u8 *)&__repair_stack{:X} + 0x{:X}))", start, offset);
            element = format!("(*{pointer})");
        }
        let repl = cs(if *value { &element } else { &pointer });
        body = super::wave3_m_util::sub(&pat, &repl, &body, 0);
    }
    if re(r"\bsp\b").search(&blank(&body), 0).is_some() { return Ok(vec![]); }
    body = super::csource::sub_with(&re(r"\(&(__repair_stack\w+\.data)\[0\]\)(?=\s*\[)"), &body, |t, m| grp(t, &m.to_vec(), 1).unwrap().to_vec());
    let head = super::csource::sub(&re_m(SLOT), &head, &[]);
    let result: Text = [head, body, tail].concat();
    Ok(if result.as_slice() != source { vec![(FAMILY.to_string(), result)] } else { vec![] })
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> { variants_inner(source, name).ok() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scratch_frame_records.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
