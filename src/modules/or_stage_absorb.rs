//! or_stage_absorb.py: a staged `|` local that takes one more operand of the final chain, the rest ored in last.
//! Complete for every `str` argument; `dispatch` answers `ni` for anything else.
//!
//! The stage may also hold a single field: `hi = (r << 8) & M; px = hi | g | b;` is written `hi = ((r << 8) & M) | g;
//! px = b | hi;`. A 50-instruction N64 function painting a 5551 pixel (SN GCC 2.7.2 `-O2 -mips3`, one function, the exact
//! judge) sat at 30 with only the pixel and the loop counter in each other's registers; the target's last `or` names the
//! new field first. Moving that field to the front of the unsplit chain is worse (440), so both edits are one child (0).
//! That form needs a stage local of full width: a `u16` one would cut the absorbed field, which the original kept.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::or_chain_order_repairs::{flatten, split, unsafe_re};
use super::pattern_repairs::{finditer, group, re, slice, Edit};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "or_stage_absorb";
const LIMIT: usize = 16;
/// Declared types too narrow to take another field without cutting it.
const NARROW: &str = "u8|s8|u16|s16|char|short|uchar|ushort|byte|bool|int8_t|uint8_t|int16_t|uint16_t";

fn paren(operand: &[char]) -> String {
    let s: String = operand.iter().collect();
    let plain = super::wave3_m_util::fullmatch(&[&cs(&format!(r"{IDENT}|[0-9a-fA-FxX]+[uUlL]*"))], 0, operand).is_some();
    if plain { s } else { format!("({s})") }
}

/// Can a stage holding the one operand `x` take another field: `x` is computed, not a copy or a constant, and the local
/// `t` is declared as wide as a word?
fn single_stage(x: &[char], t: &str, body: &[char]) -> bool {
    let plain = format!(r"[\s()]*(?:{IDENT}|[0-9a-fA-FxX]+[uUlL]*)[\s()]*");
    super::wave3_m_util::fullmatch(&[&cs(&plain)], 0, x).is_none()
        && re(&format!(r"\b(?:{NARROW})\s+{t}\s*;")).search(body, 0).is_none()
}

fn operands(pieces: &[Text]) -> Vec<Text> {
    pieces.iter().flat_map(|p| flatten(p)).map(|o| strip(&o).to_vec()).collect()
}

fn join_bar(items: &[Text]) -> String {
    items.iter().map(|o| paren(o)).collect::<Vec<_>>().join(" | ")
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|goto|volatile)\b").search(part.body(), 0).is_some() { return vec![]; }
    let clean = &part.clean;
    let pair = re(&format!(
        r"(?P<head>(?<![\w.>\]])(?P<t>{IDENT})\s*=\s*(?P<x>[^;{{}}=]+?);)(?=(?P<gap>\s*)(?P<tail>(?P<d>{IDENT}(?:(?:->|\.){IDENT})*)\s*=\s*(?P<y>[^;{{}}=]+?);))"
    ));
    let unsafe_ = unsafe_re();
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&pair, clean, part.opening + 1, part.end - 1) {
        let g = |k: usize| -> Text { group(clean, &hit, k).to_vec() };
        let (head_s, head_e) = (hit[2].unwrap(), hit[3].unwrap());
        let t = g(2);
        let (x, y, d) = (g(3), g(7), g(6));
        let tail_s = hit[10].unwrap();
        let tail_e = hit[11].unwrap();
        if unsafe_.search(&x, 0).is_some() || unsafe_.search(&y, 0).is_some() { continue; }
        let (Some(xs), Some(ys)) = (split(&x), split(&y)) else { continue };
        if ys.len() < 2 { continue; }
        let ops = operands(&ys);
        let ts: String = escape(&t).iter().collect();
        if ops.iter().filter(|o| **o == t).count() != 1 || ops.len() < 3 { continue; }
        if re(&format!(r"\b{}\b", t.iter().collect::<String>())).search(&d, 0).is_some() { continue; }
        let body = slice(clean, part.opening, part.end);
        let declared = re(&format!(r"\b{IDENT}\s+{ts}\s*;")).find_all(body).len();
        if re(&format!(r"\b{ts}\b")).find_all(body).len() as isize - declared as isize != 2 { continue; }
        let stage = operands(&xs);
        if stage.len() < 2 && !single_stage(&x, &ts, body) { continue; }
        let rest: Vec<Text> = ops.iter().filter(|o| **o != t).cloned().collect();
        for z in &rest {
            if rest.iter().filter(|o| *o == z).count() != 1 { continue; }
            let others: Vec<Text> = rest.iter().filter(|o| *o != z).cloned().collect();
            let mut stages: Vec<Vec<Text>> = vec![];
            let mut a = stage.clone(); a.push(z.clone()); stages.push(a);
            let mut b = vec![z.clone()]; b.extend(stage.iter().cloned()); stages.push(b);
            let mut finals: Vec<Vec<Text>> = vec![];
            let mut c = vec![t.clone()]; c.extend(others.iter().cloned()); finals.push(c);
            let mut e = others.clone(); e.push(t.clone()); finals.push(e);
            for new_stage in &stages {
                for fin in &finals {
                    let head = format!("{} = {};", t.iter().collect::<String>(), join_bar(new_stage));
                    let tail = format!("{} = {};", d.iter().collect::<String>(), join_bar(fin));
                    let edits: Vec<Edit> = vec![(head_s, head_e, cs(&head)), (tail_s, tail_e, cs(&tail))];
                    let text = edit(source, &edits);
                    if text != source && !out.iter().any(|(_, o)| *o == text) { out.push((FAMILY.to_string(), text)); }
                    if out.len() >= LIMIT { return out; }
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "or_stage_absorb.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a.len() > 3 { return Some("ni".into()); }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            if let Some(h) = a.get(2) { if str_arg(h, ffi).is_none() { return Some("ni".into()); } }
            Some(list(&variants(&source, &fname), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(stage_type: &str, stage: &str) -> Vec<String> {
        let source = format!(
            "void paint(s32 r, s32 g, u32 b) {{
    u16 px;
    {stage_type} hi;

    hi = {stage};
    px = hi | ((g << 3) & 0x7C0) | ((b >> 2) & 0x3E);
    put(px);
}}
"
        );
        variants(&cs(&source), &cs("paint")).into_iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn a_single_field_stage_takes_the_next_field_and_ends_the_chain() {
        let out = run("u32", "(r << 8) & 0xF800U");
        let head = "hi = ((r << 8) & 0xF800U) | ((g << 3) & 0x7C0);";
        let tail = "px = ((b >> 2) & 0x3E) | hi;";
        assert!(out.iter().any(|c| c.contains(head) && c.contains(tail)), "{out:#?}");
        assert_eq!(out.len(), 8, "two fields to absorb, each on either side of both `|`s");
    }

    #[test]
    fn a_narrow_stage_a_copy_and_a_constant_are_left_alone() {
        assert!(run("u16", "(r << 8) & 0xF800U").is_empty());
        assert!(run("u32", "r").is_empty());
        assert!(run("u32", "(0xF800U)").is_empty());
    }

    #[test]
    fn a_two_field_stage_still_absorbs() {
        let out = run("u32", "(r << 8) | (r << 16)");
        assert!(out.iter().any(|c| c.contains("hi = (r << 8) | (r << 16) | ((g << 3) & 0x7C0);")), "{out:#?}");
    }
}
