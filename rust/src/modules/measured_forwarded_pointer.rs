//! measured_forwarded_pointer.py: an unchanged entry pointer tried before a target's shifted call arguments.
//! Public: [`variants`]`(source, name, header, asm)`. Complete. `None` (`ni`) only where the Python raises
//! (`int(x, 0)` of a decimal with a leading zero, or a number beyond an `i128`).
use super::csource::{blank, find, splitlines, strip};
use super::integer_repair_support::edit;
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Option<T>;

const IDENT: &str = r"[A-Za-z_]\w*";
const ALLOWED: [&str; 11] = ["addiu", "addu", "andi", "lui", "lhu", "lw", "move", "nop", "ori", "sll", "sw"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}
fn int0(t: &[char]) -> R<i128> {
    let s = st(t);
    if !s.is_ascii() {
        return None;
    }
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') {
        return None;
    }
    s.parse::<i128>().ok()
}

/// `target_call_arity_repairs._instructions(asm)`.
fn op_lines(asm: &[char]) -> Vec<(String, Text)> {
    let line_re = re(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s*([^\n]*)$");
    let mut out = vec![];
    for line in splitlines(asm) {
        let Some(m) = line_re.match_at(line, 0) else { continue };
        let stripped = strip(line);
        let skip = stripped.starts_with(&cs(".")) || stripped.starts_with(&cs("glabel")) || stripped.starts_with(&cs("endlabel"));
        let op = st(group(line, &m, 1));
        if !skip && !op.ends_with(':') {
            out.push((op, strip(group(line, &m, 2)).to_vec()));
        }
    }
    out
}

fn no_ws(t: &[char]) -> Text {
    t.iter().copied().filter(|c| !crate::scan::py_isspace(*c)).collect()
}

/// `variants(source, name, header, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> R<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(sp) = find(source, name) else { return none };
    let clean = blank(source);
    let opening = clean[sp.0.min(clean.len())..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| sp.0 + p);
    let end = opening.and_then(|o| close(&clean, o, '{', '}')).filter(|e| *e != 0);
    let (Some(opening), Some(end)) = (opening, end) else { return none };
    let n = st(&escape(name));
    let head = slice(&clean, sp.0, opening);
    let Some(sig) = fullmatch(&format!(r"\s*void\s+{n}\s*\(\s*void\s*\*\s*({IDENT})\s*,\s*s32\s+({IDENT})\s*\)\s*"), head) else { return none };
    let (ptr, arg) = (group(head, &sig, 1).to_vec(), group(head, &sig, 2).to_vec());
    let body = slice(&clean, opening + 1, end - 1);
    let p = st(&escape(&ptr));
    if ptr == arg
        || re(r"\b(?:if|else|for|while|do|goto|switch|setjmp|longjmp|asm|__asm__)\b").search(body, 0).is_some()
        || re(&format!(r"(?<!&)\&\s*{p}\b|\b{p}\s*(?:=(?!=)|\+\+|--|[+\-*/]=)")).search(body, 0).is_some()
        || re(&format!(r"\b(?:{IDENT})\s+\**\s*{p}\s*[;=,\[]")).search(body, 0).is_some()
    {
        return none;
    }
    let ops = op_lines(asm);
    let calls: Vec<(usize, Text)> = ops
        .iter()
        .enumerate()
        .filter(|(_, (op, _))| op == "jal")
        .map(|(i, (_, args))| (i, strip(args.split(|&c| c == '+').next().unwrap()).to_vec()))
        .collect();
    if calls.len() != 1 {
        return none;
    }
    let (at, callee) = calls[0].clone();
    if at + 1 >= ops.len() {
        return none;
    }
    let setup: Vec<&(String, Text)> = ops[..at].iter().chain(ops[at + 1..at + 2].iter()).collect();
    if setup.iter().any(|(op, _)| !ALLOWED.contains(&op.as_str())) {
        return none;
    }
    let (mut a1_writes, mut argslots, mut pointer_loads): (Vec<(String, Text)>, BTreeSet<i128>, usize) = (vec![], BTreeSet::new(), 0);
    for (op, args) in setup {
        let args = no_ws(args);
        let not_sw_nop = op != "sw" && op != "nop";
        if not_sw_nop && re(r"^\$a0(?:,|$)").match_at(&args, 0).is_some() {
            return none;
        }
        if not_sw_nop && re(r"^\$a1(?:,|$)").match_at(&args, 0).is_some() {
            a1_writes.push((op.clone(), args.clone()));
        }
        if op == "lhu" && fullmatch(r"\$a[23],(?:0x[\da-fA-F]+|\d+)\(\$a0\)", &args).is_some() {
            pointer_loads += 1;
        }
        if op == "sw" {
            if let Some(m) = fullmatch(r"\$(?!ra\b)\w+,(0x[\da-fA-F]+|\d+)\(\$sp\)", &args) {
                argslots.insert(int0(group(&args, &m, 1))?);
            }
        }
    }
    if pointer_loads < 2 || a1_writes.len() != 1 || a1_writes[0].0 != "andi" {
        return none;
    }
    let Some(mask) = fullmatch(r"\$a1,\$a1,(0x[\da-fA-F]+|\d+)", &a1_writes[0].1) else { return none };
    let callee_e = st(&escape(&callee));
    let sites = finditer(&re(&format!(r"\b{callee_e}\s*\(")), body, 0, body.len());
    let before = slice(&clean, 0, sp.0);
    let declarations = finditer(&re(&format!(r"\b{IDENT}\s+{callee_e}\s*\(([^()]*)\)\s*;")), before, 0, before.len());
    if sites.len() != 1 || declarations.len() != 1 {
        return none;
    }
    let site = opening + 1 + sites[0][1].unwrap() - 1;
    let Some(stop) = close(&clean, site, '(', ')').filter(|e| *e != 0) else { return none };
    let args = split_top_level(slice(&clean, site + 1, stop - 1));
    let proto = &declarations[0];
    let params = split_top_level(group(before, proto, 1));
    let a = st(&escape(&arg));
    let first = args.first().and_then(|x| fullmatch(&format!(r"\s*{a}\s*&\s*(0x[\da-fA-F]+|\d+)\s*"), x).map(|m| (x, m)));
    let (true, true, Some((first_text, source_mask))) = (!args.is_empty() && params.len() == args.len(), params.iter().all(|p| fullmatch(r"\s*s32\s*", p).is_some()), first) else {
        return none;
    };
    if int0(group(first_text, &source_mask, 1))? != int0(group(&a1_writes[0].1, &mask, 1))? {
        return none;
    }
    let slots: BTreeSet<i128> = (0..args.len().saturating_sub(3)).map(|i| 16 + 4 * i as i128).collect();
    if argslots != slots {
        return none;
    }
    let mut ctx = header.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(source);
    let blanked = blank(&ctx);
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"));
    let macros: BTreeSet<Text> = finditer(&define, &blanked, 0, blanked.len()).iter().map(|h| group(&blanked, h, 1).to_vec()).collect();
    if [ptr.clone(), arg.clone(), callee.clone(), cs("s32")].iter().any(|x| macros.contains(x)) {
        return none;
    }
    let mut first_arg = ptr.clone();
    first_arg.extend(cs(", "));
    let (ps, _) = span(proto, 1);
    Some(vec![("forward_entry_pointer_hypothesis".to_string(), edit(source, &[(site + 1, site + 1, first_arg), (ps, ps, cs("void *, "))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_forwarded_pointer.variants" => {
            if a.len() != 4 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
