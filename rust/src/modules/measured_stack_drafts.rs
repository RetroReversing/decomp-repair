//! measured_stack_drafts.py: recover lost stack objects from KMC drafts with corroborating MIPS copies.
//! Public: [`applies`]`(asm)` and [`rewrite`]`(source, name, asm, context, resolve)`. `resolve` is the Python callable that maps
//! a symbol to its address (or `None`): it is a closure here, and the dispatch takes it as a `{symbol: address}` table plus a flag
//! saying whether Python was given a callable at all (the Python stand-in is `table.get`, see tests/modgen/measured_stack_drafts.py).
//! Complete; `None` (`ni`) only where the Python raises (an `int` beyond `i128` or `abi_register_names` handing back).
use super::channel_status_drafts as channel;
use super::fixed_code_stack as fixed_code;
use super::formatted_stack_draft as formatted;
use super::integer_repair_support::{integer, view, View, IDENT, NUMBER};
use super::message_frame_drafts as message;
use super::mips::abi_register_names;
use super::packet_write_stack as packet_write;
use super::pattern_repairs::{finditer, lstrip, re, re_m, rstrip, slice};
use super::stack_io_drafts as stack_io;
use super::unaligned_stack_drafts::stack_copy_views;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, IGNORECASE};
use crate::scan::py_isspace;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
/// `None`: Python raises.
type R<T> = Option<T>;
type Resolve<'a> = Option<&'a dyn Fn(&[char]) -> Option<i128>>;

const P: &str = "__m2c_copy_";
const VIEWS: [(&str, i128); 3] = [("lbu", 4), ("lbu", 5), ("lbu", 6)];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn has(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}
fn contains(t: &[char], s: &str) -> bool {
    super::pattern_repairs::contains(t, s)
}
fn full(p: &str, t: &[char]) -> Option<Caps> {
    fullmatch(&[&cs(p)], 0, t)
}
fn ng(re: &Regex, t: &[char], m: &Caps, name: &str) -> Option<Text> {
    let k = *re.names.get(name)?;
    match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(t[a..b].to_vec()),
        _ => None,
    }
}
fn nreq(re: &Regex, t: &[char], m: &Caps, name: &str) -> Text {
    ng(re, t, m, name).unwrap()
}
fn int(t: &[char]) -> R<i128> {
    integer(t)
}
fn s(t: &[char]) -> String {
    st(t)
}
fn split_join(line: &[char]) -> Text {
    line.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(&' ')
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_lines(asm)`: the register-named assembly with comments dropped, one stripped non-empty line each.
pub fn lines_of(asm: &[char]) -> R<Vec<Text>> {
    let named = abi_register_names(asm)?;
    let comments = re(r"/\*.*?\*/|#.*");
    Some(
        super::csource::splitlines(&named)
            .into_iter()
            .map(|raw| strip(&super::csource::sub(&comments, raw, &[])).to_vec())
            .filter(|l| !l.is_empty())
            .collect(),
    )
}

/// `MEMORY`: `(op, register, displacement or None, base)`.
fn memory(line: &[char]) -> Option<(Text, Text, Option<Text>, Text)> {
    let m = full(&format!(r"(\w+)\s+(\$\w+),\s*({NUMBER})?\((\$\w+)\)"), line)?;
    let g = |k: usize| match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(line[a..b].to_vec()),
        _ => None,
    };
    Some((g(1).unwrap(), g(2).unwrap(), g(3), g(4).unwrap()))
}
fn disp(d: &Option<Text>) -> R<i128> {
    match d {
        Some(t) => int(t),
        None => Some(0),
    }
}

/// `_outgoing_copy(lines)`.
fn outgoing_copy(lines: &[Text]) -> R<bool> {
    let offsets: [i128; 12] = [0, 3, 4, 7, 8, 11, 0, 3, 4, 7, 8, 11];
    let ops = ["lwl", "lwr", "lwl", "lwr", "lwl", "lwr", "swl", "swr", "swl", "swr", "swl", "swr"];
    for (i, line) in lines.iter().enumerate() {
        if !line.starts_with(&cs("lwl")) || i + 12 > lines.len() {
            continue;
        }
        let mem: Vec<_> = lines[i..i + 12].iter().map(|l| memory(l)).collect();
        if !mem.iter().all(|m| m.is_some()) {
            continue;
        }
        let mem: Vec<_> = mem.into_iter().map(|m| m.unwrap()).collect();
        if mem.iter().map(|m| st(&m.0)).collect::<Vec<_>>() != ops {
            continue;
        }
        let mut disps = vec![];
        for m in &mem {
            disps.push(disp(&m.2)?);
        }
        let regs: Vec<&Text> = mem.iter().map(|m| &m.1).collect();
        let bases: Vec<&Text> = mem.iter().map(|m| &m.3).collect();
        let sp = cs("$sp");
        let distinct = |v: &[&Text]| v.iter().collect::<std::collections::BTreeSet<_>>().len();
        let evens_odds = (0..6).all(|k| regs[2 * k] == regs[2 * k + 1]);
        if disps == offsets
            && regs[..6] == regs[6..]
            && evens_odds
            && distinct(&regs[..6]) == 3
            && bases[..6].iter().all(|b| **b == sp)
            && distinct(&bases[6..]) == 1
            && *bases[6] != sp
            && !regs.contains(&bases[6])
            && lines[..i].iter().any(|row| full(r"addiu\s+\$sp,\s*\$sp,\s*-(?:0x10|16)", row).is_some())
        {
            return Some(true);
        }
    }
    Some(false)
}

/// `_word_copy(lines, size=24)`.
fn word_copy(lines: &[Text]) -> R<bool> {
    let size: usize = 24;
    let prologue = rx(&[&cs(r"addiu\s+\$sp,\s*\$sp,\s*-(?:0x18|24)")], IGNORECASE);
    if !lines.iter().any(|l| prologue.match_at(l, 0).map_or(false, |m| m[1] == Some(l.len()))) {
        return Some(false);
    }
    let mems: Vec<Option<(Text, Text, Option<Text>, Text)>> = lines.iter().map(|l| memory(l)).collect();
    let sp = cs("$sp");
    let stack: Vec<&(Text, Text, Option<Text>, Text)> = mems.iter().flatten().filter(|m| m.0 == cs("sw") && m.3 == sp).collect();
    let mut stack_offsets = vec![];
    for m in &stack {
        stack_offsets.push(disp(&m.2)?);
    }
    let want: Vec<i128> = (0..size as i128).step_by(4).collect();
    if stack_offsets != want {
        return Some(false);
    }
    let first = mems.iter().position(|m| matches!(m, Some(m) if m.0 == cs("sw") && m.3 == sp)).unwrap_or(0);
    let lo = first.saturating_sub(3).min(first.max(3) - 3).max(0);
    let lo = if first >= 3 { first - 3 } else { 0 };
    let hi = (first as isize - 3 + (size / 2) as isize).max(0) as usize;
    let copies: Vec<&Option<(Text, Text, Option<Text>, Text)>> = mems[lo.min(mems.len())..hi.min(mems.len())].iter().collect();
    let _ = lo;
    if copies.len() != size / 2 || !copies.iter().all(|m| m.is_some()) {
        return Some(false);
    }
    let copies: Vec<&(Text, Text, Option<Text>, Text)> = copies.into_iter().map(|m| m.as_ref().unwrap()).collect();
    let mut loads: Vec<&(Text, Text, Option<Text>, Text)> = vec![];
    let mut offset = 0;
    while offset < size / 4 {
        let count = 3.min(size / 4 - offset);
        let a = (2 * offset).min(copies.len());
        let b = (2 * offset + count).min(copies.len());
        loads.extend(copies[a..b].iter().copied());
        offset += 3;
    }
    let bases: std::collections::BTreeSet<&Text> = loads.iter().map(|m| &m.3).collect();
    if loads.is_empty() || bases.len() != 1 || loads[0].3 == sp || !loads.iter().all(|m| m.0 == cs("lw")) {
        return Some(false);
    }
    let mut load_offsets = vec![];
    for m in &loads {
        load_offsets.push(disp(&m.2)?);
    }
    if load_offsets != want || loads.iter().map(|m| &m.1).ne(stack.iter().map(|m| &m.1)) {
        return Some(false);
    }
    for i in 0..lines.len().saturating_sub(2) {
        let shift = full(r"sll\s+(\$\w+),\s*\$\w+,\s*(?:2|0x2)", &lines[i]);
        let address = full(r"addu\s+(\$\w+),\s*(\$\w+),\s*\$sp", &lines[i + 1]);
        let load = &mems[i + 2];
        if let (Some(sh), Some(ad), Some(ld)) = (shift, address, load) {
            let (r1, a2, a1) = (super::pattern_repairs::group(&lines[i], &sh, 1), super::pattern_repairs::group(&lines[i + 1], &ad, 2), super::pattern_repairs::group(&lines[i + 1], &ad, 1));
            if r1 == a2 && ld.0 == cs("lw") && ld.3 == a1 {
                return Some(true);
            }
        }
    }
    Some(false)
}

/// `applies(asm)`: which other cached KMC drafts to regenerate.
pub fn applies(asm: &[char]) -> R<bool> {
    if contains(asm, "swr") && contains(asm, "lwr") {
        let copy = stack_copy_views(asm, &VIEWS).ok()?;
        if copy.is_some() || outgoing_copy(&lines_of(asm)?)? {
            return Some(true);
        }
    }
    if contains(asm, "swr") && contains(asm, "lbu") && stack_io::request_evidence(&lines_of(asm)?)? {
        return Some(true);
    }
    if contains(asm, stack_io::INODE_READ) && stack_io::inode_evidence(&lines_of(asm)?)? {
        return Some(true);
    }
    if contains(asm, "__osPfsGetOneChannelData") && channel::evidence(&lines_of(asm)?).ok()?.is_some() {
        return Some(true);
    }
    if contains(asm, "osCreateMesgQueue") && message::evidence(&lines_of(asm)?).ok()?.is_some() {
        return Some(true);
    }
    if contains(asm, "pakQueryStatus") && packet_write::applies(&lines_of(asm)?)? {
        return Some(true);
    }
    if contains(asm, fixed_code::BUILDER) && fixed_code::applies(&lines_of(asm)?).ok()? {
        return Some(true);
    }
    if contains(asm, "nor") && formatted::target(&lines_of(asm)?)?.is_some() {
        return Some(true);
    }
    Some(re(r"\(\$sp\)").find_all(asm).len() >= 6 && contains(asm, "sll") && word_copy(&lines_of(asm)?)?)
}

/// `_external(part, context, symbol, ctype)`: the declaration's span when only the draft uses it.
fn external(part: &View, context: &[char], symbol: &[char], ctype: &str) -> Option<(usize, usize)> {
    let sy = st(symbol);
    let m = re(&format!(r"\bextern\s+{ctype}\s+{sy}\s*;")).search(slice(&part.clean, 0, part.opening), 0)?;
    if has(&format!(r"\b{sy}\b"), context) || re(&format!(r"\b{sy}\b")).find_all(&part.clean).len() != 2 {
        return None;
    }
    Some((m[0].unwrap(), m[1].unwrap()))
}

/// `_body(part)`: `(locals as ordered pairs, flattened body, end)`; duplicate locals give `({}, '', end)`.
fn body_of(part: &View) -> (Vec<(Text, Text)>, Text, usize) {
    let end = rstrip(slice(&part.clean, 0, part.end)).len() as isize - 1;
    let region = if end < 0 { &part.clean[0..0] } else { slice(&part.clean, part.opening + 1, end as usize) };
    let mut body = split_join(region);
    let decl = re(&format!(r"(s8|u8|s16|u16|s32|u32|f32|void|M2C_UNK) (\*)?({IDENT}); "));
    let mut locals: Vec<(Text, Text)> = vec![];
    while let Some(hit) = decl.match_at(&body, 0) {
        let name = super::pattern_repairs::group(&body, &hit, 3).to_vec();
        if locals.iter().any(|(k, _)| *k == name) {
            return (vec![], vec![], end.max(0) as usize);
        }
        let mut ty = super::pattern_repairs::group(&body, &hit, 1).to_vec();
        if hit[4].is_some() {
            ty.push('*');
        }
        locals.push((name, ty));
        body = body[hit[1].unwrap()..].to_vec();
    }
    (locals, body, end.max(0) as usize)
}

fn dict_eq(loc: &[(Text, Text)], expected: &[(Option<Text>, Text)]) -> bool {
    let mut e: BTreeMap<Option<&Text>, &Text> = BTreeMap::new();
    for (k, v) in expected {
        e.insert(k.as_ref(), v);
    }
    let l: BTreeMap<Option<&Text>, &Text> = loc.iter().map(|(k, v)| (Some(k), v)).collect();
    e == l
}

fn dict_len(expected: &[(Option<Text>, Text)]) -> usize {
    expected.iter().map(|(k, _)| k).collect::<std::collections::BTreeSet<_>>().len()
}

fn params_re(name: &[char]) -> Regex {
    re(&format!(r"(\bvoid\s+{}\s*\(\s*([^()]*)\))\s*$", st(&escape(name))))
}

fn spans(base: &[char]) -> Vec<(Option<Text>, Text)> {
    (0..4).map(|i| (Some(cs(&format!("sp{i}"))), cs("s8"))).chain([(Some(base.to_vec()), vec![])]).take(4).collect()
}

fn outgoing_pattern() -> String {
    [
        format!(r"(?:(?P<read>{IDENT}) = (?P<payload>{IDENT}); )?"),
        format!(r"(?P<dest>{IDENT}) = &(?P<base>{IDENT}); "),
        format!(r"(?:(?P<write>{IDENT}) = &sp4; )?(?:(?P<clear>{IDENT}) = 3; )?"),
        format!(r"(?P<ready>{IDENT}) = (?P<ready_value>{NUMBER}); "),
        format!(r"(?P<bytes>(?:sp[0-3] = (?:{NUMBER}|{IDENT}); ){{4}})"),
        format!(
            r"(?:do {{ \*(?P=write) = \*(?P=read); (?P=write) \+= 1; (?P=read) \+= 1; }} while \(\(s32\) (?P=write) < \(s32\) &spC\); (?P<counter>{IDENT}) = 3; )?"
        ),
        format!(r"do {{ \*(?P=dest) = 0; (?P<loop>{IDENT}) -= 1; (?P=dest) \+= 1; }} while \((?P=loop) >= 0\); "),
        r"M2C_FIELD\((?P=dest), s8 \*, 0\) = M2C_UNALIGNED32\(sp0\); M2C_FIELD\((?P=dest), M2C_UNK \*, 4\) = M2C_UNALIGNED32\(sp4\); M2C_FIELD\((?P=dest), M2C_UNK \*, 8\) = M2C_UNALIGNED32\(sp8\); ".to_string(),
        format!(r"M2C_FIELD\((?P=dest), s8 \*, 0xC\) = (?P<end>{NUMBER});"),
    ]
    .concat()
}

fn relocated_pattern() -> String {
    [
        format!(r"(?:(?P<read>{IDENT}) = (?P<payload>{IDENT}); )?"),
        format!(r"(?P<dest>{IDENT}) = (?:\(char \*\))?&(?P<base>{IDENT}) \+ (?P<offset>{NUMBER}); "),
        format!(r"(?:(?P<write>{IDENT}) = &sp4; |(?P<clear>{IDENT}) = 3; )"),
        format!(r"M2C_FIELD\(&(?P=base), s32 \*, (?P<ready>{NUMBER})\) = 1; "),
        format!(r"sp0 = (?P<byte0>{NUMBER}); sp1 = (?P<byte1>{NUMBER}); sp2 = (?P<byte2>{NUMBER}); sp3 = (?P<arg>{IDENT}); "),
        format!(
            r"(?:do {{ \*(?P=write) = \*(?P=read); (?P=write) \+= 1; (?P=read) \+= 1; }} while \(\(s32\) (?P=write) < \(s32\) &spC\); (?P<counter>{IDENT}) = 3; )?"
        ),
        format!(r"do {{ \*(?P=dest) = 0; (?P<loop>{IDENT}) -= 1; (?P=dest) \+= 1; }} while \((?P=loop) >= 0\); "),
        r"M2C_FIELD\((?P=dest), s8 \*, 0\) = M2C_UNALIGNED32\(sp0\); M2C_FIELD\((?P=dest), M2C_UNK \*, 4\) = M2C_UNALIGNED32\(sp4\); M2C_FIELD\((?P=dest), M2C_UNK \*, 8\) = M2C_UNALIGNED32\(sp8\); ".to_string(),
        format!(r"M2C_FIELD\((?P=dest), s8 \*, 0xC\) = (?P<end>{NUMBER});"),
    ]
    .concat()
}

fn incoming_pattern() -> String {
    [
        format!(r"(?P<out>{IDENT}) = (?P<arg>{IDENT}); (?P<flags>{IDENT}) = 0; "),
        format!(r"(?P<input>{IDENT}) = (?:\(char \*\))?&(?P<source>{IDENT})(?: \+ (?P<offset>{NUMBER}))?; "),
        format!(r"(?P<index>{IDENT}) = 0; "),
        format!(
            r"if \(\(s32\) (?P<count>{IDENT}|M2C_FIELD\(&(?P<count_base>{IDENT}), u8 \*, (?P<count_off>{NUMBER})\)) > 0\) {{ (?P<bytes>{IDENT}) = (?P=arg) \+ 2; do {{ "
        ),
        r"sp0 = M2C_UNALIGNED32\(M2C_FIELD\((?P=input), M2C_UNK \*, 0\)\); sp4 = M2C_UNALIGNED32\(M2C_FIELD\((?P=input), M2C_UNK \*, 4\)\); ".to_string(),
        format!(r"(?P<status>{IDENT}) = \(u32\) \(sp2 & (?P<mask>{NUMBER})\) >> (?P<shift>{NUMBER}); "),
        r"M2C_FIELD\((?P=bytes), s8 \*, 1\) = \(s8\) (?P=status); if \((?P=status) == 0\) { \*(?P=out) = sp4 \| \(sp5 << 8\); (?P=flags) \|= 1 << (?P=index); M2C_FIELD\((?P=bytes), u8 \*, 0\) = sp6; } (?P=index) \+= 1; (?P=input) \+= 8; (?P=bytes) \+= 4; (?P=out) \+= 4; } ".to_string(),
        format!(r"while \((?P=index) < \(s32\) (?P=count)\); }} \*(?P<return>{IDENT}) = (?P=flags);"),
    ]
    .concat()
}

/// `_relocated_packet(...)`.
fn relocated_packet(part: &View, name: &[char], context: &[char], loc: &[(Text, Text)], body: &[char], end: usize, lines: &[Text]) -> R<Option<Text>> {
    let pattern = cs(&relocated_pattern());
    let probe = rx(&[&pattern], 0);
    let Some(m) = fullmatch(&[&pattern], 0, body) else { return Some(None) };
    let g = |k: &str| ng(&probe, body, &m, k);
    let signature = params_re(name).search(slice(&part.clean, 0, part.opening), 0);
    let mut expected: Vec<(Option<Text>, Text)> = (0..4).map(|i| (Some(cs(&format!("sp{i}"))), cs("s8"))).collect();
    expected.push((g("dest"), cs("s8*")));
    expected.push((g("loop"), cs("s32")));
    let payload = g("payload");
    if payload.is_some() {
        expected.push((Some(cs("sp4")), cs("u8")));
        expected.push((Some(cs("spC")), cs("M2C_UNK")));
        expected.push((g("read"), cs("u8*")));
        expected.push((g("write"), cs("u8*")));
    }
    let base = g("base").unwrap();
    let arg = g("arg").unwrap();
    let mut params = format!("s8 {}", st(&arg));
    if let Some(p) = &payload {
        params.push_str(&format!(", u8 *{}", st(p)));
    }
    let Some(signature) = signature else { return Some(None) };
    let sig_text = |k: usize| -> Text { match (signature[2 * k], signature[2 * k + 1]) { (Some(a), Some(b)) => part.clean[a..b].to_vec(), _ => vec![] } };
    let counter_or_clear = if payload.is_some() { g("counter") } else { g("clear") };
    let bs = st(&base);
    if !dict_eq(loc, &expected)
        || st(&sig_text(2)) != params
        || g("loop") != counter_or_clear
        || !has(&format!(r"\bextern M2C_UNK {bs};"), slice(&part.clean, 0, part.opening))
        || has(&format!(r"\bvolatile\b[^;{{}}\n]*\b{bs}\b"), context)
    {
        return Some(None);
    }
    let text: Text = lines.iter().map(|l| split_join(l)).collect::<Vec<_>>().join(&'\n');
    let (offset, ready) = (g("offset").unwrap(), g("ready").unwrap());
    for (op, off) in [("addiu", &offset), ("sw", &ready)] {
        let region = re(&format!(r"{op} [^\n]+%lo\({bs} \+ (?:\()?({NUMBER})(?: & 0xFFFF\))?\)")).find_all(&text);
        let want = int(off)?;
        let mut found = false;
        for r in &region {
            if int(super::pattern_repairs::group(&text, r, 1))? == want {
                found = true;
                break;
            }
        }
        if !found {
            return Some(None);
        }
    }
    let dests = re(&format!(r"addiu (\$\w+), \$zero, ({NUMBER})\nsb \1, ({NUMBER})?\(\$sp\)")).find_all(&text);
    let mut values = vec![];
    for i in 0..3 {
        values.push(int(&g(&format!("byte{i}")).unwrap())?);
    }
    let mut pairs: Vec<(i128, i128)> = vec![];
    for d in &dests {
        let off = match (d[6], d[7]) {
            (Some(a), Some(b)) => int(&text[a..b])?,
            _ => 0,
        };
        pairs.push((off, int(super::pattern_repairs::group(&text, d, 2))?));
    }
    let want: Vec<(i128, i128)> = values.iter().enumerate().map(|(i, v)| (i as i128, *v)).collect();
    if pairs != want || !has(r"sb \$a0, (?:0x3|3)\(\$sp\)", &text) {
        return Some(None);
    }
    let end_value = int(&g("end").unwrap())?;
    let mut ok = false;
    for m2 in re(&format!(r"addiu (\$\w+), \$zero, ({NUMBER})\nsb \1, (?:0x[cC]|12)\(\$\w+\)")).find_all(&text) {
        if int(super::pattern_repairs::group(&text, &m2, 2))? == end_value {
            ok = true;
            break;
        }
    }
    if !ok {
        return Some(None);
    }
    if payload.is_some() {
        let copied = has(r"lbu (\$\w+), (?:0x0|0)?\(\$a1\)\nsb \1, (?:0x0|0)?\(\$\w+\)", &text);
        let slots = [4, 12].iter().all(|slot| {
            rx(&[&cs(&format!(r"addiu \$\w+, \$sp, (?:0x{slot:X}|{slot})(?:\n|$)"))], IGNORECASE).search(&text, 0).is_some()
        });
        if !copied || !slots {
            return Some(None);
        }
    }
    let p = P;
    let initial: String = values.iter().enumerate().map(|(i, v)| format!("    {p}packet.bytes[{i}] = {v};\n")).collect();
    let source_decl = if payload.is_some() { format!("    u8 *{p}src;\n") } else { String::new() };
    let fill = match &payload {
        Some(pl) => format!("    {p}src = {};\n    for ({p}i = 4; {p}i < 12; {p}i++) {p}packet.bytes[{p}i] = *{p}src++;\n", st(pl)),
        None => String::new(),
    };
    let counter = format!("    {p}i = 3;\n");
    let (before, after) = if payload.is_some() { (String::new(), counter) } else { (counter, String::new()) };
    let body_text = format!(
        "typedef struct {{ u8 bytes[12]; }} {p}packet_t;\n{} {{\n    {p}packet_t {p}packet;\n    s32 {p}i;\n    s8 *{p}dst;\n{source_decl}\n    {p}dst = (char *)&{bs} + {};\n{before}    M2C_FIELD(&{bs}, s32 *, {}) = 1;\n{initial}    {p}packet.bytes[3] = {};\n{fill}{after}    do {{\n        *{p}dst = 0;\n        {p}i -= 1;\n        {p}dst += 1;\n    }} while ({p}i >= 0);\n    *({p}packet_t *){p}dst = {p}packet;\n    M2C_FIELD({p}dst, u8 *, 0xC) = {};\n}}",
        st(&sig_text(1)),
        st(&offset),
        st(&ready),
        st(&arg),
        st(&g("end").unwrap()),
    );
    Some(Some(cat(&[slice(&part.source, 0, signature[0].unwrap()), &cs(&body_text), super::pattern_repairs::slice_from(&part.source, end + 1)])))
}

/// `_packet(...)`.
fn packet(part: &View, name: &[char], context: &[char], loc: &[(Text, Text)], body: &[char], end: usize) -> R<Option<Text>> {
    let pattern = cs(&outgoing_pattern());
    let probe = rx(&[&pattern], 0);
    let m = fullmatch(&[&pattern], 0, body);
    let signature = params_re(name).search(slice(&part.clean, 0, part.opening), 0);
    let (Some(m), Some(signature)) = (m, signature) else { return Some(None) };
    let g = |k: &str| ng(&probe, body, &m, k);
    let sig_text = |k: usize| -> Text { match (signature[2 * k], signature[2 * k + 1]) { (Some(a), Some(b)) => part.clean[a..b].to_vec(), _ => vec![] } };
    let params_text = sig_text(2);
    let Some(params) = full(&format!(r"[su]8 ({IDENT})(?:, u8 \*({IDENT}))?"), &params_text) else { return Some(None) };
    let pg = |k: usize| match (params[2 * k], params[2 * k + 1]) { (Some(a), Some(b)) => Some(params_text[a..b].to_vec()), _ => None };
    let payload = g("payload");
    if pg(2) != payload {
        return Some(None);
    }
    let bytes = g("bytes").unwrap();
    let slots: Vec<(Text, Text)> = re(&format!(r"sp([0-3]) = ({NUMBER}|{IDENT});"))
        .find_all(&bytes)
        .iter()
        .map(|x| (super::pattern_repairs::group(&bytes, x, 1).to_vec(), super::pattern_repairs::group(&bytes, x, 2).to_vec()))
        .collect();
    let page = pg(1).unwrap();
    if slots.iter().map(|x| st(&x.0)).collect::<Vec<_>>() != ["0", "1", "2", "3"] || slots.last().map(|x| &x.1) != Some(&page) {
        return Some(None);
    }
    for (_, value) in &slots[..3] {
        if full(NUMBER, value).is_none() || int(value)? > 255 {
            return Some(None);
        }
    }
    let transfer = payload.is_some();
    let mut types: Vec<(Option<Text>, Text)> = (0..4).map(|i| (Some(cs(&format!("sp{i}"))), cs("s8"))).collect();
    types.push((g("dest"), cs("s8*")));
    types.push((g("loop"), cs("s32")));
    if transfer {
        types.push((Some(cs("sp4")), cs("u8")));
        types.push((Some(cs("spC")), cs("M2C_UNK")));
        types.push((g("read"), cs("u8*")));
        types.push((g("write"), cs("u8*")));
    }
    let counter_or_clear = if transfer { g("counter") } else { g("clear") };
    if !dict_eq(loc, &types) || dict_len(&types) != if transfer { 10 } else { 6 } || g("loop") != counter_or_clear {
        return Some(None);
    }
    let base = g("base").unwrap();
    let Some(decl) = external(part, context, &base, "s8") else { return Some(None) };
    let p = P;
    let initial: String = slots.iter().map(|(i, v)| format!("    {p}packet.bytes[{}] = {};\n", st(i), st(v))).collect();
    let cursor = match &payload {
        Some(pl) => format!("    u8 *{p}src = {};\n", st(pl)),
        None => String::new(),
    };
    let fill = if transfer { format!("    for ({p}i = 4; {p}i < 12; {p}i++) {p}packet.bytes[{p}i] = *{p}src++;\n") } else { String::new() };
    let b = st(&base);
    let tail = format!(
        "typedef struct {{ u8 bytes[12]; }} {p}packet_t;\n{} {{\n    {p}packet_t {p}packet;\n    u8 *{p}dst = {b};\n{cursor}    s32 {p}i;\n\n    {} = {};\n{initial}{fill}    for ({p}i = 3; {p}i >= 0; {p}i--) *{p}dst++ = 0;\n    *({p}packet_t *){p}dst = {p}packet;\n    {p}dst[12] = {};\n}}",
        st(&sig_text(1)),
        st(&g("ready").unwrap()),
        st(&g("ready_value").unwrap()),
        st(&g("end").unwrap()),
    );
    Some(Some(cat(&[
        slice(&part.source, 0, decl.0),
        &cs(&format!("extern u8 {b}[];")),
        slice(&part.source, decl.1, signature[0].unwrap()),
        &cs(&tail),
        super::pattern_repairs::slice_from(&part.source, end + 1),
    ])))
}

/// `_reply(...)`.
fn reply(part: &View, name: &[char], context: &[char], loc: &[(Text, Text)], body: &[char], end: usize, lines: &[Text], resolve: Resolve) -> R<Option<Text>> {
    let pattern = cs(&incoming_pattern());
    let probe = rx(&[&pattern], 0);
    let m = fullmatch(&[&pattern], 0, body);
    let signature = params_re(name).search(slice(&part.clean, 0, part.opening), 0);
    let (Some(m), Some(signature)) = (m, signature) else { return Some(None) };
    let g = |k: &str| ng(&probe, body, &m, k);
    let sig_text = |k: usize| -> Text { match (signature[2 * k], signature[2 * k + 1]) { (Some(a), Some(b)) => part.clean[a..b].to_vec(), _ => vec![] } };
    let params_text = sig_text(2);
    let Some(params) = full(&format!(r"s8 \*({IDENT}), s16 \*({IDENT})"), &params_text) else { return Some(None) };
    let pg = |k: usize| params_text[params[2 * k].unwrap()..params[2 * k + 1].unwrap()].to_vec();
    if pg(1) != g("return").unwrap() || pg(2) != g("arg").unwrap() {
        return Some(None);
    }
    let offset = g("offset");
    let mut types: Vec<(Option<Text>, Text)> = vec![
        (Some(cs("sp0")), cs("M2C_UNK")),
        (Some(cs("sp4")), cs("u8")),
        (g("out"), cs("s16*")),
        (g("input"), cs("M2C_UNK*")),
        (g("flags"), cs("s8")),
        (g("index"), cs("s32")),
        (g("bytes"), cs("void*")),
        (g("status"), cs("u32")),
    ];
    if offset.is_some() {
        let input = g("input");
        for t in types.iter_mut() {
            if t.0 == input {
                t.1 = cs("void*");
            }
        }
    }
    if !dict_eq(loc, &types) || dict_len(&types) != 8 || int(&g("mask").unwrap())? > 255 || int(&g("shift").unwrap())? > 7 {
        return Some(None);
    }
    let mut source = g("source").unwrap();
    let mut count = g("count").unwrap();
    let mut prefix = slice(&part.source, 0, signature[0].unwrap()).to_vec();
    if let Some(count_base) = g("count_base") {
        let (Some(offset), Some(resolve)) = (offset.clone(), resolve) else { return Some(None) };
        let count_off = int(&g("count_off").unwrap())?;
        let text: Text = lines.iter().map(|l| split_join(l)).collect::<Vec<_>>().join(&'\n');
        let cb = st(&count_base);
        let bound = re(&format!(r"lui (\$\w+), %hi\({cb} \+ ({NUMBER})\)\nlbu \1, %lo\({cb} \+ \2\)\(\1\)"));
        let mut offsets = vec![];
        for h in bound.find_all(&text) {
            offsets.push(int(super::pattern_repairs::group(&text, &h, 2))?);
        }
        let ss = st(&source);
        let cursor = re(&format!(r"lui (\$\w+), %hi\({ss} \+ ({NUMBER})\)\naddiu \1, \1, %lo\({ss} \+ \2\)"));
        let want = int(&offset)?;
        let mut found = false;
        for h in cursor.find_all(&text) {
            if int(super::pattern_repairs::group(&text, &h, 2))? == want {
                found = true;
                break;
            }
        }
        if !found {
            return Some(None);
        }
        let base = resolve(&count_base);
        let Some(base) = base else { return Some(None) };
        if offsets != [count_off, count_off] || !(0..=0xffff_ffff).contains(&(base + count_off)) {
            return Some(None);
        }
        let c = format!("D_{:08X}", base + count_off);
        let hay = cat(&[&part.clean, context]);
        if has(&format!(r"\b{c}\b"), &hay) {
            return Some(None);
        }
        prefix.extend(cs(&format!("extern u8 {c};\n")));
        count = cs(&c);
        source = cs(&format!("(u8 *)&{ss} + {}", st(&offset)));
    } else {
        if offset.is_some() {
            return Some(None);
        }
        let Some(decl) = external(part, context, &source, "M2C_UNK") else { return Some(None) };
        prefix = cat(&[slice(&part.source, 0, decl.0), &cs(&format!("extern u8 {}[];", st(&source))), slice(&part.source, decl.1, signature[0].unwrap())]);
    }
    let p = P;
    let (arg, mask, shift, ret) = (st(&g("arg").unwrap()), st(&g("mask").unwrap()), st(&g("shift").unwrap()), st(&g("return").unwrap()));
    let text = format!(
        "typedef struct {{ u8 bytes[8]; }} {p}reply_t;\ntypedef struct {{ u16 word; u8 status; u8 error; }} {p}output_t;\n{} {{\n    {p}output_t *{p}out = ({p}output_t *){arg};\n    u8 *{p}cursor;\n    {p}reply_t {p}reply;\n    int {p}i;\n    u8 {p}flags = 0;\n    {p}cursor = {};\n    for ({p}i = 0; {p}i < {}; {p}i++, {p}cursor += 8, {p}out++) {{\n        {p}reply = *({p}reply_t *){p}cursor;\n        {p}out->error = ({p}reply.bytes[2] & {mask}) >> {shift};\n        if ({p}out->error == 0) {{\n            {p}out->word = {p}reply.bytes[4] | ({p}reply.bytes[5] << 8);\n            {p}out->status = {p}reply.bytes[6];\n            {p}flags |= 1 << {p}i;\n        }}\n    }}\n    *{ret} = {p}flags;\n}}",
        st(&sig_text(1)),
        st(&source),
        st(&count),
    );
    Some(Some(cat(&[&prefix, &cs(&text), super::pattern_repairs::slice_from(&part.source, end + 1)])))
}

/// `_words(...)`.
fn words(part: &View, name: &[char], context: &[char], loc: &[(Text, Text)], body: &[char], end: usize, lines: &[Text]) -> R<Option<Text>> {
    let Some(sig) = re(&format!(r"\bs32\s+{}\(s32 ({IDENT})\)\s*$", st(&escape(name)))).search(slice(&part.clean, 0, part.opening), 0) else { return Some(None) };
    let sig_arg = part.clean[sig[2].unwrap()..sig[3].unwrap()].to_vec();
    let run = re(&format!(r"(sp[0-9A-F]+) = M2C_FIELD\(&({IDENT}), s32 \*, ({NUMBER})\);"));
    let mut stores: Vec<(Text, Text, Text)> = vec![];
    let mut rest = body.to_vec();
    while let Some(h) = run.match_at(&rest, 0) {
        let gs = |k: usize| super::pattern_repairs::group(&rest, &h, k).to_vec();
        stores.push((gs(1), gs(2), gs(3)));
        let e = h[1].unwrap();
        rest = lstrip(&rest[e..]).to_vec();
    }
    let result = full(&format!(r"return \*\(\(({IDENT}) \* 4\) \+ sp\);"), &rest);
    let want: Vec<i128> = (0..24).step_by(4).collect();
    let Some(result) = result else { return Some(None) };
    let index = super::pattern_repairs::group(&rest, &result, 1).to_vec();
    if index != sig_arg || stores.len() != 6 || !word_copy(lines)? {
        return Some(None);
    }
    let mut offs = vec![];
    for x in &stores {
        offs.push(int(&x.2)?);
    }
    if offs != want {
        return Some(None);
    }
    let mut locs = vec![];
    for x in &stores {
        let mut t = cs("0x");
        t.extend_from_slice(&x.0[2..]);
        locs.push(int(&t)?);
    }
    let expected: Vec<(Option<Text>, Text)> = stores.iter().map(|x| (Some(x.0.clone()), cs("s32"))).collect();
    let bases: std::collections::BTreeSet<&Text> = stores.iter().map(|x| &x.1).collect();
    if locs != want || !dict_eq(loc, &expected) || bases.len() != 1 {
        return Some(None);
    }
    let base = st(&stores[0].1);
    let Some(decl) = re(&format!(r"\bextern (?:M2C_UNK|s32) {base};")).search(slice(&part.clean, 0, part.opening), 0) else { return Some(None) };
    if has(&format!(r"\b{base}\b"), context) || re(&format!(r"\b{base}\b")).find_all(&part.clean).len() != 7 {
        return Some(None);
    }
    let p = P;
    let text = format!(
        "typedef struct {{ s32 words[6]; }} {p}words_t;\nextern {p}words_t {base};"
    );
    let tail = format!("\n    {p}words_t {p}table = {base};\n    return {p}table.words[{}];\n}}", st(&index));
    Some(Some(cat(&[
        slice(&part.source, 0, decl[0].unwrap()),
        &cs(&text),
        slice(&part.source, decl[1].unwrap(), part.opening + 1),
        &cs(&tail),
        super::pattern_repairs::slice_from(&part.source, end + 1),
    ])))
}

/// `rewrite(source, name, asm, context='', resolve=None)`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], context: &[char], resolve: Resolve) -> R<Option<Text>> {
    if contains(source, "__osPfsGetOneChannelData") && contains(asm, "__osPfsGetOneChannelData") {
        if let Some(fixed) = channel::rewrite(source, name, context, &lines_of(asm)?).ok()?.filter(|t| !t.is_empty()) {
            return Some(Some(fixed));
        }
    }
    if contains(source, "osCreateMesgQueue") && contains(asm, "osCreateMesgQueue") {
        if let Some(fixed) = message::rewrite(source, name, context, &lines_of(asm)?).ok()?.filter(|t| !t.is_empty()) {
            return Some(Some(fixed));
        }
    }
    if contains(source, "u8 sp") && contains(asm, "nor") {
        if let Some(target) = formatted::target(&lines_of(asm)?)? {
            if let Some(fixed) = formatted::rewrite(source, name, context, &target)?.filter(|t| !t.is_empty()) {
                return Some(Some(fixed));
            }
        }
    }
    let hay = cat(&[source, &cs("\n"), context]);
    let tokens = ["M2C_UNALIGNED32(", "+ sp)", stack_io::INODE_READ, fixed_code::BUILDER];
    if !tokens.iter().any(|t| contains(source, t))
        || has(r"\b__m2c_copy_\w+\b", &hay)
        || re_m(r"^\s*#\s*define\s+(bytes|word|status|error|words)\b").search(&hay, 0).is_some()
    {
        return Some(None);
    }
    let Some(part) = view(source, name) else { return Some(None) };
    let (loc, body, end) = body_of(&part);
    let lines = lines_of(asm)?;
    let some = |x: Option<Text>| x.filter(|t| !t.is_empty());
    if contains(source, "pakQueryStatus") {
        if let Some(fixed) = some(packet_write::rewrite(&part, name, context, &loc, &body, end as isize, &lines).ok()?) {
            return Some(Some(fixed));
        }
    }
    if contains(source, fixed_code::BUILDER) {
        let map: BTreeMap<Text, Text> = loc.iter().cloned().collect();
        if let Some(fixed) = some(fixed_code::rewrite(&part, name, &map, &body, end, &lines).ok()?) {
            return Some(Some(fixed));
        }
    }
    if contains(source, stack_io::INODE_READ) {
        if let Some(fixed) = some(stack_io::inode(&part, name, context, &loc, &body, end as isize, &lines)?) {
            return Some(Some(fixed));
        }
    }
    if contains(source, "M2C_UNALIGNED32(sp0)") {
        if let Some(fixed) = some(stack_io::request(&part, name, context, &loc, &body, end as isize, &lines, resolve)?) {
            return Some(Some(fixed));
        }
    }
    if outgoing_copy(&lines)? {
        if let Some(t) = some(packet(&part, name, context, &loc, &body, end)?) {
            return Some(Some(t));
        }
        return Some(some(relocated_packet(&part, name, context, &loc, &body, end, &lines)?));
    }
    if let Some((slot, _)) = stack_copy_views(asm, &VIEWS).ok()? {
        if slot == 0 {
            return Some(some(reply(&part, name, context, &loc, &body, end, &lines, resolve)?));
        }
    }
    Some(some(words(&part, name, context, &loc, &body, end, &lines)?))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_stack_drafts.applies" => {
            if a.len() != 1 || a[0] == "none" {
                return Some("ni".into());
            }
            Some(applies(&text(a[0])).map_or("ni".into(), b))
        }
        "measured_stack_drafts.rewrite" => {
            if a.len() != 6 || a[..4].iter().any(|x| *x == "none") || !a[4].starts_with('[') {
                return Some("ni".into());
            }
            let table: Vec<(Text, i128)> = items(a[4]).iter().map(|p| { let it = items(p); (text(it[0]), it[1].parse().unwrap()) }).collect();
            let f = move |n: &[char]| table.iter().find(|(k, _)| k == n).map(|(_, v)| *v);
            let (src, nm, asm, ctx) = (text(a[0]), text(a[1]), text(a[2]), text(a[3]));
            let r = if a[5] == "1" { rewrite(&src, &nm, &asm, &ctx, Some(&f)) } else { rewrite(&src, &nm, &asm, &ctx, None) };
            Some(r.map_or("ni".into(), |x| opt(x, |t| s_(&t))))
        }
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
