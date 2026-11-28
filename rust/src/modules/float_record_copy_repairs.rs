//! float_record_copy_repairs.py: three floats m2c copied or passed one by one, as the record the game's source moved whole.
//! Complete for every argument of `variants(source, name, asm)`; a hex or decimal offset `int(s, 0)` rejects (leading zeros,
//! beyond 128 bits) is `Err(())` for `dispatch` to hand back as `ni`, as Python raises there.
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, find_text, re, re_m, slice, splice, Edit};
use super::wave3_m_util::{find_ch, grp, int0, rfind_ch, span, strip};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "float_record_copy";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";
const RECORD: &str = "typedef struct { f32 __repair_v[3]; } __repair_vec3;\n";

fn field(n: &str) -> String {
    format!(r"M2C_FIELD\(\s*(?P<{n}>{IDENT})\s*,\s*f32\s*\*\s*,\s*(?P<{n}o>{NUM})\s*\)")
}

/// `int(s, 0)` for `-?(?:0x[0-9a-fA-F]+|\d+)`; `Err(())` when Python raises or the number is beyond 128 bits.
pub fn int_auto(t: &[char]) -> Result<i128, ()> {
    let (neg, rest) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    match int0(rest) {
        Ok(Some(v)) if v <= i128::MAX as u128 => Ok(if neg { -(v as i128) } else { v as i128 }),
        _ => Err(()),
    }
}

fn offsets(asm: &[char], op: &str) -> Result<BTreeSet<i128>, ()> {
    let r = re(&format!(r"\b{op}\s+\$\w+\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\("));
    let mut out = BTreeSet::new();
    for m in r.find_all(asm) {
        out.insert(int_auto(grp(asm, &m, 1).unwrap())?);
    }
    Ok(out)
}

fn argument_loads(asm: &[char]) -> Result<BTreeSet<(Text, i128)>, ()> {
    let r = re(r"\blw\s+\$(a[0-3])\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\(");
    let mut out = BTreeSet::new();
    for m in r.find_all(asm) {
        out.insert((grp(asm, &m, 1).unwrap().to_vec(), int_auto(grp(asm, &m, 2).unwrap())?));
    }
    Ok(out)
}

fn at(base: &[char], offset: &[char]) -> Text {
    let mut t = cs("(*(__repair_vec3 *) ((s8 *) (");
    t.extend_from_slice(base);
    t.extend_from_slice(&cs(") + "));
    t.extend_from_slice(offset);
    t.extend_from_slice(&cs("))"));
    t
}

fn rfind_text(t: &[char], needle: &[char], end: usize) -> Option<usize> {
    let end = end.min(t.len());
    if end < needle.len() {
        return None;
    }
    (0..=end - needle.len()).rev().find(|&i| t[i..i + needle.len()] == *needle)
}

fn replace_all(t: &[char], old: &[char], new: &[char]) -> Text {
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        if t[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name, asm)`; `asm` of `None` is the empty text.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    if asm.is_empty() {
        return Ok(vec![]);
    }
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let (stores, loads) = (offsets(asm, "sw")?, argument_loads(asm)?);
    let mut edits: Vec<Edit> = vec![];
    let copy = re_m(&format!(r"^(?P<indent>[ \t]*){}\s*=\s*(?:\(\s*f32\s*\)\s*)?{}\s*;[ \t]*\n", field("d"), field("s")));
    let copies = finditer(&copy, &clean, opening, end);
    let mut i = 0;
    while i + 2 < copies.len() {
        let (a, b, c) = (&copies[i], &copies[i + 1], &copies[i + 2]);
        let mut offs = vec![];
        let mut srcs = vec![];
        for m in [a, b, c] {
            offs.push(int_auto(grp(&clean, m, 3).unwrap())?);
        }
        for m in [a, b, c] {
            srcs.push(int_auto(grp(&clean, m, 5).unwrap())?);
        }
        let same = |k: usize| grp(&clean, a, k) == grp(&clean, b, k) && grp(&clean, b, k) == grp(&clean, c, k);
        if a[1] == b[0] && b[1] == c[0] && same(2) && same(4)
            && offs == [offs[0], offs[0] + 4, offs[0] + 8] && srcs == [srcs[0], srcs[0] + 4, srcs[0] + 8]
            && offs.iter().all(|o| stores.contains(o))
        {
            let mut text = grp(&clean, a, 1).unwrap().to_vec();
            text.extend(at(grp(&clean, a, 2).unwrap(), grp(&clean, a, 3).unwrap()));
            text.extend_from_slice(&cs(" = "));
            text.extend(at(grp(&clean, a, 4).unwrap(), grp(&clean, a, 5).unwrap()));
            text.extend_from_slice(&cs(";\n"));
            edits.push((a[0].unwrap(), c[1].unwrap(), text));
            i += 3;
        } else {
            i += 1;
        }
    }
    let calls = re(&format!(r"\b(?P<f>{IDENT})\s*\((?P<pre>[^;]*?){}\s*,\s*{}\s*,\s*{}\s*\)", field("p"), field("q"), field("r")));
    for m in finditer(&calls, &clean, opening, end) {
        let mut offs = vec![];
        for k in [4, 6, 8] {
            offs.push(int_auto(grp(&clean, &m, k).unwrap())?);
        }
        let pre = grp(&clean, &m, 2).unwrap();
        let k = if !strip(pre).is_empty() {
            pre.split(|&c| c == ',').filter(|p| !strip(p).is_empty()).count()
        } else {
            0
        };
        let (p, q, r) = (grp(&clean, &m, 3).unwrap(), grp(&clean, &m, 5).unwrap(), grp(&clean, &m, 7).unwrap());
        let one = p == q && q == r;
        if !one || offs != [offs[0], offs[0] + 4, offs[0] + 8] || k > 1 {
            continue;
        }
        let want: Vec<(Text, i128)> = (0..3).map(|n| (cs(&format!("a{}", k + n)), offs[n])).collect();
        if !want.iter().all(|w| loads.contains(w)) {
            continue;
        }
        let start = rfind_text(&clean[..span(&m, 3).0], &cs("M2C_FIELD"), span(&m, 3).0).unwrap();
        edits.push((start, m[1].unwrap() - 1, at(p, grp(&clean, &m, 4).unwrap())));
        let f = grp(&clean, &m, 1).unwrap();
        let proto = re_m(&format!(r"^[^\n;]*\b{}\s*\(([^()]*)\)\s*;[^\n]*\n", f.iter().collect::<String>()));
        if let Some(pm) = proto.search(&clean[..sp.0], 0) {
            let inner = grp(&clean, &pm, 1).unwrap();
            if !strip(inner).is_empty() && strip(inner) != cs("void").as_slice() {
                let mut params: Vec<Text> = inner.split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
                if params.len() >= k + 3 {
                    params.splice(k..k + 3, [cs("__repair_vec3")]);
                    let joined = params.join(&[',', ' '][..]);
                    edits.push((pm[2].unwrap(), pm[3].unwrap(), joined));
                }
            }
        }
    }
    if edits.is_empty() {
        return Ok(vec![]);
    }
    edits.sort();
    edits.reverse();
    let mut text = splice(source.to_vec(), &edits);
    let record = cs(RECORD);
    if find_text(source, &cs("__repair_vec3;"), 0).is_none() {
        let cut = sp.0.min(text.len());
        let mut t = text[..cut].to_vec();
        t.extend_from_slice(&record);
        t.extend_from_slice(&text[cut..]);
        text = t;
    }
    if let Some(first) = re(r"\b__repair_vec3\b").search(&text, 0) {
        let at_ = find_text(&text, &record, 0).map_or(-1i64, |p| p as i64);
        if (first[0].unwrap() as i64) < at_ {
            text = replace_all(&text, &record, &[]);
            let mut t = record.clone();
            t.extend_from_slice(&text);
            text = t;
        }
    }
    let _ = (slice, rfind_ch);
    Ok(vec![(cs(FAMILY), text)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_record_copy_repairs.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            match variants(&text(a[0]), &text(a[1]), &asm) {
                Ok(v) => Some(list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
                Err(()) => Some("ni".into()),
            }
        }
        _ => None,
    }
}
