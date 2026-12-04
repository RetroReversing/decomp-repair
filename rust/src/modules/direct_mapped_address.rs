//! direct_mapped_address.py: restore independent returns for two MIPS direct-mapped address ranges.
//! Public: [`applies`]`(asm)` and [`rewrite`]`(source, name, asm, header)`. `Err(())` (answered `ni`) only where the Python
//! raises (`abi_register_names` on a non-ASCII digit after `$`).
use super::integer_repair_support::{edit, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{group, re, span};
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const MASK: &str = "0x1FFFFFFF";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

const TARGET: &str = concat!(
    r"addiu \$sp, \$sp, -(?P<frame>0x[\da-f]+|\d+)\n",
    r"lui \$v1, (?:\(0x1fffffff >> 16\)|0x1fff)\nori \$v1, \$v1, (?:\(0x1fffffff & 0xffff\)|0xffff)\n",
    r"lui \$v0, (?:\(0x80000000 >> 16\)|0x8000)\nsubu \$v0, \$a0, \$v0\nsltu \$v0, \$v1, \$v0\n",
    r"beqz \$v0, (?P<direct>\.L\w+)\nsw \$ra, (?P<save>0x[\da-f]+|\d+)\(\$sp\)\n",
    r"lui \$v0, (?:\(0x60000000 >> 16\)|0x6000)\naddu \$v0, \$a0, \$v0\nsltu \$v0, \$v1, \$v0\n",
    r"beqz \$v0, (?P<exit>\.L\w+)\nand \$v0, \$a0, \$v1\n",
);
const TARGET_TAIL: &str = concat!(
    r"\nnop\nj (?P=exit)\nnop\n",
    r"(?P=direct):\nand \$v0, \$a0, \$v1\n(?P=exit):\n",
    r"lw \$ra, (?P=save)\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, (?P=frame)",
);

/// `_target(asm)`: the `fallback` name when the assembly is the two-range shape (labels differ), else `None`.
fn target(asm: &[char]) -> R<Option<Text>> {
    let has = |n: &str| super::pattern_repairs::contains(asm, n);
    if !has("sltu") || !has("jal") {
        return Ok(None);
    }
    let mut text: Text = vec![];
    let mut first = true;
    for line in lines_of(asm).ok_or(())? {
        if line.starts_with(&cs("glabel ")) || line.starts_with(&cs("endlabel ")) {
            continue;
        }
        if !first {
            text.push('\n');
        }
        first = false;
        let words: Vec<&[char]> = line.split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).collect();
        text.extend(words.join(&' '));
    }
    let pat = format!("(?:{TARGET}jal (?P<fallback>{IDENT}){TARGET_TAIL})\\Z");
    let rx_ = rx(&[&cs(&pat)], IGNORECASE);
    let Some(hit) = rx_.match_at(&text, 0) else { return Ok(None) };
    let n = |k: &str| rx_.names[k];
    if group(&text, &hit, n("direct")) == group(&text, &hit, n("exit")) {
        return Ok(None);
    }
    Ok(Some(group(&text, &hit, n("fallback")).to_vec()))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> R<bool> {
    Ok(target(asm)?.is_some())
}

/// `rewrite(source, name, asm, header='')`: two unsigned range checks and the fallback gets the live argument.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> R<Option<Text>> {
    if !super::pattern_repairs::contains(source, MASK) {
        return Ok(None);
    }
    let Some(fallback) = target(asm)? else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let head = &part.clean[..part.opening];
    let sig = re(&format!(r"\bs32\s+{}\s*\(\s*s32\s+(?P<arg>{IDENT})\s*\)\s*$", e(name)));
    let Some(m) = sig.search(head, 0) else { return Ok(None) };
    let arg = group(head, &m, sig.names["arg"]).to_vec();
    let (fb, a) = (e(&fallback), arg.iter().collect::<String>());
    if re(&format!(r"\bs32\s+{fb}\s*\(\s*\)\s*;")).search(head, 0).is_none() {
        return Ok(None);
    }
    if re(&format!(r"\b{fb}\s*\(")).search(header, 0).is_some() {
        return Ok(None);
    }
    let start = part.opening + 1;
    let Some(end) = part.clean[start..part.end.min(part.clean.len())].iter().rposition(|c| *c == '}').map(|p| p + start) else {
        return Err(());
    };
    let body: Text = part.clean[start..end].split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ');
    let mut ok = false;
    for (declaration, result) in [("", "@value"), ("s32 @other;", "@other")] {
        let sh = shape(
            &format!(
                "s32 @value; {declaration} if ((u32) ({a} - 0x80000000) > {MASK}U) {{ @value = {a} & {MASK}; if ((u32) ({a} + 0x60000000) > {MASK}U) {{ return {fb0}(); }} return @value; }} {result} = {a} & {MASK}; return {result};",
                fb0 = fallback.iter().collect::<String>()
            ),
            &[],
        );
        if sh.match_at(&body, 0).is_some() {
            ok = true;
            break;
        }
    }
    if !ok {
        return Ok(None);
    }
    let f = fallback.iter().collect::<String>();
    let text = format!(
        "\n    if (((u32){a} - 0x80000000U) <= {MASK}U) {{\n        return {a} & {MASK};\n    }}\n    if (((u32){a} + 0x60000000U) <= {MASK}U) {{\n        return {a} & {MASK};\n    }}\n    return {f}({a});\n"
    );
    let _ = span;
    Ok(Some(edit(source, &[(start, end, cs(&text))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "direct_mapped_address.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "direct_mapped_address.rewrite" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
                Ok(r) => opt(r, |t| s(&t)),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
