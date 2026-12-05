//! frame_gap_scaffold.py: an unused array that sizes the frame when the stack frame is the only thing the draft gets wrong.
//! `gap` and `from_rows` are complete except where Python's `int(x, 0)` raises (a decimal with a leading zero, or a number
//! beyond 128 bits): those return `None` (keep the Python).
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, Edit};
use super::wave3_m_util::{fullmatch, grp, int0};
use super::cs;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "frame_gap_scaffold";
const LARGEST: i128 = 0x400;
const POSITIONS: usize = 8;
const FRAME: &str = r"addiu \$sp, \$sp, -(0x[\da-fA-F]+|\d+)";

/// `gap(rows)`: bytes the target's frame is bigger by when every difference is a stack offset, else 0. `None`: `int(x, 0)` raises.
pub fn gap(rows: &[Row]) -> Option<i128> {
    if rows.is_empty() || rows.iter().any(|(m, _, _)| !(m == &cs(" ") || m == &cs("s"))) {
        return Some(0);
    }
    let pat = cs(FRAME);
    let mut frames = vec![];
    for (_, t, c) in rows {
        if let (Some(w), Some(h)) = (fullmatch(&[&pat], 0, t), fullmatch(&[&pat], 0, c)) {
            frames.push((grp(t, &w, 1).unwrap().to_vec(), grp(c, &h, 1).unwrap().to_vec()));
        }
    }
    if frames.len() != 1 {
        return Some(0);
    }
    let w = int0(&frames[0].0).ok()??;
    let h = int0(&frames[0].1).ok()??;
    let delta = w as i128 - h as i128;
    Some(if (8..=LARGEST).contains(&delta) && delta % 8 == 0 { delta } else { 0 })
}

/// Python `round(x)` (half to even) for a non-negative float.
fn py_round(x: f64) -> usize {
    let f = x.floor();
    let d = x - f;
    let r = if d > 0.5 || (d == 0.5 && (f as u64) % 2 == 1) { f + 1.0 } else { f };
    r as usize
}

/// `from_rows(source, name, rows)`.
pub fn from_rows(source: &[char], name: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let size = gap(rows)?;
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if size == 0 || re(r"\bframe_pad\b").search(&part.clean[part.opening..part.end.min(part.clean.len())], 0).is_some() {
        return Some(vec![]);
    }
    let ends = declaration_ends(&part);
    let indent: Text = match re(r"\n([ \t]*)\S").search(&source[part.opening.min(source.len())..], 0) {
        Some(m) => {
            let s = &source[part.opening..];
            grp(s, &m, 1).unwrap().to_vec()
        }
        None => cs("    "),
    };
    let mut places = vec![part.opening + 1];
    places.extend(ends);
    if places.len() > POSITIONS {
        let step = (places.len() - 1) as f64 / (POSITIONS - 1) as f64;
        places = (0..POSITIONS).map(|i| places[py_round(i as f64 * step)]).collect();
    }
    let mut uniq: Vec<usize> = vec![];
    for p in places {
        if !uniq.contains(&p) {
            uniq.push(p);
        }
    }
    let mut found = vec![];
    for (kind, decl) in [("char", format!("char frame_pad[{size}];")), ("word", format!("s32 frame_pad[{}];", size / 4))] {
        for (index, &place) in uniq.iter().enumerate() {
            if kind == "word" && index != 0 && index != uniq.len() - 1 {
                continue;
            }
            let mut text = vec!['\n'];
            text.extend_from_slice(&indent);
            text.extend(decl.chars());
            let e: Vec<Edit> = vec![(place, place, text)];
            found.push((cs(FAMILY), edit(source, &e)));
        }
    }
    Some(found)
}

fn rows_arg(a: &str) -> Vec<Row> {
    use super::fmt::*;
    items(a)
        .iter()
        .map(|r| {
            let p = items(r);
            (text(p[0]), text(p[1]), text(p[2]))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_gap_scaffold.gap" => gap(&rows_arg(a[0])).map(i),
        "frame_gap_scaffold.from_rows" => {
            from_rows(&text(a[0]), &text(a[1]), &rows_arg(a[2])).map(|v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
