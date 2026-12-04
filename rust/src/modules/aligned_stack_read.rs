//! aligned_stack_read.py: restore a stack-backed input buffer and its alignment in a KMC draft.
//! Public: `applies(asm)` and `rewrite(source, name, asm)`. `None` (`ni`) only where the Python raises (a number beyond `i128`,
//! or `abi_register_names` handing back).
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const SAVED: &str = r"\$s[0-7]";

fn txt(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &[char]) -> String { txt(&escape(t)) }

fn has(t: &[char], n: &str) -> bool { t.windows(n.chars().count()).any(|w| w.iter().copied().eq(n.chars())) }

fn move_re(dest: &str, src: &str) -> String {
    format!(r"(?:addu {dest}, {src}, \$zero|move {dest}, {src})")
}

fn entry() -> crate::pyre::Regex {
    let parts = [
        format!(r"^addiu \$sp, \$sp, -(?P<frame>{NUMBER})\n"),
        format!(r"sw (?P<input>{SAVED}), (?P<input_slot>{NUMBER})\(\$sp\)\n"),
        r"(?:addu (?P=input), \$a0, \$zero|move (?P=input), \$a0)\n".to_string(),
        format!(r"sw (?P<cursor>{SAVED}), (?P<cursor_slot>{NUMBER})\(\$sp\)\n"),
        format!(r"addiu (?P=cursor), \$sp, (?P<address>{NUMBER})\n"),
        format!(r"srl (?P=cursor), (?P=cursor), (?P<shift>{NUMBER})\n"),
        r"sll (?P=cursor), (?P=cursor), (?P=shift)\n".to_string(),
        r"(?:addu \$a1, (?P=cursor), \$zero|move \$a1, (?P=cursor))\n".to_string(),
        format!(r"sw \$ra, (?P<return_slot>{NUMBER})\(\$sp\)\n"),
        format!(r"jal (?P<callee>{IDENT})\naddiu \$a2, \$zero, (?P<length>{NUMBER})$"),
    ];
    re_m(&parts.concat())
}

struct Read {
    callee: Text,
    shift: i128,
    extent: i128,
    length: i128,
    halfword: i128,
}

/// `_evidence(asm)`; the outer `None` is `ni`.
fn evidence(asm: &[char]) -> Option<Option<Read>> {
    if !has(asm, "srl") || !has(asm, "sll") || !has(asm, "lhu") { return Some(None); }
    let mut text: Text = vec![];
    for (i, line) in lines_of(asm)?.iter().enumerate() {
        if i > 0 { text.push('\n'); }
        text.extend(line.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' '));
    }
    let Some(head) = entry().search(&text, 0) else { return Some(None) };
    let g = |k: usize| group(&text, &head, k);
    // groups: frame1 input2 input_slot3 cursor4 cursor_slot5 address6 shift7 return_slot8 callee9 length10
    if g(4) == g(2) { return Some(None); }
    let shift = integer(g(7))?;
    if ![3, 4, 5].contains(&shift) { return Some(None); }
    let alignment: i128 = 1 << shift;
    let base = integer(g(6))? - (alignment - 1);
    let mut slots = [integer(g(3))?, integer(g(5))?, integer(g(8))?];
    slots.sort();
    let extent = slots[0] - base;
    let length = integer(g(10))?;
    let frame = integer(g(1))?;
    if base < 16 || !(0 < length && length <= extent - (alignment - 1)) || !(alignment <= extent && extent <= 64)
        || slots[1] != slots[0] + 4 || slots[2] != slots[0] + 8 || slots[2] + 4 > frame
    {
        return Some(None);
    }
    let cursor = esc(g(4));
    let saved = esc(g(2));
    let he = head[1].unwrap();
    let rest = &text[he..];
    let pat = format!(r"\n(?:addu \$a0, \$zero, \$zero|move \$a0, \$zero)\nlhu {cursor}, ({NUMBER})\({cursor}\)");
    let Some(result) = re(&pat).match_at(rest, 0) else { return Some(None) };
    let offset = integer(group(rest, &result, 1))?;
    if !(0 <= offset && offset <= length - 2) || offset % 2 != 0 { return Some(None); }
    let after = &rest[result[1].unwrap()..];
    let reuse = format!(
        "^{}\\n{}\\n(?:[^\\n]+\\n){{0,2}}jal {}\\n{}$",
        move_re(r"\$a0", &saved), move_re(r"\$a1", r"\$v0"), txt(g(9)), move_re(r"\$a2", &cursor)
    );
    if re_m(&reuse).search(after, 0).is_none() { return Some(None); }
    Some(Some(Read { callee: g(9).to_vec(), shift, extent, length, halfword: offset }))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    Some(evidence(asm)?.is_some())
}

/// `rewrite(source, name, asm)`: keep the evidenced stack extent and restore the first call's incoming argument.
/// The outer `None` is `ni`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char]) -> Option<Option<Text>> {
    if !has(source, "M2C_FIELD") { return Some(None); }
    let Some(target) = evidence(asm)? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let sig = re(&format!(r"\bvoid\s+{}\(s32 ({IDENT})\)\s*$", esc(name)));
    let Some(signature) = sig.search(&part.clean[..part.opening], 0) else { return Some(None) };
    let clean = &part.clean;
    let setup_re = re_m(&format!(
        r"^[ \t]*(?P<address>{IDENT}) = \(\(u32\) &(?P<slot>{IDENT}) >> (?P<shift>{NUMBER})\) \* (?P<align>{NUMBER});\s*(?P<callee>{IDENT})\((?:(?P<arg>{IDENT}), )?(?P=address), (?P<length>{NUMBER})\);"
    ));
    let alignments = finditer(&setup_re, clean, part.opening + 1, part.end);
    if alignments.len() != 1 { return Some(None); }
    let setup = &alignments[0];
    let (ss, se) = span(setup, 0);
    // address1 slot2 shift3 align4 callee5 arg6 length7
    let argument = group(clean, &signature, 1).to_vec();
    let address = group(clean, setup, 1).to_vec();
    let slot = group(clean, setup, 2).to_vec();
    let alignment: i128 = 1 << target.shift;
    let setup_arg = if setup[12].is_some() { Some(group(clean, setup, 6)) } else { None };
    if group(clean, setup, 5) != target.callee.as_slice() || integer(group(clean, setup, 3))? != target.shift
        || integer(group(clean, setup, 4))? != alignment || integer(group(clean, setup, 7))? != target.length
        || setup_arg.is_some_and(|a| a != argument.as_slice())
    {
        return Some(None);
    }
    let sl = txt(&slot);
    let body = slice(clean, part.opening + 1, part.end);
    if re(&format!(r"\b{sl}\b")).find_all(body).len() != 2 { return Some(None); }
    let start = part.opening + 1;
    let before = slice(clean, start, ss);
    if re(&format!(r"(?:\s*(?:M2C_UNK|s32|u32) {IDENT};)+\s*\Z")).match_at(before, 0).is_none() { return Some(None); }
    let Some(declaration) = re(&format!(r"\b(?:M2C_UNK|s32) {sl};")).search(before, 0) else { return Some(None) };
    let tail = slice(clean, se, part.end);
    let field_re = re(&format!(r"\s*{IDENT} = [^;]*M2C_FIELD\({}, u16 \*, ({NUMBER})\)", txt(&address)));
    let Some(field) = field_re.match_at(tail, 0) else { return Some(None) };
    if integer(group(tail, &field, 1))? != target.halfword { return Some(None); }
    let other = re(&format!(r"\b{}\({}, {IDENT}, {IDENT}\);", txt(&target.callee), txt(&argument)));
    if other.search(tail, 0).is_none() { return Some(None); }
    let window = slice(clean, ss, se);
    let Some(cast) = re(&format!(r"\(u32\) &{sl}\b")).search(window, 0) else { return None };
    let mut edits = vec![
        (start + declaration[0].unwrap(), start + declaration[1].unwrap(), cs(&format!("u8 {sl}[{}];", target.extent))),
        (ss + cast[0].unwrap(), ss + cast[1].unwrap(), cs(&format!("((u32) &{sl} + 0x{:X})", alignment - 1))),
    ];
    if setup_arg.is_none() {
        let at = setup[11].unwrap() + 1;
        let mut r = argument.clone();
        r.extend(cs(", "));
        edits.push((at, at, r));
    }
    Some(Some(edit(source, &edits)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "aligned_stack_read.applies" => applies(&text(a[0])).map(b),
        "aligned_stack_read.rewrite" => rewrite(&text(a[0]), &text(a[1]), &text(a[2])).map(|r| opt(r, |t| s(&t))),
        _ => None,
    }
}
