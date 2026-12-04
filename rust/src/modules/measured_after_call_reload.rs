//! measured_after_call_reload.py: a call followed by a target-proven relocated pointer reload.
//! `variants(source, name, header, asm, resolve)`: `resolve` is Python's callable symbol -> address, here an
//! `Option<&dyn Fn>` (the generator's `WRAPPERS` entry passes a dict's `.get`). `None` result (`ni`): Python raises
//! (a non-ASCII digit after `$` in `asm`) or a number/address does not fit the integer widths used here.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::jutil::named;
use super::large_stack_drafts::shape;
use super::measured_indirect_self_call::Resolve;
use super::mips::{abi_register_names, normalized_integer_lines};
use super::mips_addresses::resolved;
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::sdk_io_repairs::instructions;
use super::target_call_arity_repairs::instructions as op_lines;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}
fn squeeze(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}
fn strip_ws(t: &[char]) -> Text {
    t.iter().copied().filter(|c| !py_isspace(*c)).collect()
}

/// `variants(source, name, header, asm, resolve)`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], resolve: Resolve) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let Some(resolve) = resolve else { return none };
    let Some(part) = view(source, name) else { return none };
    let sp = find(source, name)?;
    let sig = slice(&part.clean, sp.0, part.opening);
    if fullmatch(&format!(r"\s*void\s+{}\s*\(\s*void\s*\)\s*", st(&escape(name))), sig).is_none() {
        return none;
    }
    if re(r"/\*|//").search(slice(source, part.opening + 1, part.end.saturating_sub(1)), 0).is_some() {
        return none;
    }
    let body_shape = shape(
        "M2C_FIELD(&@root, s32 *, @dest) = (s32) M2C_FIELD(M2C_FIELD(&@root, void **, @ptr), s32 *, @link); @call(M2C_FIELD(M2C_FIELD(&@root, void **, @ptr), s32 *, @link), M2C_FIELD(&@root, void **, @ptr));",
        &["dest", "ptr", "link"],
    );
    let body = squeeze(part.body());
    let draft = body_shape.match_at(&body, 0);
    let abi = abi_register_names(asm)?;
    let mut lines: Vec<Text> = vec![];
    for (op, args) in op_lines(&abi) {
        let mut l = cs(&op);
        l.push(' ');
        l.extend(squeeze(&args));
        lines.push(super::csource::strip(&l).to_vec());
    }
    let norm = normalized_integer_lines(&lines)?;
    let joined: Text = norm.join(&'\n');
    let target_re = re(&format!(
        r"(?:lui \$a1, %hi\((?P<read>(?P<base>{IDENT})(?: \+ (?P<off>{NUMBER}))?)\)\nlw \$a1, %lo\((?P=read)\)\(\$a1\)\naddiu \$sp, \$sp, -(?P<frame>{NUMBER})\nsw \$ra, (?P<slot>{NUMBER})\(\$sp\)\njal (?P<call>{IDENT})\nlw \$a0, (?P<link>{NUMBER})\(\$a1\)\nlui \$v0, %hi\((?P=read)\)\nlw \$v0, %lo\((?P=read)\)\(\$v0\)\nlw \$v0, (?P=link)\(\$v0\)\nlui \$at, %hi\((?P<write>(?P<wbase>{IDENT})(?: \+ (?P<woff>{NUMBER}))?)\)\nsw \$v0, %lo\((?P=write)\)\(\$at\)\nlw \$ra, (?P=slot)\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, (?P=frame))\Z"
    ));
    let target = target_re.match_at(&joined, 0);
    let words = instructions(asm);
    let (Some(d), Some(t)) = (draft, target) else { return none };
    if lines.len() != words.len() || words.len() != 14 {
        return none;
    }
    let dg = |n: &str| named(&body_shape, &body, &d, n).unwrap().to_vec();
    let tg = |n: &str| named(&target_re, &joined, &t, n);
    if dg("call") != tg("call").unwrap() {
        return none;
    }
    if integer(&dg("link"))? != integer(tg("link").unwrap())? {
        return none;
    }
    let (Some(source_base), Some(read_base), Some(write_base)) = (resolve(&dg("root")), resolve(tg("base").unwrap()), resolve(tg("wbase").unwrap())) else {
        return none;
    };
    let zero = cs("0");
    let pointer = source_base.checked_add(integer(&dg("ptr"))?)?;
    let dest = source_base.checked_add(integer(&dg("dest"))?)?;
    if pointer != read_base.checked_add(integer(tg("off").unwrap_or(&zero))?)?
        || dest != write_base.checked_add(integer(tg("woff").unwrap_or(&zero))?)?
        || pointer.rem_euclid(4) != 0
        || dest.rem_euclid(4) != 0
    {
        return none;
    }
    for (high, low, opcode, expected) in [(0usize, 1usize, 35u32, pointer), (6, 7, 35, pointer), (9, 10, 43, dest)] {
        let mut pair = words[high].to_be_bytes().to_vec();
        pair.extend_from_slice(&words[low].to_be_bytes());
        let got = resolved(&pair, true).iter().find(|(o, _)| *o == 4).map(|(_, v)| *v as i128);
        if words[high] >> 26 != 15 || words[low] >> 26 != opcode || got != Some(expected) {
            return none;
        }
    }
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    let defs: Vec<Text> = finditer(&re_m(r"^\s*#\s*define\s+M2C_FIELD([^\n]*)"), &context, 0, context.len())
        .iter()
        .map(|h| group(&context, h, 1).to_vec())
        .collect();
    if defs.len() != 1
        || strip_ws(&defs[0]) != cs("(expr,type_ptr,offset)(*(type_ptr)((s8*)(expr)+(offset)))")
        || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some()
    {
        return none;
    }
    let blanked = blank(&context);
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"));
    let macros: BTreeSet<Text> = finditer(&define, &blanked, 0, blanked.len()).iter().map(|h| group(&blanked, h, 1).to_vec()).collect();
    if pointer < 0 || pointer > u32::MAX as i128 {
        return None;
    }
    let alias = format!("D_{:08X}", pointer);
    if resolve(&cs(&alias)) != Some(pointer)
        || re(&format!(r"\b{alias}\b")).search(&context, 0).is_some()
        || [dg("root"), dg("call"), cs("s32")].iter().any(|x| macros.contains(x))
    {
        return none;
    }
    let (call, link, root, destn) = (st(&dg("call")), st(&dg("link")), st(&dg("root")), st(&dg("dest")));
    let code = format!(
        "\n    {call}(M2C_FIELD({alias}, s32 *, {link}), {alias});\n    M2C_FIELD(&{root}, s32 *, {destn}) = (s32) M2C_FIELD({alias}, s32 *, {link});\n"
    );
    Some(vec![(
        "target_call_then_pointer_reload".to_string(),
        edit(source, &[(part.opening + 1, part.end - 1, cs(&code)), (sp.0, sp.0, cs(&format!("extern void *{alias};\n\n")))]),
    )])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_after_call_reload.variants" => {
            if a.len() != 5 || a[..4].iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let table: Option<Vec<(Text, i128)>> = (a[4] != "none").then(|| {
                items(a[4])
                    .iter()
                    .map(|p| {
                        let q = items(p);
                        (text(q[0]), q[1].parse::<i128>().unwrap())
                    })
                    .collect()
            });
            let lookup = |k: &[char]| table.as_ref().and_then(|t| t.iter().find(|(n, _)| n == k).map(|(_, v)| *v));
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), table.as_ref().map(|_| &lookup as &dyn Fn(&[char]) -> Option<i128>));
            Some(r.map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
