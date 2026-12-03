//! unaligned_stack_drafts.py: recover a record loop when m2c drops byte views of a MIPS unaligned copy.
//! `rewrite`'s `resolve` callback is passed as a table `[[name, address], ...]` (the Python stand-in is
//! `lambda n: table.get(n)`, see tests/modgen/unaligned_stack_drafts.py). Complete.
use super::arm_block_support::*;
use super::csource::{splitlines, sub};
use super::integer_repair_support::{view, IDENT, NUMBER};
use super::mips::abi_register_names;
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::wave13_c_util::*;
use super::wave3_m_util::{count_sub, lstrip, rstrip, strip};
use super::{cs, escape, rx};
use crate::pyre::VERBOSE;
use std::collections::{BTreeMap, BTreeSet};

fn comments() -> crate::pyre::Regex { re(r"/\*.*?\*/|#.*") }

const BOUND: &str = r"(?:(?P<plain>[A-Za-z_]\w*)|M2C_FIELD\(\s*&\s*(?P<base>[A-Za-z_]\w*)\s*,\s*u8\s*\*\s*,\s*(?P<offset>(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*)\s*\))";

fn draft_pattern() -> String {
    format!(r#"
    (?P<out>{IDENT})\s*=\s*(?P<arg>{IDENT})\s*;
    \s*(?P<input>{IDENT})\s*=\s*&\s*(?P<source>{IDENT})(?:\s*\+\s*(?P<source_offset>{NUMBER}))?\s*;
    \s*(?P<index>{IDENT})\s*=\s*0\s*;
    \s*if\s*\(\s*\(s32\)\s*(?P<bound>{BOUND})\s*>\s*0\s*\)\s*\{{
    \s*(?P<bytes>{IDENT})\s*=\s*(?P=arg)\s*\+\s*3\s*;
    \s*do\s*\{{
    \s*(?P<word>sp[0-9A-F]+)\s*=\s*M2C_UNALIGNED32\(M2C_FIELD\((?P=input),\s*M2C_UNK\s*\*,\s*0\)\)\s*;
    \s*(?P<half>sp[0-9A-F]+)\s*=\s*M2C_UNALIGNED32\(M2C_FIELD\((?P=input),\s*M2C_UNK\s*\*,\s*4\)\)\s*;
    \s*(?P<status>{IDENT})\s*=\s*\(u32\)\s*\(\s*(?P<flag>sp[0-9A-F]+)\s*&\s*(?P<mask>{NUMBER})\s*\)
        \s*>>\s*(?P<shift>{NUMBER})\s*;
    \s*M2C_FIELD\((?P=bytes),\s*s8\s*\*,\s*1\)\s*=\s*\(s8\)\s*(?P=status)\s*;
    \s*if\s*\(\s*(?P=status)\s*==\s*0\s*\)\s*\{{
    \s*\*(?P=out)\s*=\s*(?P=half)\s*;
    \s*M2C_FIELD\((?P=bytes),\s*u8\s*\*,\s*-1\)\s*=\s*(?P<first>sp[0-9A-F]+)\s*;
    \s*M2C_FIELD\((?P=bytes),\s*u8\s*\*,\s*0\)\s*=\s*(?P<second>sp[0-9A-F]+)\s*;
    \s*}}
    \s*(?P=index)\s*\+=\s*1\s*;
    \s*(?P=input)\s*\+=\s*8\s*;
    \s*(?P=bytes)\s*\+=\s*6\s*;
    \s*(?P=out)\s*\+=\s*6\s*;
    \s*}}\s*while\s*\(\s*(?P=index)\s*<\s*\(s32\)\s*(?P=bound)\s*\)\s*;
    \s*}}\s*
    "#)
}

fn channel_asm() -> String {
    format!(concat!(
        r"addiu \$sp, \$sp, -(?P<frame>0x10|16)\n",
        r"(?:addu \$a3, \$a1, \$zero|move \$a3, \$a1)\n",
        r"lui \$a2, %hi\((?P<base>{ident}(?: \+ {number})?)\)\n",
        r"addiu \$a2, \$a2, %lo\((?P=base)\)\n",
        r"blez \$a0, (?P<read>\.L\w+)\n",
        r"(?:addu \$v1, \$zero, \$zero|move \$v1, \$zero)\n",
        r"(?P<loop>\.L\w+):\naddiu \$v1, \$v1, (?:0x1|1)\nslt \$v0, \$v1, \$a0\n",
        r"bnez \$v0, (?P=loop)\naddiu \$a2, \$a2, (?:0x1|1)\n(?P=read):\n",
        r"lwl \$v0, (?:0x0|0)?\(\$a2\)\nlwr \$v0, (?:0x3|3)\(\$a2\)\n",
        r"lb \$v1, (?:0x4|4)\(\$a2\)\nlb \$a0, (?:0x5|5)\(\$a2\)\n",
        r"swl \$v0, (?:0x0|0)?\(\$sp\)\nswr \$v0, (?:0x3|3)\(\$sp\)\n",
        r"sb \$v1, (?:0x4|4)\(\$sp\)\nsb \$a0, (?:0x5|5)\(\$sp\)\n",
        r"lbu \$v0, (?:0x1|1)\(\$sp\)\nandi \$v0, \$v0, (?:0x[cC]0|192)\nsrl \$v0, \$v0, (?:0x4|4)\n",
        r"bnez \$v0, (?P<exit>\.L\w+)\nsb \$v0, (?:0x3|3)\(\$a3\)\n",
        r"lbu \$v0, (?:0x4|4)\(\$sp\)\nlbu \$v1, (?:0x3|3)\(\$sp\)\nsll \$v0, \$v0, (?:0x8|8)\n",
        r"or \$v1, \$v1, \$v0\nsh \$v1, (?:0x0|0)?\(\$a3\)\n",
        r"lbu \$v0, (?:0x5|5)\(\$sp\)\nsb \$v0, (?:0x2|2)\(\$a3\)\n",
        r"(?P=exit):\njr \$ra\naddiu \$sp, \$sp, (?P=frame)"), ident = IDENT, number = NUMBER)
}

fn channel_body() -> String {
    format!(r#"
    \s*(?:M2C_UNK|s32)\s+sp0\s*;\s*s8\s+sp4\s*;\s*s8\s+sp5\s*;
    (?P<locals>(?:\s*(?:s32\s+{IDENT}|u32\s+{IDENT}|(?:M2C_UNK|void)\s*\*\s*{IDENT})\s*;){{3}})
    \s*(?P<source>{IDENT})\s*=\s*(?:\(char\s*\*\)\s*)?&(?P<base>{IDENT})(?:\s*\+\s*(?P<offset>{NUMBER}))?\s*;
    \s*(?P<index>{IDENT})\s*=\s*0\s*;
    \s*if\s*\(\s*(?P<count>{IDENT})\s*>\s*0\s*\)\s*{{\s*do\s*{{
    \s*(?P=index)\s*\+=\s*1\s*;\s*(?P=source)\s*\+=\s*1\s*;
    \s*}}\s*while\s*\(\s*(?P=index)\s*<\s*(?P=count)\s*\)\s*;\s*}}
    \s*sp0\s*=\s*M2C_UNALIGNED32\(M2C_FIELD\((?P=source),\s*M2C_UNK\s*\*,\s*0\)\)\s*;
    \s*sp4\s*=\s*M2C_FIELD\((?P=source),\s*s8\s*\*,\s*4\)\s*;
    \s*sp5\s*=\s*M2C_FIELD\((?P=source),\s*s8\s*\*,\s*5\)\s*;
    \s*(?P<status>{IDENT})\s*=\s*\(u32\)\s*\(sp1\s*&\s*0x[cC]0\)\s*>>\s*4\s*;
    \s*M2C_FIELD\((?P<output>{IDENT}),\s*s8\s*\*,\s*3\)\s*=\s*\(s8\)\s*(?P=status)\s*;
    \s*if\s*\(\s*(?P=status)\s*==\s*0\s*\)\s*{{
    \s*M2C_FIELD\((?P=output),\s*s16\s*\*,\s*0\)\s*=\s*\(s16\)\s*\(sp3\s*\|\s*\(\(u8\)\s*sp4\s*<<\s*8\)\)\s*;
    \s*M2C_FIELD\((?P=output),\s*u8\s*\*,\s*2\)\s*=\s*\(u8\)\s*sp5\s*;\s*}}\s*
"#)
}

type Named = (Caps, std::collections::HashMap<String, usize>);
fn ng<'a>(t: &'a [char], m: &Named, k: &str) -> Option<&'a [char]> { go(t, &m.0, m.1[k]) }
fn nreq<'a>(t: &'a [char], m: &Named, k: &str) -> &'a [char] { g(t, &m.0, m.1[k]) }

fn clean_asm_line(line: &[char]) -> Text { sub(&comments(), line, &[]) }

/// `rewrite_channel(source, name, asm, context='')`.
pub fn rewrite_channel(source: &[char], name: &[char], asm: &[char], context: &[char]) -> R<Option<Text>> {
    let row = "__repair_channel";
    let mut both = source.to_vec();
    both.extend_from_slice(context);
    if !has(source, "M2C_UNALIGNED32(") || re(&format!(r"\b{row}\b")).search(&both, 0).is_some() { return Ok(None); }
    let named = abi_register_names(asm).ok_or(())?;
    let mut lines: Vec<Text> = vec![];
    for line in splitlines(&named) { lines.push(squash(&clean_asm_line(line))); }
    let kept: Vec<Text> = lines.into_iter().filter(|l| !l.is_empty() && !txt(l).starts_with("glabel ") && !txt(l).starts_with("endlabel ")).collect();
    let text: Text = kept.join(&'\n');
    let Some(target) = full_named(&channel_asm(), 0, &text) else { return Ok(None) };
    let (lp, rd, ex) = (nreq(&text, &target, "loop"), nreq(&text, &target, "read"), nreq(&text, &target, "exit"));
    if lp == rd || lp == ex || rd == ex { return Ok(None); }
    let Some(part) = view(source, name) else { return Ok(None) };
    let end = match close(&part.clean, part.opening, '{', '}') { Some(e) if e != 0 => e, _ => return Ok(None) };
    let body = slice(&part.clean, part.opening + 1, end.wrapping_sub(1));
    let Some(m) = full_named(&channel_body(), VERBOSE, body) else { return Ok(None) };
    let get = |k: &str| nreq(body, &m, k).to_vec();
    let (pointer, index, status, count, output, mbase) = (get("source"), get("index"), get("status"), get("count"), get("output"), get("base"));
    let distinct: BTreeSet<&Text> = [&pointer, &index, &status, &count, &output, &mbase].into_iter().collect();
    if distinct.len() != 6 { return Ok(None); }
    let sig = re(&format!(r"\bvoid\s+{}\s*\(\s*s32\s+{}\s*,\s*void\s*\*\s*{}\s*\)\s*$", txt(&escape(name)), txt(&count), txt(&output)));
    if sig.search(slice(&part.clean, 0, part.opening), 0).is_none() { return Ok(None); }
    let locals = nreq(body, &m, "locals");
    let mut types: BTreeMap<Text, Text> = BTreeMap::new();
    for d in re(&format!(r"(s32|u32|(?:M2C_UNK|void)\s*\*)\s*({IDENT})\s*;")).find_all(locals) {
        types.insert(g(locals, &d, 2).to_vec(), g(locals, &d, 1).iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect());
    }
    let ty = |k: &Text| types.get(k).map(|t| txt(t));
    if !matches!(ty(&pointer).as_deref(), Some("M2C_UNK*") | Some("void*")) || ty(&index).as_deref() != Some("s32") || ty(&status).as_deref() != Some("u32") { return Ok(None); }
    let tb = nreq(&text, &target, "base");
    let (base, offset): (Text, Text) = match find_at(tb, " + ", 0) { Some(p) => (tb[..p].to_vec(), tb[p + 3..].to_vec()), None => (tb.to_vec(), vec![]) };
    let moff = ng(body, &m, "offset").map(|t| t.to_vec());
    if base != mbase { return Ok(None); }
    let zero = cs("0");
    let a = intg(if offset.is_empty() { &zero } else { &offset })?;
    let b = intg(moff.as_deref().filter(|t| !t.is_empty()).unwrap_or(&zero))?;
    if a != b { return Ok(None); }
    let mut address = format!("(u8 *)&{}", txt(&base));
    if let Some(o) = moff.as_ref().filter(|t| !t.is_empty()) { address.push_str(&format!(" + {}", txt(o))); }
    let (p, i, s, c, o, r) = (txt(&pointer), txt(&index), txt(&status), txt(&count), txt(&output), row);
    let out = format!("
    struct {{ u8 bytes[6]; }} {r};
    u8 *{p};
    s32 {i};
    u32 {s};

    {p} = {address};
    for ({i} = 0; {i} < {c}; {i}++) {{
        {p}++;
    }}
    {r} = *(typeof({r}) *){p};
    {s} = (u32) ({r}.bytes[1] & 0xC0) >> 4;
    M2C_FIELD({o}, s8 *, 3) = (s8) {s};
    if ({s} == 0) {{
        M2C_FIELD({o}, s16 *, 0) = (s16) ({r}.bytes[3] | ((u8) {r}.bytes[4] << 8));
        M2C_FIELD({o}, u8 *, 2) = {r}.bytes[5];
    }}
");
    let mut res = source[..part.opening + 1].to_vec();
    res.extend(cs(&out));
    res.extend_from_slice(&source[end - 1..]);
    Ok(Some(res))
}

const VIEWS: [(&str, i128); 3] = [("lhu", 4), ("lbu", 6), ("lbu", 7)];

/// `stack_copy(asm)` with the default `views`: `(stack offset, input register)`.
pub fn stack_copy(asm: &[char]) -> R<Option<(i128, Text)>> {
    stack_copy_views(asm, &VIEWS)
}

/// `stack_copy(asm, views)` for an explicit `views` (measured_stack_drafts passes `lbu` at 4, 5 and 6).
pub fn stack_copy_views(asm: &[char], views: &[(&str, i128)]) -> R<Option<(i128, Text)>> {
    if !["lwl", "lwr", "swl", "swr"].iter().all(|op| has(asm, op)) { return Ok(None); }
    let named = abi_register_names(asm).ok_or(())?;
    let lines: Vec<Text> = splitlines(&named).into_iter().map(|l| strip(&clean_asm_line(l)).to_vec()).filter(|l| !l.is_empty()).collect();
    let joined: Text = lines.join(&'\n');
    let adjustments: Vec<Text> = re_m(&format!(r"^addiu\s+\$sp,\s*\$sp,\s*(-?{NUMBER})$")).find_all(&joined).iter().map(|m| g(&joined, m, 1).to_vec()).collect();
    if adjustments.len() != 2 { return Ok(None); }
    let (opening, closing) = (&adjustments[0], &adjustments[1]);
    if opening.first() != Some(&'-') || closing.first() == Some(&'-') { return Ok(None); }
    let frame = -intg(&opening[1..])?;
    let restore = intg(closing)?;
    if frame >= 0 || restore != -frame { return Ok(None); }
    let memory = format!(r"(\w+)\s+(\$\w+),\s*({NUMBER})?\((\$\w+)\)");
    let mut copies: Vec<(i128, Text)> = vec![];
    let zero = cs("0");
    for index in 0..lines.len() {
        if !txt(&lines[index]).starts_with("lwl") || index + 8 >= lines.len() { continue; }
        let ms: Vec<Option<Caps>> = lines[index..index + 9].iter().map(|l| full(&memory, l)).collect();
        if !ms.iter().all(|m| m.is_some()) { continue; }
        let (mut ops, mut regs, mut offsets, mut bases): (Vec<String>, Vec<Text>, Vec<Text>, Vec<Text>) = (vec![], vec![], vec![], vec![]);
        for (k, m) in ms.iter().enumerate() {
            let m = m.as_ref().unwrap();
            let l = &lines[index + k];
            ops.push(txt(g(l, m, 1)));
            regs.push(g(l, m, 2).to_vec());
            offsets.push(go(l, m, 3).map(|t| t.to_vec()).unwrap_or_else(|| zero.clone()));
            bases.push(g(l, m, 4).to_vec());
        }
        let mut at: Vec<i128> = vec![];
        for o in &offsets { at.push(intg(o)?); }
        let slot = at[4];
        let want_ops = ["lwl", "lwr", "lwl", "lwr", "swl", "swr", "swl", "swr", "lbu"];
        let b04: BTreeSet<&Text> = bases[..4].iter().collect();
        let b4: BTreeSet<&Text> = bases[4..].iter().collect();
        let sp = cs("$sp");
        if ops.iter().map(|s| s.as_str()).ne(want_ops)
            || at != [0, 3, 4, 7, slot, slot + 3, slot + 4, slot + 7, slot + 2]
            || slot.rem_euclid(2) != 0 || !(0 <= slot && slot <= -frame - 8)
            || b04.len() != 1 || bases[0] == sp || !(b4.len() == 1 && b4.contains(&sp))
            || regs[..4] != regs[4..8] || regs[..4] != [regs[0].clone(), regs[0].clone(), regs[2].clone(), regs[2].clone()]
            || regs[0] == regs[2] || regs[..4].contains(&bases[0]) { continue; }
        let mut reloads: BTreeSet<(Text, i128)> = BTreeSet::new();
        for l in &lines[index + 9..] {
            if let Some(m) = full(&memory, l) {
                if g(l, &m, 4) == sp.as_slice() { reloads.insert((g(l, &m, 1).to_vec(), intg(go(l, &m, 3).unwrap_or(&zero))?)); }
            }
        }
        let advance = format!(r"addiu\s+{b},\s*{b},\s*({NUMBER})", b = txt(&escape(&bases[0])));
        let wanted_ok = views.iter().all(|(op, off)| reloads.contains(&(cs(op), slot + off)));
        if !wanted_ok { continue; }
        let mut any = false;
        for l in &lines[index + 9..] {
            if let Some(h) = full(&advance, l) { if intg(g(l, &h, 1))? == 8 { any = true; break; } }
        }
        if any { copies.push((slot, bases[0].clone())); }
    }
    Ok(if copies.len() == 1 { Some(copies.remove(0)) } else { None })
}

/// `_bound(match, asm, source, context, resolve)`: `(extra declaration, bound text)`.
fn bound(m: &Named, body: &[char], asm: &[char], source: &[char], context: &[char], resolve: &dyn Fn(&[char]) -> Option<i128>) -> R<(Text, Text)> {
    if let Some(p) = ng(body, m, "plain") { if !p.is_empty() { return Ok((vec![], p.to_vec())); } }
    let base = nreq(body, m, "base").to_vec();
    let offset = intg(nreq(body, m, "offset"))?;
    if let Some(address) = resolve(&base) {
        let at = address + offset;
        if 0 <= at && at <= 0xFFFF_FFFF {
            let relocation = re(&format!(r"\blbu\s+\$\w+,\s*%lo\(\s*{}\s*\+\s*({NUMBER})\s*\)", txt(&base)));
            let mut n = 0;
            for h in relocation.find_all(asm) { if intg(g(asm, &h, 1))? == offset { n += 1; } }
            if n >= 2 {
                let alias = format!("D_{:08X}", at);
                let mut hay = source.to_vec();
                hay.push('\n');
                hay.extend_from_slice(context);
                if re(&format!(r"\b{alias}\b")).search(&hay, 0).is_none() && resolve(&cs(&alias)) == Some(at) {
                    return Ok((cs(&format!("extern u8 {alias};\n")), cs(&alias)));
                }
            }
        }
    }
    Ok((vec![], nreq(body, m, "bound").to_vec()))
}

/// `rewrite(source, name, asm, context='', resolve=None)`; `resolve` as a closure (`None` for no callback).
pub fn rewrite(source: &[char], name: &[char], asm: &[char], context: &[char], resolve: Option<&dyn Fn(&[char]) -> Option<i128>>) -> R<Option<Text>> {
    let count = count_sub(source, &cs("M2C_UNALIGNED32("));
    if count == 1 { return rewrite_channel(source, name, asm, context); }
    if count != 2 { return Ok(None); }
    let Some((slot, _)) = stack_copy(asm)? else { return Ok(None) };
    let Some(part) = view(source, name) else { return Ok(None) };
    let head = slice(&part.clean, 0, part.opening);
    let Some(signature) = re(&format!(r"\bvoid\s+{IDENT}\s*\(\s*u16\s*\*\s*({IDENT})\s*\)\s*$")).search(head, 0) else { return Ok(None) };
    let mut hay = source.to_vec();
    hay.push('\n');
    hay.extend_from_slice(context);
    if re(r"__m2c_unaligned_\w+").search(&hay, 0).is_some() { return Ok(None); }
    let mut declarations: BTreeMap<Text, Text> = BTreeMap::new();
    let mut cursor = part.opening + 1;
    let decl = re(&format!(r"\s*(M2C_UNK|s32|u32|u16|void)\s+(\*\s*)?({IDENT})\s*;"));
    while let Some(d) = decl.match_at(&part.clean, cursor) {
        let nm = g(&part.clean, &d, 3).to_vec();
        if declarations.contains_key(&nm) { return Ok(None); }
        let mut kind = g(&part.clean, &d, 1).to_vec();
        if go(&part.clean, &d, 2).is_some() { kind.push('*'); }
        declarations.insert(nm, kind);
        cursor = d[1].unwrap();
    }
    let ending = rstrip(slice(&part.clean, 0, part.end)).len() as isize - 1;
    let inner = if ending < 0 { &[][..] } else { slice(&part.clean, cursor, ending as usize) };
    let trimmed = lstrip(inner);
    let Some(m) = full_named(&draft_pattern(), VERBOSE, trimmed) else { return Ok(None) };
    let get = |k: &str| nreq(trimmed, &m, k).to_vec();
    if get("arg") != g(head, &signature, 1) { return Ok(None); }
    let mut required: BTreeMap<Text, Text> = BTreeMap::new();
    for (k, v) in [("word", "M2C_UNK"), ("half", "u16"), ("out", "u16*"), ("index", "s32"), ("status", "u32"), ("bytes", "void*")] {
        required.insert(get(k), cs(v));
    }
    let input = get("input");
    if required.len() != 6 { return Ok(None); }
    match declarations.get(&input).map(|t| txt(t)).as_deref() { Some("void*") | Some("M2C_UNK*") => {}, _ => return Ok(None) }
    required.insert(input.clone(), declarations[&input].clone());
    if declarations != required { return Ok(None); }
    let wanted = [slot, slot + 2, slot + 4, slot + 6, slot + 7];
    for (k, w) in ["word", "flag", "half", "first", "second"].iter().zip(wanted) {
        if hex_int(&get(k)[2..])? != w { return Ok(None); }
    }
    let mask = intg(&get("mask"))?;
    if !(0 <= mask && mask <= 0xFF) { return Ok(None); }
    let shift = intg(&get("shift"))?;
    if !(0 <= shift && shift <= 7) { return Ok(None); }
    let none = |_: &[char]| -> Option<i128> { None };
    let resolver: &dyn Fn(&[char]) -> Option<i128> = match resolve { Some(r) => r, None => &none };
    let (extra, bound_text) = if resolve.is_some() { bound(&m, trimmed, asm, source, context, resolver)? } else {
        // no callback: only the plain bound or the named one is read (an offset is still parsed, as Python does)
        if let Some(p) = ng(trimmed, &m, "plain") { if !p.is_empty() { (vec![], p.to_vec()) } else { (vec![], get("bound")) } }
        else { intg(nreq(trimmed, &m, "offset"))?; (vec![], get("bound")) }
    };
    let mut address = format!("(u8 *)&{}", txt(&get("source")));
    if let Some(o) = ng(trimmed, &m, "source_offset") { address.push_str(&format!(" + {}", txt(o))); }
    let sig_name = g(head, &signature, 1);
    let header = strip(&source[signature.get(0).copied().flatten().unwrap()..part.opening]).to_vec();
    let (mask_t, shift_t) = (txt(&get("mask")), txt(&get("shift")));
    let mut out = source[..signature[0].unwrap()].to_vec();
    out.extend(extra);
    out.extend(cs(&format!("struct __m2c_unaligned_output {{ u16 __m2c_unaligned_half0; u8 __m2c_unaligned_byte2; u8 __m2c_unaligned_byte3; u8 __m2c_unaligned_byte4; }};\n")));
    out.extend(header);
    out.extend(cs(&format!(" {{
    struct __m2c_unaligned_output *__m2c_unaligned_out = (struct __m2c_unaligned_output *){};
    u8 *__m2c_unaligned_src = {address};
    struct __m2c_unaligned_input {{
        u8 __m2c_unaligned_padding[2];
        u8 __m2c_unaligned_byte2;
        u8 __m2c_unaligned_byte3;
        u16 __m2c_unaligned_half4;
        u8 __m2c_unaligned_byte6;
        u8 __m2c_unaligned_byte7;
    }} __m2c_unaligned_row;
    int __m2c_unaligned_index;

    for (__m2c_unaligned_index = 0; __m2c_unaligned_index < {}; __m2c_unaligned_index++, __m2c_unaligned_src += 8, __m2c_unaligned_out++) {{
        __m2c_unaligned_row = *(struct __m2c_unaligned_input *)__m2c_unaligned_src;
        __m2c_unaligned_out->__m2c_unaligned_byte4 = (__m2c_unaligned_row.__m2c_unaligned_byte2 & {mask_t}) >> {shift_t};
        if (__m2c_unaligned_out->__m2c_unaligned_byte4 == 0) {{
            __m2c_unaligned_out->__m2c_unaligned_half0 = __m2c_unaligned_row.__m2c_unaligned_half4;
            __m2c_unaligned_out->__m2c_unaligned_byte2 = __m2c_unaligned_row.__m2c_unaligned_byte6;
            __m2c_unaligned_out->__m2c_unaligned_byte3 = __m2c_unaligned_row.__m2c_unaligned_byte7;
        }}
    }}
}}", txt(sig_name), txt(&bound_text))));
    out.extend_from_slice(&source[(ending + 1) as usize..]);
    Ok(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |r: R<Option<Text>>| match r { Ok(v) => opt(v, |t| s(&t)), Err(()) => "ni".into() };
    match name {
        "unaligned_stack_drafts.rewrite_channel" => Some(opt_text(rewrite_channel(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])))),
        "unaligned_stack_drafts.stack_copy" => Some(match stack_copy(&text(a[0])) {
            Ok(v) => opt(v, |(slot, reg)| tuple(&[slot.to_string(), s(&reg)])),
            Err(()) => "ni".into(),
        }),
        "unaligned_stack_drafts.rewrite" => {
            let table: Vec<(Text, i128)> = items(a[4]).iter().map(|p| { let it = items(p); (text(it[0]), int(it[1]) as i128) }).collect();
            let resolve = |n: &[char]| table.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let r = if a[5] == "1" { rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), Some(&resolve)) } else { rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), None) };
            Some(opt_text(r))
        }
        _ => None,
    }
}
