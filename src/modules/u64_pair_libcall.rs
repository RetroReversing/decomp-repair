//! u64_pair_libcall.py: a 64-bit global multiplied and divided, which m2c writes as two 32-bit halves and a runtime call.
//! `None` (keep the Python): the divisor `int(k, 0)` raises (a decimal with a leading zero) or exceeds 128 bits.
use super::cs;
use super::csource::{blank, find, strip};
use super::pattern_repairs::close;
use super::rx;
use super::wave3_m_util::{finditer, fullmatch, grp, int0, sub};
use crate::pyre::MULTILINE;

type Text = Vec<char>;
const FAMILY: &str = "u64_pair_libcall";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn t(x: &[char]) -> String { x.iter().collect() }
fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn rm(p: &str) -> crate::pyre::Regex { rx(&[&cs(p)], MULTILINE) }

/// `_split(args)`: the text before and after the last top-level comma, stripped.
fn split(args: &[char]) -> Option<(Text, Text)> {
    let mut depth = 0i64;
    for at in (0..args.len()).rev() {
        depth += match args[at] { ')' => 1, '(' => -1, _ => 0 };
        if args[at] == ',' && depth == 0 {
            return Some((strip(&args[..at]).to_vec(), strip(&args[at + 1..]).to_vec()));
        }
    }
    None
}

/// `_drop_declaration(text, local)`.
fn drop_declaration(text: &[char], local: &str) -> Text {
    if re(&format!(r"\b{local}\b")).find_all(&blank(text)).len() != 1 { return text.to_vec() }
    sub(&rm(&format!(r"^[ \t]*(?:s32|u32|int|s64|u64)\s+{local}\s*;[ \t]*\n")), &[], text, 1)
}

fn re(p: &str) -> crate::pyre::Regex { super::pattern_repairs::re(p) }

/// `variants(source, name)`; `None` keeps the Python (see the module comment).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let none = Some(vec![]);
    let Some(span) = find(source, name) else { return none };
    let clean = blank(source);
    let Some(opening) = clean[span.0.min(clean.len())..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return none };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return none };
    let call_re = {
        rm(&format!(
            r"^([ \t]*)({ID})\s*=\s*({ID})\(([^;{{}}]*),\s*0\s*,\s*({NUM})\s*\)\s*;[ \t]*\n[ \t]*({ID})\s*=\s*\2\s*;[ \t]*\n[ \t]*({ID})\s*=\s*(?:\(\s*u32\s*\)\s*)?\(\s*u64\s*\)\s*\2\s*;[ \t]*\n"
        ))
    };
    let Some(call) = call_re.search(&clean[..end], opening) else { return none };
    let (cs_, ce) = (call[0].unwrap(), call[1].unwrap());
    let indent = grp(&clean, &call, 1).unwrap().to_vec();
    let result_name = t(grp(&clean, &call, 2).unwrap());
    let Some((high, low)) = split(grp(&clean, &call, 4).unwrap()) else { return none };
    let (hi, lo) = (t(grp(&clean, &call, 6).unwrap()), t(grp(&clean, &call, 7).unwrap()));
    let k = grp(&clean, &call, 5).unwrap().to_vec();
    let mut start = cs_;
    let mut temp: Option<String> = None;
    let product = format!(r"(?:\(\s*u32\s*\)\s*)?{lo}\s*\*\s*({NUM})");
    // `found`: the multiplier text
    let mut found: Option<Text> = fullmatch(&[&cs(&product)], 0, &low).map(|m| grp(&low, &m, 1).unwrap().to_vec());
    if found.is_none() && fullmatch(&[&cs(ID)], 0, &low).is_some() {
        let tmp = t(&low);
        temp = Some(tmp.clone());
        found = re(&format!(r"\(\s*{tmp}\s*=\s*{product}\s*\)")).search(&high, 0).map(|m| grp(&high, &m, 1).unwrap().to_vec());
        if found.is_none() {
            let line = rm(&format!(r"^[ \t]*{tmp}\s*=\s*{product}\s*;[ \t]*\n"));
            for hit in finditer(&line, &clean, opening, cs_) {
                if hit[1].unwrap() == cs_ {
                    found = Some(grp(&clean, &hit, 1).unwrap().to_vec());
                    start = hit[0].unwrap();
                }
            }
        }
    }
    let Some(multiplier) = found else { return none };
    if !re(&format!(r"\b{hi}\b")).search(&high, 0).is_some() || !re(&format!(r"\b{lo}\b")).search(&high, 0).is_some() { return none }
    let rest = cat(&[&clean[opening..start.max(opening)], &clean[ce..end]]);
    let locals: Vec<String> = temp.iter().cloned().chain(std::iter::once(result_name.clone())).filter(|l| !l.is_empty()).collect();
    if locals.iter().any(|l| re(&format!(r"\b{l}\b")).find_all(&rest).len() > 1) { return none }
    let declared = rm(&format!(r"^extern\s+(?:s32|u32|int|M2C_UNK)\s+{hi}\s*;"));
    let low_declared = rm(&format!(r"^extern\s+(?:s32|u32|int|M2C_UNK)\s+{lo}\s*;[ \t]*\n"));
    let mut spellings: Vec<(&str, String)> = vec![];
    if declared.search(&clean, 0).is_some() && re(&format!(r"\b{lo}\b")).search(&rest, 0).is_none() { spellings.push(("retype", hi.clone())) }
    spellings.push(("cast", format!("*(unsigned long long *) &{hi}")));
    let divisor = int0(&k).ok()??;
    let mut out: Vec<(Text, Text)> = vec![];
    for (how, value) in &spellings {
        for op in ["/", "%"] {
            let line = format!("{}{value} = {value} * {} {op} {divisor}ULL;\n", t(&indent), t(&multiplier));
            let mut text = cat(&[&source[..start], &cs(&line), &source[ce..]]);
            for l in &locals { text = drop_declaration(&text, l) }
            if *how == "retype" {
                text = sub(&declared, &cs(&format!("extern unsigned long long {hi};")), &text, 1);
                text = sub(&low_declared, &[], &text, 1);
            }
            out.push((cs(FAMILY), text));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "u64_pair_libcall.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, x)| tuple(&[s(f), s(x)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
