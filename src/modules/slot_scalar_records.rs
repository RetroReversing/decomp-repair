//! slot_scalar_records.py: m2c's one-word locals that name the start of a copied record, retyped as the records the game
//! copied into. Complete. `None` (keep the Python) where Python raises (`int(x, 0)` on a leading-zero decimal), a number
//! needs more than 64 bits, or the block-move twin hands its text back.
use super::block_move_struct_assign;
use super::csource::{blank, find, sub_with};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, int0, span, sub};
use super::cs;

type Text = Vec<char>;
type Ni = ();

const FAMILY: &str = "slot_scalar_records";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const COPY: &str = r"^([ \t]*)\*\((__repair_block([0-9A-F]+)w?) \*\)\(&((sp)([0-9A-F]+))\) = (?=\*\(\2 \*\))";

fn st(t: &[char]) -> String { t.iter().collect() }

fn num(t: &[char]) -> Result<u64, Ni> {
    let v = int0(t)?.ok_or(())?;
    u64::try_from(v).map_err(|_| ())
}

/// `_byte_read(body, records)`: `None` when a read sits outside every byte record.
fn byte_read(body: &[char], records: &[(Text, (u64, u64, bool))]) -> Result<Option<Text>, Ni> {
    let pattern = re(&format!(r"M2C_FIELD\(\s*\(?\s*sp\s*\+\s*(\w+)\s*\)?\s*,\s*([su]8)\s*\*\s*,\s*({NUM})\s*\)"));
    let mut bad = false;
    let mut err = false;
    let out = sub_with(&pattern, body, |t, m| {
        let m = m.to_vec();
        let at = match num(grp(t, &m, 3).unwrap()) { Ok(v) => v, Err(_) => { err = true; return vec![]; } };
        for (slot, (start, size, words)) in records {
            if !*words && *start <= at && at < start + size {
                let index = st(grp(t, &m, 1).unwrap());
                let index = if at == *start { index } else { format!("{index} + {}", at - start) };
                let element = format!("{}.data[{index}]", st(slot));
                return cs(&if grp(t, &m, 2).unwrap() == ['u', '8'] { element } else { format!("(s8){element}") });
            }
        }
        bad = true;
        t[m[0].unwrap()..m[1].unwrap()].to_vec()
    });
    if err { return Err(()); }
    Ok(if bad { None } else { Some(out) })
}

fn variants_inner(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let array = re_m(&format!(r"^[ \t]*(?:u8|s8|char|unsigned char)\s+sp\s*\[\s*{NUM}\s*\]\s*;[ \t]*\n"));
    if array.search(source, 0).is_none() || find(source, name).is_none() { return Ok(vec![]); }
    let mut text = source.to_vec();
    for _ in 0..8 {
        let children = block_move_struct_assign::variants(&text, name)?;
        if children.is_empty() { break; }
        text = children[0].1.clone();
    }
    let Some(sp) = find(&text, name) else { return Ok(vec![]) };
    let mut body = slice(&text, sp.0, sp.1).to_vec();
    let copy_re = re_m(COPY);
    let mut records: Vec<(Text, (u64, u64, bool))> = vec![];
    let mut declarations: Vec<(Text, Text)> = vec![];
    for c in copy_re.find_all(&body) {
        let slot = grp(&body, &c, 4).unwrap().to_vec();
        let declared = re_m(&format!(r"^([ \t]*)(?:s32|u32|int|M2C_UNK|s8|u8)\s+{}\s*;[ \t]*\n", st(&slot))).find_all(&body).len();
        if records.iter().any(|(k, _)| *k == slot) || declared != 1 { return Ok(vec![]); }
        let at = u64::from_str_radix(&st(grp(&body, &c, 6).unwrap()), 16).map_err(|_| ())?;
        let size = u64::from_str_radix(&st(grp(&body, &c, 3).unwrap()), 16).map_err(|_| ())?;
        let record = grp(&body, &c, 2).unwrap().to_vec();
        records.push((slot.clone(), (at, size, record.last() == Some(&'w'))));
        declarations.push((slot, record));
    }
    let mut ordered: Vec<Text> = records.iter().map(|(s, _)| s.clone()).collect();
    let info = |s: &Text| records.iter().find(|(k, _)| k == s).unwrap().1;
    ordered.sort_by_key(|s| info(s).0);
    let decl_of = |s: &Text| declarations.iter().find(|(k, _)| k == s).unwrap().1.clone();
    if ordered.is_empty() || ordered.windows(2).any(|w| info(&w[0]).0.checked_add(info(&w[0]).1).map_or(true, |e| e > info(&w[1]).0)) { return Ok(vec![]); }

    body = sub_with(&copy_re, &body, |t, m| cs(&format!("{}{} = ", st(grp(t, &m.to_vec(), 1).unwrap()), st(grp(t, &m.to_vec(), 4).unwrap()))));
    let marker = cs("\0records\0\n");
    for (number, slot) in ordered.iter().enumerate() {
        let r = re_m(&format!(r"^[ \t]*(?:s32|u32|int|M2C_UNK|s8|u8)\s+{}\s*;[ \t]*\n", st(slot)));
        body = sub(&r, if number == 0 { &marker } else { &[] }, &body, 0);
    }
    let Some(arr) = array.search(&body, 0) else { return Ok(vec![]) };
    let (a0, a1) = (arr[0].unwrap(), arr[1].unwrap());
    let indent: Text = body[a0..a1].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
    body = [slice(&body, 0, a0), slice_from(&body, a1)].concat();
    let decls: String = ordered.iter().map(|s| format!("{}{} {};\n", st(&indent), st(&decl_of(s)), st(s))).collect();
    while let Some(at) = body.windows(marker.len()).position(|w| w == marker.as_slice()) {
        body = [slice(&body, 0, at), &cs(&decls), slice_from(&body, at + marker.len())].concat();
    }
    let Some(b) = byte_read(&body, &records)? else { return Ok(vec![]) };
    body = b;
    for slot in &ordered {
        let s = st(slot);
        let d = st(&decl_of(slot));
        let assigned = re_m(&format!(r"^[ \t]*{d} {s};\n|^[ \t]*{s} = \*\({d} \*\)[^\n]*\n"));
        let (mut kept, mut last, mut pieces): (Vec<Text>, usize, Vec<Text>) = (vec![], 0, vec![]);
        for line in finditer(&assigned, &body, 0, body.len()) {
            let (a, e) = span(&line, 0);
            pieces.push(body[last..a].to_vec());
            kept.push(body[a..e].to_vec());
            last = e;
        }
        pieces.push(body[last..].to_vec());
        let r1 = re(&format!(r"\(\s*&\s*{s}\s*\)\s*\["));
        let r2 = re(&format!(r"(?&)\s*{s}\b(?!\s*[.\[])"));
        let r3 = re(&format!(r"\b{s}\b(?!\s*\.data)"));
        let mut out = vec![];
        for (i, piece) in pieces.iter().enumerate() {
            let p = sub(&r1, &cs(&format!("{s}.data[")), piece, 0);
            let p = sub(&r2, &cs(&format!("{s}.data")), &p, 0);
            let p = sub(&r3, &cs(&format!("{s}.data[0]")), &p, 0);
            out.extend(p);
            if i < kept.len() { out.extend(kept[i].clone()); }
        }
        body = out;
    }
    if re(r"\bsp\b").search(&blank(&body), 0).is_some() { return Ok(vec![]); }
    let result: Text = [slice(&text, 0, sp.0), &body, slice_from(&text, sp.1)].concat();
    Ok(if result.as_slice() != source { vec![(FAMILY.to_string(), result)] } else { vec![] })
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> { variants_inner(source, name).ok() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "slot_scalar_records.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
