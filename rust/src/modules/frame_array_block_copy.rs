//! frame_array_block_copy.py: consecutive elements of a frame array stored one by one through a pointer, as the struct copy the game made.
//! Python `int(text, 0)` raising (a decimal with a leading zero, `010`) or a number past u64 answers `None` (keep the Python).
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn finditer(re: &Regex, t: &[char], pos: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

const I: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

/// Python `int(text, 0)` for what NUM matches; `None` when Python raises or the value does not fit.
fn int0(t: &[char]) -> Option<u64> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return None;
    }
    if !s.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn size(kind: &[char]) -> Option<u64> {
    let k: String = kind.iter().collect();
    matches!(k.as_str(), "f32" | "s32" | "u32" | "float" | "int").then_some(4)
}

struct Item {
    m: Vec<Option<usize>>,
    ptr: Text,
    off: u64,
    kind: Text,
    el: Option<(Text, u64)>,
}

/// `_element`: `(array, index)` of a value: `a[2]`, or a name `#define`d as one.
fn element(source: &[char], value: &[char]) -> Option<Option<(Text, u64)>> {
    let full = rx(&[&cs("("), &cs(I), &cs(r")\s*\[\s*(\d+)\s*\]\Z")], 0);
    if let Some(m) = full.match_at(value, 0) {
        return Some(Some((grp(value, &m, 1).unwrap().to_vec(), grp(value, &m, 2).unwrap().iter().collect::<String>().parse().ok()?)));
    }
    let d = rx(&[&cs(r"^#define\s+"), &escape(value), &cs(r"\s+("), &cs(I), &cs(r")\s*\[\s*(\d+)\s*\]\s*$")], MULTILINE);
    match d.search(source, 0) {
        Some(m) => Some(Some((grp(source, &m, 1).unwrap().to_vec(), grp(source, &m, 2).unwrap().iter().collect::<String>().parse().ok()?))),
        None => Some(None),
    }
}

fn store_re() -> Regex {
    rx(
        &[
            &cs(r"^([ \t]*)(?:\(\s*\(\s*Field_(\w+)\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*("),
            &cs(I),
            &cs(r")\s*\)\s*\+\s*("),
            &cs(NUM),
            &cs(r")\s*\)\s*\)\s*->\s*v|M2C_FIELD\(\s*("),
            &cs(I),
            &cs(r")\s*,\s*(\w+)\s*\*\s*,\s*("),
            &cs(NUM),
            &cs(r")\s*\))\s*=\s*(?:\(\s*\w+\s*\)\s*)?("),
            &cs(I),
            &cs(r"(?:\s*\[\s*\d+\s*\])?)\s*;[ \t]*\n"),
        ],
        MULTILINE,
    )
}
// groups: 1 indent, 2 t1, 3 p1, 4 o1, 5 p2, 6 t2, 7 o2, 8 x

fn runs(source: &[char], start: usize, end: usize) -> Option<Vec<Vec<Item>>> {
    let mut stores = vec![];
    for m in finditer(&store_re(), source, start, end) {
        let kind = grp(source, &m, 2).or_else(|| grp(source, &m, 6)).unwrap().to_vec();
        if size(&kind).is_none() {
            continue;
        }
        let ptr = grp(source, &m, 3).or_else(|| grp(source, &m, 5)).unwrap().to_vec();
        let off = int0(grp(source, &m, 4).or_else(|| grp(source, &m, 7)).unwrap())?;
        let el = element(source, grp(source, &m, 8).unwrap())?;
        stores.push(Item { m, ptr, off, kind, el });
    }
    let mut runs = vec![];
    let mut run: Vec<Item> = vec![];
    for item in stores {
        let cont = match (run.last(), &item.el) {
            (Some(prev), Some(el)) => match &prev.el {
                Some(pel) => {
                    prev.m[1] == item.m[0]
                        && item.ptr == prev.ptr
                        && item.kind == prev.kind
                        && item.off == prev.off + size(&prev.kind).unwrap()
                        && el.0 == pel.0
                        && el.1 == pel.1 + 1
                }
                None => false,
            },
            _ => false,
        };
        if cont {
            run.push(item);
            continue;
        }
        if run.len() >= 2 {
            runs.push(std::mem::take(&mut run));
        }
        run = if item.el.is_some() { vec![item] } else { vec![] };
    }
    if run.len() >= 2 {
        runs.push(run);
    }
    Some(runs)
}

/// `variants(source, name)`: `[(family, source)]`; `None` where Python's `int(.., 0)` would raise.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[s0..s1.min(clean.len())].iter().position(|&c| c == '{').map(|i| s0 + i) else { return Some(vec![]) };
    let mut out = vec![];
    for run in runs(source, opening, s1)?.into_iter().take(6) {
        let first = &run[0];
        let n = run.len();
        let kind: String = first.kind.iter().collect();
        let block = format!("Block{n}_{kind}");
        let (ptr, off) = (&first.ptr, first.off);
        let (array, index) = first.el.clone().unwrap();
        let ptr_s: String = ptr.iter().collect();
        let dest = if off == 0 { format!("({block} *) {ptr_s}") } else { format!("({block} *) (((char *) {ptr_s}) + 0x{off:X})") };
        let array_s: String = array.iter().collect();
        let line = format!("*({dest}) = *(({block} *) (&{array_s}[{index}]));\n");
        let mut text: Text = source[..first.m[0].unwrap()].to_vec();
        text.extend(grp(source, &first.m, 1).unwrap());
        text.extend(line.chars());
        text.extend_from_slice(&source[run.last().unwrap().m[1].unwrap()..]);
        let used = rx(&[&cs(r"\b"), &cs(&block), &cs(r"\b")], 0);
        if used.search(source, 0).is_none() {
            let td = cs(&format!("typedef struct {{ {kind} v[{n}]; }} {block};\n"));
            let mut t2 = text[..s0.min(text.len())].to_vec();
            t2.extend(td);
            t2.extend_from_slice(&text[s0.min(text.len())..]);
            text = t2;
        }
        out.push((cs("frame_array_block_copy"), text));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_array_block_copy.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
