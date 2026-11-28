//! global_record_copy_repairs.py: consecutive globals assigned from consecutive fields of one record, as the struct copy.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, py_int, re_m, re, span};
use super::cs;
use crate::pyre::Regex;

const FAMILY: &str = "global_record_copy";
const IDENT: &str = r"[A-Za-z_]\w*";

fn read_pattern() -> String {
    format!(
        r"(?:\(\s*(?:s32|u32|f32)\s*\)\s*)?(?:M2C_FIELD\(\s*(?P<b1>{IDENT})\s*,\s*(?:s32|u32|f32)\s*\*\s*,\s*(?P<o1>0x[0-9A-Fa-f]+|\d+)\s*\)|\(\(\s*{IDENT}\s*\*\s*\)\s*(?P<b2>{IDENT})\s*\)\s*->\s*field_(?P<o2>[0-9A-Fa-f]+)|\*\s*\(\s*(?:s32|u32|f32)\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(\s*(?P<b3>{IDENT})\s*\)\s*\+\s*(?P<o3>0x[0-9A-Fa-f]+|\d+)\s*\))"
    )
}

/// `int(text, 0)` for the digit strings the pattern matches. `None`: Python raises (`010`) or the text is not ASCII/too big.
pub fn int0(t: &[char]) -> Option<i128> {
    if !t.iter().all(|c| c.is_ascii()) {
        return None;
    }
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(t, 10)
}

struct Line {
    start: usize,
    end: usize,
    ind: (usize, usize),
    addr: (usize, usize),
    base: Vec<char>,
    /// `None`: Python's `int` raises when this line's offset is read.
    off: Option<i128>,
}

/// `variants(source, name, asm)`. `None`: a record offset Python's `int` rejects or one that does not fit (keep the Python).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let opening = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| sp.0 + p);
    let end = match opening {
        Some(o) => close(&clean, o, '{', '}'),
        None => None,
    };
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    if end == 0 {
        return Some(vec![]);
    }
    let line_re: Regex = re_m(&format!(r"^(?P<ind>[ \t]*)D_(?P<addr>[0-9A-Fa-f]{{8}})\s*=\s*{}\s*;[ \t]*\n", read_pattern()));
    let n = &line_re.names;
    let (gi, ga) = (n["ind"], n["addr"]);
    let mut lines: Vec<Line> = vec![];
    for m in finditer(&line_re, &clean, opening, end) {
        let mut base = vec![];
        let mut off = None::<Option<i128>>;
        for (b, o, hexed) in [("b1", "o1", false), ("b2", "o2", true), ("b3", "o3", false)] {
            if m[2 * n[b]].is_some() {
                base = group(&clean, &m, n[b]).to_vec();
                let t = group(&clean, &m, n[o]);
                off = Some(if hexed { py_int(t, 16) } else { int0(t) });
                break;
            }
        }
        lines.push(Line { start: m[0].unwrap(), end: m[1].unwrap(), ind: span(&m, gi), addr: span(&m, ga), base, off: off.unwrap() });
    }
    let ind = |l: &Line| clean[l.ind.0..l.ind.1].to_vec();
    let addr = |l: &Line| clean[l.addr.0..l.addr.1].to_vec();
    let mut result = vec![];
    let mut i = 0;
    while i < lines.len() {
        let mut run = vec![&lines[i]];
        while i + run.len() < lines.len()
            && lines[i + run.len()].start == run.last().unwrap().end
            && ind(&lines[i + run.len()]) == ind(run[0])
        {
            run.push(&lines[i + run.len()]);
        }
        i += run.len();
        let (base, first) = (&run[0].base, run[0].off?);
        let a0 = py_int(&addr(run[0]), 16)?;
        let mut good = vec![run[0]];
        for (k, m) in run.iter().enumerate().skip(1) {
            let k = k as i128;
            if &m.base != base || m.off? != first + 4 * k || py_int(&addr(m), 16)? != a0 + 4 * k {
                break;
            }
            good.push(m);
        }
        if !(2..=8).contains(&good.len()) {
            continue;
        }
        let symbol: String = format!("D_{}", addr(run[0]).iter().collect::<String>());
        let asm_re = re(&format!(r"\baddiu\s+(\$\w+)\s*,\s*\1\s*,\s*%lo\(\s*{symbol}\s*\)"));
        if asm_re.search(asm, 0).is_none() {
            continue;
        }
        let typedef = format!("__repair_record_copy_{}", good.len());
        let (start, stop) = (good[0].start, good.last().unwrap().end);
        let b: String = base.iter().collect();
        let tail = if first == 0 {
            format!("*({typedef} *) {b};\n")
        } else {
            format!("*({typedef} *) ((char *) {b} + {first:#x});\n")
        };
        let copy: String = format!("{}*({typedef} *) &{symbol} = {tail}", ind(good[0]).iter().collect::<String>());
        let mut text: Vec<char> = source[..start].to_vec();
        text.extend(copy.chars());
        text.extend_from_slice(&source[stop..]);
        let decl: Vec<char> = format!("typedef struct {{ s32 w[{}]; }} {typedef};\n", good.len()).chars().collect();
        if !text.windows(decl.len()).any(|w| w == &decl[..]) {
            let mut t2 = text[..sp.0].to_vec();
            t2.extend_from_slice(&decl);
            t2.extend_from_slice(&text[sp.0..]);
            text = t2;
        }
        result.push((cs(FAMILY), text));
    }
    result.truncate(3);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_record_copy_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
