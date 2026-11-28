//! word_byte_loop_carrier.py: stage a narrow parameter in a word local while retaining a narrow loop test.
//! `None` (keep the Python): `asm`, `arch` or `name` is `none` (Python raises or reads them differently).
use super::csource::{code_only, find};
use super::wave3_i_util::*;
use super::{cs, escape};
use crate::pyre::IGNORECASE;
use crate::pyre::MULTILINE;

const IDENT: &str = r"[A-Za-z_]\w*";
const BYTE: &str = r"(?:u8|unsigned\s+char)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let sp = match find(source, name) { Some(s) if arch == cs("mips").as_slice() => s, _ => return Some(vec![]) };
    let asm = delete(&re(r"/\*[^\n]*?\*/", 0), asm);
    let copy = match re(r"\b(?:move|addu|or)\s+(\$\w+),\s*\$a1(?:,\s*\$zero)?\s*$", MULTILINE).search(&asm, 0) { Some(c) => c, None => return Some(vec![]) };
    let copy1 = g(&asm, &copy, 1).to_vec();
    let mask = re(&format!(r"\bandi\s+(\$\w+),\s*{},\s*(?:0xff|255)\b", esc(&copy1)), IGNORECASE).search(&asm, 0);
    let compare = re(r"\blbu\s+(\$\w+),[^\n]+\n\s*beq\s+\1,\s*(\$\w+)", 0).search(&asm, 0);
    let (mask, compare) = match (mask, compare) { (Some(m), Some(c)) => (m, c), _ => return Some(vec![]) };
    let between = sl(&asm, mask[1].unwrap(), compare[0].unwrap());
    let pat = format!(r"\b(?:move|addu|or)\s+{},\s*{}(?:,\s*\$zero)?\s*$", esc(g(&asm, &compare, 2)), esc(g(&asm, &mask, 1)));
    if re(&pat, MULTILINE).search(between, 0).is_none() { return Some(vec![]); }
    let clean = code_only(source);
    let opening = find_ch(&clean, '{', sp.0, sp.1);
    if opening < 0 { return Some(vec![]); }
    let opening = opening as usize;
    let signature = sl(&clean, sp.0, opening);
    let lp = signature.iter().position(|&c| c == '(').map_or(0, |p| p + 1);
    let rp = signature.iter().rposition(|&c| c == ')');
    let end = match rp { Some(p) => p, None => signature.len().saturating_sub(1) };
    let inner = sl(signature, lp, end);
    let arguments: Vec<&[char]> = inner.split(|&c| c == ',').collect();
    if arguments.len() < 2 { return Some(vec![]); }
    let arg_m = re(&format!(r"\s*{BYTE}\s+({IDENT})\s*\Z"), 0).match_at(arguments[1], 0);
    let argument = match arg_m { Some(m) => g(arguments[1], &m, 1).to_vec(), None => return Some(vec![]) };
    let arg_s: String = argument.iter().collect();
    let carrier_re = re(&format!(r"\b(?P<type>{BYTE})\s+(?P<local>{IDENT})\s*;(?=[^{{}}]*\bif\b)"), 0);
    let carrier = match finditer(&carrier_re, &clean, opening, sp.1).into_iter().next() { Some(c) => c, None => return Some(vec![]) };
    let local = g(&clean, &carrier, 2).to_vec();
    let loc_s: String = local.iter().collect();
    let count = re(&format!(r"\b{loc_s}\b"), 0).find_all(sl(&clean, opening, sp.1)).len();
    if count != 4 { return Some(vec![]); }
    let assign = re(&format!(r"\b{loc_s}\s*=(?!=)\s*(?P<rhs>{arg_s})\s*;"), 0);
    let assignments = finditer(&assign, &clean, carrier[1].unwrap(), sp.1);
    if assignments.len() != 1 { return Some(vec![]); }
    let assignment = &assignments[0];
    let rest = sl(&clean, assignment[1].unwrap(), sp.1);
    let cmp = match re(&format!(r"\bdo\s*{{\s*if\s*\(\s*{IDENT}\s*\[[^\]\n]+\]\s*==\s*(?P<rhs>{loc_s})\b"), 0).search(rest, 0) { Some(c) => c, None => return Some(vec![]) };
    let before_test = sl(rest, 0, cmp[0].unwrap());
    if re(&format!(r"\b{loc_s}\s*==\s*(?:0x[\da-fA-F]+|\d+)\b"), 0).search(before_test, 0).is_none() { return Some(vec![]); }
    let bad = format!(r"\b{arg_s}\s*(?:=(?!=)|[-+*/%&|^]=|[<>]{{2}}=|\+\+|--)|(?:&|\+\+|--)\s*{arg_s}\b");
    if re(&bad, 0).search(before_test, 0).is_some() { return Some(vec![]); }
    let (a, b) = span(&carrier, 1);
    let (c, d) = span(assignment, 1);
    let base = assignment[1].unwrap();
    let (e, f) = (base + cmp[2].unwrap(), base + cmp[3].unwrap());
    // the Python's `(u8)` + argument at both sites
    let cast = cat(&[&cs("(u8)"), &argument]);
    let out = cat(&[sl(source, 0, a), &cs("s32"), sl(source, b, c), &cast, sl(source, d, e), &cast, from(source, f)]);
    Some(vec![(cs("word_byte_loop_carrier"), out)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_byte_loop_carrier.variants" => {
            if a.iter().any(|x| *x == "none") { return Some("ni".into()); }
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
