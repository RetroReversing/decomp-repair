//! stack_buffers_one_matrix.py: equal stack buffers at consecutive offsets, which one callee fills in turn, declared as one
//! two-dimensional array.
use super::adjacent_halfword_fields::int_base0;
use super::csource::sub_with;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, span};
use super::wave7_i_util::*;
use super::cs;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "stack_buffers_one_matrix";

/// `SIZES` in the order `TYPE` lists them (`sorted(SIZES, key=len, reverse=True)`).
const SIZES: [(&str, i128); 11] = [
    ("M2C_UNK32", 4),
    ("M2C_UNK", 4),
    ("short", 2),
    ("char", 1),
    ("s16", 2),
    ("u16", 2),
    ("s32", 4),
    ("u32", 4),
    ("int", 4),
    ("s8", 1),
    ("u8", 1),
];

fn size_of(t: &[char]) -> i128 {
    let t = st(t);
    SIZES.iter().find(|(n, _)| *n == t).unwrap().1
}

/// `variants(source, name)`. Outer `None`: an array length Python's `int(x, 0)` rejects (a leading zero) or one too long.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(part) = view(source, name) else { return none };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end.min(clean.len())];
    let ty = SIZES.iter().map(|(n, _)| *n).collect::<Vec<_>>().join("|");
    // groups: 1 type, 2 off, 3 n
    let array = re(&format!(r"(?m)^[ \t]*({ty})[ \t]+sp([0-9A-Fa-f]+)\[(0x[0-9A-Fa-f]+|\d+)\][ \t]*;[ \t]*\n"));
    let scalar = re(r"(?m)^[ \t]*(s32|u32|int|M2C_UNK)[ \t]+sp([0-9A-Fa-f]+)[ \t]*;[ \t]*\n");
    // (off, total size, element size, span in body)
    let mut arrays: Vec<(i128, i128, i128, (usize, usize))> = vec![];
    for m in array.find_all(body) {
        let elem = size_of(group(body, &m, 1));
        let n = int_base0(group(body, &m, 3))?;
        arrays.push((py_int(group(body, &m, 2), 16)?, elem * n, elem, span(&m, 0)));
    }
    arrays.sort_by_key(|a| a.0);
    let mut run: Vec<(i128, i128, i128, (usize, usize))> = vec![];
    for at in 0..arrays.len() {
        let start = arrays[at];
        let mut chain = vec![start];
        for item in &arrays[at + 1..] {
            if item.1 != start.1 || item.0 != chain.last().unwrap().0 + item.1 {
                break;
            }
            chain.push(*item);
        }
        if chain.len() > run.len() {
            run = chain;
        }
    }
    if run.len() < 2 || run[0].1 % 4 != 0 {
        return none;
    }
    let (first, size) = (run[0].0, run[0].1);
    let words = size / 4;
    let matrix = format!("sp{first:X}_rows");
    let rows: Vec<(String, usize)> = run.iter().enumerate().map(|(i, a)| (format!("sp{:X}", a.0), i)).collect();
    let mut spans: Vec<(usize, usize)> = run.iter().map(|a| (part.opening + a.3 .0, part.opening + a.3 .1)).collect();
    let mut inside: Vec<(String, i128)> = vec![];
    for m in scalar.find_all(body) {
        let off = py_int(group(body, &m, 2), 16)?;
        let key = format!("sp{off:X}");
        if first <= off && off < first + size * run.len() as i128 && (off - first) % 4 == 0 {
            if let Some(e) = inside.iter_mut().find(|e| e.0 == key) {
                e.1 = off - first;
            } else {
                inside.push((key, off - first));
            }
            spans.push((part.opening + span(&m, 0).0, part.opening + span(&m, 0).1));
        }
    }
    let mut edits = vec![(spans[0].0, spans[0].1, cs(&format!("    s32 {matrix}[{}][{words}];\n", run.len())))];
    edits.extend(spans[1..].iter().map(|&(a, b)| (a, b, vec![])));
    // groups: 1 n, 2 idx
    let hit_re = re(r"(?<![\w.>])(sp[0-9A-Fa-f]+)\b(\s*\[)?");
    for hit in hit_re.find_all(body) {
        let start = part.opening + span(&hit, 0).0;
        if spans.iter().any(|&(a, b)| a <= start && start < b) {
            continue;
        }
        let n = st(group(body, &hit, 1));
        let has_idx = hit[4].is_some();
        let len = n.chars().count();
        if let Some(&(_, row)) = rows.iter().find(|r| r.0 == n) {
            if has_idx && run[row].2 != 4 {
                return none;
            }
            edits.push((start, start + len, cs(&format!("{matrix}[{row}]"))));
        } else if let Some(&(_, off)) = inside.iter().find(|r| r.0 == n) {
            if !has_idx {
                let word = off / 4;
                edits.push((start, start + len, cs(&format!("{matrix}[{}][{}]", word / words, word % words))));
            }
        }
    }
    let text = edit(source, &edits);
    let walk = re(&format!(
        r"\*\(\s*s32\s*\*\)\(\(s8 \*\){matrix}\[0\]\s*\+\s*({IDENT}|\d+)\s*\*\s*(0x[0-9A-Fa-f]+|\d+)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\)"
    ));
    let mut raised = false;
    let rowed = sub_with(&walk, &text, |t, h| {
        let whole = &t[h[0].unwrap()..h[1].unwrap()];
        let (i, n, k) = (group(t, h, 1), group(t, h, 2), group(t, h, 3));
        let Some(nv) = int_base0(n) else {
            raised = true;
            return whole.to_vec();
        };
        if nv != size {
            return whole.to_vec();
        }
        let Some(kv) = int_base0(k) else {
            raised = true;
            return whole.to_vec();
        };
        if kv % 4 == 0 && kv < size {
            cs(&format!("{matrix}[{}][{}]", st(i), kv / 4))
        } else {
            whole.to_vec()
        }
    });
    if raised {
        return None;
    }
    let mut out = vec![(FAMILY.to_string(), text.clone())];
    if rowed != text {
        out.push((FAMILY.to_string(), rowed));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_buffers_one_matrix.variants" => Some(answer(variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
