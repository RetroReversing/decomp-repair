//! stack_slots_one_buffer.py: collapse 2+ `&spNN`-only scalar word locals and a single `frame_pad`/`pad*` array
//! into one `u8 sp<first>_buf[size];` buffer.
//! Returns `None` (`"ni"`) if a `sp<off>` hex offset exceeds `u128::MAX`, pad size exceeds 4300 digits,
//! or conflicting edits share the same `(start, end)` span with differing replacements
//! (whose order in Python's `set(edits)` depends on `PYTHONHASHSEED`).
use super::cs;
use super::csource::{blank, decimal_value, find, rfind_char};
use super::pattern_repairs::{close, re, re_m, slice, Edit};
use super::wave3_m_util::find_ch;
use super::wave10_p_util::{gn, gspan};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "stack_slots_one_buffer";
const MAXIMUM: usize = 0x1000;
const WORDS: [&str; 7] = ["s32", "u32", "M2C_UNK", "M2C_UNK32", "int", "unsigned", "long"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn decl_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re_m(
            r"^(?P<indent>[ \t]*)(?P<type>[A-Za-z_]\w*(?:[ \t]+[A-Za-z_]\w*)*?)[ \t]+sp(?P<off>[0-9A-Fa-f]+)[ \t]*;[ \t]*\n",
        )
    })
}
fn pad_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^[ \t]*(?:char|u8|s8)[ \t]+(?:frame_pad|pad\w*)\[(?P<size>\d+)\];[ \t]*\n"))
}
fn amp_end_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?&)\s*$"))
}

fn norm_ws(t: &[char]) -> String {
    let mut parts = vec![];
    let mut i = 0;
    while i < t.len() {
        while i < t.len() && py_isspace(t[i]) {
            i += 1;
        }
        let s = i;
        while i < t.len() && !py_isspace(t[i]) {
            i += 1;
        }
        if s < i {
            parts.push(st(&t[s..i]));
        }
    }
    parts.join(" ")
}

struct Slot {
    start: usize,
    end: usize,
    indent: Text,
    norm_type: String,
    off: Text,
    off_val: u128,
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    if end == 0 {
        return Some(vec![]);
    }
    let body = slice(&clean, opening, end);
    let p_re = pad_re();
    let d_re = decl_re();
    let pads = p_re.find_all(body);
    let mut slots = vec![];
    for m in d_re.find_all(body) {
        let norm_type = norm_ws(&gn(body, &m, d_re, "type"));
        if !WORDS.contains(&norm_type.as_str()) {
            continue;
        }
        let off = gn(body, &m, d_re, "off");
        let Ok(off_val) = u128::from_str_radix(&st(&off), 16) else {
            return None;
        };
        slots.push(Slot {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            indent: gn(body, &m, d_re, "indent"),
            norm_type,
            off,
            off_val,
        });
    }
    if pads.len() != 1 || slots.len() < 2 {
        return Some(vec![]);
    }
    let mut bare = body.to_vec();
    for s in &slots {
        for c in &mut bare[s.start..s.end] {
            if !py_isspace(*c) {
                *c = ' ';
            }
        }
    }
    for p in &pads {
        for c in &mut bare[p[0].unwrap()..p[1].unwrap()] {
            if !py_isspace(*c) {
                *c = ' ';
            }
        }
    }
    let mut uses: Vec<Vec<(usize, usize)>> = Vec::with_capacity(slots.len());
    for s in &slots {
        let found: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>])sp{}\b", st(&s.off)))
            .find_all(&bare)
            .into_iter()
            .map(|u| (u[0].unwrap(), u[1].unwrap()))
            .collect();
        if found.is_empty() || found.iter().any(|&(us, _)| amp_end_re().search(&bare[..us], 0).is_none()) {
            return Some(vec![]);
        }
        uses.push(found);
    }
    let mut order: Vec<usize> = (0..slots.len()).collect();
    order.sort_by_key(|&idx| slots[idx].off_val);
    let first = slots[order[0]].off_val;

    let size_chars = gn(body, &pads[0], p_re, "size");
    if size_chars.len() > 4300 {
        return None;
    }
    let mut pad_size: usize = 0;
    let mut too_big = false;
    for &c in &size_chars {
        let Some(next) = pad_size
            .checked_mul(10)
            .and_then(|v| v.checked_add(decimal_value(c) as usize))
        else {
            too_big = true;
            break;
        };
        if next > MAXIMUM {
            too_big = true;
            break;
        }
        pad_size = next;
    }
    if too_big {
        return Some(vec![]);
    }
    let raw_size = 4usize.saturating_mul(slots.len()).saturating_add(pad_size);
    let size = (raw_size + 7) & !7;
    if size > MAXIMUM {
        return Some(vec![]);
    }

    let buf = format!("sp{}_buf", st(&slots[order[0]].off));
    let mut edits: Vec<Edit> = vec![];
    let mut anchor = pads[0][0].unwrap();
    for s in &slots {
        edits.push((opening + s.start, opening + s.end, vec![]));
        if s.start < anchor {
            anchor = s.start;
        }
    }
    edits.push((opening + pads[0][0].unwrap(), opening + pads[0][1].unwrap(), vec![]));
    edits.push((
        opening + anchor,
        opening + anchor,
        cs(&format!("{}u8 {buf}[{size}];\n", st(&slots[0].indent))),
    ));
    for (s, found) in slots.iter().zip(uses.iter()) {
        let delta = s.off_val - first;
        let cast = format!("{} *", s.norm_type);
        let rep = if delta == 0 {
            cs(&format!("({cast}) {buf}"))
        } else {
            cs(&format!("({cast}) ({buf} + 0x{delta:X})"))
        };
        for &(us, ue) in found {
            let amp = rfind_char(&bare, '&', us) as usize;
            edits.push((opening + amp, opening + ue, rep.clone()));
        }
    }
    let _ = gspan(&pads[0], p_re, "size");
    edits.sort();
    edits.dedup();
    if edits.windows(2).any(|w| w[0].0 == w[1].0 && w[0].1 == w[1].1 && w[0].2 != w[1].2) {
        return None;
    }
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let mut text = source.to_vec();
    for (a, b, rep) in edits {
        let mut out = Vec::with_capacity(text.len() + rep.len());
        out.extend_from_slice(&text[..a]);
        out.extend_from_slice(&rep);
        out.extend_from_slice(&text[b..]);
        text = out;
    }
    if text != source {
        Some(vec![(FAMILY.to_string(), text)])
    } else {
        Some(vec![])
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_slots_one_buffer.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
