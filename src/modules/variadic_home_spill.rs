//! variadic_home_spill.py: a function the game wrote with a `...` tail, spelled with fixed parameters instead.
//! Complete for every argument; where the Python raises (`int('08', 0)` in a spill offset) the answer is `ni`.
use super::csource::{blank, splitlines};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{finditer, re, re_m, slice, find_text};
use super::wave3_m_util::{int0, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "variadic_home_spill";
const NOT_A_DECLARATION: [&str; 6] = ["return", "else", "do", "goto", "case", "sizeof"];
const WIDE: &str = r"\b(?:long\s+long|s64|u64|f64|f32|float|double)\b";

fn txt(t: &[char]) -> String { t.iter().collect() }
fn py_split_ws(t: &[char]) -> Vec<Text> {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
}

/// `spilled_from(asm)`: the first argument register of the `sw $aK, 4K($sp)` .. `$a3` run that opens the function.
/// `Err`: the Python raises.
fn spilled_from(asm: &[char]) -> Result<Option<usize>, ()> {
    let mut regs: Vec<usize> = vec![];
    let comment = re(r"/\*.*?\*/");
    let spill = re(r"^sw\s+\$a([0-3])\s*,\s*(0x[0-9a-fA-F]+|\d+)?\(\$sp\)\s*$");
    for raw in splitlines(asm) {
        let cleaned = sub(&comment, &[], raw, 0);
        let line = strip(&cleaned);
        let starts = |p: &str| line.starts_with(&cs(p));
        if line.is_empty() || starts("glabel") || starts(".") || starts("endlabel") || starts("nonmatching") { continue; }
        let Some(hit) = spill.match_at(line, 0) else { break };
        let reg = line[hit[2].unwrap()] as usize - '0' as usize;
        let offset = match (hit[4], hit[5]) {
            (Some(a), Some(b)) => int0(&line[a..b])?,
            _ => Some(0),
        };
        if offset != Some(4 * reg as u128) { break; }
        regs.push(reg);
    }
    if regs.is_empty() || regs != (regs[0]..4).collect::<Vec<_>>() { return Ok(None); }
    Ok(Some(regs[0]))
}

/// The frame's size when the whole target is the spills, a frame opened and closed again, and the return: a body
/// compiled out, whose only trace is its local buffer.
fn frame_only(asm: &[char]) -> Option<u128> {
    let comment = re(r"/\*.*?\*/");
    let mut frame = None;
    let mut closed = false;
    for raw in splitlines(asm) {
        let cleaned = sub(&comment, &[], raw, 0);
        let line = txt(strip(&cleaned));
        let words: Vec<&str> = line.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
        let number = |w: &str| w.strip_prefix("0x").map_or_else(|| w.parse().ok(), |h| u128::from_str_radix(h, 16).ok());
        match words.as_slice() {
            [] | ["glabel" | "endlabel" | "nonmatching", ..] | ["nop"] | ["jr", "$ra"] => {}
            ["sw", "$a0" | "$a1" | "$a2" | "$a3", _] if frame.is_none() => {}
            ["addiu", "$sp", "$sp", n] => match (n.strip_prefix('-'), frame) {
                (Some(n), None) => frame = number(n),
                (None, Some(f)) if number(n) == Some(f) => closed = true,
                _ => return None,
            },
            [first, ..] if first.starts_with('.') || first.ends_with(':') => {}
            _ => return None,
        }
    }
    frame.filter(|_| closed)
}

/// `_named(param, index)`.
fn named_param(param: &[char], index: usize) -> Text {
    let t = sub(&re(r"\bvolatile\b"), &[], param, 0);
    let t = strip(&t).to_vec();
    let t = sub(&re(r"\s+"), &cs(" "), &t, 0);
    let wide = re(WIDE);
    let t = if wide.search(&t, 0).is_some() && !t.contains(&'*') { sub(&wide, &cs("s32"), &t, 1) } else { t };
    if t.is_empty() { cs(&format!("s32 arg{index}")) } else { t }
}

/// `_list(params, count)`.
fn list_params(params: &[Text], count: usize) -> Vec<Text> {
    (0..count).map(|i| {
        if i < params.len() && !strip(&params[i]).is_empty() { named_param(&params[i], i) } else { cs(&format!("s32 arg{i}")) }
    }).collect()
}

fn split_params(text: &[char]) -> Vec<Text> {
    let t = strip(text);
    if t.is_empty() || t == cs("void").as_slice() { return vec![]; }
    split_top_level(t).iter().map(|p| strip(p).to_vec()).collect()
}

/// `_params(clean, opening)`: (index of the definition's `(`, index of its `)`, parameters).
fn params_of(clean: &[char], opening: usize) -> Option<(usize, usize, Vec<Text>)> {
    let right = clean[..opening.min(clean.len())].iter().rposition(|&c| c == ')')?;
    let (mut depth, mut left) = (0i64, right as isize);
    while left >= 0 {
        depth += (clean[left as usize] == ')') as i64 - (clean[left as usize] == '(') as i64;
        if depth == 0 { break; }
        left -= 1;
    }
    if left < 0 { return None; }
    let left = left as usize;
    Some((left, right, split_params(slice(clean, left + 1, right))))
}

fn join_params(pieces: &[Text]) -> Text {
    let mut out = vec![];
    for (i, p) in pieces.iter().enumerate() {
        if i > 0 { out.extend(cs(", ")); }
        out.extend_from_slice(p);
    }
    if !pieces.is_empty() { out.extend(cs(", ")); }
    out.extend(cs("..."));
    out
}

/// `_rewrite(source, clean, part, name, count)`.
fn rewrite(source: &[char], clean: &[char], part: &View, name: &[char], count: usize) -> Option<Text> {
    let (left, right, params) = params_of(clean, part.opening)?;
    let dots = cs("...");
    let had = params.len();
    let params: Vec<Text> = params.into_iter().filter(|p| find_text(p, &dots, 0).is_none()).collect();
    // A tail that already names the target's count is done.
    if params.len() < had && params.len() == count { return None; }
    let body = slice(&part.clean, part.opening, part.end);
    for p in params.iter().skip(count) {
        if let Some(hit) = re(&format!(r"{IDENT}\s*$")).search(p, 0) {
            let word = txt(&escape(&p[hit[0].unwrap()..hit[1].unwrap()]));
            if re(&format!(r"(?<![\w.]){word}\b")).search(body, 0).is_some() { return None; }
        }
    }
    let named = list_params(&params, count);
    let mut edits = vec![(left + 1, right, join_params(&named))];
    let proto = re_m(&format!(r"^([ \t]*(?:extern\s+|static\s+)*([A-Za-z_][\w \t\*]*?)\b{}\s*)\(([^(){{}};]*)\)\s*;", txt(&escape(name))));
    for hit in finditer(&proto, clean, 0, clean.len()) {
        let ty = &clean[hit[4].unwrap()..hit[5].unwrap()];
        let words = py_split_ws(ty);
        if words.iter().any(|w| NOT_A_DECLARATION.iter().any(|n| w.as_slice() == cs(n).as_slice())) || strip(ty).is_empty() { continue; }
        let (ls, le) = (hit[6].unwrap(), hit[7].unwrap());
        let old = split_params(&clean[ls..le]);
        let had = old.len();
        let old: Vec<Text> = old.into_iter().filter(|p| find_text(p, &dots, 0).is_none()).collect();
        if old.len() < had && old.len() == count { continue; }
        let pieces = if !old.is_empty() { list_params(&old, count) } else { named.clone() };
        edits.push((ls, le, join_params(&pieces)));
    }
    Some(edit(source, &edits))
}

/// Whether `params` end in `...` and the ones before it, a wide value among them, fill the `first` registers.
fn named_words_match(params: &[Text], first: usize) -> bool {
    let dots = cs("...");
    let named: Vec<&Text> = params.iter().filter(|p| find_text(p, &dots, 0).is_none()).collect();
    let wide = re(WIDE);
    let words: usize = named.iter().map(|p| if wide.search(p, 0).is_some() && !p.contains(&'*') { 2 } else { 1 }).sum();
    named.len() < params.len() && words > named.len() && words == first
}

/// `variants(source, name, asm)`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let first = spilled_from(asm).ok()?;
    let part = view(source, name);
    let (Some(first), Some(part)) = (first, part) else { return Some(vec![]) };
    let clean = blank(source);
    // `(f64 fmt, ...)` already names two words: a tail after as many words as stay in registers is the target's own.
    if params_of(&clean, part.opening).is_some_and(|(_, _, params)| named_words_match(&params, first)) {
        return Some(vec![]);
    }
    let mut counts = vec![first + 1];
    if first >= 1 { counts.push(first); }
    let mut out: Vec<(Text, Text)> = vec![];
    // A compiled-out body: the frame is one unread buffer, and any stores into it were the prologue's own.
    if let Some(size) = frame_only(asm) {
        let close = clean[..clean.len().min(part.end + 1)].iter().rposition(|&c| c == '}');
        if let Some(close) = close.filter(|&c| c > part.opening) {
            let body = cs(&format!("\n    char buffer[0x{size:X}];\n"));
            let emptied = edit(source, &[(part.opening + 1, close, body)]);
            let clean = blank(&emptied);
            if let Some(part) = view(&emptied, name) {
                for &count in &counts {
                    if let Some(text) = rewrite(&emptied, &clean, &part, name, count) {
                        let pair = (cs(FAMILY), text);
                        if !out.contains(&pair) { out.push(pair); }
                    }
                }
            }
        }
    }
    for count in counts {
        if let Some(text) = rewrite(source, &clean, &part, name, count) {
            let pair = (cs(FAMILY), text);
            if pair.1 != source && !out.contains(&pair) { out.push(pair); }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "variadic_home_spill.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_run_from_a2_recounts_the_tail_and_gives_an_empty_body_its_buffer() {
        let asm = "sw $a2, 0x8($sp)\nsw $a3, 0xC($sp)\naddiu $sp, $sp, -0x128\naddiu $sp, $sp, 0x128\njr $ra\nnop\n";
        let src = "void f(s32 a, s32 b, s32 c, s32 d, ...) {\n    s32 sp8[74];\n    sp8[0] = d;\n}\n";
        let out = super::variants(&crate::modules::cs(src), &crate::modules::cs("f"), &crate::modules::cs(asm)).unwrap();
        let want = "void f(s32 a, s32 b, s32 c, ...) {\n    char buffer[0x128];\n}";
        assert!(out[0].1.iter().collect::<String>().contains(want));
    }
}
